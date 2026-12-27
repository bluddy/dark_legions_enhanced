use crate::AssetError;

pub const AMP_ARENA_SIZE: usize = 240;
pub const AMP_COLS: usize = 20;
pub const AMP_ROWS: usize = 12;

/// 20x12 combat arena obstacle/tile grid (`sub_22AF0` `0x22AF0`, `sub_2042C` `0x2042C`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArenaObstacleMap {
    pub tiles: [u8; AMP_ARENA_SIZE],
}

impl ArenaObstacleMap {
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() != AMP_ARENA_SIZE {
            return Err(AssetError::InvalidSize {
                expected: AMP_ARENA_SIZE,
                actual: bytes.len(),
            });
        }
        Ok(Self {
            tiles: bytes.try_into().unwrap(),
        })
    }

    pub fn tile(&self, col: usize, row: usize) -> Option<u8> {
        if col < AMP_COLS && row < AMP_ROWS {
            Some(self.tiles[col * AMP_ROWS + row])
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_all_real_arena_amps() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        if !game_dir.exists() {
            return;
        }
        let mut count = 0;
        for entry in std::fs::read_dir(&game_dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) == Some("AMP")
                && std::fs::metadata(&path).unwrap().len() as usize == AMP_ARENA_SIZE
            {
                let bytes = std::fs::read(&path).unwrap();
                let amp = ArenaObstacleMap::parse(&bytes).unwrap();
                assert!(amp.tile(0, 0).is_some());
                assert!(amp.tile(AMP_COLS, 0).is_none());
                count += 1;
            }
        }
        assert_eq!(count, 60);
    }
}
