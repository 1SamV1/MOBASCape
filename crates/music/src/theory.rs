//! Small, deterministic music-theory helpers for the composer.
//!
//! The engine needs to understand two kinds of harmony text:
//!
//! - chord symbols such as `Gm9`, `Cmaj7/G`, `E♭maj7` or `A7`;
//! - roman numerals such as `I – iv – V7 – vi`, including borrowed chords and
//!   secondary dominants (`V7/V`).
//!
//! Everything here converts those symbols to the same [`Chord`] type. The
//! arranger then works with pitch classes, chord tones and close voicings, so
//! the generated parts stay inside the requested harmony instead of guessing
//! from a fixed diatonic scale.

use serde::{Deserialize, Serialize};

/// The seven diatonic modes plus the common harmonic-minor variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Major,
    Minor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
    HarmonicMinor,
}

impl Mode {
    pub const ALL: [Self; 8] = [
        Self::Major,
        Self::Minor,
        Self::Dorian,
        Self::Phrygian,
        Self::Lydian,
        Self::Mixolydian,
        Self::Locrian,
        Self::HarmonicMinor,
    ];

    /// Parse a mode name. `natural minor` and `aeolian` both map to minor.
    pub fn parse(text: &str) -> Option<Self> {
        match text
            .trim()
            .to_ascii_lowercase()
            .replace(['-', '_'], " ")
            .as_str()
        {
            "" | "major" | "maj" | "ionian" => Some(Self::Major),
            "minor" | "min" | "aeolian" | "natural minor" => Some(Self::Minor),
            "dorian" => Some(Self::Dorian),
            "phrygian" => Some(Self::Phrygian),
            "lydian" => Some(Self::Lydian),
            "mixolydian" | "mixo" => Some(Self::Mixolydian),
            "locrian" => Some(Self::Locrian),
            "harmonic minor" | "harmonic" => Some(Self::HarmonicMinor),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Major => "major",
            Self::Minor => "minor",
            Self::Dorian => "dorian",
            Self::Phrygian => "phrygian",
            Self::Lydian => "lydian",
            Self::Mixolydian => "mixolydian",
            Self::Locrian => "locrian",
            Self::HarmonicMinor => "harmonic minor",
        }
    }

    /// Semitone offsets from the tonic.
    pub fn scale(self) -> &'static [i32] {
        match self {
            Self::Major => &[0, 2, 4, 5, 7, 9, 11],
            Self::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Self::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Self::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Self::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Self::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Self::Locrian => &[0, 1, 3, 5, 6, 8, 10],
            Self::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
        }
    }

    pub fn is_minor(self) -> bool {
        !matches!(self, Self::Major | Self::Lydian | Self::Mixolydian)
    }
}

/// The chord qualities the parser recognises. Intervals are semitones above
/// the root and may exceed an octave for ninths, elevenths and thirteenths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChordQuality {
    Major,
    Minor,
    Diminished,
    Augmented,
    Dominant7,
    Major7,
    Minor7,
    MinorMajor7,
    Dominant9,
    Major9,
    Minor9,
    Add9,
    MinorAdd9,
    Major6,
    Minor6,
    Sus2,
    Sus4,
    Dominant7Sus4,
    Diminished7,
    HalfDiminished7,
    Power,
    Dominant11,
    Minor11,
    Major11,
    Dominant13,
    Minor13,
    Major13,
    Dominant7Flat9,
    Dominant7Sharp9,
    Dominant7Flat5,
    Dominant7Sharp5,
}

