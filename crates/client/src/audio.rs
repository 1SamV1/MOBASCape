//! Sound effects and music playback.
//!
//! Gameplay code never touches audio. The scene queues [`SoundCue`]s (a
//! sound id, where it happened, volume and pitch) and the client drains
//! them once a frame into [`Audio::play_cues`], which fades them with
//! distance from the listener and pans them left or right of the camera.
//! Sounds are rendered from the cache the first time they are needed and
//! kept. Without an audio device, or with `--mute`, everything is a no-op.
//!
//! Music beds are either cache MIDI (synthesised here) or a rendered WAV from
//! the music engine. `data/music.json` is polled so an OST assignment or a
//! re-rendered song appears without restarting the game.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use glam::Vec3;
use rodio::{Decoder, Source};

use crate::music::{
    DEFAULT_MUSIC_VOLUME, MusicConfig, MusicMood, MusicSource, Song, TrackKey, TrackPick,
};

/// One sound the scene wants played.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundCue {
    pub id: u32,
    pub pos: Vec3,
    pub volume: f32,
    /// Playback rate: above 1 is higher and shorter.
    pub speed: f32,
}

/// Where the listener is: the camera's focus and its right-hand direction.
#[derive(Debug, Clone, Copy)]
pub struct Listener {
    pub pos: Vec3,
    pub right: Vec3,
}

/// Beyond this distance a sound is silent (world units; 20 tiles).
pub const HEARING_RANGE: f32 = 2_560.0;
/// Inside this distance a sound plays at full volume.
const FULL_VOLUME_RANGE: f32 = 384.0;
/// More sounds than this in one frame are dropped (a teamfight of hits
/// should not stack into a roar).
const MAX_CUES_PER_FRAME: usize = 8;
/// How often `data/music.json` is checked for live OST edits.
const CONFIG_POLL_SECONDS: f32 = 0.5;

/// Volume and left/right gains for a sound at `pos`.
pub fn spatial_gains(listener: &Listener, pos: Vec3) -> Option<(f32, f32)> {
    let offset = Vec3::new(pos.x - listener.pos.x, 0.0, pos.z - listener.pos.z);
    let distance = offset.length();
    if distance >= HEARING_RANGE {
        return None;
    }
    let falloff = if distance <= FULL_VOLUME_RANGE {
        1.0
    } else {
        let t = (distance - FULL_VOLUME_RANGE) / (HEARING_RANGE - FULL_VOLUME_RANGE);
        (1.0 - t).powi(2)
    };
    // Constant-power pan, kept away from hard left/right.
    let pan = if distance > 1.0 {
        (offset.dot(listener.right) / distance).clamp(-1.0, 1.0) * 0.7
    } else {
        0.0
    };
    let angle = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
    Some((falloff * angle.cos(), falloff * angle.sin()))
}

/// Drop the silence some cache sounds start with (their instruments are
/// offset to line up with server ticks).
pub fn trim_leading_silence(samples: &[i16]) -> &[i16] {
    let start = samples
        .iter()
        .position(|s| s.unsigned_abs() > 64)
        .unwrap_or(samples.len());
    &samples[start..]
}

/// Volume of the combat layer when a fight is fully engaged.
const COMBAT_VOLUME: f32 = 0.11;
/// Seconds for the combat layer to answer a change in threat.
const COMBAT_FADE: f32 = 0.35;

/// A track key plus the file mtime at the time it started.
type TrackState = (TrackKey, Option<SystemTime>);

pub struct Audio {
    output: Option<(rodio::OutputStream, rodio::OutputStreamHandle)>,
    sounds: HashMap<u32, Option<Arc<Vec<i16>>>>,
    pub master: f32,
    music_config: MusicConfig,
    config_modified: Option<SystemTime>,
    config_poll: f32,
    /// Parsed cache songs, by (cache index, track id). `None` means it failed.
    songs: HashMap<(u32, u32), Option<Arc<Song>>>,
    music_sink: Option<rodio::Sink>,
    music_track: Option<TrackState>,
    music_volume: f32,
    /// Previous bed during a biome change, faded out under the new one.
    outgoing_sink: Option<rodio::Sink>,
    outgoing_volume: f32,
    /// Debounced biome id: pocket edges must not swap tracks mid-step.
    biome_key: Option<String>,
    biome_hold: f32,
    /// A second sink under the match bed: the combat layer, by intensity.
    combat_sink: Option<rodio::Sink>,
    combat_track: Option<TrackState>,
    combat_volume: f32,
    music_enabled: bool,
    music_name: String,
}

