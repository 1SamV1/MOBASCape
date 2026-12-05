//! Errors shared by the music engine.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("MIDI: {0}")]
    Midi(String),
    #[error("audio: {0}")]
    Audio(String),
    #[error("soundfont: {0}")]
    SoundFont(String),
    #[error("library: {0}")]
    Library(String),
    #[error("io {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