impl ChordQuality {
    pub fn intervals(self) -> &'static [i32] {
        match self {
            Self::Major => &[0, 4, 7],
            Self::Minor => &[0, 3, 7],
            Self::Diminished => &[0, 3, 6],
            Self::Augmented => &[0, 4, 8],
            Self::Dominant7 => &[0, 4, 7, 10],
            Self::Major7 => &[0, 4, 7, 11],
            Self::Minor7 => &[0, 3, 7, 10],
            Self::MinorMajor7 => &[0, 3, 7, 11],
            Self::Dominant9 => &[0, 4, 7, 10, 14],
            Self::Major9 => &[0, 4, 7, 11, 14],
            Self::Minor9 => &[0, 3, 7, 10, 14],
            Self::Add9 => &[0, 4, 7, 14],
            Self::MinorAdd9 => &[0, 3, 7, 14],
            Self::Major6 => &[0, 4, 7, 9],
            Self::Minor6 => &[0, 3, 7, 9],
            Self::Sus2 => &[0, 2, 7],
            Self::Sus4 => &[0, 5, 7],
            Self::Dominant7Sus4 => &[0, 5, 7, 10],
            Self::Diminished7 => &[0, 3, 6, 9],
            Self::HalfDiminished7 => &[0, 3, 6, 10],
            Self::Power => &[0, 7],
            Self::Dominant11 => &[0, 4, 7, 10, 14, 17],
            Self::Minor11 => &[0, 3, 7, 10, 14, 17],
            Self::Major11 => &[0, 4, 7, 11, 14, 17],
            Self::Dominant13 => &[0, 4, 7, 10, 14, 17, 21],
            Self::Minor13 => &[0, 3, 7, 10, 14, 17, 21],
            Self::Major13 => &[0, 4, 7, 11, 14, 17, 21],
            Self::Dominant7Flat9 => &[0, 4, 7, 10, 13],
            Self::Dominant7Sharp9 => &[0, 4, 7, 10, 15],
            Self::Dominant7Flat5 => &[0, 4, 6, 10],
            Self::Dominant7Sharp5 => &[0, 4, 8, 10],
        }
    }

    pub fn suffix(self) -> &'static str {
        match self {
            Self::Major => "",
            Self::Minor => "m",
            Self::Diminished => "dim",
            Self::Augmented => "aug",
            Self::Dominant7 => "7",
            Self::Major7 => "maj7",
            Self::Minor7 => "m7",
            Self::MinorMajor7 => "mMaj7",
            Self::Dominant9 => "9",
            Self::Major9 => "maj9",
            Self::Minor9 => "m9",
            Self::Add9 => "add9",
            Self::MinorAdd9 => "m(add9)",
            Self::Major6 => "6",
            Self::Minor6 => "m6",
            Self::Sus2 => "sus2",
            Self::Sus4 => "sus4",
            Self::Dominant7Sus4 => "7sus4",
            Self::Diminished7 => "dim7",
            Self::HalfDiminished7 => "m7b5",
            Self::Power => "5",
            Self::Dominant11 => "11",
            Self::Minor11 => "m11",
            Self::Major11 => "maj11",
            Self::Dominant13 => "13",
            Self::Minor13 => "m13",
            Self::Major13 => "maj13",
            Self::Dominant7Flat9 => "7b9",
            Self::Dominant7Sharp9 => "7#9",
            Self::Dominant7Flat5 => "7b5",
            Self::Dominant7Sharp5 => "7#5",
        }
    }

    pub fn is_minor(self) -> bool {
        matches!(
            self,
            Self::Minor
                | Self::Minor7
                | Self::MinorMajor7
                | Self::Minor9
                | Self::Minor6
                | Self::Minor11
                | Self::Minor13
                | Self::Diminished
                | Self::Diminished7
                | Self::HalfDiminished7
        )
    }
}

/// A parsed chord. `bass` is a pitch class for slash chords such as `Cmaj7/G`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    pub root: i32,
    pub quality: ChordQuality,
    #[serde(default)]
    pub bass: Option<i32>,
    /// Original or generated display spelling, e.g. `E♭maj7` or `Gm9`.
    #[serde(default)]
    pub label: String,
}

impl Chord {
    pub fn new(root: i32, quality: ChordQuality) -> Self {
        let root = root.rem_euclid(12);
        Self {
            root,
            quality,
            bass: None,
            label: format!("{}{}", note_name(root), quality.suffix()),
        }
    }

    pub fn with_bass(mut self, bass: i32) -> Self {
        self.bass = Some(bass.rem_euclid(12));
        self.label = format!("{}/{}", self.label, note_name(bass));
        self
    }