impl Audio {
    /// Open the default output device, or a silent stand-in.
    pub fn new(muted: bool, music_enabled: bool) -> Self {
        let output = if muted {
            tracing::info!("audio: muted");
            None
        } else {
            match rodio::OutputStream::try_default() {
                Ok(output) => Some(output),
                Err(err) => {
                    tracing::warn!("audio: no output device ({err}); sound is off");
                    None
                }
            }
        };
        Self {
            output,
            sounds: HashMap::new(),
            master: 0.8,
            music_config: MusicConfig::load(),
            config_modified: MusicConfig::modified(),
            config_poll: 0.0,
            songs: HashMap::new(),
            music_sink: None,
            music_track: None,
            music_volume: 0.0,
            outgoing_sink: None,
            outgoing_volume: 0.0,
            biome_key: None,
            biome_hold: 0.0,
            combat_sink: None,
            combat_track: None,
            combat_volume: 0.0,
            music_enabled,
            music_name: String::new(),
        }
    }

    pub fn enabled(&self) -> bool {
        self.output.is_some()
    }

    pub fn music_enabled(&self) -> bool {
        self.music_enabled && self.output.is_some()
    }

    /// The track currently playing, for the dev HUD and logs.
    #[allow(dead_code)]
    pub fn now_playing(&self) -> &str {
        &self.music_name
    }

    /// Render these sounds now so the first play does not stall a frame.
    pub fn preload(&mut self, cache: &rift_cache::Cache, ids: impl IntoIterator<Item = u32>) {
        if !self.enabled() {
            return;
        }
        for id in ids {
            self.samples(cache, id);
        }
    }

    fn samples(&mut self, cache: &rift_cache::Cache, id: u32) -> Option<Arc<Vec<i16>>> {
        self.sounds
            .entry(id)
            .or_insert_with(|| match rift_cache::SoundEffect::load(cache, id) {
                Ok(sound) => {
                    let rendered = sound.render();
                    Some(Arc::new(trim_leading_silence(&rendered).to_vec()))
                }
                Err(err) => {
                    tracing::warn!("audio: sound {id} unavailable: {err:#}");
                    None
                }
            })
            .clone()
    }

    /// Load, decode and parse one cache track. Parsed songs are kept for the
    /// session, so switching between menu and match is instant.
    fn song(&mut self, cache: &rift_cache::Cache, index: u32, id: u32) -> Option<Arc<Song>> {
        let key = (index, id);
        self.songs
            .entry(key)
            .or_insert_with(|| {
                match rift_cache::MusicTrack::load(cache, index, id).and_then(|track| {
                    Song::parse(&track.midi)
                        .map_err(|err| rift_cache::Error::Other(err.to_string()))
                }) {
                    Ok(song) => {
                        tracing::info!("music: cache index {index} track {id}: {}", song.summary());
                        Some(Arc::new(song))
                    }
                    Err(err) => {
                        tracing::warn!("music: cache index {index} track {id}: {err:#}");
                        None
                    }
                }
            })
            .clone()
    }

    /// Poll `data/music.json` and swap the in-memory picks when it changes.
    fn refresh_config(&mut self, dt: f32) {
        if !self.music_enabled() {
            return;
        }
        self.config_poll += dt;
        if self.config_poll < CONFIG_POLL_SECONDS {
            return;
        }
        self.config_poll = 0.0;
        let modified = MusicConfig::modified();
        if modified != self.config_modified {
            self.config_modified = modified;
            self.music_config = MusicConfig::load();
            tracing::info!("music: reloaded data/music.json");
        }
    }

