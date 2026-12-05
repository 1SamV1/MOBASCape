//! The stateful engine behind both the CLI and the MCP server.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use rift_cache::Cache;
use rift_music::audio::AudioStats;
use rift_music::compose::{ComposeOptions, PromptAnalysis, analyze_prompt, compose};
use rift_music::library::{Library, SongEntry, default_library_path, now_seconds, slugify};
use rift_music::ost::{self, OstStatus};
use rift_music::song::{Analysis, Note, Song};
use rift_music::soundfont::{
    BankStatus, PresetInfo, SoundFontRegistry, default_registry_path, inspect_soundfont,
    render_midi,
};
use serde::Serialize;
use serde_json::{Value, json};

const MUSIC_INDEX: u32 = rift_cache::music::MUSIC_INDEX;

pub struct Engine {
    pub root: PathBuf,
    pub cache_path: PathBuf,
    pub library: Library,
    pub soundfonts: SoundFontRegistry,
    cache: Option<Cache>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ComposeResult {
    pub entry: SongEntry,
    pub story: String,
    pub rendered: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render_error: Option<String>,
    /// Fields detected from the description, useful for autofilling a form.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis: Option<PromptAnalysis>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RenderResult {
    pub entry: SongEntry,
    pub stats: AudioStats,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheTrackInfo {
    pub index: u32,
    pub track: u32,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheTrackDetail {
    pub index: u32,
    pub track: u32,
    pub name: String,
    pub midi_bytes: usize,
    pub analysis: Analysis,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheSoundInfo {
    pub id: u32,
    pub length_ms: u32,
    pub loop_start: u16,
    pub loop_end: u16,
    pub classification: Vec<String>,
    pub instruments: Vec<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SoundfontFetchResult {
    pub bank: String,
    pub path: String,
    pub presets: usize,
}

#[derive(Debug, Clone, Default)]
pub struct SongPatch {
    pub title: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub tags: Option<Vec<String>>,
    pub prompt: Option<String>,
    pub loops: Option<bool>,
}

impl Engine {
    pub fn open(root: impl AsRef<Path>, cache_path: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref();
        let root = if root.is_absolute() {
            root.to_path_buf()
        } else {
            std::env::current_dir()?.join(root)
        };
        let root = root.canonicalize().unwrap_or(root);
        let cache_path = cache_path.as_ref();
        let cache_path = if cache_path.is_absolute() {
            cache_path.to_path_buf()
        } else {
            root.join(cache_path)
        };
        let library = Library::load(root.join(default_library_path()))?;
        let soundfonts = SoundFontRegistry::load(root.join(default_registry_path()))?;
        let cache = match Cache::open(&cache_path) {
            Ok(cache) => Some(cache),
            Err(err) => {
                tracing::warn!(
                    "cache unavailable at {} ({err:#}); cache library tools are disabled",
                    cache_path.display()
                );
                None
            }
        };
        Ok(Self {
            root,
            cache_path,
            library,
            soundfonts,
            cache,
        })
    }

    pub fn reload(&mut self) -> Result<()> {
        self.library = Library::load(self.root.join(default_library_path()))?;
        self.soundfonts = SoundFontRegistry::load(self.root.join(default_registry_path()))?;
        Ok(())
    }

    fn save_library(&self) -> Result<()> {
        self.library.save(self.root.join(default_library_path()))?;
        Ok(())
    }

    pub fn compose(&mut self, options: ComposeOptions) -> Result<ComposeResult> {
        let analysis = analyze_prompt(&options.prompt);
        let composed = compose(options.clone());
        let id = match &options.id {
            Some(id) => {
                if self.library.get(id).is_some() {
                    bail!("song id '{id}' already exists");
                }
                slugify(id)
            }
            None => self.library.unique_id(&composed.song.title),
        };
        let midi_rel = format!("data/music/midi/{id}.mid");
        let midi_path = self.root.join(&midi_rel);
        composed.song.save_midi(&midi_path)?;
        let category = category_for_bank(&composed.bank);
        let entry = SongEntry::from_song(
            &composed.song,
            id.clone(),
            &composed.bank,
            category,
            Some(midi_rel),
            None,
        );
        self.library.add(entry)?;
        self.save_library()?;
        let render_error = match self.render_song(&id, Some(&composed.bank)) {
            Ok(_) => None,
            Err(err) => {
                tracing::warn!("compose: {id} saved as MIDI only: {err:#}");
                Some(format!("{err:#}"))
            }
        };
        let entry = self
            .library
            .get(&id)
            .cloned()
            .context("composed song vanished from the library")?;
        Ok(ComposeResult {
            entry,
            story: composed.story,
            rendered: render_error.is_none(),
            render_error,
            analysis: Some(analysis),
        })
    }

    pub fn render_song(&mut self, id: &str, bank_override: Option<&str>) -> Result<RenderResult> {
        let entry = self
            .library
            .get(id)
            .cloned()
            .with_context(|| format!("no song '{id}' in the library"))?;
        let midi_path = entry
            .midi_path(&self.root)
            .with_context(|| format!("song '{id}' has no MIDI source; import the audio again"))?;
        let midi = std::fs::read(&midi_path)
            .map_err(|err| anyhow::anyhow!("{}: {err}", midi_path.display()))?;
        let bank_id = bank_override.unwrap_or(&entry.bank);
        let (bank_id, bank_path) = self.resolve_bank(bank_id)?;
        let tail = if entry.loops { 0.35 } else { 2.0 };
        let (clip, stats) = render_midi(&midi, &bank_path, 44_100, true, tail)
            .with_context(|| format!("render {id} with {bank_id} ({})", bank_path.display()))?;
        let audio_rel = entry
            .audio
            .clone()
            .unwrap_or_else(|| format!(".cache/music/audio/{id}.wav"));
        let audio_path = self.root.join(&audio_rel);
        clip.write_wav(&audio_path)?;
        if let Some(entry) = self.library.get_mut(id) {
            entry.audio = Some(audio_rel.clone());
            entry.bank = bank_id.clone();
            entry.duration = stats.duration_seconds;
        }
        self.save_library()?;
        let entry = self
            .library
            .get(id)
            .cloned()
            .with_context(|| format!("song '{id}' vanished from the library"))?;
        Ok(RenderResult {
            entry,
            stats,
            path: audio_rel,
        })
    }

    fn resolve_bank(&self, id: &str) -> Result<(String, PathBuf)> {
        let mut candidates = Vec::new();
        candidates.push(id.to_string());
        if let Some(bank) = self.soundfonts.bank(id) {
            if bank.category != id {
                candidates.push(bank.category.clone());
            }
        }
        candidates.push("gm".into());
        candidates.extend(self.soundfonts.banks.iter().map(|bank| bank.id.clone()));
        candidates.dedup();
        for candidate in candidates {
            let Some(bank) = self.soundfonts.bank(&candidate) else {
                continue;
            };
            if bank.kind != "sf2" {
                continue;
            }
            let path = bank.resolved(&self.root);
            if path.is_file() {
                return Ok((candidate, path));
            }
        }
        bail!(
            "no SoundFont available for bank '{id}'. Put a bank at {} or run `rift-music soundfonts fetch {id} --url <direct-sf2-url>`.\nBanks: {}",
            self.soundfonts
                .bank(id)
                .map(|bank| bank.resolved(&self.root).display().to_string())
                .unwrap_or_else(|| ".cache/soundfonts/".into()),
            self.soundfonts
                .banks
                .iter()
                .map(|bank| format!("{} ({})", bank.id, bank.resolved(&self.root).display()))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }

    pub fn import_midi(
        &mut self,
        path: impl AsRef<Path>,
        title: Option<String>,
        bank: String,
        category: Option<String>,
    ) -> Result<ComposeResult> {
        let path = path.as_ref();
        let bytes =
            std::fs::read(path).map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))?;
        let mut song =
            Song::from_midi(&bytes).with_context(|| format!("parse MIDI {}", path.display()))?;
        if let Some(title) = title {
            song.title = title;
        }
        let id = self.library.unique_id(&song.title);
        let midi_rel = format!("data/music/midi/{id}.mid");
        let midi_path = self.root.join(&midi_rel);
        if let Some(parent) = midi_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let midi = song.to_midi()?;
        std::fs::write(&midi_path, midi)?;
        let category = category.unwrap_or_else(|| category_for_bank(&bank).into());
        let entry = SongEntry::from_song(&song, id.clone(), &bank, category, Some(midi_rel), None);
        self.library.add(entry)?;
        self.save_library()?;
        let render_error = match self.render_song(&id, Some(&bank)) {
            Ok(_) => None,
            Err(err) => Some(format!("{err:#}")),
        };
        let entry = self
            .library
            .get(&id)
            .cloned()
            .context("imported MIDI vanished from the library")?;
        Ok(ComposeResult {
            entry,
            story: format!("Imported {} into the library.", path.display()),
            rendered: render_error.is_none(),
            render_error,
            analysis: None,
        })
    }

    pub fn import_audio(
        &mut self,
        path: impl AsRef<Path>,
        title: Option<String>,
        bank: String,
        category: Option<String>,
        loops: bool,
    ) -> Result<SongEntry> {
        let path = path.as_ref();
        let clip = rift_music::audio::read_audio(path)
            .with_context(|| format!("decode audio {}", path.display()))?;
        let clip = clip.into_stereo().trim_silence(24, 128);
        let title = title.unwrap_or_else(|| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("Imported Audio")
                .to_string()
        });
        let id = self.library.unique_id(&title);
        let audio_rel = format!(".cache/music/audio/{id}.wav");
        let audio_path = self.root.join(&audio_rel);
        clip.write_wav(&audio_path)?;
        let category = category.unwrap_or_else(|| category_for_bank(&bank).into());
        let mut tags = vec!["imported".into(), category.clone()];
        if loops {
            tags.push("loop".into());
        }
        let entry = SongEntry {
            id: id.clone(),
            title: title.clone(),
            category,
            bank,
            kind: "audio".into(),
            midi: None,
            audio: Some(audio_rel),
            source: Some(path.display().to_string()),
            bpm: 0.0,
            key: String::new(),
            duration: clip.duration_seconds(),
            tags,
            prompt: String::new(),
            seed: 0,
            loops,
            sections: Vec::new(),
            created: now_seconds(),
        };
        self.library.add(entry)?;
        self.save_library()?;
        self.library
            .get(&id)
            .cloned()
            .context("imported audio vanished from the library")
    }

    pub fn load_song(&self, id: &str) -> Result<Song> {
        let entry = self
            .library
            .get(id)
            .with_context(|| format!("no song '{id}' in the library"))?;
        let path = entry
            .midi_path(&self.root)
            .with_context(|| format!("song '{id}' has no editable MIDI"))?;
        let mut song = Song::load_midi(path)?;
        // MIDI carries notes, tempo, title and key signature. The library
        // carries the editor-only metadata that Standard MIDI has no field
        // for.
        song.tags = entry.tags.clone();
        song.prompt = entry.prompt.clone();
        song.seed = entry.seed;
        song.sections = entry.sections.clone();
        if !entry.key.is_empty() {
            // MIDI key signatures only carry major/minor, so the library keeps
            // the intended mode (dorian, phrygian, ...) for the editor.
            song.key = entry.key.clone();
        }
        if entry.loops {
            song.loop_start = 0.0;
            song.loop_end = song.duration_beats();
        }
        Ok(song)
    }

    fn save_song(&mut self, id: &str, song: &Song) -> Result<()> {
        let entry = self
            .library
            .get(id)
            .cloned()
            .with_context(|| format!("no song '{id}' in the library"))?;
        let midi_rel = entry
            .midi
            .clone()
            .unwrap_or_else(|| format!("data/music/midi/{id}.mid"));
        let midi_path = self.root.join(&midi_rel);
        song.save_midi(&midi_path)?;
        if let Some(entry) = self.library.get_mut(id) {
            entry.midi = Some(midi_rel);
            entry.title = song.title.clone();
            entry.bpm = song.bpm;
            entry.key = song.key.clone();
            entry.duration = song.duration_seconds();
            entry.tags = song.tags.clone();
            entry.prompt = song.prompt.clone();
            entry.seed = song.seed;
            entry.loops = song.loop_end > song.loop_start;
            entry.sections = song.sections.clone();
        }
        self.save_library()
    }

    pub fn set_notes(&mut self, id: &str, notes: Vec<Note>, replace: bool) -> Result<Analysis> {
        let mut song = self.load_song(id)?;
        if replace {
            song.notes = notes;
        } else {
            song.notes.extend(notes);
        }
        song.sort_notes();
        self.save_song(id, &song)?;
        Ok(song.analyze())
    }

    pub fn patch_song(&mut self, id: &str, patch: SongPatch) -> Result<SongEntry> {
        let mut song = self.load_song(id)?;
        if let Some(title) = patch.title {
            song.title = title;
        }
        if let Some(bpm) = patch.bpm {
            song.bpm = bpm.clamp(20.0, 260.0);
            song.tempo_changes.clear();
        }
        if let Some(key) = patch.key {
            song.key = key;
        }
        if let Some(tags) = patch.tags {
            song.tags = tags;
        }
        if let Some(prompt) = patch.prompt {
            song.prompt = prompt;
        }
        if let Some(loops) = patch.loops {
            if loops {
                song.loop_start = 0.0;
                song.loop_end = song.duration_beats();
            } else {
                song.loop_start = 0.0;
                song.loop_end = 0.0;
            }
        }
        self.save_song(id, &song)?;
        self.library
            .get(id)
            .cloned()
            .with_context(|| format!("song '{id}' vanished from the library"))
    }

    pub fn transpose(&mut self, id: &str, semitones: i32) -> Result<SongEntry> {
        let mut song = self.load_song(id)?;
        song.transpose(semitones);
        self.save_song(id, &song)?;
        self.library
            .get(id)
            .cloned()
            .with_context(|| format!("song '{id}' vanished from the library"))
    }

    pub fn quantize(&mut self, id: &str, grid: f64) -> Result<SongEntry> {
        let mut song = self.load_song(id)?;
        song.quantize(grid);
        self.save_song(id, &song)?;
        self.library
            .get(id)
            .cloned()
            .with_context(|| format!("song '{id}' vanished from the library"))
    }

    pub fn analyze_song(&self, id: &str) -> Result<Analysis> {
        Ok(self.load_song(id)?.analyze())
    }

    pub fn remove_song(&mut self, id: &str, delete_files: bool) -> Result<SongEntry> {
        let entry = self
            .library
            .remove(id)
            .with_context(|| format!("no song '{id}' in the library"))?;
        if delete_files {
            for path in [entry.midi.as_deref(), entry.audio.as_deref()]
                .into_iter()
                .flatten()
            {
                let path = self.root.join(path);
                if path.starts_with(&self.root) {
                    std::fs::remove_file(path).ok();
                }
            }
        }
        self.save_library()?;
        Ok(entry)
    }

    pub fn library_json(&self, query: Option<&str>) -> Value {
        let songs: Vec<&SongEntry> = if let Some(query) = query {
            self.library.search(query)
        } else {
            self.library.songs.iter().collect()
        };
        json!({
            "count": songs.len(),
            "songs": songs,
            "path": self.root.join(default_library_path()).display().to_string(),
        })
    }

    pub fn bank_status(&self) -> Vec<BankStatus> {
        self.soundfonts.status(&self.root)
    }

    pub fn presets(
        &self,
        bank_id: &str,
        query: Option<&str>,
        limit: usize,
    ) -> Result<Vec<PresetInfo>> {
        let Some(bank) = self.soundfonts.bank(bank_id) else {
            bail!("unknown bank '{bank_id}'");
        };
        let path = bank.resolved(&self.root);
        if !path.is_file() {
            bail!("bank '{bank_id}' is not installed at {}", path.display());
        }
        let mut presets = inspect_soundfont(&path)?;
        if let Some(query) = query {
            let query = query.to_ascii_lowercase();
            presets.retain(|preset| {
                preset.name.to_ascii_lowercase().contains(&query)
                    || preset.family.contains(&query)
                    || preset.timbre.contains(&query)
            });
        }
        presets.truncate(limit.max(1));
        Ok(presets)
    }

    pub fn fetch_soundfont(
        &self,
        bank_id: &str,
        url: &str,
        force: bool,
    ) -> Result<SoundfontFetchResult> {
        let Some(bank) = self.soundfonts.bank(bank_id) else {
            bail!("unknown bank '{bank_id}'");
        };
        if bank.kind != "sf2" {
            bail!("bank '{bank_id}' is not an SF2 file");
        }
        let target = bank.resolved(&self.root);
        if target.is_file() && !force {
            bail!(
                "{} already exists; pass --force to replace it",
                target.display()
            );
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let part = target.with_extension("sf2.part");
        if url.starts_with("http://") || url.starts_with("https://") {
            let status = Command::new("curl")
                .args([
                    "--fail",
                    "--location",
                    "--silent",
                    "--show-error",
                    "--output",
                ])
                .arg(&part)
                .arg(url)
                .status()
                .context("run curl (is it installed?)")?;
            if !status.success() {
                std::fs::remove_file(&part).ok();
                bail!("curl failed with {status}");
            }
        } else {
            let source = Path::new(url);
            std::fs::copy(source, &part)
                .map_err(|err| anyhow::anyhow!("{}: {err}", source.display()))?;
        }
        let presets = match inspect_soundfont(&part) {
            Ok(presets) => presets,
            Err(err) => {
                std::fs::remove_file(&part).ok();
                return Err(err).context("downloaded file is not a usable SoundFont");
            }
        };
        std::fs::rename(&part, &target)?;
        Ok(SoundfontFetchResult {
            bank: bank_id.into(),
            path: target.display().to_string(),
            presets: presets.len(),
        })
    }

    pub fn ost_status(&self) -> Result<Vec<OstStatus>> {
        Ok(ost::status(&self.root)?)
    }

    pub fn ost_assign(&self, slot: &str, song_id: &str, gain: f32) -> Result<()> {
        let entry = self
            .library
            .get(song_id)
            .with_context(|| format!("no song '{song_id}' in the library"))?;
        let file = entry.audio.clone().with_context(|| {
            format!("song '{song_id}' has no rendered audio; run render_song first")
        })?;
        Ok(ost::assign(
            &self.root,
            slot,
            &file,
            &entry.title,
            gain,
            Some(&entry.bank),
        )?)
    }

    pub fn ost_assign_cache(
        &self,
        slot: &str,
        index: u32,
        track: u32,
        name: &str,
        gain: f32,
    ) -> Result<()> {
        Ok(ost::assign_cache(
            &self.root, slot, index, track, name, gain,
        )?)
    }

    pub fn ost_clear(&self, slot: &str) -> Result<()> {
        Ok(ost::clear(&self.root, slot)?)
    }

    fn cache(&self) -> Result<&Cache> {
        self.cache.as_ref().with_context(|| {
            format!(
                "no cache open at {} (pass --cache)",
                self.cache_path.display()
            )
        })
    }

    pub fn cache_list(&self, index: u32, offset: u32, limit: u32) -> Result<Vec<CacheTrackInfo>> {
        let cache = self.cache()?;
        let count = cache.group_count(index);
        let names = self.cache_names()?;
        let end = offset.saturating_add(limit.max(1)).min(count);
        let mut out = Vec::new();
        for track in offset.min(count)..end {
            out.push(CacheTrackInfo {
                index,
                track,
                name: names.get(&(index, track)).cloned(),
            });
        }
        Ok(out)
    }

    fn cache_names(&self) -> Result<std::collections::HashMap<(u32, u32), String>> {
        let mut names = std::collections::HashMap::new();
        let path = self.root.join("data/music.json");
        let Ok(text) = std::fs::read_to_string(path) else {
            return Ok(names);
        };
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let mut visit = |object: &serde_json::Map<String, Value>| {
            let index = object
                .get("index")
                .and_then(Value::as_u64)
                .unwrap_or(MUSIC_INDEX as u64) as u32;
            let track = object.get("track").and_then(Value::as_u64).unwrap_or(0) as u32;
            if let Some(name) = object.get("name").and_then(Value::as_str) {
                names.insert((index, track), name.to_string());
            }
        };
        if let Some(object) = value.as_object() {
            for key in [
                "menu",
                "select",
                "match_track",
                "combat",
                "victory",
                "defeat",
            ] {
                if let Some(pick) = object.get(key).and_then(Value::as_object) {
                    visit(pick);
                }
            }
            for container in ["biomes", "jingles"] {
                if let Some(map) = object.get(container).and_then(Value::as_object) {
                    for pick in map.values().filter_map(Value::as_object) {
                        visit(pick);
                    }
                }
            }
        }
        // Optional user-maintained names for tracks the project does not use.
        let extra = self.root.join("data/music/cache_names.json");
        if let Ok(text) = std::fs::read_to_string(extra)
            && let Ok(map) =
                serde_json::from_str::<std::collections::HashMap<String, String>>(&text)
        {
            for (key, name) in map {
                let Some((index, track)) = key.split_once(':') else {
                    continue;
                };
                let (Ok(index), Ok(track)) = (index.parse(), track.parse()) else {
                    continue;
                };
                names.entry((index, track)).or_insert(name);
            }
        }
        Ok(names)
    }

    pub fn cache_track(&self, index: u32, track: u32) -> Result<CacheTrackDetail> {
        let cache = self.cache()?;
        let decoded = rift_cache::MusicTrack::load(cache, index, track)?;
        let song = Song::from_midi(&decoded.midi)
            .with_context(|| format!("parse cache music {index}:{track}"))?;
        let name = self
            .cache_names()?
            .get(&(index, track))
            .cloned()
            .unwrap_or_else(|| format!("Cache {index}:{track}"));
        Ok(CacheTrackDetail {
            index,
            track,
            name,
            midi_bytes: decoded.midi.len(),
            analysis: song.analyze(),
        })
    }

    pub fn cache_export(&self, index: u32, track: u32, out: Option<&Path>) -> Result<PathBuf> {
        let cache = self.cache()?;
        let decoded = rift_cache::MusicTrack::load(cache, index, track)?;
        let path = out.map(PathBuf::from).unwrap_or_else(|| {
            self.root
                .join(format!(".cache/music/cache/{index}_{track}.mid"))
        });
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, decoded.midi)
            .map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))?;
        Ok(path)
    }

    pub fn import_cache_music(
        &mut self,
        index: u32,
        track: u32,
        title: Option<String>,
        bank: String,
    ) -> Result<ComposeResult> {
        let cache = self.cache()?;
        let decoded = rift_cache::MusicTrack::load(cache, index, track)?;
        let mut song = Song::from_midi(&decoded.midi)
            .with_context(|| format!("parse cache music {index}:{track}"))?;
        let fallback = self
            .cache_names()?
            .get(&(index, track))
            .cloned()
            .unwrap_or_else(|| format!("Cache {index}:{track}"));
        song.title = title.unwrap_or(fallback);
        song.prompt = format!("Remix of cache track {index}:{track}");
        song.tags = vec![
            "cache-remix".into(),
            format!("cache:{index}:{track}"),
            "imported".into(),
        ];
        let id = self.library.unique_id(&song.title);
        let midi_rel = format!("data/music/midi/{id}.mid");
        let midi_path = self.root.join(&midi_rel);
        song.save_midi(&midi_path)?;
        let category = category_for_bank(&bank);
        let mut entry =
            SongEntry::from_song(&song, id.clone(), &bank, category, Some(midi_rel), None);
        entry.source = Some(format!("cache:{index}:{track}"));
        self.library.add(entry)?;
        self.save_library()?;
        let render_error = match self.render_song(&id, Some(&bank)) {
            Ok(_) => None,
            Err(err) => Some(format!("{err:#}")),
        };
        let entry = self
            .library
            .get(&id)
            .cloned()
            .context("cache remix vanished from the library")?;
        Ok(ComposeResult {
            entry,
            story: format!(
                "Imported cache track {index}:{track} as an editable MIDI remix ({} notes).",
                song.notes.len()
            ),
            rendered: render_error.is_none(),
            render_error,
            analysis: None,
        })
    }

    pub fn cache_sounds(&self, offset: u32, limit: u32) -> Result<Vec<u32>> {
        let cache = self.cache()?;
        let count = cache.group_count(rift_cache::sound::SOUND_INDEX);
        let end = offset.saturating_add(limit.max(1)).min(count);
        Ok((offset.min(count)..end).collect())
    }

    pub fn cache_sound(&self, id: u32) -> Result<CacheSoundInfo> {
        let cache = self.cache()?;
        let sound = rift_cache::SoundEffect::load(cache, id)?;
        let mut classification = Vec::new();
        let forms: Vec<(u8, &str)> = vec![(1, "square"), (2, "sine"), (3, "saw"), (4, "noise")];
        for instrument in &sound.instruments {
            let label = forms
                .iter()
                .find(|(form, _)| *form == instrument.pitch.form)
                .map(|(_, name)| *name)
                .unwrap_or("silent");
            if !classification.contains(&label.to_string()) {
                classification.push(label.to_string());
            }
            if instrument.filter.pairs != [0, 0] {
                classification.push("filtered".into());
            }
            if instrument.pitch_modifier.is_some() || instrument.volume_modifier.is_some() {
                classification.push("modulated".into());
            }
            if instrument.gate.is_some() {
                classification.push("gated".into());
            }
        }
        if sound.length_ms() < 250 && classification.iter().any(|tag| tag == "noise") {
            classification.push("percussive".into());
        }
        classification.sort();
        classification.dedup();
        let instruments = sound
            .instruments
            .iter()
            .map(|instrument| {
                json!({
                    "pitch_wave": instrument.pitch.form,
                    "volume_wave": instrument.volume.form,
                    "oscillators": instrument.oscillators.iter().map(|osc| json!({
                        "volume_percent": osc.volume,
                        "detune": osc.pitch,
                        "delay_ms": osc.delay,
                    })).collect::<Vec<_>>(),
                    "duration_ms": instrument.duration,
                    "offset_ms": instrument.offset,
                    "delay_time": instrument.delay_time,
                    "delay_decay": instrument.delay_decay,
                    "has_filter": instrument.filter.pairs != [0, 0],
                    "has_pitch_modifier": instrument.pitch_modifier.is_some(),
                    "has_volume_modifier": instrument.volume_modifier.is_some(),
                    "gated": instrument.gate.is_some(),
                })
            })
            .collect();
        Ok(CacheSoundInfo {
            id,
            length_ms: sound.length_ms(),
            loop_start: sound.loop_start,
            loop_end: sound.loop_end,
            classification,
            instruments,
        })
    }

    pub fn cache_sound_export(&self, id: u32, out: Option<&Path>) -> Result<PathBuf> {
        let cache = self.cache()?;
        let sound = rift_cache::SoundEffect::load(cache, id)?;
        let path = out
            .map(PathBuf::from)
            .unwrap_or_else(|| self.root.join(format!(".cache/music/sfx/{id}.wav")));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, sound.to_wav())
            .map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))?;
        Ok(path)
    }
}

fn category_for_bank(bank: &str) -> &'static str {
    match bank {
        "rs3" => "rs3",
        "osrs" => "osrs",
        _ => "custom",
    }
}
