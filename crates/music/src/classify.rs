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
    fn osrs_timbres_are_stable() {
        assert_eq!(category_for_program(24), Timbre::Pluck);
        assert_eq!(category_for_program(48), Timbre::Strings);
        assert_eq!(category_for_program(47), Timbre::Timpani);
        assert_eq!(category_for_program(73), Timbre::Flute);
        assert_eq!(category_for_program(89), Timbre::Pad);
    }
}
