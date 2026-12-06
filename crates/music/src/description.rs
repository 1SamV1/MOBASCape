//! Long-form song description analysis.
//!
//! A prompt may be a single line ("mysterious crypt in A minor, 24 bars") or a
//! full programme note with a title, tempo, key, seven labelled sections,
//! timings, chord progressions and an orchestration table. This module turns
//! that prose into structured data the arranger can use:
//!
//! - title, tempo, key, time signature, loop flag;
//! - sections with bar counts, clock ranges, energy and structural kind;
//! - chord progressions written as symbols (`Gm9`, `Cmaj7/G`) or roman
//!   numerals (`I – iv – V7 – vi`);
//! - the General MIDI instruments named in the text.
//!
//! The parser is deliberately conservative. It prefers sequences that look
//! like harmony lines over isolated note letters in prose, so an arch-form
//! label such as `A – B – C – D – C' – B' – A'` is not mistaken for a chord
//! progression.

use serde::{Deserialize, Serialize};

use crate::song::TimeSignature;
use crate::theory::{self, Chord, Mode};

/// Structural role used by the arranger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SectionKind {
    Cadenza,
    Exposition,
    Theme,
    Bridge,
    Climax,
    Reprise,
    Intro,
    Verse,
    Chorus,
    Turnaround,
    Outro,
    Unknown,
}

impl SectionKind {
    pub fn base_energy(self) -> f32 {
        match self {
            Self::Cadenza => 0.28,
            Self::Exposition => 0.55,
            Self::Theme => 0.72,
            Self::Bridge => 0.62,
            Self::Climax => 0.95,
            Self::Reprise => 0.62,
            Self::Intro => 0.45,
            Self::Verse => 0.65,
            Self::Chorus => 0.80,
            Self::Turnaround => 0.50,
            Self::Outro => 0.35,
            Self::Unknown => 0.60,
        }
    }

    pub fn is_cadenza(self) -> bool {
        matches!(self, Self::Cadenza)
    }

    pub fn is_climax(self) -> bool {
        matches!(self, Self::Climax)
    }
}

/// Coarse role used by the arranger. The MIDI program still carries the exact
/// timbre; the role decides whether the instrument plays melody, harmony,
/// arpeggios, bass, pads or percussion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstrumentRole {
    Lead,
    Harmony,
    Arp,
    Bass,
    Pad,
    Choir,
    Percussion,
    Timpani,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instrument {
    pub name: String,
    pub program: u8,
    pub role: InstrumentRole,
    /// GM percussion key for a single percussion sound. `None` for melodic
    /// instruments. A value of `0` marks a full drum kit.
    #[serde(default)]
    pub percussion: Option<u8>,
}

impl Instrument {
    pub fn melodic(name: &str, program: u8, role: InstrumentRole) -> Self {
        Self {
            name: name.into(),
            program,
            role,
            percussion: None,
        }
    }

    pub fn percussion(name: &str, key: u8) -> Self {
        Self {
            name: name.into(),
            program: 0,
            role: InstrumentRole::Percussion,
            percussion: Some(key),
        }
    }

    pub fn is_percussion(&self) -> bool {
        self.role == InstrumentRole::Percussion
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DescribedSection {
    /// Short label such as `A`, `B`, `C'` or `Intro`.
    pub label: String,
    /// Human-readable section name, e.g. `Opening Cadenza`.
    pub name: String,
    pub kind: SectionKind,
    pub text: String,
    /// Key for this section when the piece modulates. `None` inherits the
    /// previous section or the global key.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub start_seconds: Option<f64>,
    #[serde(default)]
    pub end_seconds: Option<f64>,
    /// A bar count written in the section header.
    #[serde(default)]
    pub stated_bars: Option<u32>,
    /// Final bar count chosen after comparing the header with its clock range.
    pub bars: u32,
    /// Chords explicitly written for this section.
    #[serde(default)]
    pub chords: Vec<Chord>,
    /// Instruments named in this section. Empty means "use the global palette".
    #[serde(default)]
    pub instruments: Vec<Instrument>,
    pub energy: f32,
    #[serde(default)]
    pub no_percussion: bool,
    #[serde(default)]
    pub no_strings: bool,
}

impl DescribedSection {
    pub fn title(&self) -> String {
        if self.name.is_empty() || self.name.eq_ignore_ascii_case(&self.label) {
            self.label.clone()
        } else {
            format!("{} - {}", self.label, self.name)
        }
    }
}

/// A planned key change, e.g. E minor -> C minor -> E minor for the loop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Modulation {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub return_to: Option<String>,
    #[serde(default)]
    pub halfway: bool,
    #[serde(default)]
    pub reason: String,
}

impl Modulation {
    pub fn summary(&self) -> String {
        let mut out = format!("{} -> {}", self.from, self.to);
        if let Some(return_to) = &self.return_to {
            out.push_str(&format!(" -> {return_to}"));
        }
        out
    }
}

/// One note from a letter-notation theme, in quarter-note beats relative to
/// the start of its phrase.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotatedNote {
    pub start: f64,
    pub duration: f64,
    /// MIDI key number.
    pub key: u8,
}

/// A theme transcribed in the programme note, such as Baroque's A and B
/// themes. `start` values in `notes` are relative to the phrase, and `chords`
/// follows the bar labels written on the notation lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotatedTheme {
    /// Normalised section label, e.g. `A` for `A`, `A'` and `A''`.
    pub section: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub bars: u32,
    #[serde(default)]
    pub notes: Vec<NotatedNote>,
    /// One chord per bar where the transcription names one.
    #[serde(default)]
    pub chords: Vec<Chord>,
}

impl NotatedTheme {
    /// Section labels are matched without primes so a reprise can reuse the
    /// exposition theme.
    pub fn label_key(label: &str) -> String {
        label
            .trim()
            .trim_end_matches(['\'', '’', '′'])
            .trim()
            .to_ascii_uppercase()
    }
}

/// Everything the description parser could understand.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Description {
    pub title: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub time_signature: TimeSignature,
    pub duration_seconds: Option<f64>,
    /// Explicit bar count when there are no labelled sections.
    #[serde(default)]
    pub bars: Option<u32>,
    #[serde(default)]
    pub modulation: Option<Modulation>,
    /// Themes written out in letter notation, if any.
    #[serde(default)]
    pub themes: Vec<NotatedTheme>,
    pub sections: Vec<DescribedSection>,
    /// Strongest progression found anywhere in the text.
    pub chords: Vec<Chord>,
    /// Every progression-like chord sequence found, longest/highest scoring
    /// first. The arranger uses this as a vocabulary for modal mixture.
    pub progressions: Vec<Vec<Chord>>,
    pub instruments: Vec<Instrument>,
    pub loops: bool,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptAnalysis {
    pub title: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub bars: Option<u32>,
    pub duration_seconds: Option<f64>,
    pub sections: usize,
    #[serde(default)]
    pub modulation: Option<String>,
    #[serde(default)]
    pub themes: usize,
    pub instruments: Vec<String>,
    pub chords: Vec<String>,
    pub loops: bool,
    pub summary: String,
}

impl Description {
    /// True when the prompt looks like a programme note rather than a one-line
    /// style request.
    pub fn is_long_form(&self) -> bool {
        self.sections.len() >= 2
            || self
                .progressions
                .iter()
                .any(|progression| progression.len() >= 3)
            || self.instruments.len() >= 5
    }

    pub fn total_bars(&self) -> Option<u32> {
        if self.sections.is_empty() {
            return self.bars;
        }
        let bars: u32 = self.sections.iter().map(|section| section.bars).sum();
        (bars > 0).then_some(bars)
    }

    pub fn beats_per_bar(&self) -> f64 {
        self.time_signature.beats_per_bar()
    }

    /// Wall-clock duration from the chosen bars, or the explicit duration when
    /// no section bars were found.
    pub fn estimated_seconds(&self) -> Option<f64> {
        if let Some(bars) = self.total_bars() {
            let bpm = self.bpm.unwrap_or(crate::compose::DEFAULT_BPM).max(1.0);
            return Some(bars as f64 * self.beats_per_bar() * 60.0 / bpm);
        }
        self.duration_seconds
    }

    pub fn analysis(&self) -> PromptAnalysis {
        let chords = self
            .themes
            .first()
            .map(|theme| theme.chords.as_slice())
            .filter(|chords| !chords.is_empty())
            .unwrap_or(&self.chords);
        PromptAnalysis {
            title: self.title.clone(),
            bpm: self.bpm,
            key: self.key.clone(),
            bars: self.total_bars(),
            duration_seconds: self.estimated_seconds(),
            sections: self.sections.len(),
            modulation: self.modulation.as_ref().map(Modulation::summary),
            themes: self.themes.len(),
            instruments: self
                .instruments
                .iter()
                .map(|instrument| instrument.name.clone())
                .collect(),
            chords: chords.iter().map(|chord| chord.display()).collect(),
            loops: self.loops,
            summary: self.summary.clone(),
        }
    }

    fn refresh_summary(&mut self) {
        let mut parts = Vec::new();
        if let Some(bpm) = self.bpm {
            parts.push(format!("{bpm:.0} BPM"));
        }
        if let Some(key) = &self.key {
            parts.push(key.clone());
        }
        if let Some(bars) = self.total_bars() {
            parts.push(format!("{bars} bars"));
        }
        if let Some(seconds) = self.estimated_seconds() {
            parts.push(format_clock(seconds));
        }
        if let Some(modulation) = &self.modulation {
            parts.push(modulation.summary());
        }
        if !self.sections.is_empty() {
            parts.push(format!("{} sections", self.sections.len()));
        }
        if !self.themes.is_empty() {
            parts.push(format!("{} notated themes", self.themes.len()));
        }
        if !self.instruments.is_empty() {
            parts.push(format!("{} instruments", self.instruments.len()));
        }
        let chords = self
            .themes
            .first()
            .map(|theme| theme.chords.as_slice())
            .filter(|chords| !chords.is_empty())
            .unwrap_or(&self.chords);
        if !chords.is_empty() {
            let names: Vec<String> = chords.iter().take(6).map(Chord::display).collect();
            parts.push(format!("chords {}", names.join(" · ")));
        }
        self.summary = parts.join(" · ");
    }
}

