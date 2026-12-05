//! Small 16-bit PCM helpers and the import/export bridge.
//!
//! WAV is the exchange format between the music engine and the game. It keeps
//! the client simple (no SoundFont synth in the render loop) and makes a
//! rendered song an ordinary file the OST can hot-reload.

use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;

use rodio::Source;
use serde::Serialize;

use crate::error::{Error, Result};

#[derive(Debug, Clone, Serialize)]
pub struct AudioStats {
    pub samples: usize,
    pub channels: u16,
    pub sample_rate: u32,
    pub duration_seconds: f64,
    pub peak: u16,
    pub rms: f64,
}

#[derive(Debug, Clone)]
pub struct AudioClip {
    /// Interleaved 16-bit samples.
    pub samples: Vec<i16>,
    pub channels: u16,
    pub sample_rate: u32,
}

impl AudioClip {
    pub fn frames(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.samples.len() / self.channels as usize
        }
    }

    pub fn duration_seconds(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames() as f64 / self.sample_rate as f64
        }
    }

    pub fn stats(&self) -> AudioStats {
        let peak = self
            .samples
            .iter()
            .map(|s| s.unsigned_abs())
            .max()
            .unwrap_or(0);
        let rms = if self.samples.is_empty() {
            0.0
        } else {
            (self
                .samples
                .iter()
                .map(|s| (*s as f64).powi(2))
                .sum::<f64>()
                / self.samples.len() as f64)
                .sqrt()
        };
        AudioStats {
            samples: self.samples.len(),
            channels: self.channels,
            sample_rate: self.sample_rate,
            duration_seconds: self.duration_seconds(),
            peak,
            rms,
        }
    }

    /// Make the clip stereo; mono is duplicated and wider layouts keep the
    /// first two channels.
    pub fn into_stereo(self) -> Self {
        match self.channels {
            2 => self,
            1 => {
                let mut samples = Vec::with_capacity(self.samples.len() * 2);
                for sample in self.samples {
                    samples.push(sample);
                    samples.push(sample);
                }
                Self {
                    samples,
                    channels: 2,
                    sample_rate: self.sample_rate,
                }
            }
            0 => Self {
                samples: Vec::new(),
                channels: 2,
                sample_rate: self.sample_rate,
            },
            channels => {
                let mut samples = Vec::with_capacity(self.frames() * 2);
                for frame in self.samples.chunks(channels as usize) {
                    let left = frame.first().copied().unwrap_or(0);
                    let right = frame.get(1).copied().unwrap_or(left);
                    samples.push(left);
                    samples.push(right);
                }
                Self {
                    samples,
                    channels: 2,
                    sample_rate: self.sample_rate,
                }
            }
        }
    }

    /// Scale the clip so its loudest sample reaches `target` (0..1).
    pub fn normalize_peak(&mut self, target: f32) {
        let peak = self
            .samples
            .iter()
            .map(|s| s.unsigned_abs())
            .max()
            .unwrap_or(0);
        if peak == 0 {
            return;
        }
        let gain = (target.clamp(0.0, 1.0) * i16::MAX as f32 / peak as f32).min(16.0);
        if (gain - 1.0).abs() < 0.001 {
            return;
        }
        for sample in &mut self.samples {
            *sample = (*sample as f32 * gain).clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        }
    }

    /// Drop leading and trailing near-silence, keeping `pad` frames.
    pub fn trim_silence(&self, threshold: i16, pad: usize) -> Self {
        let channels = self.channels.max(1) as usize;
        let silent = |frame: &[i16]| {
            frame
                .iter()
                .all(|s| s.unsigned_abs() <= threshold.unsigned_abs())
        };
        let mut first = None;
        let mut last = 0;
        for (index, frame) in self.samples.chunks(channels).enumerate() {
            if !silent(frame) {
                first.get_or_insert(index);
                last = index;
            }
        }
        let Some(first) = first else {
            return Self {
                samples: Vec::new(),
                channels: self.channels,
                sample_rate: self.sample_rate,
            };
        };
        let start = first.saturating_sub(pad) * channels;
        let end = ((last + 1 + pad) * channels).min(self.samples.len());
        Self {
            samples: self.samples[start..end].to_vec(),
            channels: self.channels,
            sample_rate: self.sample_rate,
        }
    }

    pub fn write_wav(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
        }
        let file = File::create(path).map_err(|e| Error::io(path, e))?;
        let mut out = BufWriter::new(file);
        let channels = self.channels.max(1);
        let rate = self.sample_rate.max(1);
        let data_len = (self.samples.len() * 2) as u32;
        out.write_all(b"RIFF").map_err(|e| Error::io(path, e))?;
        out.write_all(&(36 + data_len).to_le_bytes())
            .map_err(|e| Error::io(path, e))?;
        out.write_all(b"WAVEfmt ").map_err(|e| Error::io(path, e))?;
        out.write_all(&16u32.to_le_bytes())
            .map_err(|e| Error::io(path, e))?;
        out.write_all(&1u16.to_le_bytes())
            .map_err(|e| Error::io(path, e))?;
        out.write_all(&channels.to_le_bytes())
            .map_err(|e| Error::io(path, e))?;
        out.write_all(&rate.to_le_bytes())
            .map_err(|e| Error::io(path, e))?;
        out.write_all(&(rate * channels as u32 * 2).to_le_bytes())
            .map_err(|e| Error::io(path, e))?;
        out.write_all(&(channels * 2).to_le_bytes())
            .map_err(|e| Error::io(path, e))?;
        out.write_all(&16u16.to_le_bytes())
            .map_err(|e| Error::io(path, e))?;
        out.write_all(b"data").map_err(|e| Error::io(path, e))?;
        out.write_all(&data_len.to_le_bytes())
            .map_err(|e| Error::io(path, e))?;
        for sample in &self.samples {
            out.write_all(&sample.to_le_bytes())
                .map_err(|e| Error::io(path, e))?;
        }
        out.flush().map_err(|e| Error::io(path, e))?;
        Ok(())
    }

    pub fn from_stereo_f32(left: &[f32], right: &[f32], sample_rate: u32, gain: f32) -> Self {
        let mut samples = Vec::with_capacity(left.len() * 2);
        for (l, r) in left.iter().zip(right) {
            let l = (*l * gain).clamp(-1.0, 1.0);
            let r = (*r * gain).clamp(-1.0, 1.0);
            samples.push((l * i16::MAX as f32) as i16);
            samples.push((r * i16::MAX as f32) as i16);
        }
        Self {
            samples,
            channels: 2,
            sample_rate,
        }
    }
}