    /// Change the music bed with the game's mood. The sink is replaced only
    /// when the chosen track (or its WAV mtime) changes, then faded in under
    /// combat.
    pub fn update_music(
        &mut self,
        cache: &rift_cache::Cache,
        mood: MusicMood,
        biome: Option<&str>,
        dt: f32,
    ) {
        if !self.music_enabled() {
            return;
        }
        self.refresh_config(dt);
        let candidate = biome
            .filter(|_| mood == MusicMood::Match)
            .map(str::to_string);
        if candidate != self.biome_key {
            self.biome_hold += dt;
            if self.biome_hold >= 0.8 {
                self.biome_key = candidate;
                self.biome_hold = 0.0;
            }
        } else {
            self.biome_hold = 0.0;
        }
        let pick = self
            .biome_key
            .as_deref()
            .and_then(|key| self.music_config.biome(key))
            .cloned()
            .unwrap_or_else(|| self.music_config.pick(mood).clone());
        if self.track_changed(self.music_track.as_ref(), &pick) && !self.start_music(cache, &pick) {
            self.stop_music();
            return;
        }
        let target = if pick.gain > 0.0 {
            pick.gain
        } else {
            DEFAULT_MUSIC_VOLUME
        };
        // Step back under the combat layer, so the fight has the foreground
        // without ever losing the match's own melody.
        let duck = 1.0 - 0.55 * (self.combat_volume / COMBAT_VOLUME).clamp(0.0, 1.0);
        let target = target * duck;
        let blend = 1.0 - (-dt / 0.45).exp();
        self.music_volume += (target - self.music_volume) * blend;
        if let Some(sink) = &self.music_sink {
            sink.set_volume(self.music_volume);
        }
        if self.outgoing_sink.is_some() {
            self.outgoing_volume *= (-dt / 0.45).exp();
            if self.outgoing_volume < 0.01 {
                if let Some(sink) = self.outgoing_sink.take() {
                    sink.stop();
                }
                self.outgoing_volume = 0.0;
            } else if let Some(sink) = &self.outgoing_sink {
                sink.set_volume(self.outgoing_volume);
            }
        }
    }

    fn track_changed(&self, state: Option<&TrackState>, pick: &TrackPick) -> bool {
        let key = pick.key();
        let modified = key.file().and_then(file_modified);
        match state {
            Some((current, current_modified)) => {
                current != &key || (key.file().is_some() && *current_modified != modified)
            }
            None => true,
        }
    }

    fn start_music(&mut self, cache: &rift_cache::Cache, pick: &TrackPick) -> bool {
        let key = pick.key();
        let modified = key.file().and_then(file_modified);
        let Some((_, handle)) = &self.output else {
            return false;
        };
        let sink = match rodio::Sink::try_new(handle) {
            Ok(sink) => sink,
            Err(err) => {
                tracing::warn!("music: sink unavailable: {err}");
                return false;
            }
        };
        sink.set_volume(0.0);
        if !self.append_pick(&sink, cache, pick) {
            return false;
        }
        // Keep the outgoing bed alive long enough to crossfade to an edited
        // file or a new biome assignment.
        self.outgoing_sink = self.music_sink.take();
        if self.outgoing_sink.is_some() {
            self.outgoing_volume = self.music_volume;
        }
        self.music_sink = Some(sink);
        self.music_track = Some((key, modified));
        self.music_volume = 0.0;
        self.music_name = pick.name.clone();
        tracing::info!("music: now playing {}", pick.name);
        true
    }

    /// Fade the combat layer in and out with `intensity` (0..1). It is a
    /// second, looping track under the match bed; the match music is
    /// ducked while it is audible. Call every frame with 0 outside a match.
    pub fn update_combat(&mut self, cache: &rift_cache::Cache, intensity: f32, dt: f32) {
        if !self.music_enabled() {
            return;
        }
        self.refresh_config(dt);
        let intensity = intensity.clamp(0.0, 1.0);
        if intensity <= 0.01 {
            if self.combat_volume > 0.0 {
                self.combat_volume = (self.combat_volume - dt / 0.5).max(0.0);
                if let Some(sink) = &self.combat_sink {
                    sink.set_volume(self.combat_volume);
                }
                if self.combat_volume == 0.0 {
                    self.stop_combat();
                }
            }
            return;
        }
        let pick = self.music_config.combat.clone();
        if self.track_changed(self.combat_track.as_ref(), &pick) {
            self.stop_combat();
            if !self.start_combat(cache, &pick) {
                return;
            }
        }
        let target = COMBAT_VOLUME * intensity;
        let blend = 1.0 - (-dt / COMBAT_FADE).exp();
        self.combat_volume += (target - self.combat_volume) * blend;
        if let Some(sink) = &self.combat_sink {
            sink.set_volume(self.combat_volume);
        }
    }