fn detect_modulation(text: &str, from_key: Option<&str>) -> Option<Modulation> {
    let from = from_key?.to_string();
    let lower = text.to_ascii_lowercase();
    let mut to = None;
    for marker in [
        "modulation to ",
        "modulates to ",
        "modulate to ",
        "key change to ",
        "changes to ",
        "change to ",
    ] {
        if let Some(index) = lower.find(marker) {
            let rest = &text[index + marker.len()..];
            if let Some(key) = detect_key(rest)
                && key != from
            {
                to = Some(key);
                break;
            }
        }
    }

    let mut reason = String::new();
    if to.is_none() {
        let direction = if lower.contains("down") || lower.contains("lower") {
            -1
        } else if lower.contains("up") || lower.contains("higher") {
            1
        } else {
            0
        };
        if direction != 0 {
            let semitones = [
                ("major third", 4),
                ("minor third", 3),
                ("perfect fourth", 5),
                ("perfect fifth", 7),
                ("major second", 2),
                ("minor second", 1),
                ("tritone", 6),
            ]
            .iter()
            .find(|(name, _)| lower.contains(name))
            .map(|(_, semitones)| *semitones * direction);
            if let Some(semitones) = semitones
                && let Some((root, mode)) = theory::parse_key(&from)
            {
                let target = (root + semitones).rem_euclid(12);
                to = Some(theory::key_name(target, mode));
                reason = format!("{semitones:+} semitones");
            }
        }
    }
    let to = to?;
    if to == from {
        return None;
    }

    let mut return_to = None;
    for marker in ["returning to ", "returns to ", "return to ", "back to "] {
        if let Some(index) = lower.find(marker) {
            let rest = &text[index + marker.len()..];
            if let Some(key) = detect_key(rest) {
                return_to = Some(key);
                break;
            }
        }
    }

    let halfway = lower.contains("halfway") || lower.contains("half way");
    if reason.is_empty() {
        reason = "named modulation".into();
    }
    Some(Modulation {
        from,
        to,
        return_to,
        halfway,
        reason,
    })
}

fn assign_modulation_keys(sections: &mut [DescribedSection], modulation: &Modulation) {
    if sections.is_empty() {
        return;
    }
    // If a section names its own key, that key is authoritative. Inheritance
    // later fills the gaps, so a rondo that returns to the home key (Baroque:
    // C minor -> E-flat major -> C minor) is not dragged back into the middle
    // key by the global midpoint rule.
    if sections.iter().any(|section| section.key.is_some()) {
        if let Some(last) = sections.last_mut()
            && last.key.is_none()
            && matches!(last.kind, SectionKind::Outro | SectionKind::Cadenza)
            && let Some(return_to) = &modulation.return_to
        {
            last.key = Some(return_to.clone());
        }
        return;
    }
    // If the text names the new key on a section (Autumn Voyage's B1), use
    // that as the modulation anchor. Otherwise place it at the midpoint.
    let explicit_target = sections.iter().position(|section| {
        section
            .key
            .as_deref()
            .is_some_and(|key| key != modulation.from)
    });
    let total_bars: u32 = sections
        .iter()
        .map(|section| section.stated_bars.unwrap_or(4))
        .sum();
    let midpoint = total_bars as f64 / 2.0;

    let mut start_bar = 0u32;
    let count = sections.len();
    for (index, section) in sections.iter_mut().enumerate() {
        let bars = section.stated_bars.unwrap_or(4);
        let end_bar = start_bar + bars;
        if section.key.is_none() {
            let is_last = index + 1 == count;
            let return_key =
                if is_last && matches!(section.kind, SectionKind::Outro | SectionKind::Cadenza) {
                    modulation.return_to.clone()
                } else {
                    None
                };
            let use_target = if let Some(target_index) = explicit_target {
                index >= target_index
            } else {
                end_bar as f64 > midpoint
            };
            section.key = Some(if let Some(return_key) = return_key {
                return_key
            } else if use_target {
                modulation.to.clone()
            } else {
                modulation.from.clone()
            });
        }
        start_bar = end_bar;
    }
}

/// Parse the letter-notation blocks (Bar N (Chord): C5(q) ...) into themes the
/// arranger can state literally instead of recasting the melody as scale
/// degrees. The blocks are still stripped from structural analysis so they do
/// not create phantom sections, chords or instruments.
fn parse_notated_themes(text: &str) -> Vec<NotatedTheme> {
    let mut themes = Vec::new();
    let mut current: Option<NotatedTheme> = None;
    let mut first_bar: Option<u32> = None;
    let mut in_notation = false;
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if !in_notation {
            if lower.contains("melody transcriptions")
                || lower.contains("letter notation")
                || lower.contains("midi tab")
            {
                in_notation = true;
            }
            continue;
        }
        if lower.contains("general midi orchestration")
            || lower.contains("orchestration (10 channels)")
            || lower.contains("orchestration (11 channels)")
        {
            push_notated_theme(&mut themes, &mut current);
            break;
        }
        if is_top_level_heading(line) {
            push_notated_theme(&mut themes, &mut current);
            break;
        }
        if let Some((section, name)) = notated_theme_heading(line) {
            push_notated_theme(&mut themes, &mut current);
            current = Some(NotatedTheme {
                section,
                name,
                key: detect_key(line),
                bars: 0,
                notes: Vec::new(),
                chords: Vec::new(),
            });
            first_bar = None;
            continue;
        }
        let Some(theme) = current.as_mut() else {
            continue;
        };
        let Some((bar, chord, notes)) = parse_notated_bar(line) else {
            continue;
        };
        let base = *first_bar.get_or_insert(bar);
        let bar_offset = bar.saturating_sub(base);
        for (offset, duration, key) in notes {
            theme.notes.push(NotatedNote {
                start: bar_offset as f64 * 3.0 + offset,
                duration,
                key,
            });
        }
        if let Some(chord) = chord {
            theme.chords.push(chord);
        }
        theme.bars = theme.bars.max(bar_offset + 1);
    }
    push_notated_theme(&mut themes, &mut current);
    for theme in &mut themes {
        let end = theme
            .notes
            .iter()
            .map(|note| note.start + note.duration)
            .fold(0.0, f64::max);
        let note_bars = (end / 3.0).ceil().max(1.0) as u32;
        theme.bars = theme.bars.max(note_bars).max(1);
        theme.notes.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    themes
}

fn push_notated_theme(out: &mut Vec<NotatedTheme>, current: &mut Option<NotatedTheme>) {
    if let Some(theme) = current.take()
        && !theme.notes.is_empty()
    {
        out.push(theme);
    }
}

fn notated_theme_heading(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    let lower = trimmed.to_ascii_lowercase();
    let index = lower.find("section ")?;
    let prefix = trimmed[..index].trim();
    if prefix.chars().count() > 80 {
        return None;
    }
    let rest = &trimmed[index + "section ".len()..];
    let label_end = rest
        .char_indices()
        .find(|(_, ch)| ch.is_whitespace() || matches!(ch, ':' | '(' | '|' | '.' | '\'' | '’'))
        .map(|(index, _)| index)
        .unwrap_or(rest.len());
    let label = rest[..label_end].trim();
    if label.is_empty() || label.chars().any(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let name = prefix
        .trim_end_matches(['.', '—', '–', '-', ':', ' '])
        .to_string();
    Some((NotatedTheme::label_key(label), name))
}

type NotatedBar = (u32, Option<Chord>, Vec<(f64, f64, u8)>);

fn parse_notated_bar(line: &str) -> Option<NotatedBar> {
    let trimmed = line.trim();
    if !trimmed.to_ascii_lowercase().starts_with("bar ") {
        return None;
    }
    let rest = trimmed.get(4..)?;
    let bar: u32 = rest
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()?;
    let colon = rest.find(':')?;
    let header = &rest[..colon];
    let chord = header
        .find('(')
        .and_then(|start| {
            header[start + 1..]
                .find(')')
                .map(|end| &header[start + 1..start + 1 + end])
        })
        .and_then(Chord::parse);
    let mut notes = Vec::new();
    let mut offset = 0.0;
    for token in rest[colon + 1..].split_whitespace() {
        let token = token.trim_matches(|ch: char| matches!(ch, '[' | ']' | ',' | ';'));
        let Some(open) = token.find('(') else {
            continue;
        };
        let Some(close) = token[open + 1..].find(')') else {
            continue;
        };
        let note_text = token[..open].trim_matches(|ch: char| {
            !ch.is_ascii_alphanumeric() && ch != '#' && ch != 'b' && ch != '♭' && ch != '♯'
        });
        let duration_text = &token[open + 1..open + 1 + close];
        let Some(key) = parse_notated_pitch(note_text) else {
            continue;
        };
        let Some(duration) = parse_notated_duration(duration_text) else {
            continue;
        };
        notes.push((offset, duration, key));
        offset += duration;
    }
    Some((bar, chord, notes))
}

fn parse_notated_pitch(text: &str) -> Option<u8> {
    let mut chars = text.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    let mut pc: i32 = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut rest = chars.as_str();
    if let Some(stripped) = rest.strip_prefix('#') {
        pc += 1;
        rest = stripped;
    } else if let Some(stripped) = rest.strip_prefix('♯') {
        pc += 1;
        rest = stripped;
    } else if let Some(stripped) = rest.strip_prefix('b') {
        pc -= 1;
        rest = stripped;
    } else if let Some(stripped) = rest.strip_prefix('♭') {
        pc -= 1;
        rest = stripped;
    }
    let octave_text: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let octave: i32 = octave_text.parse().ok()?;
    let midi = 12 * (octave + 1) + pc.rem_euclid(12);
    (0..=127).contains(&midi).then_some(midi as u8)
}

fn parse_notated_duration(text: &str) -> Option<f64> {
    let text = text.trim().to_ascii_lowercase();
    let (base, dotted) = if let Some(stripped) = text.strip_suffix('.') {
        (stripped, true)
    } else {
        (text.as_str(), false)
    };
    let value = match base {
        "w" | "whole" => 4.0,
        "h" | "half" => 2.0,
        "q" | "quarter" => 1.0,
        "8" | "e" | "eighth" => 0.5,
        "16" | "s" | "sixteenth" => 0.25,
        "32" => 0.125,
        "64" => 0.0625,
        _ => return None,
    };
    Some(if dotted { value * 1.5 } else { value })
}

fn strip_notation_block(text: &str) -> String {
    let mut out = Vec::new();
    let mut in_notation = false;
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if !in_notation
            && (lower.contains("melody transcriptions")
                || lower.contains("letter notation")
                || lower.contains("midi tab"))
        {
            in_notation = true;
            continue;
        }
        if in_notation {
            if lower.contains("general midi orchestration")
                || lower.contains("orchestration (10 channels)")
                || lower.contains("orchestration (11 channels)")
            {
                in_notation = false;
                out.push(line);
            }
            continue;
        }
        out.push(line);
    }
    out.join("\n")
}