    pub fn intervals(&self) -> &'static [i32] {
        self.quality.intervals()
    }

    /// Distinct pitch classes in the chord, in interval order.
    pub fn pitch_classes(&self) -> Vec<i32> {
        let mut out = Vec::with_capacity(self.intervals().len());
        for interval in self.intervals() {
            let pc = (self.root + interval).rem_euclid(12);
            if !out.contains(&pc) {
                out.push(pc);
            }
        }
        out
    }

    pub fn contains(&self, key: u8) -> bool {
        self.pitch_classes().contains(&((key % 12) as i32))
    }

    pub fn is_minor(&self) -> bool {
        self.quality.is_minor()
    }

    pub fn bass_pc(&self) -> i32 {
        self.bass.unwrap_or(self.root).rem_euclid(12)
    }

    /// Display label, falling back to a generated symbol.
    pub fn display(&self) -> String {
        if self.label.is_empty() {
            let mut label = format!("{}{}", note_name(self.root), self.quality.suffix());
            if let Some(bass) = self.bass {
                label.push('/');
                label.push_str(note_name(bass));
            }
            label
        } else {
            self.label.clone()
        }
    }

    /// A low bass note for this chord. `octave` follows MIDI convention:
    /// octave 2 starts at MIDI 36 (C2 = 36, C4 = 60).
    pub fn bass_pitch(&self, octave: i32) -> u8 {
        let pc = self.bass_pc();
        let mut pitch = 12 * (octave.clamp(0, 7) + 1) + pc;
        if pitch > 127 {
            pitch = 12 * 6 + pc;
        }
        pitch.clamp(0, 127) as u8
    }

    /// Close voicing with roughly `count` notes near `center`. Every chord tone
    /// gets a chance to appear, so extended chords keep their colour.
    pub fn voicing(&self, center: i32, count: usize) -> Vec<u8> {
        self.voicing_near(center, count, &[])
    }

    /// Choose a voicing close to `previous`, for smooth voice leading between
    /// chords. An empty `previous` is the same as [`Self::voicing`].
    pub fn voicing_near(&self, center: i32, count: usize, previous: &[u8]) -> Vec<u8> {
        let count = count.max(1);
        let pcs = self.pitch_classes();
        if pcs.is_empty() {
            return Vec::new();
        }
        if count == 1 {
            let best = pcs
                .iter()
                .map(|pc| nearest_pitch_for_pc(*pc, center))
                .min_by_key(|pitch| ((*pitch as i32) - center).abs())
                .unwrap_or(60);
            return vec![best];
        }

        let mut candidates: Vec<u8> = (center - 15..=center + 15)
            .filter(|pitch| (24..=108).contains(pitch))
            .filter(|pitch| pcs.contains(&(*pitch % 12)))
            .map(|pitch| pitch as u8)
            .collect();
        if candidates.len() < count {
            candidates = (24..=108)
                .filter(|pitch| pcs.contains(&(*pitch % 12)))
                .map(|pitch| pitch as u8)
                .collect();
        }
        if candidates.len() < count {
            return self.fallback_voicing(center, count);
        }

        let mut indices: Vec<usize> = (0..count).collect();
        let mut best: Option<(i32, Vec<u8>)> = None;
        loop {
            let pitches: Vec<u8> = indices.iter().map(|&index| candidates[index]).collect();
            if let Some(score) = voicing_score(self, &pitches, center, previous) {
                if best
                    .as_ref()
                    .is_none_or(|(best_score, _)| score > *best_score)
                {
                    best = Some((score, pitches));
                }
            }
            if !next_combination(&mut indices, candidates.len()) {
                break;
            }
        }

        if let Some((_, mut pitches)) = best {
            pitches.sort();
            pitches
        } else {
            self.fallback_voicing(center, count)
        }
    }

    /// A safe upper-octave extension of the current voicing. One note from
    /// each semitone pair is omitted in the upper octave, so arpeggios and
    /// melodies can use two octaves without creating minor ninths against
    /// the sustained beds.
    pub fn safe_upper_octave(&self, center: i32) -> Vec<u8> {
        self.safe_upper_from(&self.voicing(center, 4))
    }

    /// Safe upper-octave extension of an already chosen voicing. This is used
    /// when the beds have been voice-led to an inversion different from
    /// [`Self::voicing`].
    pub fn safe_upper_from(&self, base: &[u8]) -> Vec<u8> {
        if base.is_empty() {
            return Vec::new();
        }
        let pcs: Vec<i32> = base.iter().map(|pitch| (*pitch % 12) as i32).collect();
        let mut omit = Vec::new();
        for (index, pc) in pcs.iter().enumerate() {
            for other in &pcs[index + 1..] {
                let distance = (pc - other).rem_euclid(12);
                if distance == 1 || distance == 11 {
                    let (low, _high) = if self.function_rank(*pc) <= self.function_rank(*other) {
                        (*pc, *other)
                    } else {
                        (*other, *pc)
                    };
                    omit.push(low);
                }
            }
        }
        base.iter()
            .filter(|pitch| !omit.contains(&((**pitch % 12) as i32)))
            .map(|pitch| (pitch + 12).min(120))
            .collect()
    }

    fn function_rank(&self, pc: i32) -> i32 {
        let pc = pc.rem_euclid(12);
        let intervals = self.intervals();
        let has = |interval: i32| (self.root + interval).rem_euclid(12) == pc;
        if intervals.iter().any(|interval| *interval >= 14)
            && intervals
                .iter()
                .filter(|interval| **interval >= 14)
                .any(|interval| (self.root + interval).rem_euclid(12) == pc)
        {
            return 4;
        }
        if intervals.len() >= 4 && (self.root + intervals[3]).rem_euclid(12) == pc {
            return 3;
        }
        if has(7) {
            return 2;
        }
        if has(intervals.get(1).copied().unwrap_or(4)) {
            return 1;
        }
        0
    }

    fn fallback_voicing(&self, center: i32, count: usize) -> Vec<u8> {
        let pcs = self.pitch_classes();
        let mut nearest = Vec::with_capacity(pcs.len());
        for pc in &pcs {
            nearest.push(nearest_pitch_for_pc(*pc, center));
        }
        nearest.sort_by_key(|pitch| ((*pitch as i32) - center).abs());
        nearest.truncate(count.min(nearest.len()));
        let mut index = 0;
        while nearest.len() < count && !nearest.is_empty() {
            let pitch = nearest[index % nearest.len()];
            let doubled = if pitch <= 96 { pitch + 12 } else { pitch - 12 };
            nearest.push(doubled);
            index += 1;
        }
        nearest.sort();
        nearest
    }

    /// Every chord tone in a MIDI range, ascending.
    pub fn tones_between(&self, low: u8, high: u8) -> Vec<u8> {
        let pcs = self.pitch_classes();
        (low..=high)
            .filter(|pitch| pcs.contains(&((*pitch % 12) as i32)))
            .collect()
    }

    /// Parse a concrete chord symbol. This deliberately rejects unknown
    /// suffixes so prose such as "Guitar" cannot become a chord.
    pub fn parse(text: &str) -> Option<Self> {
        let text = clean_symbol(text);
        if text.is_empty() {
            return None;
        }
        let (before, after) = split_slash(&text);
        let first_is_upper = text
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_uppercase());
        let (root, consumed) = parse_note_prefix(&before)?;
        let suffix = before[consumed..].trim();
        let quality = quality_from_text(suffix)?;
        let bass = after.as_deref().and_then(parse_note_exact);
        if !first_is_upper && suffix.is_empty() && bass.is_none() {
            // A lowercase bare letter in prose ("a", "b") is not a chord.
            return None;
        }
        let mut chord = Self {
            root,
            quality,
            bass,
            label: text.clone(),
        };
        if let Some(bass) = bass {
            chord.bass = Some(bass);
        }
        Some(chord)
    }

    /// Parse a roman numeral in a key, e.g. `iv` in D major becomes G minor,
    /// `V7/V` becomes the secondary dominant of V, and `bVI` is the flattened
    /// submediant. Case controls the default quality; explicit suffixes win.
    pub fn from_roman(text: &str, key: &str) -> Option<Self> {
        let text = clean_symbol(text);
        if text.is_empty() {
            return None;
        }
        let (before, after) = split_slash(&text);
        let (tonic, mode) = parse_key(key).unwrap_or((0, Mode::Major));

        let mut rest = before.as_str();
        let mut accidental = 0;
        loop {
            if let Some(stripped) = rest.strip_prefix(['b', '♭']) {
                accidental -= 1;
                rest = stripped;
            } else if let Some(stripped) = rest.strip_prefix(['#', '♯']) {
                accidental += 1;
                rest = stripped;
            } else {
                break;
            }
        }

        let numeral_end = rest
            .char_indices()
            .take_while(|(_, ch)| matches!(ch, 'I' | 'V' | 'i' | 'v'))
            .map(|(index, ch)| index + ch.len_utf8())
            .last()?;
        let numeral = &rest[..numeral_end];
        let suffix = rest[numeral_end..].trim();
        let degree = roman_degree(numeral)?;
        let lowercase = numeral
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_lowercase());

        // Plain numerals follow the key's mode (VI in A minor is F).
        // Accidentals are measured from the major scale, so bVI in A minor
        // also means F rather than a doubly flattened E, and bVII means G.
        let scale = if accidental == 0 {
            mode.scale()
        } else {
            Mode::Major.scale()
        };
        let scale_index = (degree - 1).rem_euclid(7) as usize;
        let root = (tonic + scale[scale_index] + accidental).rem_euclid(12);

        let (quality, inversion) = if suffix == "6" || suffix == "64" {
            let quality = if lowercase {
                ChordQuality::Minor
            } else {
                ChordQuality::Major
            };
            (quality, Some(suffix))
        } else if matches!(suffix, "65" | "43" | "42") {
            let quality = if lowercase {
                ChordQuality::Minor7
            } else {
                ChordQuality::Dominant7
            };
            (quality, Some(suffix))
        } else if suffix.is_empty() {
            let quality = if lowercase {
                ChordQuality::Minor
            } else {
                ChordQuality::Major
            };
            (quality, None)
        } else {
            let quality = match suffix {
                "7" if lowercase => ChordQuality::Minor7,
                "9" if lowercase => ChordQuality::Minor9,
                "11" if lowercase => ChordQuality::Minor11,
                "13" if lowercase => ChordQuality::Minor13,
                "maj7" | "M7" => ChordQuality::Major7,
                "maj9" | "M9" => ChordQuality::Major9,
                "maj11" | "M11" => ChordQuality::Major11,
                "maj13" | "M13" => ChordQuality::Major13,
                _ => quality_from_text(suffix)?,
            };
            (quality, None)
        };

        let mut chord = Self {
            root,
            quality,
            bass: None,
            label: String::new(),
        };

        if let Some(inversion) = inversion {
            let intervals = chord.intervals();
            let index = match inversion {
                "6" | "65" => 1,
                "64" | "43" => 2,
                "42" => 3,
                _ => 0,
            };
            if let Some(interval) = intervals.get(index) {
                chord.bass = Some((root + interval).rem_euclid(12));
            }
        } else if let Some(slash) = after {
            if let Some(note) = parse_note_exact(&slash) {
                chord.bass = Some(note);
            } else {
                // Secondary dominant: V/V, V7/ii, and so on. The target is a
                // chord; its dominant is a fifth above the target root.
                let target = Self::from_roman(&slash, key)?;
                chord.root = (target.root + 7).rem_euclid(12);
                chord.quality = ChordQuality::Dominant7;
                chord.bass = None;
            }
        }

        chord.label = chord_symbol(&chord);
        Some(chord)
    }

    /// Parse either a concrete symbol or a roman numeral.
    pub fn parse_with_key(text: &str, key: &str) -> Option<Self> {
        Self::parse(text).or_else(|| Self::from_roman(text, key))
    }

    /// The nearest chord tone to `pitch`, inside `low..=high`. Used to keep
    /// strong-beat melody notes consonant when a repeated motif passes over a
    /// borrowed chord.
    pub fn snap(&self, pitch: u8, low: u8, high: u8) -> u8 {
        let pcs = self.pitch_classes();
        if pcs.contains(&((pitch % 12) as i32)) {
            return pitch;
        }
        let mut best = pitch;
        let mut best_distance = i32::MAX;
        for candidate in low..=high {
            if !pcs.contains(&((candidate % 12) as i32)) {
                continue;
            }
            let distance = (candidate as i32 - pitch as i32).abs();
            if distance < best_distance {
                best = candidate;
                best_distance = distance;
            }
        }
        best
    }
}

