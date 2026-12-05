//! A deterministic prompt-to-song composer.
//!
//! This is intentionally a small, readable arranger, not a model. It turns a
//! text prompt into a mood, key, tempo and arrangement, then writes pad, bass,
//! arpeggio, melody and percussion parts over a diatonic progression. The MCP
//! tools let a connected assistant replace or refine any of those notes.

use serde::{Deserialize, Serialize};

use crate::song::{self, Note, Section, Song, TimeSignature};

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
        let text = prompt.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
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
            && (4..=128).contains(&value)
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

/// Compose a deterministic song from a text prompt.
pub fn compose(options: ComposeOptions) -> Composed {
    let prompt = options.prompt.trim().to_string();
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
        .clamp(4, 128);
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
    fn rng_is_stable() {
        let mut a = Rng::new(7);
        let mut b = Rng::new(7);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }
}
