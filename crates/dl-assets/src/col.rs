use crate::AssetError;

pub const COL_FILE_SIZE: usize = 776;
pub const PALETTE_LEN: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    pub file_size: u32,
    pub meta: u32,
    pub rgb8: [[u8; 3]; PALETTE_LEN],
}

impl Palette {
    /// Parses a 776-byte `.COL` file (8-byte header + 256 RGB8 triplets).
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() != COL_FILE_SIZE {
            return Err(AssetError::InvalidSize {
                expected: COL_FILE_SIZE,
                actual: bytes.len(),
            });
        }
        let file_size = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let meta = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let mut rgb8 = [[0u8; 3]; PALETTE_LEN];
        for (i, slot) in rgb8.iter_mut().enumerate() {
            let base = 8 + i * 3;
            *slot = [bytes[base], bytes[base + 1], bytes[base + 2]];
        }
        Ok(Self {
            file_size,
            meta,
            rgb8,
        })
    }

    /// Converts 8-bit RGB to 6-bit VGA DAC (`>> 2`), matching `map_read` (`0x516B8`).
    pub fn to_vga6(&self) -> [[u8; 3]; PALETTE_LEN] {
        let mut out = [[0u8; 3]; PALETTE_LEN];
        for (dst, src) in out.iter_mut().zip(self.rgb8.iter()) {
            *dst = [src[0] >> 2, src[1] >> 2, src[2] >> 2];
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_real_col_files() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let silk = game_dir.join("SILK.COL");
        if !silk.exists() {
            return;
        }
        let bytes = std::fs::read(&silk).unwrap();
        let pal = Palette::parse(&bytes).unwrap();
        assert_eq!(pal.file_size, 776);
        let vga = pal.to_vga6();
        assert_eq!(vga[1], [2, 2, 2]);
    }
}
