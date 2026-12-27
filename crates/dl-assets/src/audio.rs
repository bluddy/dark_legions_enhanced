//! OG `.RAW` unsigned 8-bit PCM (11,025 Hz) and `SOUND.CFG` (59B) loaders.
//!
//! Ported from `DL.EXE`:
//! - `sound_init_l2` (`0x52E38`): 11,025 Hz digital sample rate
//! - `file_read` (`0x53E84`): loads `.RAW` PCM up to `0xC740` (51,008) bytes per slot
//! - `sound_cfg_process` (`0x54C68`): parses 59-byte `SOUND.CFG`

use crate::AssetError;

pub const OG_SAMPLE_RATE_HZ: u32 = 11_025;
pub const OG_SOUND_SLOT_MAX_BYTES: usize = 0xC740;
pub const SOUND_CFG_SIZE: usize = 59;

/// Unsigned 8-bit mono PCM sound loaded from a `.RAW` file (`0x53E84`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPcmSound {
    pub sample_rate: u32,
    pub samples: Vec<u8>,
}

impl RawPcmSound {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self {
            sample_rate: OG_SAMPLE_RATE_HZ,
            samples: bytes.to_vec(),
        }
    }

    /// Converts unsigned 8-bit PCM (`0..=255`) to signed `f32` (`-1.0..=1.0`) for modern audio sinks.
    pub fn to_f32_samples(&self) -> Vec<f32> {
        self.samples
            .iter()
            .map(|&s| (s as f32 - 128.0) / 128.0)
            .collect()
    }
}

/// 59-byte `SOUND.CFG` driver configuration (`sound_cfg_process` at `0x54C68`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundConfig {
    pub raw: [u8; SOUND_CFG_SIZE],
}

impl SoundConfig {
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() != SOUND_CFG_SIZE {
            return Err(AssetError::InvalidSize {
                expected: SOUND_CFG_SIZE,
                actual: bytes.len(),
            });
        }
        Ok(Self {
            raw: bytes.try_into().unwrap(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn loads_real_raw_pcm_samples() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let bytes = std::fs::read(game_dir.join("BUTTON.RAW")).expect("read BUTTON.RAW");
        assert!(!bytes.is_empty());
        assert!(bytes.len() <= OG_SOUND_SLOT_MAX_BYTES);
        let pcm = RawPcmSound::from_bytes(&bytes);
        assert_eq!(pcm.sample_rate, 11_025);
        let f32s = pcm.to_f32_samples();
        assert_eq!(f32s.len(), bytes.len());
    }
}