/// Parse a key string such as `"G dorian"`, `"D major"`, `"F# minor"` or
/// `"Bb harmonic minor"`. The mode defaults to major.
pub fn parse_key(text: &str) -> Option<(i32, Mode)> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let root = parse_note_exact(words.first().copied()?)?;
    let rest = words[1..].join(" ");
    let mode = if rest.is_empty() {
        Mode::Major
    } else {
        Mode::parse(&rest)?
    };
    Some((root, mode))
}

/// Build a key label using conventional flat/sharp spellings.
pub fn key_name(root: i32, mode: Mode) -> String {
    format!("{} {}", note_name(root.rem_euclid(12)), mode.name())
}

/// Parse a note name with optional accidentals. Accepts ASCII `b`/`#` and the
/// Unicode `♭`/`♯` used in many song descriptions.
pub fn parse_note_exact(text: &str) -> Option<i32> {
    let text = text.trim().trim_matches(|ch: char| {
        !ch.is_ascii_alphabetic() && ch != '#' && ch != 'b' && ch != '♯' && ch != '♭'
    });
    if text.is_empty() {
        return None;
    }
    parse_note_prefix(text).and_then(|(note, consumed)| {
        if consumed == text.len() {
            Some(note)
        } else {
            None
        }
    })
}

/// Parse a note prefix and return the pitch class plus the bytes consumed.
pub fn parse_note_prefix(text: &str) -> Option<(i32, usize)> {
    let mut chars = text.char_indices();
    let (_, first) = chars.next()?;
    let mut value: i32 = match first.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut consumed = first.len_utf8();
    for (index, ch) in chars {
        match ch {
            '#' | '♯' => {
                value += 1;
                consumed = index + ch.len_utf8();
            }
            'b' | '♭' => {
                value -= 1;
                consumed = index + ch.len_utf8();
            }
            _ => break,
        }
    }
    Some((value.rem_euclid(12), consumed))
}

