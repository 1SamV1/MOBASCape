//! General MIDI instrument classification.
//!
//! OSRS (and the community SF2 dumps) use General MIDI program numbers, so a
//! patch number is enough to describe the sound family. The timbre names are
//! the ones used by the engine and by the MCP tools when a composer asks for
//! "a plucked lead" or "a bowed pad".

/// The sixteen General MIDI families.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GmFamily {
    Piano,
    ChromaticPercussion,
    Organ,
    Guitar,
    Bass,
    Strings,
    Ensemble,
    Brass,
    Reed,
    Pipe,
    SynthLead,
    SynthPad,
    SynthEffects,
    Ethnic,
    Percussive,
    SoundEffects,
}

impl GmFamily {
    pub const ALL: [Self; 16] = [
        Self::Piano,
        Self::ChromaticPercussion,
        Self::Organ,
        Self::Guitar,
        Self::Bass,
        Self::Strings,
        Self::Ensemble,
        Self::Brass,
        Self::Reed,
        Self::Pipe,
        Self::SynthLead,
        Self::SynthPad,
        Self::SynthEffects,
        Self::Ethnic,
        Self::Percussive,
        Self::SoundEffects,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Piano => "piano",
            Self::ChromaticPercussion => "chromatic percussion",
            Self::Organ => "organ",
            Self::Guitar => "guitar",
            Self::Bass => "bass",
            Self::Strings => "strings",
            Self::Ensemble => "ensemble",
            Self::Brass => "brass",
            Self::Reed => "reed",
            Self::Pipe => "pipe",
            Self::SynthLead => "synth lead",
            Self::SynthPad => "synth pad",
            Self::SynthEffects => "synth effects",
            Self::Ethnic => "ethnic",
            Self::Percussive => "percussive",
            Self::SoundEffects => "sound effects",
        }
    }

    pub fn from_program(program: u8) -> Self {
        Self::ALL[(program.min(127) / 8) as usize]
    }
}

/// The smaller timbre vocabulary the OSRS palette actually needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Timbre {
    Piano,
    Pluck,
    Bell,
    Organ,
    Bass,
    Strings,
    Choir,
    Brass,
    Reed,
    Flute,
    Timpani,
    Lead,
    Pad,
    Percussion,
    Fx,
}

impl Timbre {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Piano => "piano",
            Self::Pluck => "pluck",
            Self::Bell => "bell",
            Self::Organ => "organ",
            Self::Bass => "bass",
            Self::Strings => "strings",
            Self::Choir => "choir",
            Self::Brass => "brass",
            Self::Reed => "reed",
            Self::Flute => "flute",
            Self::Timpani => "timpani",
            Self::Lead => "lead",
            Self::Pad => "pad",
            Self::Percussion => "percussion",
            Self::Fx => "fx",
        }
    }
}