/// Analyze a prompt. This never fails; unrecognised prose simply leaves fields
/// empty so the composer can fall back to its mood defaults.
pub fn analyze(prompt: &str) -> Description {
    let source = prompt.replace("\r\n", "\n").replace('\r', "\n");
    let themes = parse_notated_themes(&source);
    let text = strip_notation_block(&source);
    let title = detect_title(&text);
    let bpm = detect_bpm(&text);
    let time_signature = detect_time_signature(&text);
    let instruments = detect_instruments(&text);
    let loops = detect_loops(&text);
    let duration_target = detect_duration(&text);

    let mut sections = detect_sections(&text);
    let mut progressions = Vec::new();
    let mut vocabulary = Vec::new();

    for section in &sections {
        if let Some(progression) = extract_progression(&section.text, "") {
            progressions.push(progression.clone());
            for chord in &progression {
                push_unique_chord(&mut vocabulary, chord.clone());
            }
        }
    }
    // Global extraction also catches progressions in a summary paragraph that
    // is not inside a labelled section.
    for progression in extract_all_progressions(&text, "") {
        if !progressions.iter().any(|existing| existing == &progression) {
            progressions.push(progression);
        }
    }
    progressions.sort_by_key(|progression| std::cmp::Reverse(progression.len()));
    for progression in &progressions {
        for chord in progression {
            push_unique_chord(&mut vocabulary, chord.clone());
        }
    }

    for chord in collect_chord_vocabulary(&text, "") {
        push_unique_chord(&mut vocabulary, chord);
    }

    let key = detect_key(&text)
        .or_else(|| infer_key_from_chords(&vocabulary))
        .or_else(|| infer_key_from_chords(&progressions.first().cloned().unwrap_or_default()));

    // A global modulation plan can assign keys to sections that do not name
    // their own key (Splendour's E minor -> C minor -> E minor).
    let modulation = detect_modulation(&text, key.as_deref());
    if let Some(plan) = &modulation {
        assign_modulation_keys(&mut sections, plan);
    }

    // Sections can change key (Autumn Voyage: E minor -> C minor). A section
    // with no explicit key inherits the previous section or the global key.
    let mut current_key = key.clone();
    for section in &mut sections {
        if let Some(section_key) = section.key.clone() {
            current_key = Some(section_key);
        } else {
            section.key = current_key.clone();
        }
    }

    // Re-score progressions now that the key is known: roman numerals need the
    // key to become concrete chords.
    if let Some(key) = &key {
        let mut rescored = Vec::new();
        for section in &mut sections {
            let section_key = section.key.as_deref().unwrap_or(key);
            if let Some(progression) = extract_progression(&section.text, section_key) {
                section.chords = progression.clone();
                rescored.push(progression);
            } else {
                section.chords.clear();
            }
        }
        let mut all = rescored;
        for progression in extract_all_progressions(&text, key) {
            if !all
                .iter()
                .any(|existing| same_progression(existing, &progression))
            {
                all.push(progression);
            }
        }
        all.sort_by_key(|progression| std::cmp::Reverse(progression.len()));
        progressions = all;
        vocabulary.clear();
        for progression in &progressions {
            for chord in progression {
                push_unique_chord(&mut vocabulary, chord.clone());
            }
        }
        for chord in collect_chord_vocabulary(&text, key) {
            push_unique_chord(&mut vocabulary, chord);
        }
    }

    let beats_per_bar = time_signature.beats_per_bar();
    finalize_section_bars(&mut sections, bpm, beats_per_bar, duration_target);
    let total_bars = sections.iter().map(|section| section.bars).sum::<u32>();

    let duration_seconds = sections
        .iter()
        .filter_map(|section| section.end_seconds)
        .fold(0.0, f64::max)
        .max(duration_target.unwrap_or(0.0));
    let duration_seconds = (duration_seconds > 0.0).then_some(duration_seconds);
    let global_bars = if sections.is_empty() {
        detect_bars(&text)
    } else {
        None
    };

    let has_percussion = instruments.iter().any(Instrument::is_percussion);
    let mut description = Description {
        title,
        bpm,
        key,
        time_signature,
        duration_seconds,
        bars: global_bars,
        modulation,
        themes,
        sections,
        chords: vocabulary,
        progressions,
        instruments,
        loops,
        summary: String::new(),
    };
    if total_bars == 0
        && let Some(duration) = duration_seconds
    {
        // No section bars: keep the target duration as a fallback signal.
        description.duration_seconds = Some(duration);
    }
    if !description.loops && !has_percussion {
        // Instrumental programme notes often loop implicitly. Only infer this
        // when the text is long-form, so short prompts keep the generic rule.
        description.loops = text.to_ascii_lowercase().contains("seamless");
    }
    description.refresh_summary();
    description
}

fn finalize_section_bars(
    sections: &mut [DescribedSection],
    bpm: Option<f64>,
    beats_per_bar: f64,
    duration_target: Option<f64>,
) {
    if sections.is_empty() {
        return;
    }
    let bpm = bpm.unwrap_or(crate::compose::DEFAULT_BPM).max(1.0);
    let seconds_per_bar = 60.0 / bpm * beats_per_bar.max(1.0);
    let target_bars =
        duration_target.map(|seconds| (seconds / seconds_per_bar).round().max(4.0) as u32);

    let mut bars: Vec<u32> = sections
        .iter()
        .map(|section| {
            let from_time = match (section.start_seconds, section.end_seconds) {
                (Some(start), Some(end)) if end > start => {
                    Some(((end - start) / seconds_per_bar).round().max(1.0) as u32)
                }
                _ => None,
            };
            match (section.stated_bars, from_time) {
                (Some(stated), Some(timed)) => {
                    if stated.abs_diff(timed) <= 1 {
                        stated
                    } else if stated.abs_diff(timed) <= 3 {
                        timed
                    } else {
                        stated
                    }
                }
                (Some(stated), None) => stated,
                (None, Some(timed)) => timed,
                (None, None) => 0,
            }
        })
        .collect();

    let known_total: u32 = bars.iter().sum();
    let missing: Vec<usize> = bars
        .iter()
        .enumerate()
        .filter_map(|(index, value)| (*value == 0).then_some(index))
        .collect();
    if !missing.is_empty() {
        let fallback = known_total + missing.len() as u32 * 8;
        let remaining = target_bars
            .unwrap_or(fallback)
            .saturating_sub(known_total)
            .max(missing.len() as u32);
        let each = remaining / missing.len() as u32;
        let mut extra = remaining % missing.len() as u32;
        for index in missing {
            bars[index] = each + u32::from(extra > 0);
            extra = extra.saturating_sub(1);
        }
    } else if target_bars.is_some() {
        let has_clock_ranges = sections
            .iter()
            .any(|section| section.start_seconds.is_some() && section.end_seconds.is_some());
        if !has_clock_ranges
            && known_total > 0
            && let Some(target) = target_bars
            && known_total.abs_diff(target) > 2
        {
            // The text gave bar counts but no clock ranges; a total
            // duration is a useful sanity check. Scale proportionally.
            let mut assigned = 0u32;
            let count = bars.len();
            for (index, bar) in bars.iter_mut().enumerate() {
                let scaled = if index + 1 == count {
                    target.saturating_sub(assigned).max(1)
                } else {
                    ((*bar as f64 / known_total as f64) * target as f64)
                        .round()
                        .max(1.0) as u32
                };
                *bar = scaled;
                assigned += scaled;
            }
        }
    }

    for (section, bar) in sections.iter_mut().zip(bars) {
        section.bars = bar.max(1);
    }
    let total: u32 = sections.iter().map(|section| section.bars).sum();
    if total < 4
        && let Some(last) = sections.last_mut()
    {
        last.bars += 4 - total;
    }
}

fn detect_title(text: &str) -> Option<String> {
    let first = text.lines().find(|line| !line.trim().is_empty())?.trim();
    let trimmed = first.trim_start_matches(['•', '-', '*', '#', ' ', '\t']);
    if let Some(title) = quoted_title(trimmed) {
        return Some(title);
    }
    for marker in [" is ", " was ", " - ", " — ", " – "] {
        if let Some(index) = trimmed.find(marker) {
            let candidate = trimmed[..index].trim();
            if plausible_title(candidate) {
                return Some(clean_title(candidate));
            }
        }
    }
    for marker in [" in ", " at ", " with ", " about ", " for "] {
        if let Some(index) = trimmed.find(marker) {
            let candidate = trimmed[..index].trim();
            if plausible_title(candidate) && candidate.split_whitespace().count() <= 6 {
                return Some(title_case_phrase(&clean_title(candidate)));
            }
        }
    }
    if plausible_title(trimmed)
        && trimmed.chars().count() <= 70
        && trimmed.split_whitespace().count() <= 7
        && !trimmed.contains([',', ';', ':', '(', ')'])
        && !trimmed.chars().any(|ch| ch.is_ascii_digit())
    {
        return Some(clean_title(trimmed));
    }
    None
}