const SHARP_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
const FLAT_NAMES: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
];

/// Display a pitch class. Flats are preferred for black keys, which keeps
/// borrowed chords such as `E♭maj7` readable.
pub fn note_name(pitch_class: i32) -> &'static str {
    let pc = pitch_class.rem_euclid(12) as usize;
    match pc {
        1 | 3 | 6 | 8 | 10 => FLAT_NAMES[pc],
        _ => SHARP_NAMES[pc],
    }
}

fn chord_symbol(chord: &Chord) -> String {
    let mut label = format!("{}{}", note_name(chord.root), chord.quality.suffix());
    if let Some(bass) = chord.bass {
        label.push('/');
        label.push_str(note_name(bass));
    }
    label
}

fn voicing_score(chord: &Chord, pitches: &[u8], center: i32, previous: &[u8]) -> Option<i32> {
    let mut sorted = pitches.to_vec();
    sorted.sort();
    if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
        return None;
    }
    // A minor second or minor ninth inside a sustained chord voicing is the
    // main source of accidental harshness. Reject semitone-class intervals of
    // 1 or 13 semitones. A major seventh (11 semitones) is allowed because it
    // is the correct spacing for a major-seventh chord; the root must sit
    // below the seventh, not an octave above it.
    if sorted.windows(2).any(|pair| pair[1] - pair[0] == 1) {
        return None;
    }
    for (index, low) in sorted.iter().enumerate() {
        for high in &sorted[index + 1..] {
            let distance = *high as i32 - *low as i32;
            if distance % 12 == 1 && distance != 11 {
                return None;
            }
        }
    }

    let pcs: Vec<i32> = sorted.iter().map(|pitch| (*pitch % 12) as i32).collect();
    let root = chord.root;
    let third = chord
        .intervals()
        .get(1)
        .map(|interval| (chord.root + interval).rem_euclid(12))
        .unwrap_or((chord.root + 4).rem_euclid(12));
    let seventh = chord
        .intervals()
        .get(3)
        .map(|interval| (chord.root + interval).rem_euclid(12));
    let extension_pcs: Vec<i32> = chord
        .intervals()
        .iter()
        .filter(|interval| **interval >= 14)
        .map(|interval| (chord.root + interval).rem_euclid(12))
        .collect();

    let has_extension = chord.intervals().iter().any(|interval| *interval >= 14);
    let mut score = 0;
    if pcs.contains(&root) {
        // Extended chords sound clearer rootless in the upper voices: the
        // bass supplies the root, while the upper structure keeps the 9th
        // without putting the root a minor ninth away from it.
        score += if has_extension { 10 } else { 40 };
    }
    if pcs.contains(&third) {
        score += 25;
    }
    if let Some(seventh) = seventh
        && pcs.contains(&seventh)
    {
        score += 15;
    }
    if extension_pcs.iter().any(|pc| pcs.contains(pc)) {
        score += if has_extension { 55 } else { 10 };
    } else if has_extension {
        // Keep the colour tone (9th/11th/13th) in extended chords. The bass
        // supplies the root, so a rootless or fifth-less upper voicing is
        // preferable to losing the extension.
        return None;
    }

    let mean = sorted.iter().map(|pitch| *pitch as i32).sum::<i32>() / sorted.len() as i32;
    score -= (mean - center).abs() * 2;
    let span = *sorted.last().unwrap_or(&60) as i32 - *sorted.first().unwrap_or(&60) as i32;
    score -= (span - 12).abs();
    for pair in sorted.windows(2) {
        let gap = pair[1] - pair[0];
        if gap > 9 {
            score -= (gap - 9) as i32 * 3;
        }
    }
    let unique = pcs
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    score -= (pcs.len() - unique.len()) as i32 * 8;

    if !previous.is_empty() {
        let count = sorted.len().min(previous.len());
        let mut movement = 0;
        for index in 0..count {
            movement += (sorted[index] as i32 - previous[index] as i32).abs();
        }
        score -= movement * 3;
        let previous_pcs: std::collections::BTreeSet<i32> =
            previous.iter().map(|pitch| (*pitch % 12) as i32).collect();
        score += pcs.iter().filter(|pc| previous_pcs.contains(pc)).count() as i32 * 12;
    }
    Some(score)
}

