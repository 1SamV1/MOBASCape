//! The on-disk song library.
//!
//! Metadata lives in `data/music/library.json`. MIDI files are small enough to
//! keep in the repository when the user wants to share a composition; rendered
//! WAVs and imported audio live under `.cache/music/` because they are
//! SoundFont-derived or third-party material.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::song::{Section, Song};

pub const LIBRARY_VERSION: u32 = 1;

pub fn default_library_path() -> PathBuf {
    PathBuf::from("data/music/library.json")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongEntry {
    pub id: String,
    pub title: String,
    /// `osrs`, `rs3` or `custom`.
    pub category: String,
    /// SoundFont bank id, e.g. `osrs` or `rs3`.
    pub bank: String,
    /// `midi` or `audio`.
    pub kind: String,
    /// Path to the editable MIDI, relative to the workspace root.
    #[serde(default)]
    pub midi: Option<String>,
    /// Path to the playable WAV, relative to the workspace root.
    #[serde(default)]
    pub audio: Option<String>,
    /// Original file for an imported song.
    #[serde(default)]
    pub source: Option<String>,
    pub bpm: f64,
    pub key: String,
    pub duration: f64,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub loops: bool,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub created: u64,
}

impl SongEntry {
    pub fn from_song(
        song: &Song,
        id: impl Into<String>,
        bank: impl Into<String>,
        category: impl Into<String>,
        midi: Option<String>,
        audio: Option<String>,
    ) -> Self {
        let bank = bank.into();
        Self {
            id: id.into(),
            title: song.title.clone(),
            category: category.into(),
            bank,
            kind: "midi".into(),
            midi,
            audio,
            source: None,
            bpm: song.bpm,
            key: song.key.clone(),
            duration: song.duration_seconds(),
            tags: song.tags.clone(),
            prompt: song.prompt.clone(),
            seed: song.seed,
            loops: song.loop_end > song.loop_start,
            sections: song.sections.clone(),
            created: now_seconds(),
        }
    }

    pub fn summary(&self) -> String {
        format!(
            "{} ({}) - {} {:.0} BPM, {:.1}s, bank {}, {}",
            self.title,
            self.id,
            self.key,
            self.bpm.round(),
            self.duration,
            self.bank,
            if self.audio.is_some() {
                "rendered"
            } else {
                "MIDI only"
            }
        )
    }

    pub fn audio_path<'a>(&'a self, root: &'a Path) -> Option<PathBuf> {
        self.audio.as_ref().map(|path| resolve(root, path))
    }

    pub fn midi_path<'a>(&'a self, root: &'a Path) -> Option<PathBuf> {
        self.midi.as_ref().map(|path| resolve(root, path))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Library {
    #[serde(default = "library_version")]
    pub version: u32,
    #[serde(default)]
    pub songs: Vec<SongEntry>,
}

fn library_version() -> u32 {
    LIBRARY_VERSION
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: LIBRARY_VERSION,
            songs: Vec::new(),
        }
    }
}

impl Library {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|err| Error::Library(format!("{}: {err}", path.display()))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(Error::io(path, err)),
        }
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
        }
        let text =
            serde_json::to_string_pretty(self).map_err(|err| Error::Library(err.to_string()))?;
        std::fs::write(path, format!("{text}\n")).map_err(|e| Error::io(path, e))
    }

    pub fn get(&self, id: &str) -> Option<&SongEntry> {
        self.songs.iter().find(|song| song.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut SongEntry> {
        self.songs.iter_mut().find(|song| song.id == id)
    }

    pub fn add(&mut self, entry: SongEntry) -> Result<()> {
        if self.get(&entry.id).is_some() {
            return Err(Error::Library(format!(
                "song id '{}' already exists",
                entry.id
            )));
        }
        self.songs.push(entry);
        self.songs.sort_by_key(|song| song.title.to_lowercase());
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Option<SongEntry> {
        let index = self.songs.iter().position(|song| song.id == id)?;
        Some(self.songs.remove(index))
    }

    pub fn unique_id(&self, base: &str) -> String {
        let base = slugify(base);
        if self.get(&base).is_none() {
            return base;
        }
        for suffix in 2..10_000 {
            let candidate = format!("{base}_{suffix}");
            if self.get(&candidate).is_none() {
                return candidate;
            }
        }
        format!("{base}_{}", now_seconds())
    }

    pub fn search(&self, query: &str) -> Vec<&SongEntry> {
        let query = query.to_ascii_lowercase();
        self.songs
            .iter()
            .filter(|song| {
                song.id.to_ascii_lowercase().contains(&query)
                    || song.title.to_ascii_lowercase().contains(&query)
                    || song
                        .tags
                        .iter()
                        .any(|tag| tag.to_ascii_lowercase().contains(&query))
                    || song.prompt.to_ascii_lowercase().contains(&query)
            })
            .collect()
    }
}

pub fn resolve(root: &Path, path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut last_underscore = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_underscore = false;
        } else if !last_underscore {
            out.push('_');
            last_underscore = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    let out = out.trim_matches('_').to_string();
    if out.is_empty() { "song".into() } else { out }
}

pub fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> SongEntry {
        SongEntry {
            id: id.into(),
            title: "Test Song".into(),
            category: "osrs".into(),
            bank: "osrs".into(),
            kind: "midi".into(),
            midi: Some(format!("data/music/midi/{id}.mid")),
            audio: None,
            source: None,
            bpm: 120.0,
            key: "C major".into(),
            duration: 12.0,
            tags: vec!["calm".into()],
            prompt: String::new(),
            seed: 1,
            loops: false,
            sections: Vec::new(),
            created: 0,
        }
    }

    #[test]
    fn library_round_trips() {
        let dir = std::env::temp_dir().join(format!("rift-music-lib-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("library.json");
        let mut library = Library::default();
        library.add(entry("one")).unwrap();
        library.save(&path).unwrap();
        let read = Library::load(&path).unwrap();
        assert_eq!(read.songs.len(), 1);
        assert_eq!(read.get("one").unwrap().title, "Test Song");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn ids_are_unique_and_slugged() {
        let mut library = Library::default();
        library.add(entry("jungle_dusk")).unwrap();
        assert_eq!(library.unique_id("Jungle Dusk"), "jungle_dusk_2");
        assert_eq!(slugify("  Dusk in the Jungle!  "), "dusk_in_the_jungle");
    }
}
