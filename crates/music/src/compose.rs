//! A deterministic prompt-to-song composer.
//!
//! This is intentionally a small, readable arranger, not a model. It turns a
//! text prompt into a mood, key, tempo and arrangement, then writes pad, bass,
//! arpeggio, melody and percussion parts over a diatonic progression. The MCP
//! tools let a connected assistant replace or refine any of those notes.

use serde::{Deserialize, Serialize};

pub use crate::description::PromptAnalysis;
use crate::description::{
    self, DescribedSection, Description, Instrument, InstrumentRole, NotatedTheme, SectionKind,
};
use crate::song::{self, KeyChange, Note, Section, Song, TempoChange, TimeSignature};
use crate::theory::{self, Chord, ChordQuality};

/// Default tempo for new compositions when the prompt/options do not name one.
pub const DEFAULT_BPM: f64 = 100.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ComposeOptions {
    pub prompt: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub bpm: Option<f64>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub bars: Option<u32>,
    #[serde(default)]
    pub seed: Option<u64>,
    #[serde(default)]
    pub bank: Option<String>,
    #[serde(default)]
    pub loops: Option<bool>,
    #[serde(default)]
    pub drums: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct Composed {
    pub song: Song,
    pub bank: String,
    pub mood: String,
    pub story: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mood {
    Menu,
    Calm,
    Adventure,
    Battle,
    Mysterious,
    Triumphant,
    Sad,
    Tribal,
    Desert,
}

impl Mood {
    fn from_prompt(prompt: &str) -> Self {
        // Comparison sentences ("unlike the dark Dorian tension...") should
        // not decide the mood of the new piece.
        let mood_text = prompt
            .split(['.', '!', '?', '\n', ',', ';'])
            .filter(|sentence| {
                let lower = sentence.to_ascii_lowercase();
                !["unlike", "rather than", "instead of", "avoids", "not "]
                    .iter()
                    .any(|marker| lower.contains(marker))
            })
            .collect::<Vec<_>>()
            .join(". ")
            .to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| text_has_word(&mood_text, word));
        if has(&[
            "tribal", "jungle", "savage", "ritual", "island", "karamja", "wild",
        ]) {
            Self::Tribal
        } else if has(&[
            "battle", "combat", "fight", "boss", "war", "raid", "arena", "duel", "pvp", "clash",
            "siege", "skirmish",
        ]) {
            Self::Battle
        } else if has(&[
            "mystery",
            "mysterious",
            "dark",
            "spooky",
            "cave",
            "crypt",
            "shadow",
            "haunted",
            "eerie",
            "void",
            "abyss",
            "evil",
        ]) {
            Self::Mysterious
        } else if has(&[
            "victory",
            "triumphant",
            "heroic",
            "glory",
            "champion",
            "fanfare",
            "win",
            "radiant",
            "dawn",
            "bright",
            "regal",
            "pastoral",
            "majestic",
            "ceremonial",
            "airy",
            "elevated",
            "splendour",
            "splendor",
        ]) {
            Self::Triumphant
        } else if has(&[
            "sad",
            "defeat",
            "loss",
            "mourn",
            "melancholy",
            "funeral",
            "lament",
            "tragic",
        ]) {
            Self::Sad
        } else if has(&[
            "desert",
            "sand",
            "arabic",
            "egypt",
            "pyramid",
            "kharidian",
            "al kharid",
        ]) {
            Self::Desert
        } else if has(&["menu", "login", "title screen", "main menu"]) {
            Self::Menu
        } else if has(&[
            "calm", "peaceful", "ambient", "gentle", "serene", "forest", "village", "home",
        ]) {
            Self::Calm
        } else {
            Self::Adventure
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Menu => "menu",
            Self::Calm => "calm",
            Self::Adventure => "adventure",
            Self::Battle => "battle",
            Self::Mysterious => "mysterious",
            Self::Triumphant => "triumphant",
            Self::Sad => "sad",
            Self::Tribal => "tribal",
            Self::Desert => "desert",
        }
    }

    fn title_word(self) -> &'static str {
        match self {
            Self::Menu => "Menu",
            Self::Calm => "Still",
            Self::Adventure => "Journey",
            Self::Battle => "Clash",
            Self::Mysterious => "Shadow",
            Self::Triumphant => "Victory",
            Self::Sad => "Lament",
            Self::Tribal => "Ritual",
            Self::Desert => "Sands",
        }
    }

    fn default_key(self, seed: u64) -> String {
        let pick = (seed % 3) as usize;
        match self {
            Self::Menu => ["C major", "G major", "F major"][pick].into(),
            Self::Calm => ["D major", "G major", "A major"][pick].into(),
            Self::Adventure => ["C major", "D dorian", "G major"][pick].into(),
            Self::Battle => ["D minor", "E minor", "A minor"][pick].into(),
            Self::Mysterious => ["A minor", "D minor", "E phrygian"][pick].into(),
            Self::Triumphant => ["C major", "F major", "D major"][pick].into(),
            Self::Sad => ["A minor", "D minor", "E minor"][pick].into(),
            Self::Tribal => ["E dorian", "A minor", "D dorian"][pick].into(),
            Self::Desert => ["D phrygian", "E phrygian", "A phrygian"][pick].into(),
        }
    }

    fn default_bars(self) -> u32 {
        match self {
            Self::Menu => 16,
            Self::Calm => 24,
            Self::Adventure => 32,
            Self::Battle => 32,
            Self::Mysterious => 24,
            Self::Triumphant => 16,
            Self::Sad => 20,
            Self::Tribal => 24,
            Self::Desert => 24,
        }
    }

    fn progression(self) -> &'static [usize] {
        match self {
            Self::Menu | Self::Calm | Self::Adventure | Self::Triumphant => {
                &[0, 4, 5, 3, 0, 4, 3, 4]
            }
            Self::Battle | Self::Mysterious | Self::Sad => &[0, 5, 2, 6, 0, 3, 6, 2],
            Self::Tribal => &[0, 3, 0, 6, 0, 3, 6, 3],
            Self::Desert => &[0, 1, 0, 6, 0, 3, 1, 0],
        }
    }
}

fn text_has_word(text: &str, word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    let mut start = 0;
    while let Some(index) = text[start..].find(&word) {
        let absolute = start + index;
        let before = absolute == 0
            || !text[..absolute]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric);
        let after_index = absolute + word.len();
        let after = after_index >= text.len()
            || !text[after_index..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric);
        if before && after {
            return true;
        }
        start = after_index;
    }
    false
}

#[derive(Debug, Clone, Copy)]
struct Palette {
    lead: u8,
    pad: u8,
    bass: u8,
    arp: u8,
    sparkle: u8,
}

impl Palette {
    fn for_mood(mood: Mood) -> Self {
        match mood {
            Mood::Menu => Self {
                lead: 24,
                pad: 89,
                bass: 32,
                arp: 46,
                sparkle: 14,
            },
            Mood::Calm => Self {
                lead: 24,
                pad: 89,
                bass: 32,
                arp: 24,
                sparkle: 73,
            },
            Mood::Adventure => Self {
                lead: 73,
                pad: 89,
                bass: 33,
                arp: 24,
                sparkle: 24,
            },
            Mood::Battle => Self {
                lead: 61,
                pad: 48,
                bass: 33,
                arp: 24,
                sparkle: 56,
            },
            Mood::Mysterious => Self {
                lead: 14,
                pad: 89,
                bass: 32,
                arp: 8,
                sparkle: 52,
            },
            Mood::Triumphant => Self {
                lead: 61,
                pad: 48,
                bass: 33,
                arp: 24,
                sparkle: 52,
            },
            Mood::Sad => Self {
                lead: 0,
                pad: 48,
                bass: 32,
                arp: 0,
                sparkle: 52,
            },
            Mood::Tribal => Self {
                lead: 75,
                pad: 52,
                bass: 32,
                arp: 12,
                sparkle: 14,
            },
            Mood::Desert => Self {
                lead: 104,
                pad: 89,
                bass: 32,
                arp: 104,
                sparkle: 14,
            },
        }
    }
}

#[derive(Debug, Clone)]
struct MotifNote {
    start: f64,
    duration: f64,
    degree: i32,
    velocity: u8,
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, min: i32, max: i32) -> i32 {
        if max <= min {
            min
        } else {
            min + (self.next_u64() % (max - min + 1) as u64) as i32
        }
    }

    fn chance(&mut self, chance: f64) -> bool {
        self.unit() < chance
    }
}

fn scale(mode: &str) -> &'static [i32] {
    match mode {
        "minor" => &[0, 2, 3, 5, 7, 8, 10],
        "dorian" => &[0, 2, 3, 5, 7, 9, 10],
        "phrygian" => &[0, 1, 3, 5, 7, 8, 10],
        "lydian" => &[0, 2, 4, 6, 7, 9, 11],
        "mixolydian" => &[0, 2, 4, 5, 7, 9, 10],
        "locrian" => &[0, 1, 3, 5, 6, 8, 10],
        "harmonic minor" => &[0, 2, 3, 5, 7, 8, 11],
        _ => &[0, 2, 4, 5, 7, 9, 11],
    }
}

fn root_pc(key: &str) -> i32 {
    song::split_key(key).map(|(root, _)| root).unwrap_or(0)
}

fn mode_name(key: &str) -> &'static str {
    song::split_key(key)
        .map(|(_, mode)| mode)
        .unwrap_or("major")
}

fn degree_pitch(root: i32, mode: &str, degree: i32, octave: i32) -> u8 {
    let scale = scale(mode);
    let len = scale.len() as i32;
    let oct = degree.div_euclid(len);
    let index = degree.rem_euclid(len) as usize;
    let midi = 12 * (octave + 1) + root + scale[index] + 12 * oct;
    midi.clamp(0, 127) as u8
}

fn chord_pitches(root: i32, mode: &str, degree: i32, octave: i32) -> [u8; 3] {
    [
        degree_pitch(root, mode, degree, octave),
        degree_pitch(root, mode, degree + 2, octave),
        degree_pitch(root, mode, degree + 4, octave),
    ]
}

fn nearest_chord_degree(degree: i32, chord_root: i32) -> i32 {
    let target = chord_root.rem_euclid(7);
    let mut best = degree;
    let mut best_distance = i32::MAX;
    for offset in [-2, -1, 0, 1, 2] {
        let candidate = degree + offset;
        if candidate.rem_euclid(7) == target {
            let distance = offset.abs();
            if distance < best_distance {
                best = candidate;
                best_distance = distance;
            }
        }
    }
    best
}

fn rhythm_cells(mood: Mood, intensity: f32) -> &'static [&'static [(f64, f64)]] {
    match mood {
        Mood::Battle | Mood::Triumphant => {
            if intensity > 0.8 {
                &[
                    &[
                        (0.0, 0.25),
                        (0.25, 0.25),
                        (0.5, 0.5),
                        (1.0, 0.5),
                        (1.5, 0.5),
                        (2.0, 0.5),
                        (2.5, 0.5),
                        (3.0, 1.0),
                    ],
                    &[
                        (0.0, 0.5),
                        (0.5, 0.5),
                        (1.0, 0.5),
                        (1.5, 0.5),
                        (2.0, 1.0),
                        (3.0, 1.0),
                    ],
                    &[(0.0, 1.0), (1.0, 0.5), (1.5, 0.5), (2.0, 1.0), (3.0, 1.0)],
                ]
            } else {
                &[
                    &[(0.0, 1.0), (1.0, 1.0), (2.0, 1.0), (3.0, 1.0)],
                    &[(0.0, 0.5), (0.5, 0.5), (1.0, 1.0), (2.0, 0.5), (2.5, 1.5)],
                    &[(0.0, 1.5), (1.5, 0.5), (2.0, 2.0)],
                ]
            }
        }
        Mood::Mysterious | Mood::Sad => &[
            &[(0.0, 1.0), (1.0, 1.0), (2.0, 2.0)],
            &[(0.0, 2.0), (2.0, 1.0), (3.0, 1.0)],
            &[(0.0, 1.5), (1.5, 2.5)],
        ],
        Mood::Tribal | Mood::Desert => &[
            &[
                (0.0, 0.5),
                (0.5, 0.5),
                (1.0, 0.5),
                (1.5, 0.5),
                (2.0, 1.0),
                (3.0, 1.0),
            ],
            &[(0.0, 1.0), (1.0, 0.5), (1.5, 0.5), (2.0, 1.0), (3.0, 1.0)],
            &[(0.0, 0.5), (0.5, 1.5), (2.0, 0.5), (2.5, 1.5)],
        ],
        _ => &[
            &[(0.0, 2.0), (2.0, 1.0), (3.0, 1.0)],
            &[(0.0, 1.0), (1.0, 1.0), (2.0, 1.5), (3.5, 0.5)],
            &[(0.0, 0.5), (0.5, 0.5), (1.0, 1.0), (2.0, 1.0), (3.0, 1.0)],
            &[(0.0, 1.5), (1.5, 0.5), (2.0, 2.0)],
        ],
    }
}

fn generate_motif(
    rng: &mut Rng,
    bars: u32,
    progression: &[usize],
    mood: Mood,
    intensity: f32,
) -> Vec<MotifNote> {
    let cells = rhythm_cells(mood, intensity);
    let mut notes = Vec::new();
    let mut degree = 7 + rng.range(-2, 2);
    for bar in 0..bars {
        let chord = progression[bar as usize % progression.len()];
        let rhythm = cells[rng.range(0, cells.len() as i32 - 1) as usize];
        for (index, &(start, duration)) in rhythm.iter().enumerate() {
            if rng.chance(0.08) && index > 0 {
                continue;
            }
            let strong = !(0.01..2.0).contains(&start);
            if strong {
                degree = nearest_chord_degree(degree, chord as i32);
            } else {
                degree += rng.range(-2, 2);
            }
            degree = degree.clamp(1, 14);
            if strong && index == 0 {
                degree = nearest_chord_degree(degree, chord as i32);
            }
            let velocity =
                (62.0 + intensity * 38.0 + rng.range(-7, 7) as f32).clamp(30.0, 118.0) as u8;
            notes.push(MotifNote {
                start: bar as f64 * 4.0 + start,
                duration: duration.max(0.125),
                degree,
                velocity,
            });
        }
    }
    notes
}