/// General MIDI Level 1 program names, indexed by program number.
pub const GM_PROGRAMS: [&str; 128] = [
    "Acoustic Grand Piano",
    "Bright Acoustic Piano",
    "Electric Grand Piano",
    "Honky-tonk Piano",
    "Electric Piano 1",
    "Electric Piano 2",
    "Harpsichord",
    "Clavinet",
    "Celesta",
    "Glockenspiel",
    "Music Box",
    "Vibraphone",
    "Marimba",
    "Xylophone",
    "Tubular Bells",
    "Dulcimer",
    "Drawbar Organ",
    "Percussive Organ",
    "Rock Organ",
    "Church Organ",
    "Reed Organ",
    "Accordion",
    "Harmonica",
    "Tango Accordion",
    "Acoustic Guitar (nylon)",
    "Acoustic Guitar (steel)",
    "Electric Guitar (jazz)",
    "Electric Guitar (clean)",
    "Electric Guitar (muted)",
    "Overdriven Guitar",
    "Distortion Guitar",
    "Guitar Harmonics",
    "Acoustic Bass",
    "Electric Bass (finger)",
    "Electric Bass (pick)",
    "Fretless Bass",
    "Slap Bass 1",
    "Slap Bass 2",
    "Synth Bass 1",
    "Synth Bass 2",
    "Violin",
    "Viola",
    "Cello",
    "Contrabass",
    "Tremolo Strings",
    "Pizzicato Strings",
    "Orchestral Harp",
    "Timpani",
    "String Ensemble 1",
    "String Ensemble 2",
    "SynthStrings 1",
    "SynthStrings 2",
    "Choir Aahs",
    "Voice Oohs",
    "Synth Voice",
    "Orchestra Hit",
    "Trumpet",
    "Trombone",
    "Tuba",
    "Muted Trumpet",
    "French Horn",
    "Brass Section",
    "SynthBrass 1",
    "SynthBrass 2",
    "Soprano Sax",
    "Alto Sax",
    "Tenor Sax",
    "Baritone Sax",
    "Oboe",
    "English Horn",
    "Bassoon",
    "Clarinet",
    "Piccolo",
    "Flute",
    "Recorder",
    "Pan Flute",
    "Blown Bottle",
    "Shakuhachi",
    "Whistle",
    "Ocarina",
    "Lead 1 (square)",
    "Lead 2 (sawtooth)",
    "Lead 3 (calliope)",
    "Lead 4 (chiff)",
    "Lead 5 (charang)",
    "Lead 6 (voice)",
    "Lead 7 (fifths)",
    "Lead 8 (bass + lead)",
    "Pad 1 (new age)",
    "Pad 2 (warm)",
    "Pad 3 (polysynth)",
    "Pad 4 (choir)",
    "Pad 5 (bowed)",
    "Pad 6 (metallic)",
    "Pad 7 (halo)",
    "Pad 8 (sweep)",
    "FX 1 (rain)",
    "FX 2 (soundtrack)",
    "FX 3 (crystal)",
    "FX 4 (atmosphere)",
    "FX 5 (brightness)",
    "FX 6 (goblins)",
    "FX 7 (echoes)",
    "FX 8 (sci-fi)",
    "Sitar",
    "Banjo",
    "Shamisen",
    "Koto",
    "Kalimba",
    "Bag pipe",
    "Fiddle",
    "Shanai",
    "Tinkle Bell",
    "Agogo",
    "Steel Drums",
    "Woodblock",
    "Taiko Drum",
    "Melodic Tom",
    "Synth Drum",
    "Reverse Cymbal",
    "Guitar Fret Noise",
    "Breath Noise",
    "Seashore",
    "Bird Tweet",
    "Telephone Ring",
    "Helicopter",
    "Applause",
    "Gunshot",
];

/// Display name for a GM program. Out-of-range values clamp to the palette.
pub fn program_name(program: u8) -> &'static str {
    GM_PROGRAMS[program.min(127) as usize]
}

pub fn family_for_program(program: u8) -> GmFamily {
    GmFamily::from_program(program)
}

/// A coarse, composition-friendly classification for a GM program.
pub fn category_for_program(program: u8) -> Timbre {
    match program {
        0..=7 => Timbre::Piano,
        8..=15 => Timbre::Bell,
        16..=23 => Timbre::Organ,
        24..=31 => Timbre::Pluck,
        32..=39 => Timbre::Bass,
        40..=46 => Timbre::Strings,
        47 => Timbre::Timpani,
        48..=51 => Timbre::Strings,
        52..=55 => Timbre::Choir,
        56..=63 => Timbre::Brass,
        64..=71 => Timbre::Reed,
        72..=79 => Timbre::Flute,
        80..=87 => Timbre::Lead,
        88..=95 => Timbre::Pad,
        96..=103 => Timbre::Fx,
        104..=111 => Timbre::Pluck,
        112..=119 => Timbre::Percussion,
        120..=127 => Timbre::Fx,
        _ => Timbre::Fx,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gm_families_cover_all_programs() {
        assert_eq!(family_for_program(0), GmFamily::Piano);
        assert_eq!(family_for_program(31), GmFamily::Guitar);
        assert_eq!(family_for_program(56), GmFamily::Brass);
        assert_eq!(family_for_program(127), GmFamily::SoundEffects);
    }

    #[test]
    fn gm_program_names_cover_the_palette() {
        assert_eq!(program_name(6), "Harpsichord");
        assert_eq!(program_name(24), "Acoustic Guitar (nylon)");
        assert_eq!(program_name(45), "Pizzicato Strings");
        assert_eq!(program_name(49), "String Ensemble 2");
        assert_eq!(program_name(91), "Pad 4 (choir)");
        assert_eq!(program_name(99), "FX 4 (atmosphere)");
        assert_eq!(program_name(104), "Sitar");
        assert_eq!(program_name(255), "Gunshot");
    }

    #[test]
    fn osrs_timbres_are_stable() {
        assert_eq!(category_for_program(24), Timbre::Pluck);
        assert_eq!(category_for_program(48), Timbre::Strings);
        assert_eq!(category_for_program(47), Timbre::Timpani);
        assert_eq!(category_for_program(73), Timbre::Flute);
        assert_eq!(category_for_program(89), Timbre::Pad);
    }
}
