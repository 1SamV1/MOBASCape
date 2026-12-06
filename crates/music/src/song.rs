//! The in-memory song model and its MIDI bridge.
//!
//! Times are quarter-note beats, not seconds. That keeps composition and
//! editing tempo-independent; [`Song::seconds_at_beat`] applies the tempo map
//! when a duration or an analysis needs wall-clock time.

use std::collections::BTreeMap;
use std::path::Path;

use midly::num::{u4, u7, u15, u24, u28};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};
use serde::{Deserialize, Serialize};

use crate::classify::category_for_program;
use crate::error::{Error, Result};

/// Ticks per quarter note used when writing a new song.
pub const DEFAULT_PPQ: u16 = 480;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeSignature {
    pub numerator: u8,
    /// The note value that gets one beat (4 = quarter note).
    pub denominator: u8,
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self {
            numerator: 4,
            denominator: 4,
        }
    }
}

impl TimeSignature {
    pub fn beats_per_bar(self) -> f64 {
        self.numerator as f64 * 4.0 / self.denominator.max(1) as f64
    }
}

impl std::fmt::Display for TimeSignature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.numerator, self.denominator)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TempoChange {
    pub beat: f64,
    pub bpm: f64,
}

/// A key-signature change at a musical position. Used for modulating pieces
/// such as Autumn Voyage (E minor -> C minor -> E minor).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyChange {
    pub beat: f64,
    pub key: String,
}

/// One note. `start` and `duration` are in quarter-note beats.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub start: f64,
    pub duration: f64,
    pub key: u8,
    pub velocity: u8,
    pub channel: u8,
    pub program: u8,
    #[serde(default)]
    pub bank: u16,
    #[serde(default)]
    pub percussion: bool,
}

impl Note {
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub name: String,
    pub start: f64,
    pub end: f64,
    /// 0..1, used by the composer for arrangement and by the editor for
    /// visualising intensity.
    pub intensity: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Song {
    pub title: String,
    pub bpm: f64,
    #[serde(default)]
    pub time_signature: TimeSignature,
    #[serde(default = "default_ppq")]
    pub ppq: u16,
    #[serde(default)]
    pub key: String,
    pub notes: Vec<Note>,
    #[serde(default)]
    pub tempo_changes: Vec<TempoChange>,
    #[serde(default)]
    pub key_changes: Vec<KeyChange>,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub loop_start: f64,
    #[serde(default)]
    pub loop_end: f64,
}

fn default_ppq() -> u16 {
    DEFAULT_PPQ
}

#[derive(Debug, Clone, Serialize)]
pub struct PartSummary {
    pub channel: u8,
    pub program: u8,
    pub bank: u16,
    pub percussion: bool,
    pub notes: usize,
    pub category: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Analysis {
    pub notes: usize,
    pub parts: Vec<PartSummary>,
    pub duration_beats: f64,
    pub duration_seconds: f64,
    pub bars: f64,
    pub bpm: f64,
    pub key: String,
    pub guessed_key: String,
    pub tags: Vec<String>,
    pub sections: Vec<Section>,
}

impl Default for Song {
    fn default() -> Self {
        Self {
            title: "Untitled".into(),
            bpm: 120.0,
            time_signature: TimeSignature::default(),
            ppq: DEFAULT_PPQ,
            key: "C major".into(),
            notes: Vec::new(),
            tempo_changes: Vec::new(),
            key_changes: Vec::new(),
            sections: Vec::new(),
            tags: Vec::new(),
            prompt: String::new(),
            seed: 0,
            loop_start: 0.0,
            loop_end: 0.0,
        }
    }
}

type OpenNotes = BTreeMap<(u8, u8), Vec<(u64, u8, u8, u16)>>;

impl Song {
    pub fn new(title: impl Into<String>, bpm: f64) -> Self {
        Self {
            title: title.into(),
            bpm,
            ..Self::default()
        }
    }