#[allow(clippy::too_many_arguments)]
fn add_pad(
    song: &mut Song,
    start: f64,
    bars: u32,
    root: i32,
    mode: &str,
    progression: &[usize],
    palette: Palette,
    intensity: f32,
) {
    for bar in 0..bars {
        let chord = progression[bar as usize % progression.len()];
        let pitches = chord_pitches(root, mode, chord as i32, 4);
        let velocity = (38.0 + intensity * 24.0) as u8;
        for (index, key) in pitches.into_iter().enumerate() {
            song.add_note(Note {
                start: start + bar as f64 * 4.0,
                duration: 4.0,
                key,
                velocity: velocity.saturating_sub(index as u8 * 3),
                channel: 3,
                program: palette.pad,
                bank: 0,
                percussion: false,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_bass(
    song: &mut Song,
    start: f64,
    bars: u32,
    root: i32,
    mode: &str,
    progression: &[usize],
    palette: Palette,
    mood: Mood,
    intensity: f32,
) {
    for bar in 0..bars {
        let chord = progression[bar as usize % progression.len()];
        let chord_root = degree_pitch(root, mode, chord as i32, 2);
        let fifth = degree_pitch(root, mode, chord as i32 + 4, 2);
        let pattern: &[(f64, f64, u8)] = match mood {
            Mood::Calm | Mood::Menu | Mood::Sad => &[(0.0, 4.0, 1)],
            Mood::Mysterious => &[(0.0, 2.0, 1), (2.0, 2.0, 5)],
            Mood::Battle => &[(0.0, 1.0, 1), (1.0, 0.5, 1), (2.0, 0.5, 5), (3.0, 1.0, 1)],
            Mood::Tribal => &[(0.0, 1.5, 1), (2.0, 0.5, 5), (2.5, 0.5, 7), (3.0, 1.0, 5)],
            Mood::Desert => &[(0.0, 1.0, 1), (1.5, 0.5, 1), (2.0, 1.0, 5), (3.0, 1.0, 1)],
            Mood::Adventure | Mood::Triumphant => &[(0.0, 2.0, 1), (2.0, 2.0, 5)],
        };
        for &(offset, duration, kind) in pattern {
            let key = match kind {
                5 => fifth,
                7 => (chord_root + 12).min(127),
                _ => chord_root,
            };
            song.add_note(Note {
                start: start + bar as f64 * 4.0 + offset,
                duration,
                key,
                velocity: (56.0 + intensity * 24.0) as u8,
                channel: 2,
                program: palette.bass,
                bank: 0,
                percussion: false,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_arp(
    song: &mut Song,
    start: f64,
    bars: u32,
    root: i32,
    mode: &str,
    progression: &[usize],
    palette: Palette,
    intensity: f32,
) {
    for bar in 0..bars {
        let chord = progression[bar as usize % progression.len()];
        let pitches = chord_pitches(root, mode, chord as i32, 4);
        let order = [0usize, 1, 2, 1, 2, 1, 0, 1];
        for (step, index) in order.into_iter().enumerate() {
            let key = pitches[index];
            song.add_note(Note {
                start: start + bar as f64 * 4.0 + step as f64 * 0.5,
                duration: 0.45,
                key,
                velocity: (35.0 + intensity * 18.0) as u8,
                channel: 4,
                program: palette.arp,
                bank: 0,
                percussion: false,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_sparkle(
    song: &mut Song,
    start: f64,
    bars: u32,
    root: i32,
    mode: &str,
    progression: &[usize],
    palette: Palette,
    rng: &mut Rng,
) {
    for bar in 0..bars {
        if !rng.chance(0.55) {
            continue;
        }
        let chord = progression[bar as usize % progression.len()];
        let key = degree_pitch(root, mode, chord as i32 + 7, 5);
        song.add_note(Note {
            start: start + bar as f64 * 4.0 + 2.0,
            duration: 1.5,
            key,
            velocity: rng.range(30, 48) as u8,
            channel: 5,
            program: palette.sparkle,
            bank: 0,
            percussion: false,
        });
    }
}

fn add_drums(
    song: &mut Song,
    start: f64,
    bars: u32,
    mood: Mood,
    intensity: f32,
    section_lead: bool,
    rng: &mut Rng,
) {
    if matches!(mood, Mood::Calm | Mood::Mysterious | Mood::Sad) {
        return;
    }
    let base = |key: u8, offset: f64, duration: f64, velocity: u8| Note {
        start: start + offset,
        duration,
        key,
        velocity,
        channel: 9,
        program: 0,
        bank: 128,
        percussion: true,
    };
    for bar in 0..bars {
        let bar_start = bar as f64 * 4.0;
        if section_lead && bar == 0 {
            song.add_note(base(49, bar_start, 1.0, 100));
        }
        match mood {
            Mood::Tribal => {
                song.add_note(base(36, bar_start, 0.5, 100));
                song.add_note(base(41, bar_start, 0.5, 92));
                song.add_note(base(45, bar_start + 1.5, 0.5, 78));
                song.add_note(base(36, bar_start + 2.0, 0.5, 96));
                song.add_note(base(41, bar_start + 2.0, 0.5, 88));
                song.add_note(base(45, bar_start + 3.0, 0.5, 74));
                for step in 0..8 {
                    song.add_note(base(70, bar_start + step as f64 * 0.5, 0.18, 34));
                }
            }
            Mood::Desert => {
                song.add_note(base(41, bar_start, 0.5, 84));
                song.add_note(base(45, bar_start + 2.0, 0.5, 78));
                for step in 0..4 {
                    song.add_note(base(70, bar_start + step as f64 * 1.0, 0.2, 30));
                }
            }
            Mood::Battle | Mood::Triumphant => {
                song.add_note(base(36, bar_start, 0.5, 104));
                song.add_note(base(36, bar_start + 2.0, 0.5, 96));
                song.add_note(base(38, bar_start + 1.0, 0.5, 96));
                song.add_note(base(38, bar_start + 3.0, 0.5, 98));
                for step in 0..8 {
                    song.add_note(base(42, bar_start + step as f64 * 0.5, 0.12, 38));
                }
                if rng.chance(0.35) {
                    song.add_note(base(36, bar_start + 3.5, 0.25, 72));
                }
            }
            Mood::Adventure => {
                song.add_note(base(36, bar_start, 0.5, 88));
                song.add_note(base(36, bar_start + 2.0, 0.5, 82));
                song.add_note(base(38, bar_start + 1.0, 0.4, 72));
                song.add_note(base(38, bar_start + 3.0, 0.4, 74));
                for step in 0..4 {
                    song.add_note(base(42, bar_start + step as f64, 0.15, 28));
                }
            }
            Mood::Menu => {}
            _ => {}
        }
        if intensity > 0.92 && rng.chance(0.3) {
            song.add_note(base(46, bar_start + 3.5, 0.4, 52));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_motif(
    song: &mut Song,
    start: f64,
    bars: u32,
    root: i32,
    mode: &str,
    motif: &[MotifNote],
    palette: Palette,
    octave: i32,
    velocity_boost: i32,
    close_velocity: bool,
) {
    let motif_bars = (motif
        .iter()
        .map(|n| n.start / 4.0)
        .fold(0.0, f64::max)
        .floor() as u32)
        + 1;
    for bar in 0..bars {
        let motif_bar = bar % motif_bars.max(1);
        for note in motif {
            if note.start < motif_bar as f64 * 4.0 || note.start >= (motif_bar + 1) as f64 * 4.0 {
                continue;
            }
            let key = degree_pitch(root, mode, note.degree, octave);
            let mut velocity = note.velocity as i32 + velocity_boost;
            if close_velocity {
                velocity -= 14;
            }
            song.add_note(Note {
                start: start + bar as f64 * 4.0 + (note.start - motif_bar as f64 * 4.0),
                duration: note.duration,
                key,
                velocity: velocity.clamp(20, 120) as u8,
                channel: 0,
                program: palette.lead,
                bank: 0,
                percussion: false,
            });
        }
    }
}

fn title_from_prompt(prompt: &str, mood: Mood) -> String {
    let lower = prompt.to_ascii_lowercase();
    for marker in ["titled ", "called "] {
        if let Some(index) = lower.find(marker) {
            let rest = &prompt[index + marker.len()..];
            let rest = rest.trim_matches(|c: char| c == '"' || c == '\'' || c == '.' || c == ',');
            let words: Vec<&str> = rest.split_whitespace().take(6).collect();
            if !words.is_empty() {
                return words.join(" ");
            }
        }
    }
    const STOP: &[&str] = &[
        "make",
        "compose",
        "create",
        "write",
        "a",
        "an",
        "the",
        "song",
        "music",
        "track",
        "for",
        "in",
        "with",
        "of",
        "and",
        "at",
        "to",
        "please",
        "loop",
        "looping",
        "about",
        "style",
        "game",
        "ost",
        "rs3",
        "osrs",
        "runescape",
        "bpm",
        "bar",
        "bars",
        "minor",
        "major",
        "dorian",
        "phrygian",
        "lydian",
        "mixolydian",
        "locrian",
        "theme",
        "b",
        "c",
        "d",
        "e",
        "f",
        "g",
    ];
    let words: Vec<String> = prompt
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|word| !word.is_empty() && !word.chars().all(|c| c.is_ascii_digit()))
        .filter(|word| !STOP.contains(&word.to_ascii_lowercase().as_str()))
        .take(4)
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect();
    if words.len() >= 2 {
        words.join(" ")
    } else if words.len() == 1 {
        format!("{} {}", words[0], mood.title_word())
    } else {
        format!("{} {}", mood.title_word(), "Theme")
    }
}

fn parse_prompt_tempo(prompt: &str) -> Option<f64> {
    let tokens: Vec<&str> = prompt.split_whitespace().collect();
    for (index, token) in tokens.iter().enumerate() {
        let cleaned = token.trim_matches(|c: char| !c.is_ascii_digit() && c != '.');
        if let Ok(value) = cleaned.parse::<f64>()
            && (20.0..=260.0).contains(&value)
        {
            let next = tokens
                .get(index + 1)
                .copied()
                .unwrap_or("")
                .to_ascii_lowercase();
            let previous = index
                .checked_sub(1)
                .and_then(|index| tokens.get(index))
                .copied()
                .unwrap_or("")
                .to_ascii_lowercase();
            let this = token.to_ascii_lowercase();
            if next.starts_with("bpm")
                || this.contains("bpm")
                || matches!(previous.as_str(), "at" | "tempo")
            {
                return Some(value);
            }
        }
    }
    None
}

fn parse_prompt_bars(prompt: &str) -> Option<u32> {
    let tokens: Vec<&str> = prompt.split_whitespace().collect();
    for (index, token) in tokens.iter().enumerate() {
        let cleaned = token.trim_matches(|c: char| !c.is_ascii_digit());
        if let Ok(value) = cleaned.parse::<u32>()
            && (4..=2048).contains(&value)
        {
            let next = tokens
                .get(index + 1)
                .copied()
                .unwrap_or("")
                .to_ascii_lowercase();
            let this = token.to_ascii_lowercase();
            if next.starts_with("bar") || this.contains("bar") {
                return Some(value);
            }
        }
    }
    None
}

fn parse_prompt_key(prompt: &str) -> Option<String> {
    let tokens: Vec<&str> = prompt.split_whitespace().collect();
    for (index, token) in tokens.iter().enumerate() {
        let clean = token.trim_matches(|c: char| !c.is_ascii_alphabetic() && c != '#' && c != 'b');
        if clean.is_empty() {
            continue;
        }
        let mut chars = clean.chars();
        let first = chars.next()?.to_ascii_uppercase();
        if !('A'..='G').contains(&first) {
            continue;
        }
        let next = tokens
            .get(index + 1)
            .copied()
            .unwrap_or("")
            .trim_matches(|c: char| !c.is_ascii_alphabetic())
            .to_ascii_lowercase();
        if matches!(
            next.as_str(),
            "major" | "minor" | "dorian" | "phrygian" | "lydian" | "mixolydian" | "locrian"
        ) {
            let candidate = format!("{clean} {}", next);
            if song::split_key(&candidate).is_some() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Analyze a prompt for the fields a new-song form should autofill.
pub fn analyze_prompt(prompt: &str) -> PromptAnalysis {
    description::analyze(prompt).analysis()
}

/// Compose a deterministic song from a text prompt.
pub fn compose(options: ComposeOptions) -> Composed {
    let prompt = options.prompt.trim().to_string();
    let description = description::analyze(&prompt);
    if description.is_long_form() || prompt.chars().count() > 600 {
        return compose_described(options, description);
    }
    let mood = Mood::from_prompt(&prompt);
    let seed = options.seed.unwrap_or_else(|| {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for byte in prompt.as_bytes() {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        if hash == 0 { 1 } else { hash }
    });
    let key = options
        .key
        .clone()
        .or_else(|| parse_prompt_key(&prompt))
        .unwrap_or_else(|| mood.default_key(seed));
    let bpm = options
        .bpm
        .or_else(|| parse_prompt_tempo(&prompt))
        .unwrap_or(DEFAULT_BPM)
        .clamp(20.0, 260.0);
    let bars = options
        .bars
        .or_else(|| parse_prompt_bars(&prompt))
        .unwrap_or_else(|| mood.default_bars())
        .clamp(4, 2048);
    let loops = options.loops.unwrap_or_else(|| {
        let text = prompt.to_ascii_lowercase();
        text.contains("loop")
            || matches!(
                mood,
                Mood::Menu | Mood::Calm | Mood::Tribal | Mood::Adventure
            )
    });
    let drums = options.drums.unwrap_or_else(|| {
        let text = prompt.to_ascii_lowercase();
        !(text.contains("no drum")
            || text.contains("no percussion")
            || text.contains("without drum"))
    });
    let bank = options.bank.clone().unwrap_or_else(|| {
        if prompt.to_ascii_lowercase().contains("rs3") {
            "rs3".into()
        } else {
            "osrs".into()
        }
    });
    let root = root_pc(&key);
    let mode = mode_name(&key);
    let palette = Palette::for_mood(mood);
    let mut rng = Rng::new(seed);
    let title = options
        .title
        .unwrap_or_else(|| title_from_prompt(&prompt, mood));
    let mut song = Song::new(title.clone(), bpm);
    song.key = key.clone();
    song.time_signature = TimeSignature::default();
    song.prompt = prompt.clone();
    song.seed = seed;
    song.tags = vec![mood.name().into(), mode.into(), bank.clone()];
    if loops {
        song.tags.push("loop".into());
    }

    let layout = layout_for(bars, mood, loops);
    let progression = mood.progression();
    let mut cursor = 0.0;

    for (index, (name, section_bars, intensity)) in layout.iter().enumerate() {
        let start = cursor;
        let end = start + *section_bars as f64 * 4.0;
        song.sections.push(Section {
            name: name.clone(),
            start,
            end,
            intensity: *intensity,
        });
        let is_b = name.contains("chorus") || name.contains("b");
        let is_intro = name == "intro";
        let is_outro = name == "outro";
        let close = is_outro;
        let pad_intensity = if is_intro {
            intensity * 0.8
        } else {
            *intensity
        };
        add_pad(
            &mut song,
            start,
            *section_bars,
            root,
            mode,
            progression,
            palette,
            pad_intensity,
        );
        add_bass(
            &mut song,
            start,
            *section_bars,
            root,
            mode,
            progression,
            palette,
            mood,
            *intensity,
        );
        if *intensity >= 0.75 && !is_intro {
            add_arp(
                &mut song,
                start,
                *section_bars,
                root,
                mode,
                progression,
                palette,
                *intensity,
            );
            add_sparkle(
                &mut song,
                start,
                *section_bars,
                root,
                mode,
                progression,
                palette,
                &mut rng,
            );
        }
        if drums && !is_intro && !is_outro {
            add_drums(
                &mut song,
                start,
                *section_bars,
                mood,
                *intensity,
                index == 1,
                &mut rng,
            );
        }
        let motif = generate_motif(
            &mut rng,
            (*section_bars).min(4),
            progression,
            mood,
            *intensity,
        );
        if is_intro {
            render_motif(
                &mut song,
                start,
                *section_bars,
                root,
                mode,
                &motif,
                palette,
                4,
                -18,
                false,
            );
        } else if is_outro {
            render_motif(
                &mut song,
                start,
                *section_bars,
                root,
                mode,
                &motif,
                palette,
                4,
                -12,
                true,
            );
        } else if is_b {
            let variation = generate_motif(
                &mut rng,
                (*section_bars).min(4),
                progression,
                mood,
                (*intensity + 0.1).min(1.0),
            );
            render_motif(
                &mut song,
                start,
                *section_bars,
                root,
                mode,
                &variation,
                palette,
                4,
                4,
                false,
            );
            // A quiet octave double gives the chorus a wider hero lead.
            if *intensity >= 0.8 {
                render_motif(
                    &mut song,
                    start,
                    *section_bars,
                    root,
                    mode,
                    &variation,
                    palette,
                    5,
                    -18,
                    false,
                );
            }
        } else {
            render_motif(
                &mut song,
                start,
                *section_bars,
                root,
                mode,
                &motif,
                palette,
                4,
                0,
                close,
            );
        }
        cursor = end;
    }

    if loops {
        song.loop_start = 0.0;
        song.loop_end = cursor;
    }
    song.sort_notes();
    let story = format!(
        "{}: {} mood, {} at {:.0} BPM, {} bars. Sections: {}. Palette: {} lead, {} pad, {} bass, {} arp.",
        title,
        mood.name(),
        key,
        bpm,
        bars,
        layout
            .iter()
            .map(|(name, bars, _)| format!("{name} {bars}"))
            .collect::<Vec<_>>()
            .join(", "),
        palette.lead,
        palette.pad,
        palette.bass,
        palette.arp
    );
    Composed {
        song,
        bank,
        mood: mood.name().into(),
        story,
    }
}

fn layout_for(bars: u32, mood: Mood, loops: bool) -> Vec<(String, u32, f32)> {
    let bars = bars.max(4);
    if bars < 8 {
        return vec![
            ("intro".into(), 1, 0.45),
            ("theme".into(), bars.saturating_sub(2).max(1), 0.72),
            ("outro".into(), 1, 0.4),
        ];
    }
    let intro = if loops {
        2.min(bars / 8).max(1)
    } else {
        (bars / 8).max(1)
    };
    let outro = if loops { 0 } else { (bars / 8).max(1) };
    let body = bars.saturating_sub(intro + outro).max(2);
    let mut sections = Vec::new();
    sections.push(("intro".to_string(), intro, 0.45));
    if body >= 18 {
        let a = body / 3;
        let b = body / 3;
        let a2 = body - a - b;
        sections.push(match mood {
            Mood::Menu | Mood::Calm => ("loop a".into(), a, 0.68),
            _ => ("verse".into(), a, 0.72),
        });
        sections.push(("chorus".into(), b, 0.86));
        sections.push(("climax".into(), a2, 0.98));
    } else {
        let a = body.div_ceil(2);
        let b = body - a;
        sections.push(("verse".into(), a, 0.72));
        sections.push(("chorus".into(), b, 0.86));
    }
    if outro > 0 {
        sections.push(("outro".into(), outro, 0.42));
    }
    sections
}

// ---------------------------------------------------------------------------
// Long-form description arranger
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Voice {
    name: String,
    program: u8,
    channel: u8,
    role: InstrumentRole,
    percussion: Option<u8>,
}

impl Voice {
    fn is_percussion(&self) -> bool {
        self.role == InstrumentRole::Percussion
    }
}

#[derive(Debug, Clone)]
struct ChordSpan {
    start: f64,
    end: f64,
    chord: Chord,
}

#[derive(Debug, Clone)]
struct MelodyNote {
    start: f64,
    duration: f64,
    degree: i32,
    velocity: u8,
    strong: bool,
}

#[derive(Debug, Clone)]
struct ThemeMotif {
    notes: Vec<MelodyNote>,
}

struct SectionPalette<'a> {
    leads: Vec<&'a Voice>,
    harmony: Vec<&'a Voice>,
    arps: Vec<&'a Voice>,
    bass: Option<&'a Voice>,
    percussion: Vec<&'a Voice>,
    timpani: Option<&'a Voice>,
}

fn prompt_seed(prompt: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in prompt.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    if hash == 0 { 1 } else { hash }
}

fn compose_described(options: ComposeOptions, description: Description) -> Composed {
    let prompt = options.prompt.trim().to_string();
    let mood = Mood::from_prompt(&prompt);
    let seed = options.seed.unwrap_or_else(|| prompt_seed(&prompt));
    let key = options
        .key
        .clone()
        .or_else(|| description.key.clone())
        .unwrap_or_else(|| mood.default_key(seed));
    let mode = theory::parse_key(&key)
        .map(|(_, mode)| mode.name())
        .unwrap_or_else(|| mode_name(&key));
    let bpm = options
        .bpm
        .or(description.bpm)
        .unwrap_or(DEFAULT_BPM)
        .clamp(20.0, 260.0);
    let time_signature = description.time_signature;
    let beats_per_bar = time_signature.beats_per_bar().max(1.0);
    let loops = options.loops.unwrap_or(
        description.loops
            || matches!(
                mood,
                Mood::Menu | Mood::Calm | Mood::Tribal | Mood::Adventure
            ),
    );
    let bank = options.bank.clone().unwrap_or_else(|| {
        if prompt.to_ascii_lowercase().contains("rs3") {
            "rs3".into()
        } else {
            "osrs".into()
        }
    });
    let bars = options
        .bars
        .or_else(|| description.total_bars())
        .or_else(|| {
            if description.sections.is_empty() {
                parse_prompt_bars(&prompt)
            } else {
                None
            }
        })
        .or_else(|| {
            description
                .estimated_seconds()
                .map(|seconds| (seconds * bpm / (60.0 * beats_per_bar)).round() as u32)
        })
        .unwrap_or_else(|| mood.default_bars())
        .clamp(4, 2048);
    let title = options
        .title
        .clone()
        .or_else(|| description.title.clone())
        .unwrap_or_else(|| title_from_prompt(&prompt, mood));
    let drums = options.drums.unwrap_or_else(|| {
        if description
            .instruments
            .iter()
            .any(Instrument::is_percussion)
        {
            true
        } else {
            let text = prompt.to_ascii_lowercase();
            !(text.contains("no drum")
                || text.contains("no percussion")
                || text.contains("without drum")
                || text.contains("without percussion"))
        }
    });

    let mut song = Song::new(title.clone(), bpm);
    song.key = key.clone();
    song.time_signature = time_signature;
    song.prompt = prompt.clone();
    song.seed = seed;

    let mut sections = described_sections(&description, bars, mood, loops);
    fit_section_bars(&mut sections, bars);
    let voices = build_voices(&description, mood, drums);
    let mut cursor = 0.0;
    let mut theme_motif: Option<ThemeMotif> = None;
    let mut rng = Rng::new(seed ^ 0x51ed_270b_9e37_79b9);
    let mut previous_key = key.clone();
    let mut key_changes: Vec<KeyChange> = Vec::new();

    for (section_index, section) in sections.iter().enumerate() {
        let start = cursor;
        let end = start + section.bars as f64 * beats_per_bar;
        let section_key = section.key.clone().unwrap_or_else(|| key.clone());
        let (section_root, section_mode) = theory::parse_key(&section_key)
            .map(|(root, mode)| (root, mode.name()))
            .unwrap_or_else(|| (root_pc(&section_key), mode_name(&section_key)));
        if section_key != previous_key {
            key_changes.push(KeyChange {
                beat: start,
                key: section_key.clone(),
            });
            previous_key = section_key.clone();
        }
        song.sections.push(Section {
            name: section.title(),
            start,
            end,
            intensity: section.energy,
        });
        let theme = theme_for_section(section, &description.themes);
        let progression = if let Some(theme) = theme {
            let notated = theme_progression(theme, &section_key);
            if notated.is_empty() {
                choose_progression(section, &description, &section_key, section_mode)
            } else {
                notated
            }
        } else {
            choose_progression(section, &description, &section_key, section_mode)
        };
        // A transcribed theme names one chord per bar; do not stretch its
        // harmony over two bars as the generic arranger would.
        let span_bars = if theme.is_some() {
            1
        } else {
            bars_per_chord(section.kind, section.bars, progression.len())
        };
        let mut spans = build_spans(start, section.bars, beats_per_bar, &progression, span_bars);
        // When a modulating piece loops, finish with the dominant of the
        // opening key so the restart is seamless (Autumn Voyage: G7 -> B7 -> Em).
        if loops && section_index + 1 == sections.len() && section_key != key {
            if let Some(v7) = Chord::from_roman("V7", &key) {
                let last_bar_start = end - beats_per_bar;
                if let Some(last) = spans.last_mut() {
                    if last.end > last_bar_start + 1e-6 {
                        last.end = last_bar_start;
                        spans.push(ChordSpan {
                            start: last_bar_start,
                            end,
                            chord: v7,
                        });
                        key_changes.push(KeyChange {
                            beat: last_bar_start,
                            key: key.clone(),
                        });
                    } else {
                        last.chord = v7;
                    }
                }
            }
        }
        arrange_section(
            &mut song,
            section,
            start,
            beats_per_bar,
            &spans,
            &voices,
            section_root,
            section_mode,
            &section_key,
            &mut rng,
            drums,
            &mut theme_motif,
            &description.themes,
            section_index + 1 == sections.len(),
        );
        cursor = end;
    }
    if loops && previous_key != key {
        key_changes.push(KeyChange {
            beat: cursor,
            key: key.clone(),
        });
    }
    song.key_changes = key_changes;

    // A written-out ritardando/outro cadence applies to the last two bars. The
    // tempo map keeps the MIDI and the rendered WAV in step.
    let prompt_lower = prompt.to_ascii_lowercase();
    let has_ritardando = prompt_lower.contains("ritardando")
        || prompt_lower.split_whitespace().any(|word| {
            let word = word.trim_matches(|ch: char| !ch.is_ascii_alphabetic() && ch != '.');
            word == "rit." || word == "rit"
        });
    if (has_ritardando || prompt_lower.contains("outro cadence"))
        && let Some(last) = sections.last()
    {
        let last_start = cursor - last.bars as f64 * beats_per_bar;
        let rit_start = (cursor - 2.0 * beats_per_bar).max(last_start);
        song.tempo_changes.push(TempoChange {
            beat: rit_start,
            bpm: bpm * 0.95,
        });
        song.tempo_changes.push(TempoChange {
            beat: cursor - beats_per_bar,
            bpm: bpm * 0.88,
        });
        song.tempo_changes.push(TempoChange {
            beat: cursor - beats_per_bar * 0.25,
            bpm: bpm * 0.80,
        });
    }

    song.sort_notes();
    if loops {
        song.loop_start = 0.0;
        song.loop_end = cursor;
    }

    let mut tags = vec![mood.name().into(), mode.into(), bank.clone()];
    if loops {
        tags.push("loop".into());
    }
    if description.sections.len() >= 4 {
        tags.push("long-form".into());
    }
    if description.sections.len() >= 5 {
        tags.push("arch-form".into());
    }
    if description
        .sections
        .iter()
        .any(|section| section.key.as_deref() != Some(key.as_str()))
    {
        tags.push("modulation".into());
    }
    if prompt.to_ascii_lowercase().contains("roman")
        || description
            .sections
            .iter()
            .any(|section| section.text.to_ascii_lowercase().contains("roman"))
    {
        tags.push("roman-numerals".into());
    }
    if !description.themes.is_empty() {
        tags.push("notated-theme".into());
    }
    for instrument in description.instruments.iter().take(8) {
        tags.push(instrument.name.clone());
    }
    tags.dedup();
    song.tags = tags;

    let section_summary = sections
        .iter()
        .map(|section| {
            let change = section
                .key
                .as_deref()
                .filter(|section_key| *section_key != key)
                .map(|section_key| format!(" ({section_key})"))
                .unwrap_or_default();
            format!("{} {}{}", section.label, section.bars, change)
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut palette_instruments = description.instruments.iter().collect::<Vec<_>>();
    palette_instruments.sort_by_key(|instrument| role_priority(instrument.role));
    let palette = palette_instruments
        .iter()
        .take(10)
        .map(|instrument| instrument.name.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let harmony = description
        .themes
        .first()
        .map(|theme| theme.chords.as_slice())
        .filter(|chords| !chords.is_empty())
        .or_else(|| description.progressions.first().map(Vec::as_slice))
        .map(|progression| {
            progression
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_else(|| "diatonic/modal palette".into());
    let actual_bars: u32 = sections.iter().map(|section| section.bars).sum();
    let story = format!(
        "{}: {} mood, {} at {:.0} BPM, {} bars ({:.1}s). Sections: {}. Palette: {}. Harmony: {}. {}",
        title,
        mood.name(),
        key,
        bpm,
        actual_bars,
        song.duration_seconds(),
        section_summary,
        if palette.is_empty() {
            "default palette"
        } else {
            &palette
        },
        harmony,
        description.summary
    );

    Composed {
        song,
        bank,
        mood: mood.name().into(),
        story,
    }
}

fn described_sections(
    description: &Description,
    bars: u32,
    mood: Mood,
    loops: bool,
) -> Vec<DescribedSection> {
    if !description.sections.is_empty() {
        return description.sections.clone();
    }
    layout_for(bars, mood, loops)
        .into_iter()
        .map(|(name, section_bars, intensity)| DescribedSection {
            label: name.clone(),
            name: name.clone(),
            kind: kind_from_layout_name(&name),
            text: String::new(),
            key: None,
            start_seconds: None,
            end_seconds: None,
            stated_bars: Some(section_bars),
            bars: section_bars,
            chords: Vec::new(),
            instruments: Vec::new(),
            energy: intensity,
            no_percussion: false,
            no_strings: false,
        })
        .collect()
}

fn kind_from_layout_name(name: &str) -> SectionKind {
    match name {
        "intro" => SectionKind::Intro,
        "verse" => SectionKind::Verse,
        "chorus" => SectionKind::Chorus,
        "climax" => SectionKind::Climax,
        "outro" => SectionKind::Outro,
        "theme" => SectionKind::Theme,
        _ => SectionKind::Unknown,
    }
}

fn fit_section_bars(sections: &mut [DescribedSection], target: u32) {
    if sections.is_empty() {
        return;
    }
    let total: u32 = sections.iter().map(|section| section.bars).sum();
    if total == target && total > 0 {
        return;
    }
    if target <= sections.len() as u32 {
        for section in sections.iter_mut() {
            section.bars = 1;
        }
        return;
    }
    if total == 0 {
        let each = target / sections.len() as u32;
        let mut extra = target % sections.len() as u32;
        for section in sections.iter_mut() {
            section.bars = each + u32::from(extra > 0);
            extra = extra.saturating_sub(1);
        }
        return;
    }
    let mut assigned = 0u32;
    let count = sections.len();
    for (index, section) in sections.iter_mut().enumerate() {
        let scaled = if index + 1 == count {
            target.saturating_sub(assigned).max(1)
        } else {
            ((section.bars as f64 / total as f64) * target as f64)
                .round()
                .max(1.0) as u32
        };
        section.bars = scaled;
        assigned += scaled;
    }
}

fn build_voices(description: &Description, mood: Mood, drums: bool) -> Vec<Voice> {
    let mut instruments = description.instruments.clone();
    if instruments.is_empty() {
        let palette = Palette::for_mood(mood);
        instruments.push(Instrument::melodic(
            "lead",
            palette.lead,
            InstrumentRole::Lead,
        ));
        instruments.push(Instrument::melodic("pad", palette.pad, InstrumentRole::Pad));
        instruments.push(Instrument::melodic(
            "bass",
            palette.bass,
            InstrumentRole::Bass,
        ));
        instruments.push(Instrument::melodic("arp", palette.arp, InstrumentRole::Arp));
        instruments.push(Instrument::melodic(
            "sparkle",
            palette.sparkle,
            InstrumentRole::Arp,
        ));
    }
    if !instruments
        .iter()
        .any(|instrument| instrument.role == InstrumentRole::Bass)
    {
        instruments.push(Instrument::melodic("bass", 32, InstrumentRole::Bass));
    }
    if !instruments.iter().any(|instrument| {
        matches!(
            instrument.role,
            InstrumentRole::Harmony | InstrumentRole::Pad | InstrumentRole::Choir
        )
    }) {
        instruments.push(Instrument::melodic("strings", 48, InstrumentRole::Harmony));
    }
    if !instruments
        .iter()
        .any(|instrument| instrument.role == InstrumentRole::Arp)
    {
        instruments.push(Instrument::melodic("piano", 0, InstrumentRole::Arp));
    }
    if !instruments
        .iter()
        .any(|instrument| instrument.role == InstrumentRole::Lead)
        && !instruments
            .iter()
            .any(|instrument| is_melodic_arp(instrument.program))
    {
        instruments.push(Instrument::melodic("oboe", 68, InstrumentRole::Lead));
    }
    if drums && !instruments.iter().any(Instrument::is_percussion) {
        instruments.push(Instrument::percussion("drum kit", 0));
    }
    if !drums {
        instruments.retain(|instrument| !instrument.is_percussion());
    }
    let mut usage: std::collections::BTreeMap<(u8, Option<u8>), u32> =
        std::collections::BTreeMap::new();
    for section in &description.sections {
        for instrument in &section.instruments {
            *usage
                .entry((instrument.program, instrument.percussion))
                .or_insert(0) += 1;
        }
    }
    instruments.sort_by_key(|instrument| {
        let key = (instrument.program, instrument.percussion);
        let used = usage.get(&key).copied().unwrap_or(0) > 0;
        let essential = instrument.role == InstrumentRole::Bass;
        (!(used || essential), role_priority(instrument.role))
    });

    let mut voices = Vec::new();
    let mut seen = Vec::new();
    for instrument in instruments {
        let key = (instrument.program, instrument.percussion);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        voices.push(Voice {
            name: instrument.name,
            program: instrument.program,
            channel: 0,
            role: instrument.role,
            percussion: instrument.percussion,
        });
    }

    let mut next_channel = 0u8;
    for voice in &mut voices {
        if voice.is_percussion() {
            voice.channel = 9;
        } else {
            while next_channel == 9 {
                next_channel += 1;
            }
            if next_channel > 15 {
                voice.channel = u8::MAX;
            } else {
                voice.channel = next_channel;
                next_channel += 1;
            }
        }
    }
    voices.retain(|voice| voice.channel <= 15);
    voices
}

fn role_priority(role: InstrumentRole) -> u8 {
    match role {
        InstrumentRole::Lead => 0,
        InstrumentRole::Harmony => 1,
        InstrumentRole::Pad => 2,
        InstrumentRole::Choir => 3,
        InstrumentRole::Arp => 4,
        InstrumentRole::Bass => 5,
        InstrumentRole::Timpani => 6,
        InstrumentRole::Percussion => 7,
    }
}

fn is_melodic_arp(program: u8) -> bool {
    matches!(program, 0..=15 | 24..=31 | 46 | 104)
}

fn is_solo_interlude(section: &DescribedSection) -> bool {
    let text = format!("{} {}", section.label, section.name).to_ascii_lowercase();
    text.contains("solo") || text.contains("interlude")
}

fn starts_on_relative_minor(chord: &Chord, key: &str) -> bool {
    let Some((tonic, mode)) = theory::parse_key(key) else {
        return false;
    };
    mode == theory::Mode::Major && chord.root == (tonic + 9).rem_euclid(12) && chord.is_minor()
}

fn is_pedal_vamp(progression: &[Chord]) -> bool {
    progression.len() <= 4
        && progression.first().is_some_and(|first| {
            progression
                .iter()
                .filter(|chord| chord.root == first.root)
                .count()
                >= 3
        })
}

fn starts_on_key(chord: &Chord, key: &str) -> bool {
    let Some((tonic, mode)) = theory::parse_key(key) else {
        return false;
    };
    chord.root == tonic
        && if mode.is_minor() {
            chord.is_minor()
        } else {
            !chord.is_minor()
        }
}

fn choose_progression(
    section: &DescribedSection,
    description: &Description,
    key: &str,
    mode: &str,
) -> Vec<Chord> {
    if !section.chords.is_empty() {
        return section.chords.clone();
    }
    // The intro can use a short tonic-pedal vamp from the programme note.
    if section.kind == SectionKind::Intro
        && let Some(pedal) = description
            .progressions
            .iter()
            .find(|progression| is_pedal_vamp(progression))
    {
        return pedal.clone();
    }
    // A named piano solo / interlude can use the secondary progression from
    // the programme note (typically vi - iii6 - IVmaj7 - I6 ...).
    if is_solo_interlude(section)
        && let Some(alternate) = description.progressions.get(1)
        && alternate.len() >= 2
        && starts_on_relative_minor(&alternate[0], key)
    {
        return alternate.clone();
    }
    let global = description
        .progressions
        .first()
        .cloned()
        .unwrap_or_default();
    if !global.is_empty() && !starts_on_key(&global[0], key) {
        if let Some(matching) = description
            .progressions
            .iter()
            .filter(|progression| progression.len() >= 4 && starts_on_key(&progression[0], key))
            .max_by_key(|progression| progression.len())
        {
            return matching.clone();
        }
    }
    let borrowed = borrowed_flat_six(description, key);
    match section.kind {
        SectionKind::Cadenza | SectionKind::Intro | SectionKind::Outro => {
            if global.len() >= 2 {
                global
            } else {
                default_progression(key, mode, section.kind, borrowed.as_ref())
            }
        }
        SectionKind::Exposition => {
            if global.len() >= 2 {
                global
            } else {
                default_progression(key, mode, section.kind, borrowed.as_ref())
            }
        }
        SectionKind::Theme | SectionKind::Reprise | SectionKind::Verse | SectionKind::Chorus => {
            if global.len() >= 4 {
                global
            } else if global.len() >= 2 {
                if let Some(borrowed) = borrowed {
                    vec![
                        global[0].clone(),
                        global[1].clone(),
                        global[0].clone(),
                        borrowed,
                    ]
                } else {
                    global
                }
            } else {
                default_progression(key, mode, section.kind, borrowed.as_ref())
            }
        }
        SectionKind::Bridge => {
            if global.len() >= 2 {
                if let Some(borrowed) = borrowed {
                    vec![
                        global[1].clone(),
                        borrowed,
                        global[0].clone(),
                        global[1].clone(),
                    ]
                } else {
                    global
                }
            } else {
                default_progression(key, mode, section.kind, borrowed.as_ref())
            }
        }
        SectionKind::Climax => {
            if global.len() >= 4 {
                global
            } else {
                default_progression(key, mode, section.kind, borrowed.as_ref())
            }
        }
        _ => {
            if global.len() >= 2 {
                global
            } else {
                default_progression(key, mode, section.kind, borrowed.as_ref())
            }
        }
    }
}

fn borrowed_flat_six(description: &Description, key: &str) -> Option<Chord> {
    let (tonic, _) = theory::parse_key(key)?;
    let target = (tonic + 8).rem_euclid(12);
    description.chords.iter().find_map(|chord| {
        (chord.root == target
            && matches!(
                chord.quality,
                ChordQuality::Major
                    | ChordQuality::Major7
                    | ChordQuality::Major9
                    | ChordQuality::Major6
                    | ChordQuality::Add9
            ))
        .then(|| chord.clone())
    })
}

fn default_progression(
    key: &str,
    mode: &str,
    kind: SectionKind,
    borrowed: Option<&Chord>,
) -> Vec<Chord> {
    let romans: &[&str] = match (kind, mode) {
        (SectionKind::Cadenza | SectionKind::Intro | SectionKind::Outro, "major") => &["I", "IV"],
        (SectionKind::Cadenza | SectionKind::Intro | SectionKind::Outro, _) => &["i9", "IVmaj7"],
        (SectionKind::Climax, "major") => &["vi", "IV", "I", "V7"],
        (SectionKind::Climax, _) => &["i", "bVI", "iv", "V7"],
        (SectionKind::Bridge, "major") => &["vi", "IV", "I", "V"],
        (SectionKind::Bridge, _) => &["bVI", "iv", "i", "V7"],
        (
            SectionKind::Theme | SectionKind::Reprise | SectionKind::Verse | SectionKind::Chorus,
            "major",
        ) => &["I", "IV", "vi", "V"],
        (
            SectionKind::Theme | SectionKind::Reprise | SectionKind::Verse | SectionKind::Chorus,
            _,
        ) => &["i9", "IVmaj7", "i9", "bVImaj7"],
        (SectionKind::Exposition, "major") => &["I", "vi", "IV", "V"],
        (SectionKind::Exposition, _) => &["i9", "IVmaj7"],
        _ => &["I", "IV", "vi", "V"],
    };
    let mut chords: Vec<Chord> = romans
        .iter()
        .filter_map(|roman| Chord::from_roman(roman, key))
        .collect();
    if chords.is_empty()
        && let Some((tonic, mode)) = theory::parse_key(key)
    {
        chords.push(Chord::new(
            tonic,
            if mode == theory::Mode::Major {
                ChordQuality::Major
            } else {
                ChordQuality::Minor
            },
        ));
    }
    if matches!(
        kind,
        SectionKind::Cadenza | SectionKind::Intro | SectionKind::Outro
    ) && chords.len() > 1
        && let Some((tonic, _)) = theory::parse_key(key)
        && chords[1].root == (tonic + 5).rem_euclid(12)
    {
        chords[1] = chords[1].clone().with_bass(tonic);
    }
    if let Some(borrowed) = borrowed
        && matches!(
            kind,
            SectionKind::Theme
                | SectionKind::Reprise
                | SectionKind::Verse
                | SectionKind::Chorus
                | SectionKind::Bridge
        )
    {
        if let Some(last) = chords.last_mut()
            && last.root == borrowed.root
        {
            *last = borrowed.clone();
        } else if chords.len() >= 2 {
            let index = chords.len() - 1;
            chords[index] = borrowed.clone();
        }
    }
    chords
}

fn bars_per_chord(kind: SectionKind, bars: u32, chords: usize) -> u32 {
    let chords = chords.max(1) as u32;
    let ideal = (bars / chords).max(1);
    let (min, max) = match kind {
        SectionKind::Cadenza => (2, 4),
        SectionKind::Exposition => (1, 4),
        SectionKind::Theme | SectionKind::Reprise | SectionKind::Bridge => (1, 2),
        SectionKind::Climax => (1, 2),
        SectionKind::Outro => (2, 4),
        _ => (1, 2),
    };
    ideal.clamp(min, max)
}

fn build_spans(
    start: f64,
    bars: u32,
    beats_per_bar: f64,
    progression: &[Chord],
    bars_per_chord: u32,
) -> Vec<ChordSpan> {
    let mut spans = Vec::new();
    if progression.is_empty() || bars == 0 {
        return spans;
    }
    let mut bar = 0u32;
    let mut index = 0usize;
    while bar < bars {
        let length = bars_per_chord.max(1).min(bars - bar);
        spans.push(ChordSpan {
            start: start + bar as f64 * beats_per_bar,
            end: start + (bar + length) as f64 * beats_per_bar,
            chord: progression[index % progression.len()].clone(),
        });
        bar += length;
        index += 1;
    }
    spans
}

fn chord_at(spans: &[ChordSpan], beat: f64) -> &Chord {
    spans
        .iter()
        .find(|span| beat >= span.start - 1e-6 && beat < span.end - 1e-6)
        .or_else(|| spans.last())
        .map(|span| &span.chord)
        .expect("described section has at least one chord")
}

fn section_palette<'a>(section: &DescribedSection, voices: &'a [Voice]) -> SectionPalette<'a> {
    let keys: Vec<(u8, Option<u8>)> = section
        .instruments
        .iter()
        .map(|instrument| (instrument.program, instrument.percussion))
        .collect();
    let selected =
        |voice: &&Voice| keys.is_empty() || keys.contains(&(voice.program, voice.percussion));

    let mut leads: Vec<&Voice> = voices
        .iter()
        .filter(|voice| {
            selected(voice)
                && (voice.role == InstrumentRole::Lead
                    || (voice.role == InstrumentRole::Arp && is_melodic_arp(voice.program)))
        })
        .collect();
    if leads.is_empty() {
        leads = voices
            .iter()
            .filter(|voice| {
                voice.role == InstrumentRole::Lead
                    || (voice.role == InstrumentRole::Arp && is_melodic_arp(voice.program))
            })
            .collect();
    }

    let mut harmony: Vec<&Voice> = voices
        .iter()
        .filter(|voice| {
            selected(voice)
                && matches!(
                    voice.role,
                    InstrumentRole::Harmony | InstrumentRole::Pad | InstrumentRole::Choir
                )
        })
        .collect();
    if harmony.is_empty() && !section.kind.is_cadenza() {
        // Prefer one sustained bed over a pizzicato line when the section did
        // not name its own harmony instruments. Naming several beds in the
        // section (A': slow strings + choir) still selects all of them.
        harmony = voices
            .iter()
            .filter(|voice| {
                matches!(
                    voice.role,
                    InstrumentRole::Harmony | InstrumentRole::Pad | InstrumentRole::Choir
                ) && voice.program != 45
            })
            .take(1)
            .collect();
        if harmony.is_empty() {
            harmony = voices
                .iter()
                .filter(|voice| {
                    matches!(
                        voice.role,
                        InstrumentRole::Harmony | InstrumentRole::Pad | InstrumentRole::Choir
                    )
                })
                .take(1)
                .collect();
        }
    }
    if section.no_strings {
        harmony.retain(|voice| {
            !(voice.role == InstrumentRole::Harmony && voice.name.contains("string"))
        });
    }
    if matches!(section.kind, SectionKind::Reprise | SectionKind::Outro) {
        harmony.truncate(2);
    }

    let mut arps: Vec<&Voice> = voices
        .iter()
        .filter(|voice| selected(voice) && voice.role == InstrumentRole::Arp)
        .collect();
    if arps.is_empty() && section.kind != SectionKind::Climax {
        arps = voices
            .iter()
            .filter(|voice| voice.role == InstrumentRole::Arp)
            .collect();
    }
    if is_interlude_section(section) {
        // Keep the interlude transparent: two arpeggiators answer the lead
        // instead of blanketing it with every plucked colour.
        arps.truncate(2);
    }

    let bass = voices
        .iter()
        .find(|voice| voice.role == InstrumentRole::Bass);

    let mut percussion: Vec<&Voice> = voices
        .iter()
        .filter(|voice| selected(voice) && voice.role == InstrumentRole::Percussion)
        .collect();
    // A section that names its own palette but no drum kit is intentionally
    // percussion-free (Baroque A). Sections with no palette use the global
    // palette, including any global drum kit.
    if section.no_percussion {
        percussion.clear();
    }

    let timpani = voices.iter().find(|voice| {
        voice.role == InstrumentRole::Timpani
            && (selected(voice) || section.kind == SectionKind::Climax)
    });

    SectionPalette {
        leads,
        harmony,
        arps,
        bass,
        percussion,
        timpani,
    }
}

fn theme_for_section<'a>(
    section: &DescribedSection,
    themes: &'a [NotatedTheme],
) -> Option<&'a NotatedTheme> {
    let label = NotatedTheme::label_key(&section.label);
    themes.iter().find(|theme| theme.section == label)
}

fn is_counterpoint_section(section: &DescribedSection) -> bool {
    let text = format!("{} {}", section.label, section.name).to_ascii_lowercase();
    text.contains("counterpoint")
        || text.contains("counter-melody")
        || text.contains("counter melody")
}

fn is_interlude_section(section: &DescribedSection) -> bool {
    format!("{} {}", section.label, section.name)
        .to_ascii_lowercase()
        .contains("interlude")
}

/// Pitch classes of the transcribed melody active in this span.
fn theme_melody_pcs(
    theme: &NotatedTheme,
    semitones: i32,
    start_beat: f64,
    beats_per_bar: f64,
    span: &ChordSpan,
) -> Vec<i32> {
    let phrase_beats = theme.bars as f64 * beats_per_bar;
    if phrase_beats <= 0.0 {
        return Vec::new();
    }
    let local_start = (span.start - start_beat).rem_euclid(phrase_beats);
    let local_end = local_start + (span.end - span.start);
    let mut pcs = Vec::new();
    for note in &theme.notes {
        let note_end = note.start + note.duration;
        if note.start < local_end - 1e-6 && note_end > local_start + 1e-6 {
            let pc = (note.key as i32 + semitones).rem_euclid(12);
            if !pcs.contains(&pc) {
                pcs.push(pc);
            }
        }
    }
    pcs
}

/// A sustained chord tone may not sit a minor second from the theme, and a
/// non-dominant tritone with the theme is also masked. The functional V7
/// third/seventh tritone is deliberately kept.
fn theme_pitch_clashes(pitch: u8, melody_pcs: &[i32], chord: &Chord) -> bool {
    let pc = (pitch % 12) as i32;
    let dominant = dominant_tritone_pcs(chord);
    for melody in melody_pcs {
        let interval = (pc - *melody).rem_euclid(12);
        if interval == 1 || interval == 11 {
            return true;
        }
        if interval == 6 {
            if let Some((third, seventh)) = dominant
                && ((pc == third && *melody == seventh) || (pc == seventh && *melody == third))
            {
                continue;
            }
            return true;
        }
    }
    false
}

fn theme_progression(theme: &NotatedTheme, section_key: &str) -> Vec<Chord> {
    let semitones = theme_key_delta(theme.key.as_deref(), section_key);
    theme
        .chords
        .iter()
        .map(|chord| transpose_chord(chord, semitones))
        .collect()
}

fn theme_key_delta(theme_key: Option<&str>, section_key: &str) -> i32 {
    let Some(theme_key) = theme_key else {
        return 0;
    };
    let (Some((theme_root, _)), Some((section_root, _))) =
        (theory::parse_key(theme_key), theory::parse_key(section_key))
    else {
        return 0;
    };
    (section_root - theme_root).rem_euclid(12)
}

fn transpose_chord(chord: &Chord, semitones: i32) -> Chord {
    if semitones == 0 {
        return chord.clone();
    }
    let mut out = chord.clone();
    out.root = (out.root + semitones).rem_euclid(12);
    out.bass = out.bass.map(|bass| (bass + semitones).rem_euclid(12));
    out.label.clear();
    out
}

#[allow(clippy::too_many_arguments)]
fn arrange_section(
    song: &mut Song,
    section: &DescribedSection,
    start_beat: f64,
    beats_per_bar: f64,
    spans: &[ChordSpan],
    voices: &[Voice],
    root: i32,
    mode: &str,
    section_key: &str,
    rng: &mut Rng,
    drums: bool,
    theme_motif: &mut Option<ThemeMotif>,
    themes: &[NotatedTheme],
    is_final: bool,
) {
    let palette = section_palette(section, voices);
    let center = section_voicing_center(section);
    let voicings = plan_voicings(spans, center);
    let theme = theme_for_section(section, themes);
    let theme_semitones = theme
        .map(|theme| theme_key_delta(theme.key.as_deref(), section_key))
        .unwrap_or(0);
    let counterpoint = theme.is_some_and(|_| is_counterpoint_section(section));
    if !counterpoint {
        arrange_harmony(
            song,
            section,
            spans,
            &voicings,
            &palette.harmony,
            beats_per_bar,
            theme,
            theme_semitones,
            start_beat,
        );
    }
    arrange_bass(song, section, spans, palette.bass, beats_per_bar, rng);
    arrange_arpeggios(
        song,
        section,
        start_beat,
        beats_per_bar,
        spans,
        &voicings,
        &palette.arps,
        rng,
        theme,
        theme_semitones,
    );
    let used_theme = theme.is_some_and(|theme| {
        arrange_notated_theme(
            song,
            section,
            start_beat,
            beats_per_bar,
            theme,
            &palette,
            section_key,
            is_final,
        )
    });
    if !used_theme {
        arrange_melody(
            song,
            section,
            start_beat,
            beats_per_bar,
            spans,
            &voicings,
            &palette.leads,
            palette.harmony.first().copied(),
            root,
            mode,
            rng,
            theme_motif,
        );
    }
    arrange_percussion(
        song,
        section,
        start_beat,
        beats_per_bar,
        &palette.percussion,
        drums,
    );
    arrange_timpani(song, section, spans, palette.timpani);
}

fn plan_voicings(spans: &[ChordSpan], center: i32) -> Vec<Vec<u8>> {
    let mut out = Vec::with_capacity(spans.len());
    let mut previous = Vec::new();
    for span in spans {
        let voicing = if previous.is_empty() {
            span.chord.voicing(center, 4)
        } else {
            span.chord.voicing_near(center, 4, &previous)
        };
        previous = voicing.clone();
        out.push(voicing);
    }
    out
}

fn section_voicing_center(section: &DescribedSection) -> i32 {
    match section.kind {
        SectionKind::Cadenza => 72,
        SectionKind::Exposition => 67,
        SectionKind::Theme => 72,
        SectionKind::Bridge => 72,
        SectionKind::Climax => 55,
        SectionKind::Reprise => 67,
        SectionKind::Intro => 60,
        SectionKind::Verse | SectionKind::Chorus => 64,
        SectionKind::Turnaround => 60,
        SectionKind::Outro => 72,
        SectionKind::Unknown => 64,
    }
}

#[allow(clippy::too_many_arguments)]
fn arrange_harmony(
    song: &mut Song,
    section: &DescribedSection,
    spans: &[ChordSpan],
    voicings: &[Vec<u8>],
    voices: &[&Voice],
    beats_per_bar: f64,
    theme: Option<&NotatedTheme>,
    theme_semitones: i32,
    start_beat: f64,
) {
    if section.kind.is_cadenza() {
        return;
    }
    for (span_index, span) in spans.iter().enumerate() {
        let voicing = &voicings[span_index];
        if voicing.is_empty() {
            continue;
        }
        let length = span.end - span.start;
        // Re-articulate long chords at their midpoint. The pitch content is
        // unchanged, so this adds a slow pulse and air without new clashes.
        let attacks: &[(f64, f64, f32)] = if length >= 8.0 {
            &[
                (0.0, length * 0.5 - 0.03, 0.0),
                (length * 0.5, length * 0.5 - 0.03, 2.5),
            ]
        } else {
            &[(0.0, length - 0.03, 0.0)]
        };
        let tritone = dominant_tritone_pcs(&span.chord);
        let final_bar = section.name.to_ascii_lowercase().contains("final")
            && span.start
                >= start_beat + section.bars as f64 * beats_per_bar - beats_per_bar - 1e-6;
        let melody_pcs = if final_bar {
            Vec::new()
        } else {
            theme
                .map(|theme| {
                    theme_melody_pcs(theme, theme_semitones, start_beat, beats_per_bar, span)
                })
                .unwrap_or_default()
        };
        for (voice_index, voice) in voices.iter().enumerate() {
            if section.no_strings && voice.name.contains("string") {
                continue;
            }
            let base_velocity = match voice.role {
                InstrumentRole::Harmony if voice.program == 45 => 34.0,
                InstrumentRole::Harmony => 32.0,
                InstrumentRole::Pad => 30.0,
                InstrumentRole::Choir => 30.0,
                _ => continue,
            };
            let mut notes: Vec<u8> = match voice.role {
                InstrumentRole::Pad if voicing.len() > 3 => {
                    if span_index % 2 == 0 {
                        voicing[1..].to_vec()
                    } else {
                        voicing[..3].to_vec()
                    }
                }
                InstrumentRole::Choir if voicing.len() > 3 => {
                    if span_index % 2 == 0 {
                        voicing[..3].to_vec()
                    } else {
                        voicing[1..].to_vec()
                    }
                }
                _ => voicing.clone(),
            };
            // Only the first sustained bed keeps the full V7 tritone. The
            // other beds omit one side of it, so the cadence stays functional
            // without three or four sustained minor-second doublings.
            if let Some((third, seventh)) = tritone {
                let primary = voice_index == 0 && voice.role == InstrumentRole::Harmony;
                if !primary {
                    let omit = if voice.role == InstrumentRole::Pad {
                        seventh
                    } else {
                        third
                    };
                    notes.retain(|pitch| ((*pitch % 12) as i32) != omit);
                }
            }
            // A sustained bed must not sit a minor second or a non-dominant
            // tritone against a passing tone in the transcribed melody. The
            // melody already carries that colour, so the bed can safely omit
            // the colliding chord tone.
            if !melody_pcs.is_empty() {
                notes.retain(|pitch| !theme_pitch_clashes(*pitch, &melody_pcs, &span.chord));
            }
            if notes.is_empty() {
                continue;
            }
            if voice.program == 45 {
                let bars = (length / beats_per_bar).round().max(1.0) as u32;
                for bar in 0..bars {
                    let bar_start = span.start + bar as f64 * beats_per_bar;
                    // Vary the pluck: the second half of a span gets a lighter
                    // syncopated answer instead of repeating the same four
                    // beats.
                    let offsets: &[(f64, f64)] = if beats_per_bar <= 3.5 {
                        // Waltz "boom - chick - chick": the bass has the
                        // downbeat, pizzicato answers on beats two and three.
                        &[(1.0, 0.25), (2.0, 0.25)]
                    } else {
                        match span_index % 4 {
                            0 => &[(0.0, 0.3), (1.0, 0.22), (2.0, 0.3), (3.0, 0.22)],
                            1 => &[(0.0, 0.22), (0.5, 0.18), (2.0, 0.3), (3.5, 0.2)],
                            2 => &[(0.0, 0.4), (1.5, 0.3), (2.0, 0.4), (3.0, 0.25)],
                            _ => &[(0.0, 0.2), (0.5, 0.2), (1.0, 0.3), (2.5, 0.2), (3.0, 0.3)],
                        }
                    };
                    for (offset, duration) in offsets {
                        if *offset >= beats_per_bar {
                            continue;
                        }
                        for (index, key) in notes.iter().enumerate() {
                            let velocity =
                                (base_velocity + section.energy * 20.0 - index as f32 * 2.0)
                                    .clamp(18.0, 100.0) as u8;
                            song.notes.push(Note {
                                start: bar_start + offset,
                                duration: *duration,
                                key: *key,
                                velocity,
                                channel: voice.channel,
                                program: voice.program,
                                bank: 0,
                                percussion: false,
                            });
                        }
                    }
                }
                continue;
            }
            for (offset, duration, lift) in attacks {
                for (index, key) in notes.iter().enumerate() {
                    let velocity = (base_velocity + section.energy * 22.0 + lift
                        - index as f32 * 2.0)
                        .clamp(18.0, 105.0) as u8;
                    song.notes.push(Note {
                        start: span.start + offset,
                        duration: *duration,
                        key: *key,
                        velocity,
                        channel: voice.channel,
                        program: voice.program,
                        bank: 0,
                        percussion: false,
                    });
                }
            }
        }
    }
}

fn dominant_tritone_pcs(chord: &Chord) -> Option<(i32, i32)> {
    let intervals = chord.intervals();
    if intervals.get(1) != Some(&4) || intervals.get(3) != Some(&10) {
        return None;
    }
    Some((
        (chord.root + 4).rem_euclid(12),
        (chord.root + 10).rem_euclid(12),
    ))
}

fn chord_fifth_pitch(chord: &Chord, bass: u8) -> u8 {
    let pc = (chord.root + 7).rem_euclid(12);
    let mut pitch = (bass as i32 / 12) * 12 + pc;
    if pitch <= bass as i32 {
        pitch += 12;
    }
    pitch.clamp(0, 127) as u8
}

fn arrange_bass(
    song: &mut Song,
    section: &DescribedSection,
    spans: &[ChordSpan],
    voice: Option<&Voice>,
    beats_per_bar: f64,
    rng: &mut Rng,
) {
    let Some(voice) = voice else {
        return;
    };
    let patterns = bass_patterns(section.kind, beats_per_bar <= 3.5);
    for (span_index, span) in spans.iter().enumerate() {
        let bars = ((span.end - span.start) / beats_per_bar).round().max(1.0) as u32;
        for bar in 0..bars {
            let pattern = patterns[(span_index + (bar as usize) / 2) % patterns.len()];
            let bar_start = span.start + bar as f64 * beats_per_bar;
            for &(offset, duration, kind) in pattern {
                if offset >= beats_per_bar {
                    continue;
                }
                let duration = duration.min(beats_per_bar - offset);
                if duration <= 0.0 {
                    continue;
                }
                let root = span.chord.bass_pitch(2);
                let fifth = chord_fifth_pitch(&span.chord, root);
                let octave = (root as i32 + 12).clamp(0, 127) as u8;
                let key = match kind {
                    5 => fifth,
                    7 => octave,
                    _ => root,
                };
                let mut velocity = (44.0 + section.energy * 32.0).clamp(20.0, 112.0);
                if section.kind.is_cadenza() {
                    velocity = velocity.min(46.0);
                }
                velocity += rng.range(-3, 4) as f32;
                song.notes.push(Note {
                    start: bar_start + offset,
                    duration,
                    key,
                    velocity: velocity.clamp(16.0, 118.0) as u8,
                    channel: voice.channel,
                    program: voice.program,
                    bank: 0,
                    percussion: false,
                });
            }
        }
    }
}

fn bass_patterns(kind: SectionKind, waltz: bool) -> &'static [&'static [(f64, f64, u8)]] {
    if waltz {
        return match kind {
            SectionKind::Cadenza | SectionKind::Outro => {
                &[&[(0.0, 3.0, 0)], &[(0.0, 1.5, 0), (1.5, 1.5, 5)]]
            }
            SectionKind::Exposition => &[
                &[(0.0, 1.0, 0), (1.0, 1.0, 5), (2.0, 1.0, 5)],
                &[(0.0, 1.0, 0), (1.0, 1.0, 5), (2.0, 1.0, 7)],
            ],
            SectionKind::Bridge => &[
                &[(0.0, 1.0, 0), (1.0, 1.0, 5), (2.0, 1.0, 7)],
                &[(0.0, 1.0, 0), (1.0, 0.5, 5), (1.5, 0.5, 5), (2.0, 1.0, 7)],
            ],
            SectionKind::Climax => &[
                &[
                    (0.0, 0.5, 0),
                    (0.5, 0.5, 0),
                    (1.0, 0.5, 5),
                    (1.5, 0.5, 0),
                    (2.0, 0.5, 5),
                    (2.5, 0.5, 0),
                ],
                &[(0.0, 1.0, 0), (1.0, 1.0, 5), (2.0, 1.0, 5)],
            ],
            _ => &[
                &[(0.0, 1.0, 0), (1.0, 1.0, 5), (2.0, 1.0, 5)],
                &[(0.0, 1.0, 0), (1.0, 1.0, 5), (2.0, 1.0, 7)],
                &[(0.0, 1.5, 0), (1.5, 1.5, 5)],
            ],
        };
    }
    match kind {
        SectionKind::Cadenza | SectionKind::Outro => &[
            &[(0.0, 4.0, 0)],
            &[(0.0, 2.0, 0), (2.0, 2.0, 7)],
            &[(0.0, 3.0, 0), (3.0, 1.0, 5)],
        ],
        SectionKind::Exposition => &[
            &[(0.0, 2.0, 0), (2.0, 2.0, 5)],
            &[(0.0, 4.0, 0)],
            &[(0.0, 2.0, 0), (2.0, 1.0, 5), (3.0, 1.0, 7)],
        ],
        SectionKind::Bridge => &[
            &[(0.0, 1.0, 0), (1.0, 1.0, 5), (2.0, 1.0, 7), (3.0, 1.0, 5)],
            &[(0.0, 1.5, 0), (1.5, 0.5, 5), (2.0, 1.0, 7), (3.0, 1.0, 5)],
            &[
                (0.0, 0.5, 0),
                (0.5, 0.5, 0),
                (1.0, 1.0, 5),
                (2.0, 1.0, 7),
                (3.0, 1.0, 5),
            ],
        ],
        SectionKind::Climax => &[
            &[
                (0.0, 0.5, 0),
                (0.5, 0.5, 0),
                (1.0, 0.5, 5),
                (1.5, 0.5, 0),
                (2.0, 0.5, 0),
                (2.5, 0.5, 0),
                (3.0, 0.5, 5),
                (3.5, 0.5, 0),
            ],
            &[(0.0, 2.0, 0), (2.0, 2.0, 5)],
            &[(0.0, 1.0, 0), (1.0, 1.0, 5), (2.0, 1.0, 7), (3.0, 1.0, 5)],
        ],
        _ => &[
            &[(0.0, 2.0, 0), (2.0, 1.0, 5), (3.0, 1.0, 0)],
            &[(0.0, 1.0, 0), (1.0, 1.0, 5), (2.0, 1.0, 7), (3.0, 1.0, 5)],
            &[(0.0, 2.0, 0), (2.0, 2.0, 7)],
        ],
    }
}

#[allow(clippy::too_many_arguments)]
fn arrange_arpeggios(
    song: &mut Song,
    section: &DescribedSection,
    start_beat: f64,
    beats_per_bar: f64,
    spans: &[ChordSpan],
    voicings: &[Vec<u8>],
    voices: &[&Voice],
    rng: &mut Rng,
    theme: Option<&NotatedTheme>,
    theme_semitones: i32,
) {
    if voices.is_empty() {
        return;
    }
    let total_beats = spans
        .last()
        .map(|span| span.end - start_beat)
        .unwrap_or(1.0)
        .max(1.0);
    let closing = section.name.to_ascii_lowercase().contains("closing")
        || section.text.to_ascii_lowercase().contains("fade out");
    for (voice_index, voice) in voices.iter().enumerate() {
        for (span_index, span) in spans.iter().enumerate() {
            // In the larger sections, let the arpeggio instruments answer each
            // other chord by chord instead of doubling every span.
            if voices.len() > 1
                && !section.kind.is_cadenza()
                && span_index % voices.len() != voice_index
            {
                continue;
            }
            let base = &voicings[span_index];
            let mut tones = base.clone();
            tones.extend(span.chord.safe_upper_from(base));
            tones.sort();
            tones.dedup();
            let final_bar = section.name.to_ascii_lowercase().contains("final")
                && span.start
                    >= start_beat + section.bars as f64 * beats_per_bar - beats_per_bar - 1e-6;
            let melody_pcs = if final_bar {
                Vec::new()
            } else {
                theme
                    .map(|theme| {
                        theme_melody_pcs(theme, theme_semitones, start_beat, beats_per_bar, span)
                    })
                    .unwrap_or_default()
            };
            if !melody_pcs.is_empty() {
                tones.retain(|pitch| !theme_pitch_clashes(*pitch, &melody_pcs, &span.chord));
            }
            if tones.len() < 2 {
                continue;
            }
            let bridge_step = if is_interlude_section(section) {
                0.5
            } else {
                0.25
            };
            let step = if beats_per_bar <= 3.5 {
                match section.kind {
                    SectionKind::Cadenza | SectionKind::Bridge => bridge_step,
                    _ => 0.5,
                }
            } else {
                match section.kind {
                    SectionKind::Cadenza | SectionKind::Bridge => bridge_step,
                    SectionKind::Exposition => 1.0,
                    _ => 0.5,
                }
            };
            let count = (((span.end - span.start) / step).floor() as usize).max(1);
            let style = (span_index + voice_index) % 4;
            let mut running = span_index * 3 + voice_index * 2;
            for step_index in 0..count {
                if !section.kind.is_cadenza() && rng.chance(0.05) {
                    running += 1;
                    continue;
                }
                let pitch = tones[arp_index_styled(style, running, tones.len())];
                let elapsed = (span.start + step_index as f64 * step - start_beat).max(0.0);
                let progress = (elapsed / total_beats).clamp(0.0, 1.0) as f32;
                let mut base_velocity = 24.0 + section.energy * 28.0 - voice_index as f32 * 3.0;
                if section.kind.is_cadenza() {
                    base_velocity *= if closing {
                        1.0 - progress * 0.55
                    } else {
                        0.45 + progress * 0.55
                    };
                } else if section.kind == SectionKind::Outro {
                    base_velocity *= 1.0 - progress * 0.45;
                }
                let accent = if step_index % 4 == 0 { 5.0 } else { 0.0 };
                let jitter = rng.range(-4, 4) as f32;
                let velocity = (base_velocity + accent + jitter).clamp(12.0, 108.0) as u8;
                song.notes.push(Note {
                    start: span.start + step_index as f64 * step,
                    duration: (step * 0.9).max(0.08),
                    key: pitch,
                    velocity,
                    channel: voice.channel,
                    program: voice.program,
                    bank: 0,
                    percussion: false,
                });
                running += 1;
            }
        }
    }
}

fn arp_index_styled(style: usize, step: usize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let index = match style % 4 {
        0 => step % len,
        1 => len - 1 - (step % len),
        2 => {
            let period = (2 * len - 2).max(1);
            let position = step % period;
            if position < len {
                position
            } else {
                period - position
            }
        }
        _ => [0usize, 2, 4, 2, 1, 3, 5, 3][step % 8] % len,
    };
    index.min(len - 1)
}

#[allow(clippy::too_many_arguments)]
fn arrange_notated_theme(
    song: &mut Song,
    section: &DescribedSection,
    start_beat: f64,
    beats_per_bar: f64,
    theme: &NotatedTheme,
    palette: &SectionPalette,
    section_key: &str,
    is_final: bool,
) -> bool {
    if theme.notes.is_empty() || theme.bars == 0 {
        return false;
    }
    let counterpoint = is_counterpoint_section(section);
    let candidates: Vec<&Voice> = if counterpoint {
        if palette.harmony.is_empty() {
            palette.leads.clone()
        } else {
            palette.harmony.clone()
        }
    } else if palette.leads.is_empty() {
        palette.harmony.clone()
    } else {
        palette.leads.clone()
    };
    if candidates.is_empty() {
        return false;
    }
    let max_voices = if is_final && !counterpoint { 4 } else { 2 };
    let voices: Vec<&Voice> = candidates.into_iter().take(max_voices).collect();
    let semitones = theme_key_delta(theme.key.as_deref(), section_key);
    let phrase_beats = theme.bars as f64 * beats_per_bar;
    let section_end = start_beat + section.bars as f64 * beats_per_bar;
    let full_reps = (section.bars / theme.bars) as usize;
    let remainder = section.bars % theme.bars;
    let reps = if is_final && full_reps > 0 && remainder > 0 {
        full_reps
    } else {
        section.bars.div_ceil(theme.bars).max(1) as usize
    };
    let octave_shift = |voice_index: usize, program: u8| -> i32 {
        if voice_index == 1 && matches!(program, 24 | 91) {
            -12
        } else {
            0
        }
    };
    for rep in 0..reps {
        let rep_start = start_beat + rep as f64 * phrase_beats;
        if rep_start >= section_end - 1e-6 {
            break;
        }
        for (voice_index, voice) in voices.iter().enumerate() {
            let shift = octave_shift(voice_index, voice.program);
            for (note_index, note) in theme.notes.iter().enumerate() {
                let note_start = rep_start + note.start;
                if note_start >= section_end - 1e-6 {
                    continue;
                }
                let mut key = note.key as i32 + semitones + shift;
                key = key.clamp(0, 127);
                let duration = if counterpoint {
                    let next_start = theme.notes[note_index + 1..]
                        .iter()
                        .find(|next| next.start > note.start + 1e-6)
                        .map(|next| next.start)
                        .unwrap_or(phrase_beats);
                    (next_start - note.start).max(note.duration)
                } else {
                    note.duration * theme_gate(voice.program, note.duration)
                };
                let duration = duration.min((section_end - note_start).max(0.08)).max(0.08);
                let velocity = theme_velocity(voice.program, counterpoint, section.energy)
                    .saturating_sub((voice_index.min(3) as u8) * 3);
                song.notes.push(Note {
                    start: note_start,
                    duration,
                    key: key as u8,
                    velocity,
                    channel: voice.channel,
                    program: voice.program,
                    bank: 0,
                    percussion: false,
                });
            }
        }
    }
    // A final section that does not divide evenly into phrases ends on a held
    // tonic rather than restarting the theme for a partial bar.
    let covered = reps as u32 * theme.bars;
    if is_final && full_reps > 0 && section.bars > covered {
        let cadence_bars = section.bars - covered;
        let cadence_start = start_beat + covered as f64 * beats_per_bar;
        let last = theme.notes.last().map(|note| note.key).unwrap_or(60);
        for bar in 0..cadence_bars {
            let bar_start = cadence_start + bar as f64 * beats_per_bar;
            for (voice_index, voice) in voices.iter().enumerate() {
                let shift = octave_shift(voice_index, voice.program);
                let key = (last as i32 + semitones + shift).clamp(0, 127) as u8;
                song.notes.push(Note {
                    start: bar_start,
                    duration: (beats_per_bar - 0.05).max(0.1),
                    key,
                    velocity: theme_velocity(voice.program, counterpoint, section.energy)
                        .saturating_sub(4 + voice_index.min(3) as u8 * 3),
                    channel: voice.channel,
                    program: voice.program,
                    bank: 0,
                    percussion: false,
                });
            }
        }
    }
    true
}

fn theme_gate(program: u8, duration: f64) -> f64 {
    match program {
        24 => 0.62,
        104 => 0.68,
        91 | 49 => 1.0,
        11 => 0.92,
        6 => {
            if duration >= 2.0 {
                0.9
            } else {
                0.55
            }
        }
        _ => {
            if duration >= 2.0 {
                0.9
            } else {
                0.6
            }
        }
    }
}

fn theme_velocity(program: u8, counterpoint: bool, energy: f32) -> u8 {
    let base = if counterpoint {
        match program {
            91 => 52.0,
            49 => 60.0,
            _ => 58.0,
        }
    } else {
        match program {
            6 => 86.0,
            24 => 76.0,
            11 => 80.0,
            104 => 78.0,
            _ => 78.0,
        }
    };
    (base + energy * 14.0).clamp(30.0, 108.0) as u8
}

#[allow(clippy::too_many_arguments)]
fn arrange_melody(
    song: &mut Song,
    section: &DescribedSection,
    start_beat: f64,
    beats_per_bar: f64,
    spans: &[ChordSpan],
    voicings: &[Vec<u8>],
    leads: &[&Voice],
    double: Option<&Voice>,
    root: i32,
    mode: &str,
    rng: &mut Rng,
    theme_motif: &mut Option<ThemeMotif>,
) {
    if section.kind.is_cadenza() || leads.is_empty() {
        return;
    }
    let block_bars = 4.min(section.bars.max(1));
    let base_motif = if matches!(section.kind, SectionKind::Theme | SectionKind::Reprise) {
        theme_motif.as_ref().map(|motif| motif.notes.clone())
    } else {
        None
    }
    .unwrap_or_else(|| {
        generate_melody_motif(
            section,
            start_beat,
            beats_per_bar,
            spans,
            block_bars,
            root,
            mode,
            rng,
        )
    });
    if matches!(section.kind, SectionKind::Theme | SectionKind::Reprise) && theme_motif.is_none() {
        *theme_motif = Some(ThemeMotif {
            notes: base_motif.clone(),
        });
    }

    let block_beats = block_bars as f64 * beats_per_bar;
    let section_end = start_beat + section.bars as f64 * beats_per_bar;
    let blocks = section.bars.div_ceil(block_bars).max(1);
    for block in 0..blocks {
        let phase = match section.kind {
            SectionKind::Reprise => (block + 1) % 4,
            SectionKind::Climax => block % 4,
            _ => block % 4,
        };
        let motif = vary_motif(&base_motif, phase, block_beats, rng);
        let block_start = start_beat + (block * block_bars) as f64 * beats_per_bar;
        let voice = leads[block as usize % leads.len()];
        let octave = melody_octave(voice);
        for note in &motif {
            let note_start = block_start + note.start;
            if note_start >= section_end {
                break;
            }
            let span_index = span_index_at(spans, note_start);
            let span = &spans[span_index];
            if span.end - note_start < 0.08 {
                continue;
            }
            let chord = &span.chord;
            let choices = melody_choices(chord, &voicings[span_index]);
            let pitch = nearest_pitch_in(degree_pitch(root, mode, note.degree, octave), &choices);
            let duration = note
                .duration
                .min(span.end - note_start)
                .min(section_end - note_start)
                .max(0.08);
            let accent = if note.strong { 4.0 } else { 0.0 };
            let phrase = match block {
                0 => 0.95,
                1 => 0.98,
                _ => 1.0,
            };
            let dynamic = lead_velocity_scale(voice.program) * phrase;
            let velocity = (note.velocity as f32 * dynamic + section.energy * 12.0 + accent)
                .clamp(18.0, lead_velocity_cap(voice.program)) as u8;
            song.notes.push(Note {
                start: note_start,
                duration,
                key: pitch,
                velocity,
                channel: voice.channel,
                program: voice.program,
                bank: 0,
                percussion: false,
            });
        }
        if (section.kind == SectionKind::Climax || section.energy >= 0.86)
            && let Some(double) = double
            && double.program != voice.program
        {
            for note in &motif {
                let note_start = block_start + note.start;
                if note_start >= section_end {
                    break;
                }
                let span_index = span_index_at(spans, note_start);
                let span = &spans[span_index];
                if span.end - note_start < 0.08 {
                    continue;
                }
                let chord = &span.chord;
                let choices = melody_choices(chord, &voicings[span_index]);
                let lead_pitch =
                    nearest_pitch_in(degree_pitch(root, mode, note.degree, octave), &choices);
                // A lower counterline at least a third below the horn, rather
                // than a straight octave/unison double.
                let counter = choices
                    .iter()
                    .copied()
                    .filter(|pitch| *pitch < lead_pitch && lead_pitch - *pitch >= 3)
                    .max()
                    .unwrap_or(lead_pitch);
                let duration = note
                    .duration
                    .min(span.end - note_start)
                    .min(section_end - note_start)
                    .max(0.08);
                song.notes.push(Note {
                    start: note_start,
                    duration,
                    key: counter,
                    velocity: (note.velocity as f32 * 0.55).clamp(12.0, 80.0) as u8,
                    channel: double.channel,
                    program: double.program,
                    bank: 0,
                    percussion: false,
                });
            }
        }
    }
}

fn span_index_at(spans: &[ChordSpan], beat: f64) -> usize {
    spans
        .iter()
        .position(|span| beat >= span.start - 1e-6 && beat < span.end - 1e-6)
        .unwrap_or_else(|| spans.len().saturating_sub(1))
}

fn melody_choices(chord: &Chord, base: &[u8]) -> Vec<u8> {
    let mut choices = base.to_vec();
    choices.extend(chord.safe_upper_from(base));
    choices.sort();
    choices.dedup();
    choices
}

fn vary_motif(
    motif: &[MelodyNote],
    variation: u32,
    block_beats: f64,
    rng: &mut Rng,
) -> Vec<MelodyNote> {
    if variation == 0 {
        return motif.to_vec();
    }
    let mut notes = motif.to_vec();
    for (index, note) in notes.iter_mut().enumerate() {
        match variation % 4 {
            1 => {
                // Diminution with a neighbour-note ornament.
                if index % 4 == 1 {
                    note.duration = (note.duration * 0.5).max(0.25);
                }
                if !note.strong && index % 3 == 0 {
                    note.degree += rng.range(-1, 1);
                }
            }
            2 => {
                // Sequence up a diatonic step and slightly lighter rhythm.
                note.degree += 1;
                if index % 3 == 1 {
                    note.duration = (note.duration * 0.75).max(0.25);
                }
            }
            _ => {
                // Sequence down and augmentation, like a consequent phrase.
                note.degree -= 1;
                if index % 2 == 0 {
                    note.duration = (note.duration * 1.3).min(2.0);
                }
            }
        }
        note.degree = note.degree.clamp(2, 14);
        note.start = note.start.clamp(0.0, (block_beats - 0.25).max(0.0));
        note.duration = note
            .duration
            .min((block_beats - note.start).max(0.1))
            .max(0.1);
    }
    if matches!(variation % 4, 1 | 3) {
        let last_end = notes
            .iter()
            .map(|note| note.start + note.duration)
            .fold(0.0, f64::max);
        if last_end + 0.75 <= block_beats {
            let base = notes.last().map(|note| note.degree).unwrap_or(7);
            for (index, offset) in [0.0, 0.25, 0.5].into_iter().enumerate() {
                notes.push(MelodyNote {
                    start: last_end + offset,
                    duration: 0.25,
                    degree: (base + index as i32 - 1).clamp(2, 14),
                    velocity: 60,
                    strong: false,
                });
            }
        }
    }
    notes
}

#[allow(clippy::too_many_arguments)]
fn generate_melody_motif(
    section: &DescribedSection,
    start_beat: f64,
    beats_per_bar: f64,
    spans: &[ChordSpan],
    bars: u32,
    root: i32,
    mode: &str,
    rng: &mut Rng,
) -> Vec<MelodyNote> {
    let cells = melody_cells(section.kind, beats_per_bar <= 3.5);
    if cells.is_empty() {
        return Vec::new();
    }
    let mut notes = Vec::new();
    let mut degree = 7 + rng.range(-2, 2);
    for bar in 0..bars {
        let bar_start = start_beat + bar as f64 * beats_per_bar;
        let chord = chord_at(spans, bar_start + 0.01);
        let cell = cells[rng.range(0, cells.len() as i32 - 1) as usize];
        for (index, &(offset, duration)) in cell.iter().enumerate() {
            if offset >= beats_per_bar {
                continue;
            }
            if index > 0 && !section.kind.is_climax() && rng.chance(0.08) {
                continue;
            }
            let strong = offset.fract().abs() < 1e-6 && (offset as i32 % 2 == 0 || offset == 0.0);
            if strong {
                degree = degree_near_chord(root, mode, degree, chord);
            } else {
                degree += rng.range(-2, 2);
            }
            degree = degree.clamp(2, 14);
            let velocity = match section.kind {
                SectionKind::Exposition => 58 + rng.range(-4, 6),
                SectionKind::Theme | SectionKind::Reprise => 72 + rng.range(-4, 8),
                SectionKind::Bridge => 68 + rng.range(-4, 8),
                SectionKind::Climax => 88 + rng.range(-4, 10),
                _ => 64 + rng.range(-4, 8),
            }
            .clamp(1, 127) as u8;
            notes.push(MelodyNote {
                start: bar as f64 * beats_per_bar + offset,
                duration: duration.min(beats_per_bar - offset).max(0.1),
                degree,
                velocity,
                strong,
            });
        }
    }
    notes
}

fn melody_cells(kind: SectionKind, waltz: bool) -> &'static [&'static [(f64, f64)]] {
    if waltz {
        return match kind {
            SectionKind::Cadenza => &[],
            SectionKind::Exposition => &[
                &[(0.0, 1.0), (1.0, 1.0), (2.0, 1.0)],
                &[(0.0, 1.5), (1.5, 0.5), (2.0, 1.0)],
                &[(0.0, 0.5), (0.5, 0.5), (1.0, 1.0), (2.0, 1.0)],
            ],
            SectionKind::Theme
            | SectionKind::Reprise
            | SectionKind::Verse
            | SectionKind::Chorus => &[
                &[(0.0, 1.0), (1.0, 0.5), (1.5, 0.5), (2.0, 1.0)],
                &[(0.0, 1.5), (1.5, 0.5), (2.0, 1.0)],
                &[(0.0, 0.5), (0.5, 1.0), (1.5, 0.5), (2.0, 1.0)],
                &[(0.0, 1.0), (1.0, 1.0), (2.0, 0.5), (2.5, 0.5)],
            ],
            SectionKind::Bridge => &[
                &[(0.0, 0.5), (0.5, 0.5), (1.0, 0.5), (1.5, 0.5), (2.0, 1.0)],
                &[(0.0, 1.0), (1.0, 1.0), (2.0, 1.0)],
            ],
            SectionKind::Climax => &[
                &[(0.0, 1.0), (1.0, 1.0), (2.0, 1.0)],
                &[(0.0, 1.5), (1.5, 1.5)],
            ],
            SectionKind::Outro => &[&[(0.0, 1.5), (1.5, 1.5)]],
            _ => &[
                &[(0.0, 1.0), (1.0, 0.5), (1.5, 0.5), (2.0, 1.0)],
                &[(0.0, 1.5), (1.5, 1.5)],
            ],
        };
    }
    match kind {
        SectionKind::Cadenza => &[],
        SectionKind::Exposition => &[
            &[(0.0, 2.0), (2.0, 1.0), (3.0, 1.0)],
            &[(0.0, 1.0), (1.0, 1.0), (2.0, 2.0)],
            &[(0.0, 1.5), (1.5, 0.5), (2.0, 1.0), (3.0, 1.0)],
        ],
        SectionKind::Theme | SectionKind::Reprise | SectionKind::Verse | SectionKind::Chorus => &[
            &[(0.0, 1.0), (1.0, 0.5), (1.5, 0.5), (2.0, 1.0), (3.0, 1.0)],
            &[(0.0, 1.5), (1.5, 0.5), (2.0, 1.0), (3.0, 1.0)],
            &[(0.0, 1.0), (1.0, 1.0), (2.0, 0.5), (2.5, 0.5), (3.0, 1.0)],
            &[(0.0, 2.0), (2.0, 1.0), (3.0, 0.5), (3.5, 0.5)],
        ],
        SectionKind::Bridge => &[
            &[
                (0.0, 0.5),
                (0.5, 0.5),
                (1.0, 0.5),
                (1.5, 0.5),
                (2.0, 1.0),
                (3.0, 1.0),
            ],
            &[
                (0.0, 0.5),
                (0.5, 0.5),
                (1.0, 1.0),
                (2.0, 0.5),
                (2.5, 0.5),
                (3.0, 1.0),
            ],
        ],
        SectionKind::Climax => &[
            &[(0.0, 2.0), (2.0, 1.0), (3.0, 1.0)],
            &[(0.0, 1.0), (1.0, 1.0), (2.0, 2.0)],
            &[(0.0, 1.5), (1.5, 0.5), (2.0, 2.0)],
        ],
        SectionKind::Outro => &[&[(0.0, 2.0), (2.0, 2.0)]],
        _ => &[
            &[(0.0, 2.0), (2.0, 1.0), (3.0, 1.0)],
            &[(0.0, 1.5), (1.5, 2.5)],
        ],
    }
}

fn degree_near_chord(root: i32, mode: &str, degree: i32, chord: &Chord) -> i32 {
    let mut best = degree;
    let mut best_distance = i32::MAX;
    for candidate in (degree - 4)..=(degree + 4) {
        let pitch = degree_pitch(root, mode, candidate, 4);
        if chord.contains(pitch) {
            let distance = (candidate - degree).abs();
            if distance < best_distance {
                best = candidate;
                best_distance = distance;
            }
        }
    }
    best
}

fn nearest_pitch_in(pitch: u8, choices: &[u8]) -> u8 {
    choices
        .iter()
        .copied()
        .min_by_key(|choice| (*choice as i32 - pitch as i32).abs())
        .unwrap_or(pitch)
}

fn lead_velocity_scale(program: u8) -> f32 {
    match program {
        68..=79 => 0.72,
        56..=63 => 0.86,
        _ => 1.0,
    }
}

fn lead_velocity_cap(program: u8) -> f32 {
    match program {
        68..=79 => 78.0,
        56..=63 => 94.0,
        _ => 120.0,
    }
}

fn melody_octave(voice: &Voice) -> i32 {
    match voice.program {
        60 | 42 => 3,
        57 => 4,
        0..=7 | 24..=31 => 4,
        8..=15 | 40..=41 | 46 | 72 | 76..=79 => 5,
        68 | 71 | 73..=75 => 4,
        _ => 4,
    }
}

fn arrange_percussion(
    song: &mut Song,
    section: &DescribedSection,
    start_beat: f64,
    beats_per_bar: f64,
    voices: &[&Voice],
    drums: bool,
) {
    if section.no_percussion {
        return;
    }
    let has_kit = voices.iter().any(|voice| voice.percussion == Some(0));
    let keys: Vec<u8> = voices
        .iter()
        .filter_map(|voice| voice.percussion)
        .filter(|key| *key > 0)
        .collect();
    let kit = has_kit
        || (keys.is_empty()
            && drums
            && section.instruments.is_empty()
            && matches!(section.kind, SectionKind::Exposition | SectionKind::Climax));
    if keys.is_empty() && !kit {
        return;
    }
    for bar in 0..section.bars {
        let bar_start = start_beat + bar as f64 * beats_per_bar;
        let velocity = (44.0 + section.energy * 26.0).clamp(20.0, 105.0) as u8;
        let add = |song: &mut Song, offset: f64, key: u8, velocity: u8| {
            if offset < beats_per_bar {
                add_percussion_note(song, bar_start + offset, key, velocity);
            }
        };
        if keys.contains(&62) {
            add(song, 0.0, 62, velocity);
            add(song, 2.0, 62, velocity.saturating_sub(6));
        }
        if keys.contains(&64) {
            add(song, 1.5, 64, velocity.saturating_sub(8));
            add(song, 3.5, 64, velocity.saturating_sub(8));
        }
        if keys.contains(&53) {
            add(song, 3.0, 53, velocity.saturating_sub(4));
        }
        if keys.contains(&51) {
            add(song, 1.0, 51, velocity.saturating_sub(8));
            add(song, 3.0, 51, velocity.saturating_sub(8));
        }
        if keys.contains(&50) {
            add(song, 3.5, 50, velocity.saturating_sub(2));
        }
        if keys.contains(&45) {
            add(song, 0.0, 45, velocity.saturating_sub(4));
        }
        if keys.contains(&52) {
            add(song, 3.0, 52, velocity.saturating_sub(6));
        }
        if keys.contains(&47) {
            if bar % 4 == 0 {
                add(song, 0.0, 47, velocity.saturating_sub(6));
            }
            if bar % 4 == 3 {
                add(
                    song,
                    (beats_per_bar - 1.0).max(0.0),
                    47,
                    velocity.saturating_sub(16),
                );
            }
        }
        if keys.contains(&55) {
            if bar == 0 {
                add(song, 0.0, 55, velocity.saturating_sub(12));
            }
            if bar + 1 == section.bars {
                add(
                    song,
                    (beats_per_bar - 1.0).max(0.0),
                    55,
                    velocity.saturating_sub(20),
                );
            }
        }
        if keys.contains(&70) {
            let steps = (beats_per_bar * 2.0) as u32;
            for step in 0..steps {
                add(song, step as f64 * 0.5, 70, velocity.saturating_sub(12));
            }
        }
        if kit {
            if beats_per_bar <= 3.5 {
                // Light waltz kit: bass drum on one, snare on two and three.
                add(song, 0.0, 36, velocity);
                add(song, 1.0, 38, velocity.saturating_sub(14));
                add(song, 2.0, 38, velocity.saturating_sub(12));
                for beat in 0..3 {
                    add(song, beat as f64, 42, velocity.saturating_sub(26));
                }
                if bar % 16 == 0 {
                    add(song, 0.0, 49, velocity.saturating_sub(22));
                }
            } else {
                add(song, 0.0, 36, velocity);
                add(song, 2.0, 36, velocity.saturating_sub(8));
                add(song, 1.0, 38, velocity.saturating_sub(12));
                add(song, 3.0, 38, velocity.saturating_sub(10));
                let steps = (beats_per_bar * 2.0) as u32;
                for step in 0..steps {
                    add(song, step as f64 * 0.5, 42, velocity.saturating_sub(24));
                }
            }
        }
    }
}

fn add_percussion_note(song: &mut Song, start: f64, key: u8, velocity: u8) {
    if velocity == 0 {
        return;
    }
    song.notes.push(Note {
        start,
        duration: 0.18,
        key,
        velocity,
        channel: 9,
        program: 0,
        bank: 128,
        percussion: true,
    });
}

fn arrange_timpani(
    song: &mut Song,
    section: &DescribedSection,
    spans: &[ChordSpan],
    voice: Option<&Voice>,
) {
    if section.kind != SectionKind::Climax
        && !section
            .instruments
            .iter()
            .any(|instrument| instrument.role == InstrumentRole::Timpani)
    {
        return;
    }
    let Some(voice) = voice else {
        return;
    };
    for (span_index, span) in spans.iter().enumerate() {
        let root = span.chord.bass_pitch(2);
        let fifth = chord_fifth_pitch(&span.chord, root);
        let velocity = (82.0 + section.energy * 20.0).clamp(70.0, 115.0) as u8;
        song.notes.push(Note {
            start: span.start,
            duration: (span.end - span.start).clamp(0.2, 2.0),
            key: root,
            velocity,
            channel: voice.channel,
            program: voice.program,
            bank: 0,
            percussion: false,
        });
        if span.end - span.start >= 4.0 {
            song.notes.push(Note {
                start: span.start + 2.0,
                duration: 2.0,
                key: fifth,
                velocity: velocity.saturating_sub(12),
                channel: voice.channel,
                program: voice.program,
                bank: 0,
                percussion: false,
            });
        }
        if span_index % 4 == 3 && span.end - span.start >= 8.0 {
            let roll_start = span.end - 2.0;
            for step in 0..8 {
                let key = if step % 2 == 0 { root } else { fifth };
                let roll_velocity = (58.0 + step as f32 * 4.0).clamp(50.0, 96.0) as u8;
                song.notes.push(Note {
                    start: roll_start + step as f64 * 0.25,
                    duration: 0.2,
                    key,
                    velocity: roll_velocity,
                    channel: voice.channel,
                    program: voice.program,
                    bank: 0,
                    percussion: false,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(prompt: &str) -> ComposeOptions {
        ComposeOptions {
            prompt: prompt.into(),
            ..ComposeOptions::default()
        }
    }

    #[test]
    fn composing_is_deterministic() {
        let a = compose(options("dark jungle battle at 140 bpm in D minor, 16 bars"));
        let b = compose(options("dark jungle battle at 140 bpm in D minor, 16 bars"));
        assert_eq!(a.song.notes, b.song.notes);
        assert_eq!(a.song.seed, b.song.seed);
        assert_eq!(a.song.key, b.song.key);
        assert!((a.song.bpm - 140.0).abs() < 0.01);
        assert!(a.song.notes.len() > 80, "{} notes", a.song.notes.len());
        assert!(a.song.bars() >= 15.9);
    }

    #[test]
    fn wind_leads_are_tamed_and_lower() {
        let flute = Voice {
            name: "flute".into(),
            program: 73,
            channel: 0,
            role: InstrumentRole::Lead,
            percussion: None,
        };
        assert_eq!(melody_octave(&flute), 4);
        assert!(lead_velocity_scale(73) < 0.8);
        assert_eq!(lead_velocity_cap(73), 78.0);
        assert!(lead_velocity_scale(56) < 0.9);
        assert_eq!(lead_velocity_cap(56), 94.0);
        let piano = Voice {
            name: "piano".into(),
            program: 0,
            channel: 1,
            role: InstrumentRole::Arp,
            percussion: None,
        };
        assert_eq!(melody_octave(&piano), 4);
        assert_eq!(lead_velocity_scale(0), 1.0);
    }

    #[test]
    fn bright_regal_waltz_is_not_dark() {
        assert_eq!(
            Mood::from_prompt(
                "Unlike Book of Spells' dark Dorian tension, this is bright, regal and pastoral."
            ),
            Mood::Triumphant
        );
    }

    #[test]
    fn new_songs_default_to_one_hundred_bpm() {
        for prompt in [
            "calm forest menu",
            "battle boss fight",
            "mysterious crypt",
            "tribal jungle ritual",
            "triumphant victory",
        ] {
            let composed = compose(options(prompt));
            assert!(
                (composed.song.bpm - DEFAULT_BPM).abs() < 0.01,
                "{prompt}: {}",
                composed.song.bpm
            );
        }
    }

    #[test]
    fn seeds_make_variations() {
        let mut a = options("calm forest loop");
        a.seed = Some(1);
        let mut b = options("calm forest loop");
        b.seed = Some(2);
        assert_ne!(compose(a).song.notes, compose(b).song.notes);
    }

    #[test]
    fn prompt_key_and_mood_are_used() {
        let composed = compose(options("spooky cave theme in A minor"));
        assert_eq!(composed.mood, "mysterious");
        assert_eq!(composed.song.key, "A minor");
        assert!(composed.song.tags.contains(&"minor".to_string()));
    }

    #[test]
    fn tribal_arena_wins_over_the_generic_arena_keyword() {
        let composed = compose(options(
            "tribal war drum arena for character selection in E dorian, 128 bpm",
        ));
        assert_eq!(composed.mood, "tribal");
        assert_eq!(composed.song.key, "E dorian");
        assert!((composed.song.bpm - 128.0).abs() < 0.01);
    }

    #[test]
    fn notes_stay_in_midi_range() {
        let composed = compose(options("triumphant victory fanfare, 32 bars"));
        for note in &composed.song.notes {
            assert!(note.key <= 127);
            assert!(note.duration > 0.0);
            assert!(note.start >= 0.0);
            assert!(note.velocity > 0);
        }
    }

    #[test]
    fn long_form_descriptions_become_full_arrangements() {
        let prompt = "Ember Archive is a two-minute arch-form piece in G dorian at 100 bpm.
Section A: Opening Cadenza (4 bars). Harp and celesta over Gm9 to Cmaj7/G, without any percussion.
Section B: Primary Theme (8 bars). Piano, ocarina, nylon guitar, slow strings and Pad 1, with chords Gm9 - Cmaj7/G - Gm9 - Ebmaj7.
Section C: Closing Cadenza (4 bars). Harp and celesta fade out, loop restarts seamlessly.";
        let composed = compose(options(prompt));
        assert_eq!(composed.song.key, "G dorian");
        assert!((composed.song.bpm - 100.0).abs() < 0.01);
        assert_eq!(composed.song.sections.len(), 3);
        assert!((composed.song.bars() - 16.0).abs() < 0.01);
        assert!((composed.song.duration_seconds() - 38.4).abs() < 0.2);
        assert!(
            composed.song.notes.len() > 400,
            "{} notes",
            composed.song.notes.len()
        );
        assert!(composed.song.loop_end > composed.song.loop_start);

        let programs: Vec<u8> = composed
            .song
            .analyze()
            .parts
            .iter()
            .map(|part| part.program)
            .collect();
        for program in [0, 8, 24, 32, 46, 49, 79, 89] {
            assert!(
                programs.contains(&program),
                "missing program {program}: {programs:?}"
            );
        }
        // The opening cadenza has no percussion, and the closing cadenza is
        // sparse rather than a drum feature.
        assert!(
            composed
                .song
                .notes
                .iter()
                .filter(|note| note.percussion)
                .all(|note| note.start > 16.0)
        );
    }

    #[test]
    fn notated_baroque_theme_is_stated_literally() {
        let text = "Baroque Test is a 48-bar chamber waltz in 3/4 at 135 BPM in C minor with a ritardando/outro cadence.
Section A: Harpsichord & Acoustic Guitar Exposition (16 bars). Harpsichord, Nylon Guitar, Acoustic Bass and Pizzicato Strings.
Section B: Relative Major Marketplace Theme (16 bars). Modulates to E♭ Major. Vibraphone, Sitar and Standard Drum Kit.
Section A'': Final Statement & Cadence (16 bars). Returns to C Minor. Full chamber ensemble returns for a final pass.
4. Melody Transcriptions (Letter Notation in 3/4 Time)
A. Main Theme — Section A (C Minor | Harpsichord & Nylon Guitar)
text
Bar 1 (Cm): C5(q) G4(8) Eb5(8) D5(8) C5(8)
Bar 2 (G7/B): B4(q) G4(q) D5(q)
Bar 3 (Cm): C5(q) G4(8) Eb5(8) D5(8) C5(8)
Bar 4 (Fm): F5(h) Eb5(8) D5(8)
Bar 5 (Cm/G): Eb5(q) C5(q) G4(q)
Bar 6 (Ab): Ab4(q) C5(q) Eb5(q)
Bar 7 (G7): D5(h) B4(q)
Bar 8 (Cm): C5(h.)
Use code with caution.
B. Marketplace Theme — Section B (E♭ Major | Vibraphone & Strings)
text
Bar 25 (Eb): Eb5(q) G5(q) Bb5(q)
Bar 26 (Bb/D): F5(h) D5(q)
Use code with caution.
5. General MIDI Orchestration (10 Channels)
Harpsichord, Acoustic Guitar (Nylon), Sitar, Vibraphone, String Ensemble 2 (Slow Strings), Pad 4 (Choir), FX 4 (Atmosphere), Acoustic Bass, Pizzicato Strings, Standard Drum Kit.";
        let composed = compose(options(text));
        let song = &composed.song;
        assert_eq!(song.key, "C minor");
        assert!((song.bpm - 135.0).abs() < 0.01);
        assert_eq!(
            song.time_signature,
            TimeSignature {
                numerator: 3,
                denominator: 4
            }
        );
        assert_eq!(song.sections.len(), 3);
        assert!((song.sections[0].end - 48.0).abs() < 0.01);
        assert!((song.sections[1].end - 96.0).abs() < 0.01);
        assert!(!song.tempo_changes.is_empty());

        // The A theme is stated at its written pitches by both plucked leads.
        for program in [6, 24] {
            for (start, key) in [(0.0, 72), (1.0, 67), (1.5, 75), (2.0, 74), (2.5, 72)] {
                assert!(
                    song.notes.iter().any(|note| {
                        !note.percussion
                            && note.program == program
                            && (note.start - start).abs() < 1e-6
                            && note.key == key
                    }),
                    "missing theme note {key} at {start} on program {program}"
                );
            }
        }
        // The B theme is stated by vibraphone and sitar at bar 25 (beat 48).
        for program in [11, 104] {
            for (start, key) in [(48.0, 75), (49.0, 79), (50.0, 82)] {
                assert!(
                    song.notes.iter().any(|note| {
                        !note.percussion
                            && note.program == program
                            && (note.start - start).abs() < 1e-6
                            && note.key == key
                    }),
                    "missing B theme note {key} at {start} on program {program}"
                );
            }
        }
        // The notated Ab bar replaces the prose progression's missing bVI:
        // the bass lands on Ab at bar 6 (beat 15).
        assert!(song.notes.iter().any(|note| {
            note.program == 32 && (note.start - 15.0).abs() < 1e-6 && note.key % 12 == 8
        }));
        // Only the E-flat marketplace section has drums.
        assert!(
            song.notes
                .iter()
                .filter(|note| note.percussion)
                .all(|note| { note.start >= 48.0 && note.start < 96.0 })
        );
        // A'' reuses the A theme and ends on the written C5 cadence.
        let last_start = song.sections.last().unwrap().end - 3.0;
        assert!(song.notes.iter().any(|note| {
            note.program == 6
                && (note.start - last_start).abs() < 1e-6
                && note.key == 72
                && note.duration > 2.0
        }));

        // The melody-aware beds leave no minor-second overlaps.
        let notes: Vec<&Note> = song.notes.iter().filter(|note| !note.percussion).collect();
        for (index, left) in notes.iter().enumerate() {
            for right in notes.iter().skip(index + 1) {
                if right.start >= left.start + left.duration {
                    break;
                }
                if left.start >= right.start + right.duration || left.key == right.key {
                    continue;
                }
                let interval = (left.key as i32 - right.key as i32).rem_euclid(12);
                assert!(
                    interval != 1 && interval != 11,
                    "minor-second overlap at {}: {} vs {}",
                    left.start,
                    left.key,
                    right.key
                );
            }
        }
    }

    #[test]
    fn roman_progressions_select_the_expected_chords() {
        let text = "Roman Test is a theme in A minor at 100 bpm.
Section A: Verse (4 bars). Chords: i – iv – V7 – i.
Section B: Chorus (4 bars). Chords: bVI – bVII – i.";
        let description = crate::description::analyze(text);
        let first = &description.sections[0];
        let progression = choose_progression(first, &description, "A minor", "minor");
        assert_eq!(
            progression.iter().map(Chord::display).collect::<Vec<_>>(),
            vec!["Am", "Dm", "E7", "Am"]
        );
        let second = &description.sections[1];
        let progression = choose_progression(second, &description, "A minor", "minor");
        assert_eq!(
            progression.iter().map(Chord::display).collect::<Vec<_>>(),
            vec!["F", "G", "Am"]
        );
    }

    #[test]
    fn sections_can_modulate_to_a_new_key_and_progression() {
        let text = "Autumn Test is a 16-bar piece in E minor at 120 bpm in 4/4.
Chords: Em – B7/D# – Em – Am | D – G – C – B7.
Second: Cm – G7/B – Cm – Fm | Bb – Eb – Ab – G7.
Section A1: Primary Theme in E Minor (8 bars). Strings.
Section B1: Key Change to C Minor (8 bars). Strings.";
        let description = crate::description::analyze(text);
        assert_eq!(description.sections[0].key.as_deref(), Some("E minor"));
        assert_eq!(description.sections[1].key.as_deref(), Some("C minor"));

        let a = &description.sections[0];
        assert_eq!(
            choose_progression(a, &description, "E minor", "minor")
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["Em", "B7/D#", "Em", "Am", "D", "G", "C", "B7"]
        );
        let b = &description.sections[1];
        assert_eq!(
            choose_progression(b, &description, "C minor", "minor")
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["Cm", "G7/B", "Cm", "Fm", "Bb", "Eb", "Ab", "G7"]
        );
    }

    #[test]
    fn piano_solo_uses_the_secondary_progression() {
        let text = "Splendour is a waltz in G major at 120 bpm in 3/4.
Chords: G – D/F# – Em7 – Cadd9 | Am7 – D7sus4 – D7 – G.
Roman: I – V6 – vi7 – IVadd9 | ii7 – V7sus4 – V7 – I.
Bridge: Em – Bm/D – Cmaj7 – G/B | Am7 – D – G.
Bridge Roman: vi – iii6 – IVmaj7 – I6 | ii7 – V – I.
Section A: Harp Intro (8 bars). Harp and slow strings.
Section C: Piano Solo & Bell Interlude (8 bars). Piano, tubular bells and sci-fi pad.";
        let description = crate::description::analyze(text);
        assert_eq!(
            description.progressions.len(),
            2,
            "{:?}",
            description.progressions
        );
        let solo = description
            .sections
            .iter()
            .find(|section| section.name.contains("Piano Solo"))
            .unwrap();
        assert_eq!(
            choose_progression(solo, &description, "G major", "major")
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["Em", "Bm/D", "Cmaj7", "G/B", "Am7", "D", "G"]
        );
        let intro = &description.sections[0];
        assert_eq!(
            choose_progression(intro, &description, "G major", "major")
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["G", "D/F#", "Em7", "Cadd9", "Am7", "D7sus4", "D7", "G"]
        );
    }

    #[test]
    fn described_harmony_uses_modal_mixture_and_climax_resolution() {
        let text = "Modal Test is a piece in G dorian at 110 bpm.
Section A: Opening Cadenza (4 bars). Harp and celesta over Gm9 to Cmaj7/G, borrowing Ebmaj7.
Section B: Primary Theme (8 bars). Piano, ocarina and slow strings.
Section C: Rhythmic Bridge (4 bars). Celesta and choir.
Section D: Dark Climax (4 bars). French horns, timpani and choir.
Section E: Reprise (4 bars). Piano and guitar.";
        let description = crate::description::analyze(text);
        let theme = description
            .sections
            .iter()
            .find(|section| section.kind == SectionKind::Theme)
            .unwrap();
        assert_eq!(
            choose_progression(theme, &description, "G dorian", "dorian")
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["Gm9", "Cmaj7/G", "Gm9", "Ebmaj7"]
        );
        let bridge = description
            .sections
            .iter()
            .find(|section| section.kind == SectionKind::Bridge)
            .unwrap();
        assert_eq!(
            choose_progression(bridge, &description, "G dorian", "dorian")
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["Cmaj7/G", "Ebmaj7", "Gm9", "Cmaj7/G"]
        );
        let climax = description
            .sections
            .iter()
            .find(|section| section.kind == SectionKind::Climax)
            .unwrap();
        assert_eq!(
            choose_progression(climax, &description, "G dorian", "dorian")
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["Gm", "Eb", "Cm", "D7"]
        );
    }

    #[test]
    fn long_form_arrangement_is_deterministic() {
        let prompt = "Ashen Choir is a 16-bar theme in D minor at 90 bpm.
Section A: Verse (8 bars). Chords: i – iv – V7 – i. Piano, strings, choir and bass.
Section B: Chorus (8 bars). Chords: bVI – bVII – i – V7. French horns, timpani and choir.";
        let a = compose(options(prompt));
        let b = compose(options(prompt));
        assert_eq!(a.song.notes, b.song.notes);
        assert_eq!(a.song.sections, b.song.sections);
    }

    #[test]
    fn long_form_without_sections_uses_the_generic_layout() {
        let prompt = "D major theme with chords I – IV – V7 – vi and piano, strings, bass and flute at 100 bpm";
        let composed = compose(options(prompt));
        assert_eq!(composed.song.key, "D major");
        assert!(!composed.song.sections.is_empty());
        assert!(composed.song.notes.len() > 100);
    }

    #[test]
    fn rng_is_stable() {
        let mut a = Rng::new(7);
        let mut b = Rng::new(7);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }
}