fn title_case_phrase(text: &str) -> String {
    if text.chars().any(|ch| ch.is_ascii_uppercase()) {
        return text.to_string();
    }
    const SMALL: [&str; 8] = ["a", "an", "and", "for", "in", "of", "on", "the"];
    text.split_whitespace()
        .enumerate()
        .map(|(index, word)| {
            if index > 0 && SMALL.contains(&word) {
                word.to_string()
            } else {
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn quoted_title(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    for marker in ["titled ", "called ", "title:"] {
        let Some(index) = lower.find(marker) else {
            continue;
        };
        let rest = text[index + marker.len()..].trim();
        let rest = rest.trim_start_matches(['"', '\'', '“', '‘', ' ']);
        let end = rest
            .find(['"', '\'', '”', '’', '.', ',', ';', '\n'])
            .unwrap_or(rest.len());
        let candidate = rest[..end].trim();
        if plausible_title(candidate) {
            return Some(clean_title(candidate));
        }
    }
    None
}

fn plausible_title(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 70 {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("compose")
        || lower.starts_with("create")
        || lower.starts_with("make")
        || lower.starts_with("write")
        || lower.starts_with("a song")
        || lower.starts_with("the song")
        || lower.starts_with("section")
    {
        return false;
    }
    text.chars().any(|ch| ch.is_alphabetic())
}

fn clean_title(text: &str) -> String {
    text.trim()
        .trim_matches(|ch: char| {
            matches!(
                ch,
                '"' | '\'' | '“' | '”' | '‘' | '’' | '.' | ',' | ';' | ':' | '•' | '-'
            )
        })
        .trim()
        .to_string()
}

fn detect_bpm(text: &str) -> Option<f64> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for (index, token) in tokens.iter().enumerate() {
        let cleaned = token.trim_matches(|ch: char| !ch.is_ascii_digit() && ch != '.');
        let Ok(value) = cleaned.parse::<f64>() else {
            continue;
        };
        if !(20.0..=300.0).contains(&value) {
            continue;
        }
        let next = tokens
            .get(index + 1)
            .copied()
            .unwrap_or("")
            .trim_matches(|ch: char| !ch.is_ascii_alphabetic())
            .to_ascii_lowercase();
        let this = token.to_ascii_lowercase();
        let previous = index
            .checked_sub(1)
            .and_then(|index| tokens.get(index))
            .copied()
            .unwrap_or("")
            .trim_matches(|ch: char| !ch.is_ascii_alphabetic())
            .to_ascii_lowercase();
        if next.starts_with("bpm")
            || this.contains("bpm")
            || (previous == "tempo" && next.is_empty())
            || (previous == "at" && next.is_empty())
        {
            return Some(value);
        }
    }
    None
}

fn detect_time_signature(text: &str) -> TimeSignature {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for token in tokens {
        let cleaned = token.trim_matches(|ch: char| !ch.is_ascii_digit() && ch != '/');
        let Some((numerator, denominator)) = cleaned.split_once('/') else {
            continue;
        };
        let (Ok(numerator), Ok(denominator)) = (numerator.parse::<u8>(), denominator.parse::<u8>())
        else {
            continue;
        };
        if (1..=16).contains(&numerator) && matches!(denominator, 2 | 4 | 8 | 16) {
            return TimeSignature {
                numerator,
                denominator,
            };
        }
    }
    TimeSignature::default()
}

fn detect_loops(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("loop")
        || lower.contains("restarts seamlessly")
        || lower.contains("seamless loop")
}

fn detect_duration(text: &str) -> Option<f64> {
    let lower = text.to_ascii_lowercase();
    // "5 minutes and 28 seconds"
    if let Some(value) = duration_from_words(&lower) {
        return Some(value);
    }
    // A standalone clock such as 5:28, but not the 0:35 in a section range.
    let clocks = clock_values(text);
    clocks
        .into_iter()
        .map(|(_, seconds)| seconds)
        .reduce(f64::max)
}

fn duration_from_words(lower: &str) -> Option<f64> {
    let words: Vec<&str> = lower
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != ':')
        .filter(|word| !word.is_empty())
        .collect();
    for (index, word) in words.iter().enumerate() {
        let Ok(minutes) = word.parse::<f64>() else {
            continue;
        };
        let next = words.get(index + 1).copied().unwrap_or("");
        if !next.starts_with("minute") {
            continue;
        }
        let mut seconds = 0.0;
        if let Some(and_index) = words[index..]
            .iter()
            .position(|word| *word == "and")
            .map(|offset| index + offset)
        {
            if let Some(value) = words
                .get(and_index + 1)
                .and_then(|word| word.parse::<f64>().ok())
            {
                if words
                    .get(and_index + 2)
                    .is_some_and(|word| word.starts_with("second"))
                {
                    seconds = value;
                }
            }
        }
        return Some(minutes * 60.0 + seconds);
    }
    None
}

fn clock_values(text: &str) -> Vec<(usize, f64)> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if !chars[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        while index < chars.len() && chars[index].is_ascii_digit() {
            index += 1;
        }
        if index >= chars.len() || chars[index] != ':' {
            continue;
        }
        let first_text: String = chars[start..index].iter().collect();
        let Ok(first) = first_text.parse::<f64>() else {
            continue;
        };
        index += 1;
        let seconds_start = index;
        while index < chars.len() && chars[index].is_ascii_digit() {
            index += 1;
        }
        if index == seconds_start {
            continue;
        }
        let second_text: String = chars[seconds_start..index].iter().collect();
        let Ok(second) = second_text.parse::<f64>() else {
            continue;
        };
        let seconds = if index < chars.len()
            && chars[index] == ':'
            && chars.get(index + 1).is_some_and(char::is_ascii_digit)
        {
            index += 1;
            let third_start = index;
            while index < chars.len() && chars[index].is_ascii_digit() {
                index += 1;
            }
            let third_text: String = chars[third_start..index].iter().collect();
            let Ok(third) = third_text.parse::<f64>() else {
                continue;
            };
            first * 3600.0 + second * 60.0 + third
        } else {
            first * 60.0 + second
        };
        out.push((start, seconds));
    }
    out
}

fn detect_key(text: &str) -> Option<String> {
    let normalized = text.replace(['♭'], "b").replace(['♯'], "#");
    let tokens: Vec<&str> = normalized
        .split(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';' | ':' | '(' | ')' | '.'))
        .filter(|token| !token.is_empty())
        .collect();
    let mut best: Option<(i32, String)> = None;
    for (index, token) in tokens.iter().enumerate() {
        let Some(root) = theory::parse_note_exact(token) else {
            continue;
        };
        let mut mode_end = index + 1;
        let mut mode_words = Vec::new();
        while let Some(word) = tokens.get(mode_end) {
            let clean = word
                .trim_matches(|ch: char| !ch.is_ascii_alphabetic())
                .to_ascii_lowercase();
            if matches!(
                clean.as_str(),
                "natural"
                    | "harmonic"
                    | "melodic"
                    | "major"
                    | "minor"
                    | "dorian"
                    | "phrygian"
                    | "lydian"
                    | "mixolydian"
                    | "locrian"
                    | "aeolian"
                    | "ionian"
            ) {
                mode_words.push(clean);
                mode_end += 1;
                if mode_words.len() == 2 {
                    break;
                }
            } else {
                break;
            }
        }
        if mode_words.is_empty() {
            // A bare section label such as "Section A" is not a key.
            continue;
        }
        let Some(mode) = Mode::parse(&mode_words.join(" ")) else {
            continue;
        };
        let previous = index
            .checked_sub(1)
            .and_then(|index| tokens.get(index))
            .copied()
            .unwrap_or("")
            .to_ascii_lowercase();
        let after = tokens
            .get(mode_end)
            .copied()
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut score = 10;
        if previous == "in" || previous == "key" || previous == "tonic" {
            score += 30;
        }
        if matches!(
            after.as_str(),
            "pedal" | "key" | "tonic" | "harmony" | "mode" | "based" | "feel"
        ) {
            score += 20;
        }
        if matches!(
            mode,
            Mode::Dorian | Mode::Phrygian | Mode::Lydian | Mode::Mixolydian | Mode::Locrian
        ) {
            score += 5;
        }
        // Preserve the spelling in the text (F# major stays F#, not Gb).
        let mut chars = token.chars();
        let candidate = match chars.next() {
            Some(first) => format!(
                "{}{} {}",
                first.to_ascii_uppercase(),
                chars.as_str(),
                mode.name()
            ),
            None => theory::key_name(root, mode),
        };
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, candidate));
        }
    }
    best.map(|(_, key)| key)
}

/// Read a section's key from its heading first, then from prose such as
/// "modulates to E-flat major" or "returns to C minor". This keeps rondo
/// sections in the right key without needing a global midpoint guess.
fn detect_section_key(label: &str, name: &str, text: &str) -> Option<String> {
    if let Some(key) = detect_key(&format!("{label} {name}")) {
        return Some(key);
    }
    let lower = text.to_ascii_lowercase();
    for marker in [
        "modulates to ",
        "modulation to ",
        "key change to ",
        "changes to ",
        "change to ",
        "returns to ",
        "return to ",
        "back to ",
        "resolves to ",
        "resolving to ",
        "cadence on ",
        "cadence in ",
        "cadences on ",
        "cadences in ",
    ] {
        if let Some(index) = lower.find(marker) {
            let rest = &text[index + marker.len()..];
            if let Some(key) = detect_key(rest) {
                return Some(key);
            }
        }
    }
    // A closing cadence often names the key after the word "cadence" rather
    // than at the start of a prepositional phrase.
    if (lower.contains("cadence") || lower.contains("cadenza"))
        && let Some(key) = detect_key(text)
    {
        return Some(key);
    }
    None
}

fn infer_key_from_chords(chords: &[Chord]) -> Option<String> {
    let first = chords.first()?;
    let mode = if first.is_minor() {
        Mode::Minor
    } else {
        Mode::Major
    };
    Some(theory::key_name(first.root, mode))
}

fn detect_sections(text: &str) -> Vec<DescribedSection> {
    let lines: Vec<&str> = text.lines().collect();
    let mut starts: Vec<(usize, usize, String, String)> = Vec::new();
    for (line_index, line) in lines.iter().enumerate() {
        if let Some((char_index, label, name)) = section_marker(line) {
            starts.push((line_index, char_index, label, name));
        }
    }

    if starts.is_empty() {
        // A one-paragraph programme note may put every "Section A:" marker on
        // one line. Fall back to scanning the flattened text.
        let markers = section_marker_positions(text);
        if markers.len() >= 2 {
            let mut out = Vec::new();
            for (index, (start, end, label, name)) in markers.iter().enumerate() {
                let next = markers
                    .get(index + 1)
                    .map(|(next_start, _, _, _)| *next_start)
                    .unwrap_or(text.len());
                let section_text = text[*start..next].trim().to_string();
                let header = text[*start..*end].to_string();
                out.push(make_section(label, name, &section_text, &header));
            }
            return out;
        }
        return Vec::new();
    }

    let mut out = Vec::new();
    for (index, (line_index, char_index, label, name)) in starts.iter().enumerate() {
        let next_line = starts
            .get(index + 1)
            .map(|(next_line, _, _, _)| *next_line)
            .unwrap_or(lines.len());
        let mut section_text = String::new();
        if *line_index < lines.len() {
            let first = &lines[*line_index][*char_index..];
            section_text.push_str(first);
            section_text.push('\n');
        }
        for line in lines.iter().take(next_line).skip(*line_index + 1) {
            if is_top_level_heading(line) {
                break;
            }
            section_text.push_str(line);
            section_text.push('\n');
        }
        let header = lines
            .get(*line_index)
            .map(|line| line[*char_index..].to_string())
            .unwrap_or_default();
        out.push(make_section(label, name, section_text.trim(), &header));
    }
    out
}