    fn start_combat(&mut self, cache: &rift_cache::Cache, pick: &TrackPick) -> bool {
        let key = pick.key();
        let modified = key.file().and_then(file_modified);
        let Some((_, handle)) = &self.output else {
            return false;
        };
        let sink = match rodio::Sink::try_new(handle) {
            Ok(sink) => sink,
            Err(err) => {
                tracing::warn!("music: combat sink unavailable: {err}");
                return false;
            }
        };
        sink.set_volume(0.0);
        if !self.append_pick(&sink, cache, pick) {
            return false;
        }
        self.combat_sink = Some(sink);
        self.combat_track = Some((key, modified));
        self.combat_volume = 0.0;
        tracing::info!("music: combat layer {}", pick.name);
        true
    }

    /// Append a pick's file, or fall back to its cache track when a rendered
    /// WAV is missing. The requested key is kept for change detection, so a
    /// missing file is retried only when its mtime later appears.
    fn append_pick(
        &mut self,
        sink: &rodio::Sink,
        cache: &rift_cache::Cache,
        pick: &TrackPick,
    ) -> bool {
        let key = pick.key();
        if append_track(sink, cache, &key, self) {
            return true;
        }
        let TrackKey::File(_) = &key else {
            return false;
        };
        if pick.track == 0 {
            return false;
        }
        let fallback = TrackKey::Cache(pick.index, pick.track);
        if append_track(sink, cache, &fallback, self) {
            tracing::warn!(
                "music: {} missing; using cache fallback {}:{}",
                pick.name,
                pick.index,
                pick.track
            );
            true
        } else {
            false
        }
    }

    /// Decode the combat track ahead of the first fight.
    pub fn preload_combat(&mut self, cache: &rift_cache::Cache) {
        if !self.music_enabled() {
            return;
        }
        let pick = self.music_config.combat.clone();
        if !pick.is_file() {
            self.song(cache, pick.index, pick.track);
        }
    }

    pub fn stop_combat(&mut self) {
        if let Some(sink) = self.combat_sink.take() {
            sink.stop();
        }
        self.combat_track = None;
        self.combat_volume = 0.0;
    }

    pub fn stop_music(&mut self) {
        if let Some(sink) = self.music_sink.take() {
            sink.stop();
        }
        if let Some(sink) = self.outgoing_sink.take() {
            sink.stop();
        }
        self.outgoing_volume = 0.0;
        self.music_track = None;
        self.music_name.clear();
        self.music_volume = 0.0;
    }

    /// Play a champion's hero-select identity sting, if the data file maps
    /// that champion to a cache jingle.
    pub fn play_champion_sting(&mut self, cache: &rift_cache::Cache, champion_id: &str) {
        let Some(name) = self
            .music_config
            .champion_sting(champion_id)
            .map(str::to_string)
        else {
            return;
        };
        self.play_jingle(cache, &name);
    }

    /// Play a short fanfare over the music (first blood, kill streak, a
    /// structure falling). Missing jingle names are silent.
    pub fn play_jingle(&mut self, cache: &rift_cache::Cache, name: &str) {
        if !self.music_enabled() {
            return;
        }
        let Some(pick) = self.music_config.jingle(name).cloned() else {
            return;
        };
        let gain = if pick.gain > 0.0 { pick.gain } else { 0.55 };
        if let Some(path) = pick.file.as_deref() {
            let Some(path) = resolve_music_file(path) else {
                tracing::warn!("music: jingle {name}: missing {}", path);
                return;
            };
            let Ok(file) = File::open(&path) else {
                tracing::warn!("music: jingle {name}: cannot open {}", path.display());
                return;
            };
            let Ok(source) = Decoder::new(BufReader::new(file)) else {
                tracing::warn!("music: jingle {name}: cannot decode {}", path.display());
                return;
            };
            if let Some((_, handle)) = &self.output {
                if let Err(err) = handle.play_raw(source.amplify(gain).convert_samples()) {
                    tracing::warn!("music: jingle {name} failed: {err}");
                }
            }
            return;
        }
        let Some(song) = self.song(cache, pick.index, pick.track) else {
            return;
        };
        let Some((_, handle)) = &self.output else {
            return;
        };
        let source = MusicSource::new(song, false, gain);
        if let Err(err) = handle.play_raw(source.convert_samples()) {
            tracing::warn!("music: jingle {name} failed: {err}");
        } else {
            tracing::debug!("music: jingle {name} ({})", pick.name);
        }
    }

