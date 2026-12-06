//! Rift's music engine: songs, composition, SoundFont rendering and the OST
//! library.
//!
//! This crate is deliberately independent of the game client and of the cache.
//! The MCP/CLI binary and the client both use the same on-disk formats:
//!
//! - `data/music/library.json` is the song library (original metadata only).
//! - `data/music/soundfonts.json` names local SF2 banks. The banks themselves
//!   live under `.cache/soundfonts/` and are never committed.
//! - `data/music.json` remains the game's OST slot file. A slot may point at a
//!   rendered WAV with `file` instead of a cache MIDI track.
//!
//! Cache MIDI is still the game's default palette. Composed songs are standard
//! MIDI and can use an OSRS or RS3 SoundFont for rendering.

pub mod audio;
pub mod classify;
pub mod compose;
pub mod description;
pub mod error;
pub mod library;
pub mod ost;
pub mod song;
pub mod soundfont;
pub mod theory;

pub use audio::{AudioClip, AudioStats};
pub use classify::{
    GM_PROGRAMS, GmFamily, Timbre, category_for_program, family_for_program, program_name,
};
pub use compose::{ComposeOptions, Composed, PromptAnalysis, analyze_prompt, compose};
pub use description::{Description, NotatedNote, NotatedTheme, analyze as analyze_description};
pub use error::{Error, Result};
pub use library::{Library, SongEntry, default_library_path, slugify};
pub use song::{Analysis, KeyChange, Note, Section, Song, TempoChange, TimeSignature};
pub use soundfont::{
    BankStatus, PresetInfo, SoundFontBank, SoundFontRegistry, default_registry_path,
    inspect_soundfont, render_midi,
};
pub use theory::{Chord, ChordQuality, Mode};