fn labelled_section_marker(line: &str) -> Option<(usize, String, String)> {
    let lower = line.to_ascii_lowercase();
    for token in ["-section", " section"] {
        let mut start = 0;
        while let Some(index) = lower[start..].find(token) {
            let absolute = start + index;
            let Some((label_index, _)) = line[..absolute].char_indices().next_back() else {
                start = absolute + token.len();
                continue;
            };
            let label = line[label_index..].chars().next()?;
            let before = line[..label_index].chars().next_back();
            let boundary = before.is_none_or(|ch| {
                ch.is_whitespace() || matches!(ch, '/' | '•' | '-' | '–' | '—' | ':')
            });
            if label.is_ascii_uppercase() && boundary {
                let name = line[..label_index]
                    .trim()
                    .trim_end_matches(['/', '-', '–', '—', '•'])
                    .trim()
                    .to_string();
                return Some((label_index, label.to_string(), name));
            }
            start = absolute + token.len();
        }
    }
    None
}

fn is_top_level_heading(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with('#') {
        return true;
    }
    let mut chars = trimmed.chars().peekable();
    let mut digits = 0;
    while chars.peek().is_some_and(char::is_ascii_digit) {
        chars.next();
        digits += 1;
    }
    digits > 0 && chars.next() == Some('.')
}

fn section_marker(line: &str) -> Option<(usize, String, String)> {
    let trimmed = line.trim_start_matches(|ch: char| {
        matches!(ch, '•' | '-' | '*' | '#' | ' ' | '\t') || ch.is_ascii_digit() || ch == '.'
    });
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("section ") {
        let offset = line.len() - trimmed.len();
        let rest = &trimmed["section ".len()..];
        let (label, name) = split_section_header(rest);
        if !label.is_empty() {
            return Some((offset, label, name));
        }
    }
    if let Some(marker) = labelled_section_marker(line) {
        return Some(marker);
    }

    const HEADS: [&str; 16] = [
        "intro",
        "opening",
        "verse",
        "chorus",
        "theme",
        "bridge",
        "climax",
        "exposition",
        "reprise",
        "recapitulation",
        "cadenza",
        "interlude",
        "turnaround",
        "outro",
        "coda",
        "closing",
    ];
    for head in HEADS {
        let Some(after) = lower.strip_prefix(head) else {
            continue;
        };
        let after = after.chars().next();
        if after.is_none_or(|ch| {
            ch.is_whitespace() || matches!(ch, ':' | '(' | '-' | '–' | '—' | '\'' | '’')
        }) {
            // "Bridge: Em - Bm/D - ..." is a chord label, not a section
            // heading. Section headings that also mention bars still pass.
            if lower.contains("vamp")
                || lower.contains("progression")
                || lower.contains("roman numeral")
                || lower.contains("first half")
                || lower.contains("second half")
            {
                continue;
            }
            if extract_progression(line, "").is_some() && !lower.contains("bar") {
                continue;
            }
            let char_index = line.len() - trimmed.len();
            let (label, name) = split_section_header(trimmed);
            let label = if label.is_empty() {
                title_case(head)
            } else {
                label
            };
            return Some((char_index, label, name));
        }
    }
    None
}

fn section_marker_positions(text: &str) -> Vec<(usize, usize, String, String)> {
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut search = 0;
    while let Some(index) = lower[search..].find("section ") {
        let start = search + index;
        let rest = &text[start + "section ".len()..];
        let (label, name) = split_section_header(rest);
        if !label.is_empty() {
            let header_end = rest
                .find(['(', '.', '\n'])
                .map(|offset| start + "section ".len() + offset)
                .unwrap_or(text.len());
            out.push((start, header_end, label, name));
        }
        search = start + "section ".len();
    }
    out
}

fn split_section_header(rest: &str) -> (String, String) {
    let rest = rest.trim_start();
    let label_end = rest
        .char_indices()
        .find(|(_, ch)| ch.is_whitespace() || matches!(ch, ':' | '(' | '.' | '|'))
        .map(|(index, _)| index)
        .unwrap_or(rest.len());
    let label = rest[..label_end]
        .trim()
        .trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '\'' && ch != '’')
        .to_string();
    let after_label = rest[label_end..].trim_start_matches([':', ' ', '\t']);
    let name_end = after_label
        .find(['(', '.', '|', '\n'])
        .unwrap_or(after_label.len());
    let name = after_label[..name_end]
        .trim()
        .trim_matches(|ch: char| matches!(ch, '-' | '–' | '—' | ':' | ' '))
        .to_string();
    (label, name)
}

fn make_section(label: &str, name: &str, text: &str, header: &str) -> DescribedSection {
    let combined = format!("{label} {name} {text}").to_ascii_lowercase();
    let kind = section_kind(&combined);
    let no_percussion = contains_any(
        &combined,
        &[
            "no percussion",
            "without percussion",
            "without any percussion",
            "no drums",
            "without drums",
            "percussion-free",
        ],
    ) || (contains_any(&combined, &["chamber ensemble", "chamber orchestra"])
        && !contains_any(&combined, &["drum", "percussion"]));
    let no_strings = contains_any(
        &combined,
        &[
            "strings drop out",
            "strings drop away",
            "without strings",
            "no strings",
            "strings rest",
        ],
    );
    let mut energy = kind.base_energy();
    for (word, delta) in [
        ("crescendo", 0.08),
        ("builds", 0.05),
        ("build", 0.05),
        ("decrescendo", -0.1),
        ("fade", -0.1),
        ("fades", -0.1),
        ("dying", -0.08),
        ("gentle", -0.08),
        ("soft", -0.05),
        ("quiet", -0.06),
        ("dark", 0.06),
        ("heavy", 0.06),
        ("weight", 0.05),
        ("climax", 0.10),
        ("full chamber ensemble", 0.12),
        ("full ensemble", 0.12),
        ("final statement", 0.08),
        ("final pass", 0.06),
        ("strips back", -0.08),
        ("stripped back", -0.08),
    ] {
        if combined.contains(word) {
            energy += delta;
        }
    }
    energy = energy.clamp(0.15, 1.0);

    let key = detect_section_key(label, name, text);
    let start_seconds = clock_values(header).first().map(|(_, seconds)| *seconds);
    let end_seconds = clock_values(header).get(1).map(|(_, seconds)| *seconds);
    let stated_bars = detect_bars(header).or_else(|| detect_bars(text));
    let instruments = detect_instruments(text);

    DescribedSection {
        label: label.to_string(),
        name: name.to_string(),
        kind,
        text: text.to_string(),
        key,
        start_seconds,
        end_seconds,
        stated_bars,
        bars: stated_bars.unwrap_or(0),
        chords: Vec::new(),
        instruments,
        energy,
        no_percussion,
        no_strings,
    }
}

fn section_kind(combined: &str) -> SectionKind {
    if combined.contains("cadenza") {
        SectionKind::Cadenza
    } else if combined.contains("climax") {
        SectionKind::Climax
    } else if combined.contains("reprise")
        || combined.contains("recapitulation")
        || combined.contains("final statement")
        || combined.contains("final pass")
    {
        SectionKind::Reprise
    } else if combined.contains("bridge") || combined.contains("interlude") {
        SectionKind::Bridge
    } else if combined.contains("exposition") {
        SectionKind::Exposition
    } else if combined.contains("theme")
        || combined.contains("chorus")
        || combined.contains("melody")
    {
        SectionKind::Theme
    } else if combined.contains("turnaround") {
        SectionKind::Turnaround
    } else if combined.contains("outro")
        || combined.contains("coda")
        || combined.contains("closing")
    {
        SectionKind::Outro
    } else if combined.contains("intro") || combined.contains("opening") {
        SectionKind::Intro
    } else if combined.contains("verse") {
        SectionKind::Verse
    } else {
        SectionKind::Unknown
    }
}

fn detect_bars(text: &str) -> Option<u32> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for (index, token) in tokens.iter().enumerate() {
        let cleaned = token.trim_matches(|ch: char| !ch.is_ascii_digit());
        let Ok(value) = cleaned.parse::<u32>() else {
            continue;
        };
        if !(1..=2048).contains(&value) {
            continue;
        }
        let next = tokens
            .get(index + 1)
            .copied()
            .unwrap_or("")
            .trim_matches(|ch: char| !ch.is_ascii_alphabetic())
            .to_ascii_lowercase();
        let this = token.to_ascii_lowercase();
        if next.starts_with("bar") || this.contains("bar") {
            return Some(value);
        }
    }
    None
}