/// Decode WAV, OGG or MP3 through `rodio`'s decoder.
pub fn read_audio(path: impl AsRef<Path>) -> Result<AudioClip> {
    let path = path.as_ref();
    let file = File::open(path).map_err(|e| Error::io(path, e))?;
    let decoder = rodio::Decoder::new(BufReader::new(file))
        .map_err(|e| Error::Audio(format!("{}: {e}", path.display())))?;
    let channels = decoder.channels();
    let sample_rate = decoder.sample_rate();
    let samples: Vec<i16> = decoder.collect();
    Ok(AudioClip {
        samples,
        channels,
        sample_rate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone() -> AudioClip {
        let mut samples = Vec::new();
        for index in 0..1000 {
            let value = ((index as f32 / 1000.0 * std::f32::consts::TAU).sin() * 8000.0) as i16;
            samples.push(value);
            samples.push(value);
        }
        AudioClip {
            samples,
            channels: 2,
            sample_rate: 44_100,
        }
    }

    #[test]
    fn wav_round_trip() {
        let dir = std::env::temp_dir().join(format!("rift-music-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.wav");
        let clip = tone();
        clip.write_wav(&path).unwrap();
        let read = read_audio(&path).unwrap();
        assert_eq!(read.channels, 2);
        assert_eq!(read.sample_rate, 44_100);
        assert_eq!(read.samples.len(), clip.samples.len());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn normalization_raises_peak() {
        let mut clip = tone();
        clip.normalize_peak(0.5);
        let peak = clip.stats().peak as f32 / i16::MAX as f32;
        assert!((peak - 0.5).abs() < 0.01, "peak {peak}");
    }

    #[test]
    fn mono_is_duplicated_to_stereo() {
        let clip = AudioClip {
            samples: vec![1, 2, 3],
            channels: 1,
            sample_rate: 22_050,
        }
        .into_stereo();
        assert_eq!(clip.channels, 2);
        assert_eq!(clip.samples, vec![1, 1, 2, 2, 3, 3]);
    }
}