fn next_combination(indices: &mut [usize], n: usize) -> bool {
    let k = indices.len();
    for position in (0..k).rev() {
        if indices[position] < n - k + position {
            indices[position] += 1;
            for next in position + 1..k {
                indices[next] = indices[next - 1] + 1;
            }
            return true;
        }
    }
    false
}

fn nearest_pitch_for_pc(pc: i32, center: i32) -> u8 {
    let mut best = 0u8;
    let mut best_distance = i32::MAX;
    for octave in 0..=9 {
        let pitch = 12 * (octave + 1) + pc;
        if !(0..=127).contains(&pitch) {
            continue;
        }
        let distance = (pitch - center).abs();
        if distance < best_distance {
            best = pitch as u8;
            best_distance = distance;
        }
    }
    best
}

fn clean_symbol(text: &str) -> String {
    text.trim()
        .trim_matches(|ch: char| {
            matches!(
                ch,
                '"' | '\'' | '(' | ')' | '[' | ']' | ',' | ';' | ':' | '.' | '•' | '·'
            )
        })
        .replace('\u{266d}', "b")
        .replace('\u{266f}', "#")
        .replace('\u{0394}', "maj")
        .replace('\u{00b0}', "dim")
        .replace("\u{00f8}7", "m7b5")
        .replace('\u{00f8}', "m7b5")
}

fn split_slash(text: &str) -> (String, Option<String>) {
    match text.split_once('/') {
        Some((before, after)) => (
            before.trim().to_string(),
            Some(after.trim().to_string()).filter(|part| !part.is_empty()),
        ),
        None => (text.to_string(), None),
    }
}