fn detect_instruments(text: &str) -> Vec<Instrument> {
    let filtered = text
        .lines()
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            !lower.contains("guitar/midi")
                && !lower.contains("midi tab")
                && !lower.contains("letter notation")
                && !lower.contains("rhythm values")
                && !lower.contains("code with care")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let lower = filtered.to_ascii_lowercase();
    let mut out = Vec::new();

    // Longest/most specific names first so "nylon guitar" wins over "guitar"
    // and "bassoon" is not read as "bass".
    const SPECS: &[(&str, &str, u8, InstrumentRole)] = &[
        ("pad 4 (choir)", "pad 4 choir", 91, InstrumentRole::Choir),
        (
            "string ensemble 2",
            "slow strings",
            49,
            InstrumentRole::Harmony,
        ),
        ("acoustic bass", "acoustic bass", 32, InstrumentRole::Bass),
        ("bass drum", "bass drum", 0, InstrumentRole::Percussion),
        ("french horn", "french horn", 60, InstrumentRole::Lead),
        ("french horns", "french horn", 60, InstrumentRole::Lead),
        ("english horn", "english horn", 69, InstrumentRole::Lead),
        ("nylon guitar", "nylon guitar", 24, InstrumentRole::Arp),
        ("acoustic guitar", "nylon guitar", 24, InstrumentRole::Arp),
        (
            "electric guitar",
            "electric guitar",
            27,
            InstrumentRole::Arp,
        ),
        (
            "pizzicato strings",
            "pizzicato strings",
            45,
            InstrumentRole::Harmony,
        ),
        (
            "pizzicato string",
            "pizzicato strings",
            45,
            InstrumentRole::Harmony,
        ),
        ("slow strings", "slow strings", 49, InstrumentRole::Harmony),
        ("string ensemble", "strings", 48, InstrumentRole::Harmony),
        ("choir aahs", "choir aahs", 52, InstrumentRole::Choir),
        ("choir aah", "choir aahs", 52, InstrumentRole::Choir),
        ("synth pad", "pad", 89, InstrumentRole::Pad),
        ("pad 1 (new age)", "new age pad", 88, InstrumentRole::Pad),
        ("new age", "new age pad", 88, InstrumentRole::Pad),
        ("pad 1", "pad", 89, InstrumentRole::Pad),
        ("fantasia", "fantasia pad", 89, InstrumentRole::Pad),
        ("glockenspiel", "glockenspiel", 9, InstrumentRole::Arp),
        ("tubular bells", "tubular bells", 14, InstrumentRole::Arp),
        ("chimes", "chimes", 14, InstrumentRole::Arp),
        ("music box", "music box", 10, InstrumentRole::Arp),
        ("harpsichord", "harpsichord", 6, InstrumentRole::Arp),
        ("grand piano", "piano", 0, InstrumentRole::Arp),
        ("xylophone", "xylophone", 13, InstrumentRole::Arp),
        ("vibraphone", "vibraphone", 11, InstrumentRole::Arp),
        ("marimba", "marimba", 12, InstrumentRole::Arp),
        ("celesta", "celesta", 8, InstrumentRole::Arp),
        ("celeste", "celesta", 8, InstrumentRole::Arp),
        ("piano", "piano", 0, InstrumentRole::Arp),
        ("guitar", "guitar", 24, InstrumentRole::Arp),
        ("ocarina", "ocarina", 79, InstrumentRole::Lead),
        ("piccolo", "piccolo", 72, InstrumentRole::Lead),
        ("pan flute", "pan flute", 75, InstrumentRole::Lead),
        ("pan pipes", "pan pipes", 75, InstrumentRole::Lead),
        ("recorder", "recorder", 74, InstrumentRole::Lead),
        ("clarinet", "clarinet", 71, InstrumentRole::Lead),
        ("bassoon", "bassoon", 70, InstrumentRole::Lead),
        ("harmonica", "harmonica", 22, InstrumentRole::Lead),
        ("saxophone", "saxophone", 65, InstrumentRole::Lead),
        ("sax", "saxophone", 65, InstrumentRole::Lead),
        ("trumpet", "trumpet", 56, InstrumentRole::Lead),
        ("trombone", "trombone", 57, InstrumentRole::Lead),
        ("flugelhorn", "flugelhorn", 59, InstrumentRole::Lead),
        ("flute", "flute", 73, InstrumentRole::Lead),
        ("oboe", "oboe", 68, InstrumentRole::Lead),
        ("violin", "violin", 40, InstrumentRole::Lead),
        ("viola", "viola", 41, InstrumentRole::Harmony),
        ("cello", "cello", 42, InstrumentRole::Harmony),
        ("contrabass", "contrabass", 43, InstrumentRole::Bass),
        ("double bass", "double bass", 43, InstrumentRole::Bass),
        ("synth bass 2", "synth bass", 39, InstrumentRole::Bass),
        ("synth bass", "synth bass", 39, InstrumentRole::Bass),
        ("strings", "strings", 48, InstrumentRole::Harmony),
        ("string", "strings", 48, InstrumentRole::Harmony),
        ("choir", "choir aahs", 52, InstrumentRole::Choir),
        ("pad", "pad", 89, InstrumentRole::Pad),
        ("fx 4", "atmosphere", 99, InstrumentRole::Pad),
        ("atmosphere", "atmosphere", 99, InstrumentRole::Pad),
        ("fx 8", "sci-fi", 103, InstrumentRole::Pad),
        ("sci-fi", "sci-fi", 103, InstrumentRole::Pad),
        ("organ", "organ", 19, InstrumentRole::Pad),
        ("harp", "harp", 46, InstrumentRole::Arp),
        ("sitar", "sitar", 104, InstrumentRole::Arp),
        ("violins", "violins", 40, InstrumentRole::Harmony),
        ("bass", "bass", 32, InstrumentRole::Bass),
        ("timpani", "timpani", 47, InstrumentRole::Timpani),
        ("kettledrum", "timpani", 47, InstrumentRole::Timpani),
        ("tuba", "tuba", 58, InstrumentRole::Bass),
        ("congas", "congas", 0, InstrumentRole::Percussion),
        ("conga", "congas", 0, InstrumentRole::Percussion),
        ("bongos", "bongos", 0, InstrumentRole::Percussion),
        ("bongo", "bongos", 0, InstrumentRole::Percussion),
        ("ride bells", "ride bell", 0, InstrumentRole::Percussion),
        ("ride bell", "ride bell", 0, InstrumentRole::Percussion),
        ("ride cymbals", "ride cymbal", 0, InstrumentRole::Percussion),
        ("ride cymbal", "ride cymbal", 0, InstrumentRole::Percussion),
        (
            "china cymbals",
            "china cymbal",
            0,
            InstrumentRole::Percussion,
        ),
        (
            "china cymbal",
            "china cymbal",
            0,
            InstrumentRole::Percussion,
        ),
        ("high toms", "high tom", 0, InstrumentRole::Percussion),
        ("high tom", "high tom", 0, InstrumentRole::Percussion),
        ("low toms", "low tom", 0, InstrumentRole::Percussion),
        ("low tom", "low tom", 0, InstrumentRole::Percussion),
        ("floor tom", "low tom", 0, InstrumentRole::Percussion),
        ("toms", "toms", 0, InstrumentRole::Percussion),
        ("tom", "tom", 0, InstrumentRole::Percussion),
        ("taiko drum", "taiko drum", 0, InstrumentRole::Percussion),
        ("taiko", "taiko drum", 0, InstrumentRole::Percussion),
        (
            "reverse cymbal",
            "reverse cymbal",
            0,
            InstrumentRole::Percussion,
        ),
        (
            "reverse crash",
            "reverse cymbal",
            0,
            InstrumentRole::Percussion,
        ),
        ("ride", "ride cymbal", 0, InstrumentRole::Percussion),
        ("china", "china cymbal", 0, InstrumentRole::Percussion),
        ("shaker", "shaker", 0, InstrumentRole::Percussion),
        ("maracas", "shaker", 0, InstrumentRole::Percussion),
        ("tambourine", "tambourine", 0, InstrumentRole::Percussion),
        ("triangle", "triangle", 0, InstrumentRole::Percussion),
        ("drum kit", "drum kit", 0, InstrumentRole::Percussion),
        ("drums", "drum kit", 0, InstrumentRole::Percussion),
    ];

    let mut specs: Vec<&(&str, &str, u8, InstrumentRole)> = SPECS.iter().collect();
    specs.sort_by_key(|(keyword, _, _, _)| std::cmp::Reverse(keyword.len()));
    let mut matched: Vec<(usize, usize)> = Vec::new();
    for &&(keyword, name, program, role) in &specs {
        let occurrences: Vec<(usize, usize)> = find_word_occurrences(&lower, keyword)
            .into_iter()
            .filter(|(start, end)| {
                !matched.iter().any(|(matched_start, matched_end)| {
                    start >= matched_start && end <= matched_end
                })
            })
            .filter(|(start, _)| !is_comparison_context(&lower, *start))
            .filter(|(start, end)| {
                if keyword == "string" {
                    let after = lower[*end..].trim_start();
                    let before = lower[..*start].trim_end();
                    !(after.starts_with("counterpoint")
                        || after.starts_with("counter-melody")
                        || after.starts_with("counter melody")
                        || before.ends_with("open-"))
                } else {
                    true
                }
            })
            .collect();
        if occurrences.is_empty() {
            continue;
        }
        matched.extend(occurrences);
        match (name, role) {
            ("congas", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("high conga", 62));
                push_instrument(&mut out, Instrument::percussion("low conga", 64));
            }
            ("bongos", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("high bongo", 60));
                push_instrument(&mut out, Instrument::percussion("low bongo", 61));
            }
            ("ride bell", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("ride bell", 53));
            }
            ("ride cymbal", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("ride", 51));
            }
            ("china cymbal", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("china cymbal", 52));
            }
            ("high tom", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("high tom", 50));
            }
            ("low tom", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("low tom", 45));
            }
            ("toms", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("high tom", 50));
                push_instrument(&mut out, Instrument::percussion("low tom", 45));
            }
            ("tom", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("high tom", 50));
            }
            ("taiko drum", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("taiko drum", 47));
            }
            ("reverse cymbal", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("reverse cymbal", 55));
            }
            ("shaker", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("shaker", 70));
            }
            ("tambourine", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("tambourine", 54));
            }
            ("triangle", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("triangle", 81));
            }
            ("drum kit", InstrumentRole::Percussion) => {
                push_instrument(&mut out, Instrument::percussion("drum kit", 0));
            }
            _ => push_instrument(&mut out, Instrument::melodic(name, program, role)),
        }
    }
    out
}

fn push_instrument(out: &mut Vec<Instrument>, instrument: Instrument) {
    if !out.iter().any(|existing| {
        existing.program == instrument.program && existing.percussion == instrument.percussion
    }) {
        out.push(instrument);
    }
}

fn same_chord(left: &Chord, right: &Chord) -> bool {
    left.root == right.root && left.quality == right.quality && left.bass == right.bass
}

fn same_progression(left: &[Chord], right: &[Chord]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| same_chord(left, right))
}

fn push_unique_chord(out: &mut Vec<Chord>, chord: Chord) {
    if !out.iter().any(|existing| {
        existing.root == chord.root
            && existing.quality == chord.quality
            && existing.bass == chord.bass
    }) {
        out.push(chord);
    }
}

#[derive(Debug, Clone)]
struct Candidate {
    chord: Chord,
    start: usize,
    end: usize,
    roman: bool,
}

fn collect_chord_vocabulary(text: &str, key: &str) -> Vec<Chord> {
    let mut out = Vec::new();
    for line in text.lines() {
        for candidate in chord_candidates(line, key) {
            if candidate.roman {
                continue;
            }
            let explicit_quality = !matches!(
                candidate.chord.quality,
                theory::ChordQuality::Major
                    | theory::ChordQuality::Minor
                    | theory::ChordQuality::Power
            ) || candidate.chord.bass.is_some();
            if explicit_quality {
                push_unique_chord(&mut out, candidate.chord);
            }
        }
    }
    out
}

fn extract_all_progressions(text: &str, key: &str) -> Vec<Vec<Chord>> {
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(progression) = extract_progression(line, key)
            && !out.iter().any(|existing| existing == &progression)
        {
            out.push(progression);
        }
    }
    out.sort_by_key(|progression| std::cmp::Reverse(progression.len()));
    out
}