    pub fn duration_beats(&self) -> f64 {
        let notes = self.notes.iter().map(Note::end).fold(0.0, f64::max);
        let sections = self.sections.iter().map(|s| s.end).fold(0.0, f64::max);
        notes.max(sections).max(self.loop_end).max(1.0)
    }

    pub fn bars(&self) -> f64 {
        self.duration_beats() / self.time_signature.beats_per_bar()
    }

    pub fn duration_seconds(&self) -> f64 {
        self.seconds_at_beat(self.duration_beats())
    }

    /// Wall-clock seconds at a musical position, following the tempo map.
    pub fn seconds_at_beat(&self, beat: f64) -> f64 {
        let mut changes = self.tempo_changes.clone();
        changes.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        let mut bpm = self.bpm.max(1.0);
        let mut last = 0.0;
        let mut seconds = 0.0;
        for change in changes {
            if change.beat <= last {
                bpm = change.bpm.max(1.0);
                continue;
            }
            if change.beat >= beat {
                break;
            }
            seconds += (change.beat - last) * 60.0 / bpm;
            last = change.beat;
            bpm = change.bpm.max(1.0);
        }
        seconds + (beat - last).max(0.0) * 60.0 / bpm
    }

    pub fn add_note(&mut self, note: Note) {
        if note.duration <= 0.0 || note.start < 0.0 || note.key > 127 {
            return;
        }
        self.notes.push(note);
        self.sort_notes();
    }

