//! Music: cache MIDI playback through a small software synth.
//!
//! Tracks are decoded from cache index 6 (music) and 11 (fanfares) as
//! standard MIDI by [`rift_cache::music`]. This module parses that MIDI and
//! streams it through a channel-less oscillator bank, so a four-minute song
//! costs no render pass and starts as soon as the first note does.
//!
//! It is deliberately a game synth, not a General MIDI device: programs are
//! grouped into a handful of plucked, bowed, blown and struck voices. That
//! keeps the OSRS melodies and rhythms recognisable while the palette stays
//! light enough to mix under combat.

use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use rodio::Source;
use serde::Deserialize;

/// Mono samples per second. Plenty for the synth's simple waveforms.
pub const SAMPLE_RATE: u32 = 22_050;
/// Default volume for a music bed under combat.
pub const DEFAULT_MUSIC_VOLUME: f32 = 0.22;

/// A decoded song, with notes in seconds.
#[derive(Debug, Clone, Default)]
pub struct Song {
    pub notes: Vec<Note>,
    pub length: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Note {
    pub start: f32,
    pub end: f32,
    pub key: u8,
    pub velocity: u8,
    pub program: u8,
    /// Channel volume, 0..127.
    pub volume: u8,
    /// MIDI channel 9 is percussion.
    pub percussion: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EventKind {
    Tempo(u32),
    Program(u8),
    Volume(u8),
    NoteOff(u8),
    NoteOn(u8, u8),
}

#[derive(Debug, Clone, Copy)]
struct Event {
    tick: u64,
    priority: u8,
    channel: u8,
    kind: EventKind,
}

/// A note-on waiting for its note-off.
#[derive(Debug, Clone, Copy)]
struct HeldNote {
    start: f64,
    velocity: u8,
    program: u8,
    volume: u8,
}

type OpenNotes = BTreeMap<(u8, u8), Vec<HeldNote>>;

fn read_varint(data: &[u8], pos: &mut usize) -> Result<u32> {
    let mut value = 0u32;
    loop {
        let byte = *data.get(*pos).context("MIDI ended inside a varint")?;
        *pos += 1;
        value = (value << 7) | (byte & 0x7f) as u32;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        if value > 0x0fff_ffff {
            bail!("MIDI varint too long");
        }
    }
}

impl Song {
    /// Parse a standard MIDI file (`MThd`) from the cache decoder.
    pub fn parse(midi: &[u8]) -> Result<Self> {
        if midi.len() < 14 || &midi[0..4] != b"MThd" {
            bail!("not a standard MIDI file");
        }
        let header_len = u32::from_be_bytes(midi[4..8].try_into().unwrap()) as usize;
        let division = u16::from_be_bytes(midi[12..14].try_into().unwrap());
        if header_len < 6 || division == 0 {
            bail!("bad MIDI header");
        }
        let mut pos = 8 + header_len;
        let mut events = Vec::new();
        let mut track_count = 0usize;

        while pos + 8 <= midi.len() {
            let id = &midi[pos..pos + 4];
            let len = u32::from_be_bytes(midi[pos + 4..pos + 8].try_into().unwrap()) as usize;
            pos += 8;
            if pos + len > midi.len() {
                bail!("MIDI track runs past the file");
            }
            let end = pos + len;
            if id == b"MTrk" {
                track_count += 1;
                parse_track(midi, pos, end, &mut events)?;
            }
            pos = end;
        }
        if track_count == 0 {
            bail!("MIDI file has no tracks");
        }

        // Tempo comes from meta events; program, volume and pan are channel
        // state. Sort by tick, then by what must happen first at that tick.
        events.sort_by_key(|e| (e.tick, e.priority));

        let mut tempo = 500_000u32;
        let mut seconds = 0.0f64;
        let mut last_tick = 0u64;
        let mut programs = [0u8; 16];
        let mut volumes = [100u8; 16];
        let mut open: OpenNotes = BTreeMap::new();
        let mut notes = Vec::new();
        let mut last_time = 0.0f64;

        for event in &events {
            // Advance the clock to this event's tick using the tempo in
            // force since the previous event.
            if event.tick != last_tick {
                let ticks = (event.tick - last_tick) as f64;
                seconds += ticks * tempo as f64 / 1_000_000.0 / division as f64;
                last_tick = event.tick;
            }
            last_time = last_time.max(seconds);
            match event.kind {
                EventKind::Tempo(value) => tempo = value.max(1),
                EventKind::Program(program) => programs[event.channel as usize] = program & 0x7f,
                EventKind::Volume(volume) => volumes[event.channel as usize] = volume & 0x7f,
                EventKind::NoteOn(key, velocity) => {
                    if velocity == 0 {
                        close_note(&mut open, &mut notes, event.channel, key, seconds);
                    } else {
                        open.entry((event.channel, key))
                            .or_default()
                            .push(HeldNote {
                                start: seconds,
                                velocity,
                                program: programs[event.channel as usize],
                                volume: volumes[event.channel as usize],
                            });
                    }
                }
                EventKind::NoteOff(key) => {
                    close_note(&mut open, &mut notes, event.channel, key, seconds)
                }
            }
        }

        // Notes still held when the last event arrives ring out briefly.
        for ((channel, key), starts) in open {
            for held in starts {
                notes.push(Note {
                    start: held.start as f32,
                    end: (seconds.max(held.start) + 0.6) as f32,
                    key,
                    velocity: held.velocity,
                    program: held.program,
                    volume: held.volume,
                    percussion: channel == 9,
                });
            }
        }

        notes.sort_by(|a, b| a.start.total_cmp(&b.start));
        let length = notes
            .iter()
            .map(|note| note.end)
            .fold(last_time as f32 + 0.5, f32::max)
            .max(1.0);
        Ok(Self { notes, length })
    }

    /// Note count and length, for logs and dev tools.
    pub fn summary(&self) -> String {
        format!("{} notes, {:.1}s", self.notes.len(), self.length)
    }
}

fn close_note(open: &mut OpenNotes, notes: &mut Vec<Note>, channel: u8, key: u8, end: f64) {
    let Some(starts) = open.get_mut(&(channel, key)) else {
        return;
    };
    let Some(held) = starts.pop() else {
        return;
    };
    if starts.is_empty() {
        open.remove(&(channel, key));
    }
    // A zero-length note is a click; give it just enough to be heard.
    let end = end.max(held.start + 0.02);
    notes.push(Note {
        start: held.start as f32,
        end: end as f32,
        key,
        velocity: held.velocity,
        program: held.program,
        volume: held.volume,
        percussion: channel == 9,
    });
}

fn parse_track(midi: &[u8], mut pos: usize, end: usize, events: &mut Vec<Event>) -> Result<()> {
    let mut tick = 0u64;
    let mut running = 0u8;
    while pos < end {
        tick += read_varint(midi, &mut pos)? as u64;
        let mut status = *midi.get(pos).context("MIDI track ended inside an event")?;
        if status & 0x80 != 0 {
            pos += 1;
            running = status;
        } else {
            status = running;
            if status == 0 {
                bail!("MIDI running status without a status byte");
            }
        }

        match status {
            0xff => {
                let kind = *midi.get(pos).context("MIDI meta event has no type")?;
                pos += 1;
                let len = read_varint(midi, &mut pos)? as usize;
                let data = midi
                    .get(pos..pos + len)
                    .context("MIDI meta event runs past the track")?;
                pos += len;
                running = 0;
                match kind {
                    0x51 if len == 3 => {
                        events.push(Event {
                            tick,
                            priority: 0,
                            channel: 0,
                            kind: EventKind::Tempo(
                                ((data[0] as u32) << 16) | ((data[1] as u32) << 8) | data[2] as u32,
                            ),
                        });
                    }
                    0x2f => return Ok(()),
                    _ => {}
                }
            }
            0xf0 | 0xf7 => {
                let len = read_varint(midi, &mut pos)? as usize;
                pos = pos.checked_add(len).context("MIDI sysex offset overflow")?;
                if pos > end {
                    bail!("MIDI sysex runs past the track");
                }
                running = 0;
            }
            _ => {
                let channel = status & 0x0f;
                let kind = status & 0xf0;
                let (data1, data2) = match kind {
                    0x80 | 0x90 | 0xa0 | 0xb0 | 0xe0 => {
                        let first = *midi.get(pos).context("MIDI event runs past the track")?;
                        let second = *midi
                            .get(pos + 1)
                            .context("MIDI event runs past the track")?;
                        pos += 2;
                        (first, second)
                    }
                    0xc0 | 0xd0 => {
                        let first = *midi.get(pos).context("MIDI event runs past the track")?;
                        pos += 1;
                        (first, 0)
                    }
                    _ => bail!("unknown MIDI status {status:#x}"),
                };
                let priority = match kind {
                    0xc0 | 0xb0 => 1,
                    0x80 => 2,
                    _ => 3,
                };
                let kind = match kind {
                    0x90 if data2 > 0 => EventKind::NoteOn(data1 & 0x7f, data2 & 0x7f),
                    0x90 | 0x80 => EventKind::NoteOff(data1 & 0x7f),
                    0xc0 => EventKind::Program(data1 & 0x7f),
                    0xb0 if data1 == 7 => EventKind::Volume(data2 & 0x7f),
                    _ => continue,
                };
                events.push(Event {
                    tick,
                    priority,
                    channel,
                    kind,
                });
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wave {
    Sine,
    Triangle,
    Saw,
    Square,
    Pluck,
    Bell,
    Noise,
}

fn voice_for(program: u8, percussion: bool) -> (Wave, f32, f32, f32) {
    // (waveform, attack seconds, decay seconds, sustain level)
    if percussion {
        return (Wave::Noise, 0.005, 0.06, 0.0);
    }
    match program {
        0..=7 => (Wave::Pluck, 0.005, 0.28, 0.10),
        8..=15 => (Wave::Bell, 0.005, 0.45, 0.15),
        16..=23 => (Wave::Square, 0.01, 0.1, 0.65),
        24..=31 => (Wave::Pluck, 0.005, 0.18, 0.20),
        32..=39 => (Wave::Triangle, 0.01, 0.08, 0.70),
        40..=55 => (Wave::Saw, 0.08, 0.20, 0.70),
        56..=71 => (Wave::Square, 0.02, 0.10, 0.65),
        72..=79 => (Wave::Sine, 0.02, 0.08, 0.75),
        80..=87 => (Wave::Square, 0.01, 0.12, 0.60),
        88..=103 => (Wave::Triangle, 0.10, 0.25, 0.70),
        104..=111 => (Wave::Pluck, 0.005, 0.20, 0.18),
        _ => (Wave::Triangle, 0.01, 0.15, 0.55),
    }
}

struct Voice {
    note: Note,
    phase: f32,
    phase2: f32,
    wave: Wave,
    attack: f32,
    decay: f32,
    sustain: f32,
    noise: u32,
    frequency: f32,
}

impl Voice {
    fn new(note: Note, sample_rate: u32) -> Self {
        let (wave, attack, decay, sustain) = voice_for(note.program, note.percussion);
        let frequency = if note.percussion {
            // Map percussion keys to rough noise colours, not pitch.
            80.0 + (note.key as f32) * 4.0
        } else {
            440.0 * 2.0f32.powf((note.key as f32 - 69.0) / 12.0)
        };
        Self {
            note,
            phase: 0.0,
            phase2: 0.0,
            wave,
            attack: attack.max(0.001),
            decay,
            sustain,
            noise: 0x9e37_79b9 ^ (note.key as u32) << 16 ^ (note.start as u32),
            frequency: frequency * (SAMPLE_RATE as f32 / sample_rate as f32),
        }
    }

    fn sample(&mut self, time: f32, sample_rate: u32) -> f32 {
        if time < self.note.start || time >= self.note.end + 0.25 {
            return 0.0;
        }
        let dt = 1.0 / sample_rate as f32;
        let age = time - self.note.start;
        let release = (time - self.note.end).max(0.0);
        if release > 0.25 {
            return 0.0;
        }

        self.phase += self.frequency * dt;
        if self.phase >= 1.0 {
            self.phase -= self.phase.floor();
        }
        // A second detuned oscillator for pads and strings.
        self.phase2 += self.frequency * 1.004 * dt;
        if self.phase2 >= 1.0 {
            self.phase2 -= self.phase2.floor();
        }

        let envelope = if age < self.attack {
            age / self.attack
        } else if age < self.attack + self.decay {
            1.0 - (1.0 - self.sustain) * (age - self.attack) / self.decay.max(0.0001)
        } else {
            self.sustain
        } * if release > 0.0 {
            (1.0 - release / 0.25).max(0.0)
        } else {
            1.0
        };

        let value = match self.wave {
            Wave::Sine => (self.phase * TAU).sin(),
            Wave::Triangle => 1.0 - 4.0 * (self.phase - 0.5).abs(),
            Wave::Saw => self.phase * 2.0 - 1.0,
            Wave::Square => {
                if self.phase < 0.5 {
                    0.7
                } else {
                    -0.7
                }
            }
            Wave::Pluck => {
                let triangle = 1.0 - 4.0 * (self.phase - 0.5).abs();
                let decay = (-4.0 * age).exp();
                triangle * (0.35 + 0.65 * decay)
            }
            Wave::Bell => {
                (self.phase * TAU).sin() * 0.65
                    + (self.phase2 * TAU * 2.01).sin() * 0.25
                    + (self.phase * TAU * 3.99).sin() * 0.12
            }
            Wave::Noise => {
                self.noise ^= self.noise << 13;
                self.noise ^= self.noise >> 17;
                self.noise ^= self.noise << 5;
                let noise = (self.noise as f32 / u32::MAX as f32) * 2.0 - 1.0;
                noise * (-18.0 * age).exp()
            }
        };
        let detune = matches!(self.wave, Wave::Saw | Wave::Triangle) as u8 as f32 * 0.05;
        let value = value + detune * (self.phase2 * TAU).sin();
        value * envelope * (self.note.velocity as f32 / 127.0) * (self.note.volume as f32 / 127.0)
    }

    fn done(&self, time: f32) -> bool {
        time > self.note.end + 0.26
    }
}

/// A streaming audio source that plays one [`Song`].
pub struct MusicSource {
    song: std::sync::Arc<Song>,
    time: f32,
    next_note: usize,
    voices: Vec<Voice>,
    looping: bool,
    gain: f32,
}

impl MusicSource {
    pub fn new(song: std::sync::Arc<Song>, looping: bool, gain: f32) -> Self {
        Self {
            song,
            time: 0.0,
            next_note: 0,
            voices: Vec::with_capacity(32),
            looping,
            gain,
        }
    }
}

impl Iterator for MusicSource {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        if self.time >= self.song.length {
            if self.looping && self.song.length > 0.5 {
                self.time = 0.0;
                self.next_note = 0;
                self.voices.clear();
            } else {
                return None;
            }
        }

        while self.next_note < self.song.notes.len()
            && self.song.notes[self.next_note].start <= self.time
        {
            let note = self.song.notes[self.next_note];
            self.next_note += 1;
            self.voices.push(Voice::new(note, SAMPLE_RATE));
        }

        let mut mix = 0.0f32;
        for voice in &mut self.voices {
            mix += voice.sample(self.time, SAMPLE_RATE);
        }
        self.voices.retain(|voice| !voice.done(self.time));
        self.time += 1.0 / SAMPLE_RATE as f32;

        let value = (mix * self.gain).clamp(-1.0, 1.0);
        Some((value * i16::MAX as f32) as i16)
    }
}

impl Source for MusicSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        1
    }

    fn sample_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// One track choice in `data/music.json`.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct TrackPick {
    /// Cache index: 6 for music, 11 for fanfares.
    #[serde(default = "music_index")]
    pub index: u32,
    #[serde(default)]
    pub track: u32,
    #[serde(default)]
    pub name: String,
    /// Linear gain for this track. Zero uses [`DEFAULT_MUSIC_VOLUME`].
    #[serde(default)]
    pub gain: f32,
    /// A rendered WAV from the music engine. When set, the cache track is
    /// ignored and the file is streamed instead.
    #[serde(default)]
    pub file: Option<String>,
}

/// Identity of the playing bed. File tracks also carry their mtime so the
/// client can hot-reload an edited render without a restart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackKey {
    Cache(u32, u32),
    File(String),
}

impl TrackKey {
    pub fn file(&self) -> Option<&str> {
        match self {
            Self::File(path) => Some(path),
            Self::Cache(_, _) => None,
        }
    }
}

impl TrackPick {
    pub fn key(&self) -> TrackKey {
        match &self.file {
            Some(file) => TrackKey::File(file.clone()),
            None => TrackKey::Cache(self.index, self.track),
        }
    }

    pub fn is_file(&self) -> bool {
        self.file.is_some()
    }
}

fn music_index() -> u32 {
    rift_cache::music::MUSIC_INDEX
}

fn jingle_index() -> u32 {
    rift_cache::music::JINGLE_INDEX
}

/// `data/music.json`: the game's music book. A missing file keeps the
/// built-in picks, which are all cache tracks.
#[derive(Debug, Clone, Deserialize)]
pub struct MusicConfig {
    #[serde(default = "default_menu")]
    pub menu: TrackPick,
    #[serde(default = "default_select")]
    pub select: TrackPick,
    #[serde(default = "default_match")]
    pub match_track: TrackPick,
    #[serde(default = "default_combat")]
    pub combat: TrackPick,
    #[serde(default = "default_victory")]
    pub victory: TrackPick,
    #[serde(default = "default_defeat")]
    pub defeat: TrackPick,
    #[serde(default = "default_jingles")]
    pub jingles: BTreeMap<String, TrackPick>,
    /// Match-bed alternatives keyed by the map's stable biome id.
    #[serde(default)]
    pub biomes: BTreeMap<String, TrackPick>,
    /// Champion id to jingle name, played when a hero is highlighted or
    /// locked in. Cache ids stay in the data file.
    #[serde(default)]
    pub champion_stings: BTreeMap<String, String>,
}

fn default_menu() -> TrackPick {
    TrackPick {
        index: 6,
        track: 0,
        name: "Born to Do This".into(),
        gain: 0.0,
        file: None,
    }
}

fn default_select() -> TrackPick {
    TrackPick {
        index: 6,
        track: 16,
        name: "Scape Main".into(),
        gain: 0.0,
        file: None,
    }
}

fn default_match() -> TrackPick {
    TrackPick {
        index: 6,
        track: 362,
        name: "Karamja Jam".into(),
        gain: 0.0,
        file: None,
    }
}

fn default_combat() -> TrackPick {
    TrackPick {
        index: 6,
        track: 24,
        name: "Attack 1".into(),
        gain: 0.0,
        file: None,
    }
}

fn default_victory() -> TrackPick {
    TrackPick {
        index: 6,
        track: 528,
        name: "Victory is Mine".into(),
        gain: 0.0,
        file: None,
    }
}

fn default_defeat() -> TrackPick {
    TrackPick {
        index: 6,
        track: 331,
        name: "Scape Sad".into(),
        gain: 0.0,
        file: None,
    }
}

fn default_jingles() -> BTreeMap<String, TrackPick> {
    let mut jingles = BTreeMap::new();
    for (name, track, label) in [
        ("first_blood", 9u32, "First Blood"),
        ("kill_streak", 3, "Kill Streak"),
        ("shutdown", 10, "Shutdown"),
        ("objective", 12, "Objective"),
    ] {
        jingles.insert(
            name.to_string(),
            TrackPick {
                index: jingle_index(),
                track,
                name: label.into(),
                gain: 0.0,
                file: None,
            },
        );
    }
    jingles
}

impl Default for MusicConfig {
    fn default() -> Self {
        Self {
            menu: default_menu(),
            select: default_select(),
            match_track: default_match(),
            combat: default_combat(),
            victory: default_victory(),
            defeat: default_defeat(),
            jingles: default_jingles(),
            biomes: BTreeMap::new(),
            champion_stings: BTreeMap::new(),
        }
    }
}

impl MusicConfig {
    pub fn load() -> Self {
        match std::fs::read_to_string("data/music.json") {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(config) => config,
                Err(err) => {
                    tracing::warn!("music: data/music.json: {err}; using built-in picks");
                    Self::default()
                }
            },
            Err(_) => Self::default(),
        }
    }

    /// The file's modification time, used to hot-reload OST assignments.
    pub fn modified() -> Option<std::time::SystemTime> {
        std::fs::metadata("data/music.json")
            .and_then(|meta| meta.modified())
            .ok()
    }

    pub fn pick(&self, mood: MusicMood) -> &TrackPick {
        match mood {
            MusicMood::Menu => &self.menu,
            MusicMood::Select => &self.select,
            MusicMood::Match => &self.match_track,
            MusicMood::Victory => &self.victory,
            MusicMood::Defeat => &self.defeat,
        }
    }

    pub fn jingle(&self, name: &str) -> Option<&TrackPick> {
        self.jingles
            .get(name)
            .filter(|pick| pick.track > 0 || pick.is_file())
    }

    /// Bed override for a biome id; falls back to the match track.
    pub fn biome(&self, key: &str) -> Option<&TrackPick> {
        self.biomes
            .get(key)
            .filter(|pick| pick.track > 0 || pick.is_file())
    }

    /// Jingle name for a champion's hero-select identity sting.
    pub fn champion_sting(&self, id: &str) -> Option<&str> {
        self.champion_stings.get(id).map(String::as_str)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MusicMood {
    Menu,
    Select,
    Match,
    Victory,
    Defeat,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A format-0 MIDI with one track: tempo, note on, note off.
    fn tiny_midi() -> Vec<u8> {
        let mut track = Vec::new();
        track.extend_from_slice(&[0x00, 0xff, 0x51, 0x03, 0x07, 0xa1, 0x20]);
        track.extend_from_slice(&[0x00, 0x90, 60, 100]);
        track.extend_from_slice(&[0x81, 0x70, 0x80, 60, 64]); // 240 ticks later
        track.extend_from_slice(&[0x00, 0xff, 0x2f, 0x00]);
        let mut midi = Vec::new();
        midi.extend_from_slice(b"MThd");
        midi.extend_from_slice(&6u32.to_be_bytes());
        midi.extend_from_slice(&0u16.to_be_bytes());
        midi.extend_from_slice(&1u16.to_be_bytes());
        midi.extend_from_slice(&480u16.to_be_bytes());
        midi.extend_from_slice(b"MTrk");
        midi.extend_from_slice(&(track.len() as u32).to_be_bytes());
        midi.extend_from_slice(&track);
        midi
    }

    #[test]
    fn a_midi_note_becomes_seconds() {
        let song = Song::parse(&tiny_midi()).unwrap();
        assert_eq!(song.notes.len(), 1);
        let note = song.notes[0];
        assert!((note.end - note.start - 0.25).abs() < 0.01);
        assert_eq!(note.key, 60);
        assert!(song.length >= 0.25);
    }

    #[test]
    fn a_song_plays_its_note_and_then_ends() {
        let song = std::sync::Arc::new(Song::parse(&tiny_midi()).unwrap());
        let mut source = MusicSource::new(song, false, 0.2);
        let mut peak = 0i16;
        let mut frames = 0;
        for sample in source.by_ref() {
            peak = peak.max(sample.unsigned_abs() as i16);
            frames += 1;
            if frames > SAMPLE_RATE as usize * 2 {
                break;
            }
        }
        assert!(peak > 100, "the note is audible (peak {peak})");
        assert!(frames > SAMPLE_RATE as usize / 8);
        assert!(frames < SAMPLE_RATE as usize * 2);
    }

    #[test]
    fn a_looping_source_never_runs_dry() {
        let song = std::sync::Arc::new(Song::parse(&tiny_midi()).unwrap());
        let mut source = MusicSource::new(song, true, 0.2);
        for _ in 0..SAMPLE_RATE as usize * 2 {
            assert!(source.next().is_some());
        }
    }

    #[test]
    fn bad_midi_is_an_error_not_a_panic() {
        assert!(Song::parse(b"").is_err());
        assert!(Song::parse(b"not midi").is_err());
    }

    #[test]
    fn a_file_pick_becomes_a_file_track() {
        let config: MusicConfig = serde_json::from_str(
            r#"{
                "menu": { "name": "Custom", "file": ".cache/music/audio/menu.wav" }
            }"#,
        )
        .unwrap();
        assert!(config.menu.is_file());
        assert_eq!(
            config.menu.key(),
            TrackKey::File(".cache/music/audio/menu.wav".into())
        );
        assert!(config.jingle("missing").is_none());
    }

    #[test]
    fn the_shipped_music_file_parses_and_names_real_picks() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/music.json");
        let text = std::fs::read_to_string(path).expect("data/music.json");
        let config: MusicConfig = serde_json::from_str(&text).expect("music json");
        assert_eq!(config.menu.name, "Autumn Voyage");
        assert_eq!(config.menu.track, 2);
        assert_eq!(
            config.menu.file.as_deref(),
            Some(".cache/music/audio/autumn_voyage.wav")
        );
        assert_eq!(config.match_track.index, 6);
        assert_eq!(config.match_track.track, 362);
        assert_eq!(config.combat.track, 24);
        assert_eq!(config.select.track, 16);
        assert!(config.jingles.contains_key("first_blood"));
        assert!(config.jingles.contains_key("shutdown"));
        assert!(config.biomes.contains_key("dire_dark_magic"));
        assert!(config.biomes.contains_key("radiant_gnome_stronghold"));
        assert!(config.jingles.contains_key("ping_attack"));
        assert_eq!(
            config.champion_stings.get("zulrah").map(String::as_str),
            Some("pick_zulrah")
        );
        assert!(config.jingles.contains_key("wave_clear"));
        assert!(config.jingles.contains_key("assist"));
    }

    #[test]
    fn the_pinned_cache_song_renders_audible_samples() {
        let cache_dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.cache/osrs-235/cache");
        if !cache_dir.exists() {
            return;
        }
        let cache = rift_cache::Cache::open(&cache_dir).unwrap();
        let track = rift_cache::MusicTrack::load(&cache, 6, 362).unwrap();
        let song = std::sync::Arc::new(Song::parse(&track.midi).unwrap());
        let mut source = MusicSource::new(song, false, 0.25);
        let mut peak = 0u16;
        let mut rms = 0.0f64;
        let frames = SAMPLE_RATE as usize * 8;
        for _ in 0..frames {
            let sample = source.next().unwrap_or(0);
            peak = peak.max(sample.unsigned_abs());
            rms += (sample as f64).powi(2);
        }
        assert!(peak > 800, "Karamja Jam is audible (peak {peak})");
        assert!(rms / frames as f64 > 1000.0, "not just silence");
    }
}