fn extract_progression(text: &str, key: &str) -> Option<Vec<Chord>> {
    let mut best: Option<(i32, Vec<Chord>)> = None;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let has_harmony = contains_any(
            &lower,
            &[
                "chord",
                "progression",
                "roman",
                "numeral",
                "harmony",
                "harmonic",
                "cadence",
            ],
        );
        if contains_any(
            &lower,
            &[
                "avoid",
                "rather than",
                "instead of",
                "not use",
                "never uses",
                "resolving",
                "restart",
                "seamlessly",
            ],
        ) {
            continue;
        }
        let candidates = chord_candidates(line, key);
        if candidates.is_empty() {
            continue;
        }
        for group in group_candidates(line, &candidates, has_harmony) {
            if group.len() < 2 {
                continue;
            }
            if !has_harmony
                && group.iter().all(|candidate| {
                    !candidate.roman
                        && candidate.chord.bass.is_none()
                        && matches!(
                            candidate.chord.quality,
                            theory::ChordQuality::Major | theory::ChordQuality::Minor
                        )
                        && candidate.chord.display().chars().count() <= 2
                })
            {
                // `A – B – C – D – C' – B' – A'` is an arch-form label, not a
                // chord progression.
                continue;
            }
            let mut score = group.len() as i32 * 20;
            if has_harmony {
                score += 40;
            }
            if lower.contains("roman") || lower.contains("numeral") {
                score += 30;
            }
            for candidate in &group {
                if candidate.roman {
                    score += 4;
                }
                if candidate.chord.bass.is_some() {
                    score += 3;
                }
                if !matches!(
                    candidate.chord.quality,
                    theory::ChordQuality::Major | theory::ChordQuality::Minor
                ) {
                    score += 2;
                }
            }
            if best
                .as_ref()
                .is_none_or(|(best_score, _)| score > *best_score)
            {
                best = Some((
                    score,
                    group
                        .iter()
                        .map(|candidate| candidate.chord.clone())
                        .collect(),
                ));
            }
        }
    }
    best.map(|(_, progression)| progression)
}

fn chord_candidates(line: &str, key: &str) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut token_start: Option<usize> = None;
    let mut push = |start: usize, end: usize| {
        let raw = &line[start..end];
        let token = raw.trim_matches(|ch: char| {
            ch.is_whitespace()
                || matches!(
                    ch,
                    '"' | '\''
                        | '“'
                        | '”'
                        | '‘'
                        | '’'
                        | '('
                        | ')'
                        | '['
                        | ']'
                        | ','
                        | ';'
                        | ':'
                        | '.'
                        | '•'
                        | '·'
                        | '-'
                        | '–'
                        | '—'
                )
        });
        if token.is_empty() {
            return;
        }
        if let Some(chord) = Chord::parse(token) {
            let start = start + raw.find(token).unwrap_or(0);
            out.push(Candidate {
                chord,
                start,
                end: start + token.len(),
                roman: false,
            });
        } else if let Some(chord) = Chord::from_roman(token, key) {
            let start = start + raw.find(token).unwrap_or(0);
            out.push(Candidate {
                chord,
                start,
                end: start + token.len(),
                roman: true,
            });
        }
    };
    for (index, ch) in line.char_indices() {
        let is_symbol = ch.is_alphanumeric()
            || matches!(
                ch,
                '#' | 'b' | '♭' | '♯' | '\'' | '’' | '/' | '(' | ')' | '°' | 'ø'
            );
        if is_symbol {
            token_start.get_or_insert(index);
        } else if let Some(start) = token_start.take() {
            push(start, index);
        }
    }
    if let Some(start) = token_start {
        push(start, line.len());
    }
    out
}

fn group_candidates<'a>(
    line: &str,
    candidates: &'a [Candidate],
    allow_whitespace: bool,
) -> Vec<Vec<&'a Candidate>> {
    let mut groups: Vec<Vec<&Candidate>> = Vec::new();
    let mut current: Vec<&Candidate> = Vec::new();
    for candidate in candidates {
        if let Some(previous) = current.last()
            && !connector_between(line, previous.end, candidate.start, allow_whitespace)
            && !current.is_empty()
        {
            groups.push(std::mem::take(&mut current));
        }
        current.push(candidate);
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
}

fn connector_between(line: &str, start: usize, end: usize, allow_whitespace: bool) -> bool {
    if start >= end || end > line.len() {
        return false;
    }
    let between = &line[start..end];
    if between.contains(['(', ')', '.', ':', '\n']) {
        return false;
    }
    let has_separator = between.contains(['-', '–', '—', '|', ';']);
    let cleaned = between
        .trim_matches(|ch: char| {
            ch.is_whitespace()
                || matches!(
                    ch,
                    '-' | '–' | '—' | '|' | ';' | ',' | '/' | '→' | '>' | '<'
                )
        })
        .trim();
    if cleaned.is_empty() {
        return has_separator || allow_whitespace;
    }
    matches!(cleaned, "to" | "then" | "into" | "->" | "→")
}

fn find_word_occurrences(text: &str, word: &str) -> Vec<(usize, usize)> {
    let word = word.to_ascii_lowercase();
    let mut out = Vec::new();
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
            out.push((absolute, after_index));
        }
        start = after_index;
    }
    out
}

fn is_comparison_context(text: &str, start: usize) -> bool {
    let prefix = &text[..start];
    let words: Vec<&str> = prefix
        .split(|ch: char| !ch.is_ascii_alphabetic())
        .filter(|word| !word.is_empty())
        .rev()
        .take(3)
        .collect();
    words.iter().any(|word| {
        matches!(
            *word,
            "like" | "unlike" | "than" | "instead" | "replaces" | "without"
        )
    })
}

fn contains_any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| text.contains(needle))
}

fn format_clock(seconds: f64) -> String {
    let seconds = seconds.max(0.0).round() as u64;
    let minutes = seconds / 60;
    let rest = seconds % 60;
    format!("{minutes}:{rest:02}")
}

