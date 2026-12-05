//! Local SoundFont banks and offline rendering.
//!
//! Jagex-derived banks are never stored in the repository. The registry names
//! where a user put them (normally `.cache/soundfonts/`), and the MCP/CLI can
//! inspect and render with whichever banks are present.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustysynth::{MidiFile, MidiFileSequencer, SoundFont, Synthesizer, SynthesizerSettings};
use serde::{Deserialize, Serialize};

use crate::audio::{AudioClip, AudioStats};
use crate::classify::{category_for_program, family_for_program};
use crate::error::{Error, Result};

pub fn default_registry_path() -> PathBuf {
    PathBuf::from("data/music/soundfonts.json")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundFontBank {
    pub id: String,
    pub name: String,
    /// `osrs`, `rs3` or `custom`.
    pub category: String,
    /// Path relative to the workspace root. Empty for a non-file bank.
    #[serde(default)]
    pub path: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    /// Optional user-supplied download URL. The tool never fetches silently.
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub credit: String,
}

fn default_kind() -> String {
    "sf2".into()
}

impl SoundFontBank {
    pub fn resolved(&self, root: &Path) -> PathBuf {
        if Path::new(&self.path).is_absolute() {
            PathBuf::from(&self.path)
        } else {
            root.join(&self.path)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundFontRegistry {
    #[serde(default = "registry_version")]
    pub version: u32,
    #[serde(default)]
    pub banks: Vec<SoundFontBank>,
}

fn registry_version() -> u32 {
    1
}

impl Default for SoundFontRegistry {
    fn default() -> Self {
        Self {
            version: 1,
            banks: vec![
                SoundFontBank {
                    id: "osrs".into(),
                    name: "OSRS SoundFont".into(),
                    category: "osrs".into(),
                    path: ".cache/soundfonts/osrs.sf2".into(),
                    kind: "sf2".into(),
                    url: String::new(),
                    credit: "Community OSRS soundbank. Jagex-derived; local use only.".into(),
                },
                SoundFontBank {
                    id: "rs3".into(),
                    name: "RS3 / Pre-RS3 SoundFont".into(),
                    category: "rs3".into(),
                    path: ".cache/soundfonts/rs3.sf2".into(),
                    kind: "sf2".into(),
                    url: String::new(),
                    credit: "Community pre-RS3 soundbank. Jagex-derived; local use only.".into(),
                },
                SoundFontBank {
                    id: "gm".into(),
                    name: "General MIDI fallback".into(),
                    category: "custom".into(),
                    path: ".cache/soundfonts/gm.sf2".into(),
                    kind: "sf2".into(),
                    url: String::new(),
                    credit: "Any GM SoundFont you have the right to use.".into(),
                },
            ],
        }
    }
}

impl SoundFontRegistry {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|err| Error::SoundFont(format!("{}: {err}", path.display()))),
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
            serde_json::to_string_pretty(self).map_err(|err| Error::SoundFont(err.to_string()))?;
        std::fs::write(path, format!("{text}\n")).map_err(|e| Error::io(path, e))
    }

    pub fn bank(&self, id: &str) -> Option<&SoundFontBank> {
        self.banks.iter().find(|bank| bank.id == id)
    }

    pub fn bank_for_category(&self, category: &str) -> Option<&SoundFontBank> {
        self.banks.iter().find(|bank| bank.category == category)
    }

    pub fn status(&self, root: &Path) -> Vec<BankStatus> {
        self.banks
            .iter()
            .map(|bank| {
                let path = bank.resolved(root);
                let exists = path.is_file();
                let presets = if exists {
                    inspect_soundfont(&path).ok().map(|presets| presets.len())
                } else {
                    None
                };
                BankStatus {
                    id: bank.id.clone(),
                    name: bank.name.clone(),
                    category: bank.category.clone(),
                    kind: bank.kind.clone(),
                    path: path.display().to_string(),
                    exists,
                    presets,
                    credit: bank.credit.clone(),
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BankStatus {
    pub id: String,
    pub name: String,
    pub category: String,
    pub kind: String,
    pub path: String,
    pub exists: bool,
    pub presets: Option<usize>,
    pub credit: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PresetInfo {
    pub bank: u16,
    pub patch: u8,
    pub name: String,
    pub family: String,
    pub timbre: String,
}

/// Read every preset in an SF2 file. Useful for auditioning and for mapping a
/// GM program to an OSRS timbre.
pub fn inspect_soundfont(path: impl AsRef<Path>) -> Result<Vec<PresetInfo>> {
    let path = path.as_ref();
    let file = File::open(path).map_err(|e| Error::io(path, e))?;
    let soundfont = SoundFont::new(&mut BufReader::new(file))
        .map_err(|err| Error::SoundFont(format!("{}: {err}", path.display())))?;
    let mut presets: Vec<PresetInfo> = soundfont
        .get_presets()
        .iter()
        .map(|preset| {
            let patch = preset.get_patch_number().clamp(0, 127) as u8;
            PresetInfo {
                bank: preset.get_bank_number().clamp(0, u16::MAX as i32) as u16,
                patch,
                name: preset.get_name().to_string(),
                family: family_for_program(patch).name().into(),
                timbre: category_for_program(patch).as_str().into(),
            }
        })
        .collect();
    presets.sort_by(|a, b| (a.bank, a.patch, &a.name).cmp(&(b.bank, b.patch, &b.name)));
    Ok(presets)
}

/// Render a Standard MIDI File with one SF2 bank to 44.1 kHz stereo WAV data.
pub fn render_midi(
    midi: &[u8],
    soundfont_path: impl AsRef<Path>,
    sample_rate: u32,
    normalize: bool,
    tail_seconds: f64,
) -> Result<(AudioClip, AudioStats)> {
    let path = soundfont_path.as_ref();
    let mut sf2 = File::open(path).map_err(|e| Error::io(path, e))?;
    let soundfont = Arc::new(
        SoundFont::new(&mut BufReader::new(&mut sf2))
            .map_err(|err| Error::SoundFont(format!("{}: {err}", path.display())))?,
    );
    let midi_file = Arc::new(
        MidiFile::new(&mut std::io::Cursor::new(midi))
            .map_err(|err| Error::Midi(err.to_string()))?,
    );
    let rate = sample_rate.clamp(16_000, 192_000);
    let settings = SynthesizerSettings::new(rate as i32);
    let synthesizer =
        Synthesizer::new(&soundfont, &settings).map_err(|err| Error::SoundFont(err.to_string()))?;
    let mut sequencer = MidiFileSequencer::new(synthesizer);
    sequencer.play(&midi_file, false);
    let tail = tail_seconds.max(0.0);
    let frames = ((midi_file.get_length() + tail) * rate as f64).ceil() as usize;
    let mut samples = Vec::with_capacity(frames * 2);
    let mut remaining = frames;
    let mut left = vec![0.0f32; 4096];
    let mut right = vec![0.0f32; 4096];
    while remaining > 0 {
        let block = remaining.min(left.len());
        left[..block].fill(0.0);
        right[..block].fill(0.0);
        sequencer.render(&mut left[..block], &mut right[..block]);
        for index in 0..block {
            samples.push((left[index] * i16::MAX as f32) as i16);
            samples.push((right[index] * i16::MAX as f32) as i16);
        }
        remaining -= block;
    }
    let mut clip = AudioClip {
        samples,
        channels: 2,
        sample_rate: rate,
    };
    if normalize {
        clip.normalize_peak(0.82);
    }
    let stats = clip.stats();
    Ok((clip, stats))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_registry_has_osrs_and_rs3_categories() {
        let registry = SoundFontRegistry::default();
        assert_eq!(
            registry.bank_for_category("osrs").map(|b| b.id.as_str()),
            Some("osrs")
        );
        assert_eq!(
            registry.bank_for_category("rs3").map(|b| b.id.as_str()),
            Some("rs3")
        );
        assert!(registry.bank("osrs").unwrap().path.ends_with("osrs.sf2"));
    }
}