    pub fn play_cues(
        &mut self,
        cache: &rift_cache::Cache,
        listener: &Listener,
        cues: impl IntoIterator<Item = SoundCue>,
    ) {
        if !self.enabled() {
            return;
        }
        for cue in cues.into_iter().take(MAX_CUES_PER_FRAME) {
            let Some((left, right)) = spatial_gains(listener, cue.pos) else {
                continue;
            };
            let Some(samples) = self.samples(cache, cue.id) else {
                continue;
            };
            tracing::debug!(id = cue.id, volume = cue.volume, "audio: cue");
            let gain = cue.volume * self.master;
            if gain * left.max(right) < 0.01 || samples.is_empty() {
                continue;
            }
            let stereo: Vec<i16> = samples
                .iter()
                .flat_map(|&s| {
                    let s = s as f32 * gain;
                    [(s * left) as i16, (s * right) as i16]
                })
                .collect();
            let source =
                rodio::buffer::SamplesBuffer::new(2, rift_cache::sound::SAMPLE_RATE, stereo)
                    .speed(cue.speed.clamp(0.25, 4.0));
            if let Some((_, handle)) = &self.output
                && let Err(err) = handle.play_raw(source.convert_samples())
            {
                tracing::warn!("audio: play failed: {err}");
            }
        }
    }
}

/// Append a cache MIDI bed or a rendered WAV to a sink. Returns false when
/// the source cannot be opened; the caller keeps the old bed in that case.
fn append_track(
    sink: &rodio::Sink,
    cache: &rift_cache::Cache,
    key: &TrackKey,
    audio: &mut Audio,
) -> bool {
    match key {
        TrackKey::Cache(index, track) => {
            let Some(song) = audio.song(cache, *index, *track) else {
                return false;
            };
            sink.append(MusicSource::new(song, true, 0.9));
            true
        }
        TrackKey::File(path) => {
            let Some(path) = resolve_music_file(path) else {
                tracing::debug!("music: missing rendered track {path}");
                return false;
            };
            let file = match File::open(&path) {
                Ok(file) => file,
                Err(err) => {
                    tracing::debug!("music: cannot open {}: {err}", path.display());
                    return false;
                }
            };
            match Decoder::new(BufReader::new(file)) {
                Ok(source) => {
                    sink.append(source.repeat_infinite());
                    true
                }
                Err(err) => {
                    tracing::debug!("music: cannot decode {}: {err}", path.display());
                    false
                }
            }
        }
    }
}

/// Resolve a path from `data/music.json`. The game normally runs from the
/// workspace root, but screenshot/tool runs may start elsewhere.
fn resolve_music_file(path: &str) -> Option<PathBuf> {
    let direct = PathBuf::from(path);
    if direct.is_file() {
        return Some(direct);
    }
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let candidate = base.join(path);
    candidate.is_file().then_some(candidate)
}

fn file_modified(path: &str) -> Option<SystemTime> {
    resolve_music_file(path)
        .and_then(|path| std::fs::metadata(path).ok())
        .and_then(|meta| meta.modified().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listener() -> Listener {
        Listener {
            pos: Vec3::ZERO,
            right: Vec3::X,
        }
    }

    #[test]
    fn near_sounds_are_full_and_far_sounds_are_silent() {
        let (l, r) = spatial_gains(&listener(), Vec3::new(0.0, 0.0, 100.0)).unwrap();
        assert!((l * l + r * r - 1.0).abs() < 0.01, "constant power");
        assert!((l - r).abs() < 0.01, "straight ahead is centred");
        assert!(spatial_gains(&listener(), Vec3::new(0.0, 0.0, HEARING_RANGE)).is_none());
        let (fl, fr) = spatial_gains(&listener(), Vec3::new(0.0, 0.0, 1800.0)).unwrap();
        assert!(fl < l && fr < r);
    }

    #[test]
    fn sounds_on_the_right_play_louder_on_the_right() {
        let (l, r) = spatial_gains(&listener(), Vec3::new(600.0, 0.0, 0.0)).unwrap();
        assert!(r > l * 2.0, "{l} {r}");
        assert!(l > 0.0, "never hard-panned");
        let (l, r) = spatial_gains(&listener(), Vec3::new(-600.0, 0.0, 0.0)).unwrap();
        assert!(l > r * 2.0);
    }

    #[test]
    fn leading_silence_is_trimmed() {
        let samples = [0i16, 3, -10, 0, 900, -800, 0];
        assert_eq!(trim_leading_silence(&samples), &[900, -800, 0]);
        assert!(trim_leading_silence(&[0, 0]).is_empty());
    }
}