fn title_case(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAMME: &str = "Book of Spells is a through-composed, arch-form ambient tone poem at 110 BPM in G Dorian.
Section A: Opening Cadenza (~4 bars | 0:00–0:08). Harp and celesta over Gm9 to Cmaj7/G, without any percussion.
Section B: Atmospheric Exposition (~8 bars | 0:08–0:26). Congas, ride bells, pizzicato strings and vibraphone enter.
Section C: Primary Theme (~8 bars | 0:26–0:43). Nylon guitar, piano, ocarina, slow strings and Pad 1 (Fantasia), alternating Cmaj7 or E♭maj7.
Section D: Rhythmic Bridge (~6 bars | 0:43–0:56). Celesta and Choir Aahs take over; strings drop out.
Section E: Dark Climax (~6 bars | 0:56–1:09). French horns, timpani and low choir take the lead.
Section C': Reprise (~4 bars | 1:09–1:18). Piano and guitar restate the theme.
Section A': Closing Cadenza (~4 bars | 1:18–1:27). Harp and celesta fade out so the loop restarts seamlessly.";

    #[test]
    fn programme_note_yields_sections_and_fields() {
        let description = analyze(PROGRAMME);
        assert_eq!(description.title.as_deref(), Some("Book of Spells"));
        assert!((description.bpm.unwrap() - 110.0).abs() < 0.01);
        assert_eq!(description.key.as_deref(), Some("G dorian"));
        assert_eq!(description.sections.len(), 7);
        assert_eq!(description.total_bars(), Some(40));
        assert!(description.loops);
        assert!(description.estimated_seconds().unwrap() > 70.0);

        let opening = &description.sections[0];
        assert_eq!(opening.kind, SectionKind::Cadenza);
        assert!(opening.no_percussion);
        assert_eq!(
            opening
                .chords
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["Gm9", "Cmaj7/G"]
        );

        let theme = description
            .sections
            .iter()
            .find(|section| section.kind == SectionKind::Theme)
            .unwrap();
        assert!(
            theme
                .instruments
                .iter()
                .any(|instrument| instrument.name == "ocarina")
        );
        assert!(
            theme
                .instruments
                .iter()
                .any(|instrument| instrument.name == "piano")
        );
        assert!(
            theme
                .instruments
                .iter()
                .any(|instrument| instrument.name == "nylon guitar")
        );

        let bridge = description
            .sections
            .iter()
            .find(|section| section.kind == SectionKind::Bridge)
            .unwrap();
        assert!(bridge.no_strings);

        let climax = description
            .sections
            .iter()
            .find(|section| section.kind == SectionKind::Climax)
            .unwrap();
        assert!(
            climax
                .instruments
                .iter()
                .any(|instrument| instrument.name == "timpani")
        );
        assert!(
            climax
                .instruments
                .iter()
                .any(|instrument| instrument.name == "french horn")
        );

        let reprise = description
            .sections
            .iter()
            .find(|section| section.kind == SectionKind::Reprise)
            .unwrap();
        assert!(
            reprise
                .instruments
                .iter()
                .any(|instrument| instrument.name == "piano")
        );

        assert!(
            description
                .instruments
                .iter()
                .any(|instrument| instrument.name == "congas" || instrument.name == "high conga")
        );
        assert!(
            description
                .chords
                .iter()
                .any(|chord| chord.display() == "Ebmaj7")
        );
    }

    #[test]
    fn roman_progressions_become_concrete_chords() {
        let text = "Test Piece is a theme in D major at 100 bpm.
Section A: Verse (4 bars). Chords: I – IV – V7 – vi.
Section B: Chorus (4 bars). Chords: ii – V7 – I.";
        let description = analyze(text);
        assert_eq!(description.key.as_deref(), Some("D major"));
        assert_eq!(
            description.sections[0]
                .chords
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["D", "G", "A7", "Bm"]
        );
        assert_eq!(
            description.sections[1]
                .chords
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["Em", "A7", "D"]
        );
        assert_eq!(description.total_bars(), Some(8));
    }

    #[test]
    fn arch_form_letters_are_not_a_chord_progression() {
        let text = "Arch Form: A – B – C – D – C' – B' – A'.
Section A: Opening Cadenza (4 bars). Harp and celesta.";
        let description = analyze(text);
        assert!(
            !description
                .chords
                .iter()
                .any(|chord| chord.display() == "A")
        );
    }

    #[test]
    fn prose_title_and_loop_detection() {
        let description = analyze(
            "Compose a calm swamp theme called \"Mist over Lumbridge\" in G dorian, 16 bars, looping.",
        );
        assert_eq!(description.title.as_deref(), Some("Mist over Lumbridge"));
        assert_eq!(description.key.as_deref(), Some("G dorian"));
        assert!(description.loops);
    }

    #[test]
    fn lettered_sections_with_descriptive_names_are_read() {
        let text = "Suite is a theme at 100 bpm.
Main Flute Melody / A-Section (8 bars). Flute and strings.
Bridge / B-Section (4 bars). Oboe and choir.";
        let description = analyze(text);
        assert_eq!(description.sections.len(), 2);
        assert_eq!(description.sections[0].label, "A");
        assert!(description.sections[0].name.contains("Main Flute Melody"));
        assert_eq!(description.sections[1].label, "B");
        assert_eq!(description.sections[1].kind, SectionKind::Bridge);
        assert_eq!(description.total_bars(), Some(12));
    }

    #[test]
    fn key_spelling_is_preserved_from_the_text() {
        assert_eq!(
            analyze("A bright fanfare in F# major at 120 bpm")
                .key
                .as_deref(),
            Some("F# major")
        );
        assert_eq!(
            analyze("A warm theme in Bb dorian").key.as_deref(),
            Some("Bb dorian")
        );
    }

    #[test]
    fn short_prompts_autofill_the_form() {
        let description = analyze("tribal war drum arena in E dorian, 128 bpm, 24 bars, looping");
        assert_eq!(description.title.as_deref(), Some("Tribal War Drum Arena"));
        assert!((description.bpm.unwrap() - 128.0).abs() < 0.01);
        assert_eq!(description.key.as_deref(), Some("E dorian"));
        assert_eq!(description.total_bars(), Some(24));
        assert!(description.loops);
    }

    #[test]
    fn clock_ranges_can_correct_a_stated_bar_count() {
        let text = "Clock Test is a piece at 110 bpm.
Section A: Opening Cadenza (12 bars | 0:00-0:30). Harp and celesta.
Section B: Closing Cadenza (4 bars | 0:30-0:39). Harp and celesta.";
        let description = analyze(text);
        assert_eq!(description.sections[0].bars, 14);
        assert_eq!(description.sections[1].bars, 4);
        assert_eq!(description.total_bars(), Some(18));
    }

    #[test]
    fn modulation_plan_assigns_section_keys_and_return() {
        let text = "Test Splendour is a 32-bar piece in E minor at 120 bpm in 3/4.
Primary Keys. Opens in E Minor, then executes a direct major-third downward modulation to C Minor halfway through before returning to E Minor for the loop.
Section A: Intro (8 bars). Harp.
Section B: Theme (8 bars). Strings.
Section C: Bridge (8 bars). Piano.
Section D: Outro (8 bars). Harp.";
        let description = analyze(text);
        let modulation = description.modulation.as_ref().unwrap();
        assert_eq!(modulation.summary(), "E minor -> C minor -> E minor");
        assert_eq!(description.sections[0].key.as_deref(), Some("E minor"));
        assert_eq!(description.sections[1].key.as_deref(), Some("E minor"));
        assert_eq!(description.sections[2].key.as_deref(), Some("C minor"));
        assert_eq!(description.sections[3].key.as_deref(), Some("E minor"));
    }

    #[test]
    fn modulation_can_be_inferred_from_a_major_third_down() {
        let text = "Test is a 16-bar piece in E minor at 120 bpm in 4/4.
It modulates down a major third halfway through before returning to E minor for the loop.
Section A: Intro (8 bars). Harp.
Section B: Outro (8 bars). Harp.";
        let description = analyze(text);
        assert_eq!(
            description.modulation.as_ref().unwrap().summary(),
            "E minor -> C minor -> E minor"
        );
        assert_eq!(description.sections[0].key.as_deref(), Some("E minor"));
        assert_eq!(description.sections[1].key.as_deref(), Some("E minor"));
    }

    #[test]
    fn notated_baroque_themes_and_rondo_keys_are_read() {
        let text = "Baroque Test is a 48-bar chamber waltz in 3/4 at 135 BPM in C minor.
Section A: Harpsichord & Acoustic Guitar Exposition (16 bars). Harpsichord, Nylon Guitar, Acoustic Bass and Pizzicato Strings.
Section B: Relative Major Marketplace Theme (16 bars). Modulates to E♭ Major. Vibraphone, Sitar and Standard Drum Kit.
Section C: Final Statement & Cadence (16 bars). Returns to C Minor. Full chamber ensemble returns for a final pass.
4. Melody Transcriptions (Letter Notation in 3/4 Time)
A. Main Theme — Section A (C Minor | Harpsichord & Nylon Guitar)
text
Bar 1 (Cm): C5(q) G4(8) Eb5(8) D5(8) C5(8)
Bar 2 (G7/B): B4(q) G4(q) D5(q)
Use code with caution.
B. Marketplace Theme — Section B (E♭ Major | Vibraphone & Strings)
text
Bar 25 (Eb): Eb5(q) G5(q) Bb5(q)
Bar 26 (Bb/D): F5(h) D5(q)
Use code with caution.
5. General MIDI Orchestration (10 Channels)
Harpsichord, Acoustic Guitar (Nylon), Sitar, Vibraphone, String Ensemble 2 (Slow Strings), Pad 4 (Choir), FX 4 (Atmosphere), Acoustic Bass, Pizzicato Strings, Standard Drum Kit.";
        let description = analyze(text);
        assert_eq!(description.title.as_deref(), Some("Baroque Test"));
        assert!((description.bpm.unwrap() - 135.0).abs() < 0.01);
        assert_eq!(
            description.time_signature,
            TimeSignature {
                numerator: 3,
                denominator: 4
            }
        );
        assert_eq!(description.key.as_deref(), Some("C minor"));
        assert_eq!(description.total_bars(), Some(48));
        assert_eq!(
            description.modulation.as_ref().unwrap().summary(),
            "C minor -> Eb major -> C minor"
        );
        assert_eq!(description.sections.len(), 3);
        assert_eq!(description.sections[0].key.as_deref(), Some("C minor"));
        assert_eq!(description.sections[1].key.as_deref(), Some("Eb major"));
        assert_eq!(description.sections[2].key.as_deref(), Some("C minor"));
        assert!(description.sections[2].no_percussion);

        assert_eq!(description.themes.len(), 2);
        let theme_a = &description.themes[0];
        assert_eq!(theme_a.section, "A");
        assert_eq!(theme_a.key.as_deref(), Some("C minor"));
        assert_eq!(theme_a.bars, 2);
        assert_eq!(theme_a.notes.len(), 8);
        assert_eq!(theme_a.notes[0].start, 0.0);
        assert_eq!(theme_a.notes[0].duration, 1.0);
        assert_eq!(theme_a.notes[0].key, 72); // C5
        assert_eq!(theme_a.notes[1].start, 1.0);
        assert_eq!(theme_a.notes[1].key, 67); // G4
        assert_eq!(
            theme_a
                .chords
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["Cm", "G7/B"]
        );
        let theme_b = &description.themes[1];
        assert_eq!(theme_b.section, "B");
        assert_eq!(theme_b.key.as_deref(), Some("Eb major"));
        assert_eq!(theme_b.bars, 2);
        assert_eq!(theme_b.notes[0].key, 75); // Eb5
        assert_eq!(
            theme_b
                .chords
                .iter()
                .map(Chord::display)
                .collect::<Vec<_>>(),
            vec!["Eb", "Bb/D"]
        );

        let programs: Vec<u8> = description
            .instruments
            .iter()
            .map(|instrument| instrument.program)
            .collect();
        for expected in [6, 24, 104, 11, 49, 91, 99, 32, 45, 0] {
            assert!(
                programs.contains(&expected),
                "missing program {expected}: {programs:?}"
            );
        }
        assert!(
            !programs.contains(&48),
            "generic strings leaked: {programs:?}"
        );
        assert!(
            description
                .instruments
                .iter()
                .any(|instrument| instrument.name == "pad 4 choir" && instrument.program == 91)
        );
    }

    #[test]
    fn waltz_programme_reads_time_signature_and_synth_palette() {
        let text = "Splendour is a waltz in 3/4 at 120 bpm in G major.
Section A: Harp & Atmosphere Intro (24 bars | 0:00-0:36). Harp, FX 4 (Atmosphere), Slow Strings, without drums.
Section B: Main String & Flute Theme (32 bars | 0:36-1:24). String Ensemble 1, Flute, Synth Bass 2, Pizzicato Strings and Standard Drum Kit.
Section C: Piano Solo & Bell Interlude (36 bars | 1:24-2:18). Piano, Tubular Bells and FX 8 (Sci-Fi).
Section A': Harp & Violin Outro (24 bars | 3:06-3:43). Harp and sustained Violins.";
        let description = analyze(text);
        assert_eq!(
            description.time_signature,
            TimeSignature {
                numerator: 3,
                denominator: 4
            }
        );
        assert_eq!(description.sections.len(), 4);
        assert!((description.bpm.unwrap() - 120.0).abs() < 0.01);
        assert_eq!(description.key.as_deref(), Some("G major"));
        let names: Vec<&str> = description
            .instruments
            .iter()
            .map(|instrument| instrument.name.as_str())
            .collect();
        for expected in [
            "harp",
            "atmosphere",
            "slow strings",
            "strings",
            "flute",
            "synth bass",
            "pizzicato strings",
            "drum kit",
            "piano",
            "tubular bells",
            "sci-fi",
            "violins",
        ] {
            assert!(names.contains(&expected), "missing {expected}: {names:?}");
        }
        assert!(!names.contains(&"choir aahs"), "{names:?}");
        assert!(description.sections[0].no_percussion);
    }

    #[test]
    fn counterpoint_and_open_string_prose_are_not_generic_strings() {
        let instruments = detect_instruments(
            "String Counterpoint Reprise, open-string resonance, Slow Strings and Pizzicato Strings",
        );
        assert!(
            instruments
                .iter()
                .any(|instrument| instrument.program == 49)
        );
        assert!(
            instruments
                .iter()
                .any(|instrument| instrument.program == 45)
        );
        assert!(
            !instruments
                .iter()
                .any(|instrument| instrument.program == 48),
            "{instruments:?}"
        );
    }

    #[test]
    fn bassoon_is_not_a_bass() {
        let instruments = detect_instruments("bassoon and contrabass");
        assert!(
            instruments
                .iter()
                .any(|instrument| instrument.name == "bassoon")
        );
        assert!(
            instruments
                .iter()
                .any(|instrument| instrument.name == "contrabass")
        );
    }

    #[test]
    fn analysis_is_serializable_and_summarised() {
        let description = analyze(PROGRAMME);
        let analysis = description.analysis();
        assert_eq!(analysis.sections, 7);
        assert!(analysis.summary.contains("110 BPM"));
        assert!(analysis.summary.contains("G dorian"));
        let json = serde_json::to_value(&analysis).unwrap();
        assert_eq!(json["sections"], 7);
    }
}