    pub fn sort_notes(&mut self) {
        self.notes.sort_by(|a, b| {
            (a.start, a.channel, a.key)
                .partial_cmp(&(b.start, b.channel, b.key))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }

    /// Replace the GM program used by every melodic note on `channel`.
    /// Pitch, timing, velocity and bank are untouched. Returns the number of
    /// notes changed; the percussion channel is ignored.
    pub fn set_channel_program(&mut self, channel: u8, program: u8) -> usize {
        if channel == 9 {
            return 0;
        }
        let mut changed = 0;
        for note in &mut self.notes {
            if note.channel == channel && !note.percussion {
                note.program = program;
                changed += 1;
            }
        }
        changed
    }

    pub fn transpose(&mut self, semitones: i32) {
        for note in &mut self.notes {
            note.key = (note.key as i32 + semitones).clamp(0, 127) as u8;
        }
        if let Some((root, mode)) = split_key(&self.key) {
            let pc = (root + semitones).rem_euclid(12) as usize;
            self.key = format!("{} {mode}", NOTE_NAMES[pc]);
        }
        for change in &mut self.key_changes {
            if let Some((root, mode)) = split_key(&change.key) {
                let pc = (root + semitones).rem_euclid(12) as usize;
                change.key = format!("{} {mode}", NOTE_NAMES[pc]);
            }
        }
    }

    pub fn quantize(&mut self, grid: f64) {
        let grid = grid.max(0.01);
        for note in &mut self.notes {
            note.start = (note.start / grid).round() * grid;
            note.duration = (note.duration / grid).round().max(1.0) * grid;
        }
        self.sort_notes();
    }

    pub fn analyze(&self) -> Analysis {
        let mut parts: BTreeMap<(u8, u8, u16, bool), PartSummary> = BTreeMap::new();
        for note in &self.notes {
            let key = (note.channel, note.program, note.bank, note.percussion);
            let part = parts.entry(key).or_insert_with(|| PartSummary {
                channel: note.channel,
                program: note.program,
                bank: note.bank,
                percussion: note.percussion,
                notes: 0,
                category: if note.percussion {
                    "percussion".into()
                } else {
                    category_for_program(note.program).as_str().into()
                },
            });
            part.notes += 1;
        }
        Analysis {
            notes: self.notes.len(),
            parts: parts.into_values().collect(),
            duration_beats: self.duration_beats(),
            duration_seconds: self.duration_seconds(),
            bars: self.bars(),
            bpm: self.bpm,
            key: self.key.clone(),
            guessed_key: self.guessed_key(),
            tags: self.tags.clone(),
            sections: self.sections.clone(),
        }
    }

    /// A lightweight Krumhansl-style key estimate. The composer still stores
    /// its intended key; this is for imported MIDI and for the library report.
    pub fn guessed_key(&self) -> String {
        if self.notes.is_empty() {
            return self.key.clone();
        }
        const MAJOR: [f64; 12] = [
            6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
        ];
        const MINOR: [f64; 12] = [
            6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
        ];
        let mut histogram = [0.0f64; 12];
        for note in &self.notes {
            histogram[(note.key % 12) as usize] += note.duration.max(0.05);
        }
        let mut root = 0usize;
        let mut mode = "major";
        let mut best_score = f64::MIN;
        for (profile, candidate_mode) in [(&MAJOR, "major"), (&MINOR, "minor")] {
            for offset in 0..12 {
                let mut score = 0.0;
                for (pc, weight) in histogram.iter().enumerate() {
                    score += weight * profile[(pc + 12 - offset) % 12];
                }
                if score > best_score {
                    best_score = score;
                    root = offset;
                    mode = candidate_mode;
                }
            }
        }
        format!("{} {mode}", NOTE_NAMES[root])
    }

    pub fn summary(&self) -> String {
        format!(
            "{}: {} notes, {:.1}s, {} BPM, {}",
            self.title,
            self.notes.len(),
            self.duration_seconds(),
            self.bpm.round(),
            self.key
        )
    }

    /// Encode as a format-1 Standard MIDI File.
    pub fn to_midi(&self) -> Result<Vec<u8>> {
        let ppq = self.ppq.max(24);
        let mut tracks: Vec<Vec<TrackEvent<'static>>> = Vec::new();

        let mut conductor_events: Vec<(u32, u8, MetaMessage<'static>)> = Vec::new();
        conductor_events.push((
            0,
            0,
            MetaMessage::TrackName(Box::leak(self.title.clone().into_boxed_str()).as_bytes()),
        ));
        conductor_events.push((
            0,
            1,
            MetaMessage::TimeSignature(
                self.time_signature.numerator.max(1),
                self.time_signature.denominator.max(1).ilog2() as u8,
                24,
                8,
            ),
        ));
        let mut tempo_events = self.tempo_changes.clone();
        // A ritardando later in the piece must not hide the opening tempo.
        // MIDI defaults to 120 BPM, so always write beat 0 unless the tempo map
        // already starts with an explicit change there.
        if tempo_events.first().is_none_or(|change| change.beat > 0.0) {
            tempo_events.push(TempoChange {
                beat: 0.0,
                bpm: self.bpm,
            });
        }
        tempo_events.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        for change in &tempo_events {
            let micros = (60_000_000.0 / change.bpm.max(1.0)).round() as u32;
            conductor_events.push((
                beat_to_tick(change.beat, ppq),
                2,
                MetaMessage::Tempo(u24::from(micros.min(0x00ff_ffff))),
            ));
        }

        let mut key_events = Vec::new();
        if let Some((root, major)) = key_signature(&self.key) {
            key_events.push((0.0, root, major));
        }
        for change in &self.key_changes {
            if let Some((root, major)) = key_signature(&change.key) {
                key_events.push((change.beat, root, major));
            }
        }
        key_events.sort_by(|left, right| left.0.total_cmp(&right.0));
        let mut deduped: Vec<(f64, i8, bool)> = Vec::new();
        for event in key_events {
            if let Some(last) = deduped.last_mut()
                && (last.0 - event.0).abs() < 1e-9
            {
                *last = event;
            } else {
                deduped.push(event);
            }
        }
        for (beat, root, major) in deduped {
            conductor_events.push((
                beat_to_tick(beat, ppq),
                3,
                MetaMessage::KeySignature(root, major),
            ));
        }
        conductor_events.push((
            beat_to_tick(self.duration_beats(), ppq),
            4,
            MetaMessage::EndOfTrack,
        ));
        conductor_events.sort_by_key(|(tick, order, _)| (*tick, *order));

        let mut conductor = Vec::new();
        let mut last_tick = 0u32;
        for (tick, _, message) in conductor_events {
            let delta = tick.saturating_sub(last_tick);
            push_meta(&mut conductor, delta, message);
            last_tick = tick;
        }
        tracks.push(conductor);

        let mut groups: BTreeMap<(u8, u8, u16, bool), Vec<Note>> = BTreeMap::new();
        for note in &self.notes {
            let percussion = note.percussion || note.channel == 9;
            let channel = if percussion { 9 } else { note.channel };
            let bank = if percussion && note.bank == 0 {
                128
            } else {
                note.bank
            };
            groups
                .entry((channel, note.program, bank, percussion))
                .or_default()
                .push(Note {
                    channel,
                    bank,
                    percussion,
                    ..*note
                });
        }

        for ((channel, program, bank, percussion), notes) in groups {
            let mut track = Vec::new();
            let name = format!(
                "{} {}",
                if percussion { "drums" } else { "part" },
                category_for_program(program).as_str()
            );
            push_meta(
                &mut track,
                0,
                MetaMessage::TrackName(Box::leak(name.into_boxed_str()).as_bytes()),
            );
            if bank > 0 {
                push_midi(
                    &mut track,
                    0,
                    channel,
                    MidiMessage::Controller {
                        controller: u7::from(0),
                        value: u7::from((bank >> 7) as u8 & 0x7f),
                    },
                );
                push_midi(
                    &mut track,
                    0,
                    channel,
                    MidiMessage::Controller {
                        controller: u7::from(32),
                        value: u7::from((bank & 0x7f) as u8),
                    },
                );
            }
            push_midi(
                &mut track,
                0,
                channel,
                MidiMessage::ProgramChange {
                    program: u7::from(program),
                },
            );
            push_midi(
                &mut track,
                0,
                channel,
                MidiMessage::Controller {
                    controller: u7::from(7),
                    value: u7::from(100),
                },
            );
            push_midi(
                &mut track,
                0,
                channel,
                MidiMessage::Controller {
                    controller: u7::from(10),
                    value: u7::from(64),
                },
            );

            let mut events: Vec<(u32, u8, u8, u8)> = Vec::new();
            for note in &notes {
                let start = beat_to_tick(note.start, ppq);
                let end = beat_to_tick(note.end(), ppq).max(start + 1);
                events.push((start, 1, note.key, note.velocity));
                events.push((end, 0, note.key, 64));
            }
            events.sort_by_key(|(tick, order, key, _)| (*tick, *order, *key));
            let mut last = 0u32;
            for (tick, on, key, velocity) in events {
                let delta = tick.saturating_sub(last);
                let message = if on == 1 {
                    MidiMessage::NoteOn {
                        key: u7::from(key & 0x7f),
                        vel: u7::from(velocity.max(1) & 0x7f),
                    }
                } else {
                    MidiMessage::NoteOff {
                        key: u7::from(key & 0x7f),
                        vel: u7::from(64),
                    }
                };
                push_midi(&mut track, delta, channel, message);
                last = tick;
            }
            push_meta(&mut track, 0, MetaMessage::EndOfTrack);
            tracks.push(track);
        }

        let mut out = Vec::new();
        let header = Header::new(
            if tracks.len() == 1 {
                Format::SingleTrack
            } else {
                Format::Parallel
            },
            Timing::Metrical(u15::from(ppq.min(0x7fff))),
        );
        Smf { header, tracks }
            .write_std(&mut out)
            .map_err(|err| Error::Midi(err.to_string()))?;
        Ok(out)
    }

    pub fn save_midi(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let bytes = self.to_midi()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
        }
        std::fs::write(path, bytes).map_err(|e| Error::io(path, e))
    }

    pub fn load_midi(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|e| Error::io(path, e))?;
        Self::from_midi(&bytes)
    }

    /// Parse a Standard MIDI File into beats. Tempo changes are preserved.
    pub fn from_midi(bytes: &[u8]) -> Result<Self> {
        let smf = Smf::parse(bytes).map_err(|err| Error::Midi(err.to_string()))?;
        let ppq = match smf.header.timing {
            Timing::Metrical(ppq) => ppq.as_int().max(1),
            Timing::Timecode(_, _) => {
                return Err(Error::Midi("SMPTE timecode MIDI is not supported".into()));
            }
        };
        let mut notes: Vec<Note> = Vec::new();
        let mut tempo_changes: Vec<TempoChange> = Vec::new();
        let mut signature = TimeSignature::default();
        let mut signature_key: Option<String> = None;
        let mut key_changes: Vec<KeyChange> = Vec::new();
        let mut title = String::new();

        for track in &smf.tracks {
            let mut tick = 0u64;
            let mut programs = [0u8; 16];
            let mut banks = [0u16; 16];
            let mut open: OpenNotes = BTreeMap::new();

            for event in track {
                tick += event.delta.as_int() as u64;
                match event.kind {
                    TrackEventKind::Midi { channel, message } => {
                        let channel = channel.as_int();
                        match message {
                            MidiMessage::NoteOn { key, vel } => {
                                let key = key.as_int();
                                let vel = vel.as_int();
                                if vel == 0 {
                                    close_note(&mut open, &mut notes, channel, key, tick, ppq);
                                } else {
                                    open.entry((channel, key)).or_default().push((
                                        tick,
                                        vel,
                                        programs[channel as usize],
                                        banks[channel as usize],
                                    ));
                                }
                            }
                            MidiMessage::NoteOff { key, .. } => {
                                close_note(&mut open, &mut notes, channel, key.as_int(), tick, ppq);
                            }
                            MidiMessage::ProgramChange { program } => {
                                programs[channel as usize] = program.as_int();
                            }
                            MidiMessage::Controller { controller, value } => {
                                match controller.as_int() {
                                    0 => {
                                        banks[channel as usize] = (banks[channel as usize] & 0x7f)
                                            | ((value.as_int() as u16) << 7);
                                    }
                                    32 => {
                                        banks[channel as usize] = (banks[channel as usize]
                                            & 0x7f80)
                                            | value.as_int() as u16;
                                    }
                                    _ => {}
                                }
                            }
                            _ => {}
                        }
                    }
                    TrackEventKind::Meta(meta) => match meta {
                        MetaMessage::Tempo(micros) => {
                            let bpm = 60_000_000.0 / micros.as_int().max(1) as f64;
                            let beat = tick as f64 / ppq as f64;
                            if !tempo_changes.iter().any(|c| (c.beat - beat).abs() < 1e-9) {
                                tempo_changes.push(TempoChange { beat, bpm });
                            }
                        }
                        MetaMessage::TimeSignature(num, den, _, _) => {
                            signature = TimeSignature {
                                numerator: num.max(1),
                                denominator: 1u8.checked_shl(den as u32).unwrap_or(4).max(1),
                            };
                        }
                        MetaMessage::KeySignature(sharps, minor) => {
                            if let Some(key) = key_name_from_signature(sharps, minor) {
                                let beat = tick as f64 / ppq as f64;
                                if !key_changes
                                    .iter()
                                    .any(|change| (change.beat - beat).abs() < 1e-9)
                                {
                                    key_changes.push(KeyChange {
                                        beat,
                                        key: key.clone(),
                                    });
                                }
                                if signature_key.is_none() {
                                    signature_key = Some(key);
                                }
                            }
                        }
                        MetaMessage::TrackName(name) if title.is_empty() => {
                            let candidate = String::from_utf8_lossy(name).trim().to_string();
                            if !candidate.is_empty()
                                && !candidate.eq_ignore_ascii_case("tempo track")
                            {
                                title = candidate;
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
            for ((channel, key), starts) in open {
                for (start, velocity, program, bank) in starts {
                    notes.push(make_note(
                        start,
                        tick.max(start + 1),
                        ppq,
                        channel,
                        key,
                        velocity,
                        program,
                        bank,
                    ));
                }
            }
        }

        tempo_changes.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        if tempo_changes.first().is_none_or(|change| change.beat > 0.0) {
            tempo_changes.insert(
                0,
                TempoChange {
                    beat: 0.0,
                    bpm: 120.0,
                },
            );
        }
        let bpm = tempo_changes.first().map(|c| c.bpm).unwrap_or(120.0);
        let mut song = Self {
            title: if title.is_empty() {
                "Imported MIDI".into()
            } else {
                title
            },
            bpm,
            time_signature: signature,
            ppq,
            key: String::new(),
            notes,
            tempo_changes,
            key_changes,
            sections: Vec::new(),
            tags: vec!["imported".into()],
            prompt: String::new(),
            seed: 0,
            loop_start: 0.0,
            loop_end: 0.0,
        };
        song.sort_notes();
        song.key = signature_key.unwrap_or_else(|| song.guessed_key());
        Ok(song)
    }
}

#[allow(clippy::too_many_arguments)]
fn make_note(
    start_tick: u64,
    end_tick: u64,
    ppq: u16,
    channel: u8,
    key: u8,
    velocity: u8,
    program: u8,
    bank: u16,
) -> Note {
    let start = start_tick as f64 / ppq as f64;
    let end = end_tick as f64 / ppq as f64;
    Note {
        start,
        duration: (end - start).max(0.02),
        key,
        velocity: velocity.max(1),
        channel,
        program,
        bank,
        percussion: channel == 9,
    }
}

fn close_note(
    open: &mut OpenNotes,
    notes: &mut Vec<Note>,
    channel: u8,
    key: u8,
    tick: u64,
    ppq: u16,
) {
    let Some(starts) = open.get_mut(&(channel, key)) else {
        return;
    };
    let Some((start, velocity, program, bank)) = starts.pop() else {
        return;
    };
    if starts.is_empty() {
        open.remove(&(channel, key));
    }
    notes.push(make_note(
        start,
        tick.max(start + 1),
        ppq,
        channel,
        key,
        velocity,
        program,
        bank,
    ));
}

fn beat_to_tick(beat: f64, ppq: u16) -> u32 {
    (beat.max(0.0) * ppq as f64).round().min(u32::MAX as f64) as u32
}

fn push_meta(track: &mut Vec<TrackEvent<'static>>, delta: u32, message: MetaMessage<'static>) {
    track.push(TrackEvent {
        delta: u28::from(delta),
        kind: TrackEventKind::Meta(message),
    });
}

fn push_midi(track: &mut Vec<TrackEvent<'static>>, delta: u32, channel: u8, message: MidiMessage) {
    track.push(TrackEvent {
        delta: u28::from(delta),
        kind: TrackEventKind::Midi {
            channel: u4::from(channel & 0x0f),
            message,
        },
    });
}

const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

pub fn note_name(key: u8) -> String {
    format!("{}{}", NOTE_NAMES[(key % 12) as usize], key as i32 / 12 - 1)
}

/// Parse a key string such as `"D minor"`, `"F# major"` or `"Bb dorian"`.
pub fn split_key(text: &str) -> Option<(i32, &'static str)> {
    let mut it = text.split_whitespace();
    let root = parse_note_name(it.next()?)?;
    let mode = match it.next().unwrap_or("major").to_ascii_lowercase().as_str() {
        "major" | "maj" | "ionian" => "major",
        "minor" | "min" | "aeolian" => "minor",
        "dorian" => "dorian",
        "phrygian" => "phrygian",
        "lydian" => "lydian",
        "mixolydian" | "mixo" => "mixolydian",
        "locrian" => "locrian",
        "harmonic" => "harmonic minor",
        _ => "major",
    };
    Some((root, mode))
}

fn parse_note_name(text: &str) -> Option<i32> {
    let text = text.trim();
    let mut chars = text.chars();
    let base = match chars.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut value: i32 = base;
    for accidental in chars {
        match accidental {
            '#' | 's' => value += 1,
            'b' | 'f' => value -= 1,
            _ => return None,
        }
    }
    Some(value.rem_euclid(12))
}

fn key_name_from_signature(sharps: i8, minor: bool) -> Option<String> {
    const MAJOR: [&str; 15] = [
        "Cb", "Gb", "Db", "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E", "B", "F#", "C#",
    ];
    const MINOR: [&str; 15] = [
        "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E", "B", "F#", "C#", "G#", "D#", "A#",
    ];
    let index = (sharps as i32 + 7).clamp(0, 14) as usize;
    Some(format!(
        "{} {}",
        if minor { MINOR[index] } else { MAJOR[index] },
        if minor { "minor" } else { "major" }
    ))
}

fn key_signature(text: &str) -> Option<(i8, bool)> {
    let (root, mode) = split_key(text)?;
    // MIDI key signatures only encode the accidentals and a major/minor
    // flag, not a mode. Use the major scale that shares the mode's pitch
    // classes: G Dorian -> F major (one flat), D Dorian -> C major (no
    // accidentals), not G minor/D minor.
    let major_root = match mode {
        "major" => root,
        "minor" | "harmonic minor" => (root + 3).rem_euclid(12),
        "dorian" => (root + 10).rem_euclid(12),
        "phrygian" => (root + 8).rem_euclid(12),
        "lydian" => (root + 7).rem_euclid(12),
        "mixolydian" => (root + 5).rem_euclid(12),
        "locrian" => (root + 1).rem_euclid(12),
        _ => root,
    };
    // Circle of fifths: C=0, G=1, D=2, A=3, E=4, B=5, F#=6, C#=7,
    // F=-1, Bb=-2, Eb=-3, Ab=-4, Db=-5, Gb=-6, Cb=-7.
    let sharps = match major_root {
        0 => 0,
        7 => 1,
        2 => 2,
        9 => 3,
        4 => 4,
        11 => 5,
        6 => 6,
        1 => 7,
        5 => -1,
        10 => -2,
        3 => -3,
        8 => -4,
        _ => 0,
    };
    let minor = matches!(mode, "minor" | "harmonic minor");
    Some((sharps, minor))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> Song {
        let mut song = Song::new("Test", 120.0);
        song.key = "D minor".into();
        song.add_note(Note {
            start: 0.0,
            duration: 1.0,
            key: 62,
            velocity: 100,
            channel: 0,
            program: 0,
            bank: 0,
            percussion: false,
        });
        song.add_note(Note {
            start: 1.0,
            duration: 0.5,
            key: 65,
            velocity: 90,
            channel: 0,
            program: 0,
            bank: 0,
            percussion: false,
        });
        song
    }

    #[test]
    fn midi_round_trip_keeps_notes() {
        let song = tiny();
        let bytes = song.to_midi().unwrap();
        assert_eq!(&bytes[..4], b"MThd");
        let parsed = Song::from_midi(&bytes).unwrap();
        assert_eq!(parsed.notes.len(), 2);
        assert!((parsed.duration_beats() - 1.5).abs() < 0.01);
        assert!((parsed.duration_seconds() - 0.75).abs() < 0.01);
        assert_eq!(parsed.notes[0].key, 62);
        assert_eq!(parsed.key, "D minor");
    }

    #[test]
    fn tempo_and_time_signature_survive_a_round_trip() {
        let mut song = tiny();
        song.bpm = 90.0;
        song.time_signature = TimeSignature {
            numerator: 3,
            denominator: 4,
        };
        let parsed = Song::from_midi(&song.to_midi().unwrap()).unwrap();
        assert!((parsed.bpm - 90.0).abs() < 0.1);
        assert_eq!(parsed.time_signature, song.time_signature);
    }

    #[test]
    fn a_late_tempo_change_does_not_hide_the_opening_tempo() {
        let mut song = tiny();
        song.bpm = 135.0;
        song.tempo_changes.push(TempoChange {
            beat: 12.0,
            bpm: 120.0,
        });
        let parsed = Song::from_midi(&song.to_midi().unwrap()).unwrap();
        assert!((parsed.bpm - 135.0).abs() < 0.1, "{}", parsed.bpm);
        assert!(
            parsed
                .tempo_changes
                .iter()
                .any(|change| (change.beat - 12.0).abs() < 0.01)
        );
    }

    #[test]
    fn key_signatures_follow_the_mode() {
        assert_eq!(key_signature("G dorian"), Some((-1, false)));
        assert_eq!(key_signature("D dorian"), Some((0, false)));
        assert_eq!(key_signature("E phrygian"), Some((0, false)));
        assert_eq!(key_signature("G mixolydian"), Some((0, false)));
        assert_eq!(key_signature("A minor"), Some((0, true)));
        assert_eq!(key_signature("G harmonic minor"), Some((-2, true)));
        assert_eq!(key_signature("F# major"), Some((6, false)));
    }

    #[test]
    fn key_changes_survive_a_round_trip() {
        let mut song = tiny();
        song.key = "E minor".into();
        song.key_changes.push(KeyChange {
            beat: 64.0,
            key: "C minor".into(),
        });
        let parsed = Song::from_midi(&song.to_midi().unwrap()).unwrap();
        assert_eq!(parsed.key, "E minor");
        assert!(
            parsed
                .key_changes
                .iter()
                .any(|change| (change.beat - 64.0).abs() < 0.01 && change.key == "C minor")
        );
    }

    #[test]
    fn channel_program_change_preserves_note_placement() {
        let mut song = tiny();
        let before: Vec<_> = song
            .notes
            .iter()
            .map(|note| {
                (
                    note.start,
                    note.duration,
                    note.key,
                    note.velocity,
                    note.channel,
                    note.bank,
                )
            })
            .collect();
        assert_eq!(song.set_channel_program(0, 6), 2);
        assert!(song.notes.iter().all(|note| note.program == 6));
        let after: Vec<_> = song
            .notes
            .iter()
            .map(|note| {
                (
                    note.start,
                    note.duration,
                    note.key,
                    note.velocity,
                    note.channel,
                    note.bank,
                )
            })
            .collect();
        assert_eq!(before, after);
        assert_eq!(song.set_channel_program(9, 6), 0);
        let parsed = Song::from_midi(&song.to_midi().unwrap()).unwrap();
        assert_eq!(parsed.notes.len(), 2);
        assert!(parsed.notes.iter().all(|note| note.program == 6));
    }

    #[test]
    fn transpose_moves_notes_and_key() {
        let mut song = tiny();
        song.transpose(2);
        assert_eq!(song.notes[0].key, 64);
        assert_eq!(song.key, "E minor");
    }

    #[test]
    fn quantization_snaps_to_the_grid() {
        let mut song = tiny();
        song.notes[0].start = 0.31;
        song.notes[0].duration = 0.62;
        song.quantize(0.25);
        assert!((song.notes[0].start - 0.25).abs() < 1e-9);
        assert!((song.notes[0].duration - 0.5).abs() < 1e-9);
    }

    #[test]
    fn key_parser_reads_common_forms() {
        assert_eq!(split_key("D minor"), Some((2, "minor")));
        assert_eq!(split_key("F# major"), Some((6, "major")));
        assert_eq!(split_key("Bb dorian"), Some((10, "dorian")));
    }
}