fn quality_from_text(text: &str) -> Option<ChordQuality> {
    let text = text
        .trim()
        .replace(['(', ')', ' '], "")
        .replace('\u{266d}', "b")
        .replace('\u{266f}', "#")
        .replace('\u{0394}', "maj")
        .replace('\u{00b0}', "dim")
        .replace("\u{00f8}7", "m7b5")
        .replace('\u{00f8}', "m7b5");
    Some(match text.as_str() {
        "" | "M" | "maj" => ChordQuality::Major,
        "m" | "min" | "-" => ChordQuality::Minor,
        "dim" | "o" => ChordQuality::Diminished,
        "aug" | "+" => ChordQuality::Augmented,
        "7" => ChordQuality::Dominant7,
        "maj7" | "M7" => ChordQuality::Major7,
        "m7" | "min7" | "-7" => ChordQuality::Minor7,
        "mMaj7" | "mmaj7" | "minmaj7" | "mM7" | "m(maj7)" => ChordQuality::MinorMajor7,
        "9" => ChordQuality::Dominant9,
        "maj9" | "M9" => ChordQuality::Major9,
        "m9" | "min9" | "-9" => ChordQuality::Minor9,
        "add9" | "add2" => ChordQuality::Add9,
        "madd9" | "minadd9" | "madd2" => ChordQuality::MinorAdd9,
        "6" => ChordQuality::Major6,
        "m6" | "min6" => ChordQuality::Minor6,
        "sus2" => ChordQuality::Sus2,
        "sus" | "sus4" => ChordQuality::Sus4,
        "7sus" | "7sus4" => ChordQuality::Dominant7Sus4,
        "dim7" | "o7" => ChordQuality::Diminished7,
        "m7b5" | "min7b5" | "half-dim7" | "halfdim7" => ChordQuality::HalfDiminished7,
        "5" => ChordQuality::Power,
        "11" => ChordQuality::Dominant11,
        "m11" | "min11" | "-11" => ChordQuality::Minor11,
        "maj11" | "M11" => ChordQuality::Major11,
        "13" => ChordQuality::Dominant13,
        "m13" | "min13" | "-13" => ChordQuality::Minor13,
        "maj13" | "M13" => ChordQuality::Major13,
        "7b9" => ChordQuality::Dominant7Flat9,
        "7#9" | "7+9" => ChordQuality::Dominant7Sharp9,
        "7b5" => ChordQuality::Dominant7Flat5,
        "7#5" | "7+5" | "aug7" => ChordQuality::Dominant7Sharp5,
        _ => return None,
    })
}

