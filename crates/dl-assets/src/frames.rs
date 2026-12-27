use crate::AssetError;

pub const DM_RECORD_SIZE: usize = 10;
pub const BDM_RECORD_SIZE: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameRecord {
    pub data_offset: u32,
    pub raw_meta: Vec<u8>,
}

impl FrameRecord {
    /// For 10-byte `.DMP`/`.DMC` records (`dm_frame_blit` `0x4B334`): `(width, height)`.
    pub fn as_dm_dims(&self) -> Option<(u8, u8)> {
        if self.raw_meta.len() != 6 {
            return None;
        }
        Some((self.raw_meta[0], self.raw_meta[1]))
    }

    /// For 12-byte `.BDM` records (`bdm_frame_blit` `0x1F08C`): `(width, height, x_off, y_off)`.
    pub fn as_bdm_rect(&self) -> Option<(u16, u16, i16, i16)> {
        if self.raw_meta.len() != 8 {
            return None;
        }
        let w = u16::from_le_bytes(self.raw_meta[0..2].try_into().unwrap());
        let h = u16::from_le_bytes(self.raw_meta[2..4].try_into().unwrap());
        let x = i16::from_le_bytes(self.raw_meta[4..6].try_into().unwrap());
        let y = i16::from_le_bytes(self.raw_meta[6..8].try_into().unwrap());
        Some((w, h, x, y))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameTable {
    pub header1: u32,
    pub header2: u32,
    pub records: Vec<FrameRecord>,
}

impl FrameTable {
    /// Parses a `.DMP` or `.DMC` frame table (8-byte header + 10-byte records).
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        Self::parse_with_stride(bytes, DM_RECORD_SIZE)
    }

    /// Parses a `.BDM` button/UI frame table (8-byte header + 12-byte records).
    pub fn parse_bdm(bytes: &[u8]) -> Result<Self, AssetError> {
        Self::parse_with_stride(bytes, BDM_RECORD_SIZE)
    }

    fn parse_with_stride(bytes: &[u8], stride: usize) -> Result<Self, AssetError> {
        if bytes.len() < 8 {
            return Err(AssetError::TooShort {
                needed: 8,
                actual: bytes.len(),
            });
        }
        let body_len = bytes.len() - 8;
        if body_len % stride != 0 {
            return Err(AssetError::InvalidHeader(format!(
                "frame table body {body_len} is not a multiple of {stride}"
            )));
        }
        let header1 = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let header2 = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let mut records = Vec::with_capacity(body_len / stride);
        for chunk in bytes[8..].chunks_exact(stride) {
            let data_offset = u32::from_le_bytes(chunk[0..4].try_into().unwrap());
            let raw_meta = chunk[4..].to_vec();
            records.push(FrameRecord {
                data_offset,
                raw_meta,
            });
        }
        Ok(Self {
            header1,
            header2,
            records,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_real_frame_tables() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        for name in ["BBER.DMP", "BERS.DMC"] {
            let path = game_dir.join(name);
            if path.exists() {
                let table = FrameTable::parse(&std::fs::read(&path).unwrap()).unwrap();
                assert!(!table.records.is_empty());
                assert_eq!(table.records[0].data_offset, 0);
                let (w, h) = table.records[0].as_dm_dims().unwrap();
                assert!(w > 0 && h > 0);
            }
        }
        let bdm = game_dir.join("DRBUT.BDM");
        if bdm.exists() {
            let table = FrameTable::parse_bdm(&std::fs::read(&bdm).unwrap()).unwrap();
            assert_eq!(table.records.len(), 160);
            assert_eq!(table.records[0].data_offset, 0);
            assert_eq!(table.records[1].data_offset, 0x18F);
        }
    }
}
