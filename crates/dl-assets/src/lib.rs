//! OG asset loaders for Dark Legions (`game/`).

pub mod amp;
pub mod audio;
pub mod col;
pub mod decompress;
pub mod flc;
pub mod frames;
pub mod gif;
pub mod map;
pub mod midi;
pub mod save;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AssetError {
    #[error("unexpected file size: expected {expected}, got {actual}")]
    InvalidSize { expected: usize, actual: usize },
    #[error("file too short: need at least {needed} bytes, got {actual}")]
    TooShort { needed: usize, actual: usize },
    #[error("invalid header field: {0}")]
    InvalidHeader(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}