fn roman_degree(text: &str) -> Option<i32> {
    match text.to_ascii_uppercase().as_str() {
        "I" => Some(1),
        "II" => Some(2),
        "III" => Some(3),
        "IV" => Some(4),
        "V" => Some(5),
        "VI" => Some(6),
        "VII" => Some(7),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chord_symbols_parse_common_extensions() {
        let gm9 = Chord::parse("Gm9").unwrap();
        assert_eq!(gm9.root, 7);
        assert_eq!(gm9.quality, ChordQuality::Minor9);
        assert_eq!(gm9.pitch_classes(), vec![7, 10, 2, 5, 9]);

        let cmaj7 = Chord::parse("Cmaj7/G").unwrap();
        assert_eq!(cmaj7.root, 0);
        assert_eq!(cmaj7.quality, ChordQuality::Major7);
        assert_eq!(cmaj7.bass, Some(7));
        assert_eq!(cmaj7.pitch_classes(), vec![0, 4, 7, 11]);

        let ebmaj7 = Chord::parse("E♭maj7").unwrap();
        assert_eq!(ebmaj7.root, 3);
        assert_eq!(ebmaj7.quality, ChordQuality::Major7);

        let a7 = Chord::parse("A7").unwrap();
        assert_eq!(a7.pitch_classes(), vec![9, 1, 4, 7]);

        let em_add9 = Chord::parse("Em(add9)/E").unwrap();
        assert_eq!(em_add9.quality, ChordQuality::MinorAdd9);
        assert_eq!(em_add9.bass, Some(4));
        assert_eq!(em_add9.pitch_classes(), vec![4, 7, 11, 6]);
    }

    #[test]
    fn chord_parser_rejects_prose() {
        assert!(Chord::parse("Guitar").is_none());
        assert!(Chord::parse("the").is_none());
        assert!(Chord::parse("runs").is_none());
        assert!(Chord::parse("a").is_none());
        assert!(Chord::parse("b").is_none());
        assert!(Chord::parse("gm9").is_some());
    }

    #[test]
    fn roman_numerals_follow_the_key_and_borrow_accidentals() {
        let i = Chord::from_roman("I", "D major").unwrap();
        assert_eq!((i.root, i.quality), (2, ChordQuality::Major));

        let iv = Chord::from_roman("iv", "D major").unwrap();
        assert_eq!((iv.root, iv.quality), (7, ChordQuality::Minor));

        let v7 = Chord::from_roman("V7", "D major").unwrap();
        assert_eq!((v7.root, v7.quality), (9, ChordQuality::Dominant7));

        let flat_six = Chord::from_roman("bVI", "D major").unwrap();
        assert_eq!((flat_six.root, flat_six.quality), (10, ChordQuality::Major));

        let dorian_four = Chord::from_roman("IV", "G dorian").unwrap();
        assert_eq!(
            (dorian_four.root, dorian_four.quality),
            (0, ChordQuality::Major)
        );

        let dorian_flat_six = Chord::from_roman("bVImaj7", "G dorian").unwrap();
        assert_eq!(
            (dorian_flat_six.root, dorian_flat_six.quality),
            (3, ChordQuality::Major7)
        );

        let minor_flat_six = Chord::from_roman("bVI", "A minor").unwrap();
        assert_eq!(
            (minor_flat_six.root, minor_flat_six.quality),
            (5, ChordQuality::Major)
        );
        let minor_flat_seven = Chord::from_roman("bVII", "A minor").unwrap();
        assert_eq!(
            (minor_flat_seven.root, minor_flat_seven.quality),
            (7, ChordQuality::Major)
        );
    }

    #[test]
    fn lowercase_roman_numerals_with_extensions_stay_minor() {
        let i9 = Chord::from_roman("i9", "G dorian").unwrap();
        assert_eq!((i9.root, i9.quality), (7, ChordQuality::Minor9));
        let iv7 = Chord::from_roman("iv7", "D major").unwrap();
        assert_eq!((iv7.root, iv7.quality), (7, ChordQuality::Minor7));
        let v7 = Chord::from_roman("V7/V", "D major").unwrap();
        assert_eq!((v7.root, v7.quality), (4, ChordQuality::Dominant7));
    }

    #[test]
    fn secondary_dominants_resolve_to_the_target() {
        let e7 = Chord::from_roman("V7/V", "D major").unwrap();
        assert_eq!((e7.root, e7.quality), (4, ChordQuality::Dominant7));

        let b7 = Chord::from_roman("V7/ii", "D major").unwrap();
        assert_eq!((b7.root, b7.quality), (11, ChordQuality::Dominant7));
    }

    #[test]
    fn roman_inversions_set_the_bass() {
        let first = Chord::from_roman("I6", "D major").unwrap();
        assert_eq!(first.bass, Some(6));
        let second = Chord::from_roman("I64", "D major").unwrap();
        assert_eq!(second.bass, Some(9));
        let v65 = Chord::from_roman("V65", "E minor").unwrap();
        assert_eq!(
            (v65.root, v65.quality, v65.bass),
            (11, ChordQuality::Dominant7, Some(3))
        );
    }

    #[test]
    fn voicings_stay_near_the_requested_centre() {
        let chord = Chord::parse("Gm9").unwrap();
        let voicing = chord.voicing(64, 4);
        assert_eq!(voicing.len(), 4);
        assert!(voicing.iter().all(|pitch| *pitch >= 48 && *pitch <= 84));
        assert!(voicing.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn sustained_voicings_avoid_minor_seconds() {
        for symbol in ["Gm9", "Cmaj7", "Cmaj7/G", "Ebmaj7", "D7", "Am", "F"] {
            let chord = Chord::parse(symbol).unwrap();
            let voicing = chord.voicing(60, 4);
            assert_eq!(voicing.len(), 4, "{symbol}");
            assert!(
                voicing.windows(2).all(|pair| pair[1] - pair[0] > 1),
                "{symbol}: {voicing:?}"
            );
            for (index, low) in voicing.iter().enumerate() {
                for high in &voicing[index + 1..] {
                    let distance = *high as i32 - *low as i32;
                    assert!(
                        distance % 12 != 1 || distance == 11,
                        "{symbol}: minor ninth {low}->{high} in {voicing:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn upper_octave_extension_avoids_minor_ninths() {
        for symbol in ["Gm9", "Cmaj7", "Cmaj7/G", "Ebmaj7", "D7", "Am", "F"] {
            let chord = Chord::parse(symbol).unwrap();
            let base = chord.voicing(60, 4);
            let upper = chord.safe_upper_octave(60);
            let mut all = base.clone();
            all.extend(upper);
            all.sort();
            for (index, low) in all.iter().enumerate() {
                for high in &all[index + 1..] {
                    let distance = *high as i32 - *low as i32;
                    assert!(
                        distance % 12 != 1 || distance == 11,
                        "{symbol}: {low}->{high} in {all:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn voicing_near_prefers_smooth_voice_leading() {
        let a = Chord::parse("Gm9").unwrap().voicing(60, 4);
        let b = Chord::parse("Cmaj7/G").unwrap().voicing_near(60, 4, &a);
        let c = Chord::parse("Cmaj7/G").unwrap().voicing(60, 4);
        let movement = |x: &[u8], y: &[u8]| {
            x.iter()
                .zip(y)
                .map(|(left, right)| (*left as i32 - *right as i32).abs())
                .sum::<i32>()
        };
        assert!(
            movement(&a, &b) <= movement(&a, &c),
            "{a:?} -> {b:?} vs {c:?}"
        );
    }

    #[test]
    fn snapping_uses_chord_tones() {
        let chord = Chord::parse("Gm9").unwrap();
        let snapped = chord.snap(60, 48, 84);
        assert!(chord.contains(snapped));
        assert!((snapped as i32 - 60).abs() <= 2);
    }

    #[test]
    fn key_names_round_trip() {
        assert_eq!(parse_key("G dorian"), Some((7, Mode::Dorian)));
        assert_eq!(parse_key("F# minor"), Some((6, Mode::Minor)));
        assert_eq!(
            parse_key("Bb harmonic minor"),
            Some((10, Mode::HarmonicMinor))
        );
        assert_eq!(key_name(3, Mode::Major), "Eb major");
    }
}
