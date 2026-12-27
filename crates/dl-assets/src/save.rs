use crate::AssetError;

pub const GAM_FILE_SIZE: usize = 89_179;

/// Complete 89,179-byte `.GAM` / `.QGM` / `AUTO0.SGM` saved game state (`0x4810C`, `0x4896C`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedGame {
    pub occupancy_grid: Vec<u8>,       // 0x4E20 (20,000 B: 100x100 u16)
    pub trap_grid: Vec<u8>,            // 0x2710 (10,000 B: 100x100 u8)
    pub orb_alive: [u16; 2],           // 0x0004
    pub units_raw: Vec<u8>,            // 0x3348 (13,128 B: 3 x 0x1118 PlayerUnits)
    pub unit_idxs_raw: Vec<u8>,        // 0x0644 (1,604 B)
    pub char_moves_left_raw: Vec<u8>,  // 0x0190 (400 B)
    pub active_player: u16,            // 0x0002
    pub player_is_human: [u8; 2],      // 0x0002
    pub some_struct_arr: Vec<u8>,      // 0x0960 (2,400 B)
    pub some_val_0: u16,               // 0x0002
    pub terrain_grid: Vec<u8>,         // 0x2710 (10,000 B: 100x100 u8)
    pub arena_amp: [u8; 240],          // 0x00F0 (240 B)
    pub viewport_x: i32,               // 0x0004
    pub viewport_y: i32,               // 0x0004
    pub small_arr: [u8; 8],            // 0x0008
    pub unit_info_raw: Vec<u8>,        // 0x01F4 (500 B)
    pub num_units_flag: u8,            // 0x0001
    pub d18f8_raw: Vec<u8>,            // 0x00C8 (200 B)
    pub d988ac: u32,                   // 0x0004
    pub ai_threat_grid: Vec<u8>,       // 0x7530 (30,000 B: 100x100x3)
    pub map_width: u32,                // 0x0004
    pub map_height: u32,               // 0x0004
    pub b8afe_raw: Vec<u8>,            // 0x00C8 (200 B)
    pub d96022: u16,                   // 0x0002
    pub d98b28: u8,                    // 0x0001
    pub time_of_day: u8,               // 0x0001
    pub board3_raw: Vec<u8>,           // 0x00C8 (200 B)
    pub d1470_raw: Vec<u8>,            // 0x0064 (100 B)
    pub d1656_raw: [u8; 5],            // 0x0005
    pub d98540: u8,                    // 0x0001
    pub moves_remaining: i32,          // 0x0004
    pub moves_per_turn_limit: i32,     // 0x0004
    pub d15a3_raw: Vec<u8>,            // 0x0096 (150 B)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let s = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        s
    }
    fn u8(&mut self) -> u8 {
        self.take(1)[0]
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take(2).try_into().unwrap())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.take(4).try_into().unwrap())
    }
}

impl SavedGame {
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() != GAM_FILE_SIZE {
            return Err(AssetError::InvalidSize {
                expected: GAM_FILE_SIZE,
                actual: bytes.len(),
            });
        }
        let mut c = Cursor { bytes, pos: 0 };
        let occupancy_grid = c.take(0x4E20).to_vec();
        let trap_grid = c.take(0x2710).to_vec();
        let orb_alive = [c.u16(), c.u16()];
        let units_raw = c.take(0x3348).to_vec();
        let unit_idxs_raw = c.take(0x0644).to_vec();
        let char_moves_left_raw = c.take(0x0190).to_vec();
        let active_player = c.u16();
        let player_is_human = [c.u8(), c.u8()];
        let some_struct_arr = c.take(0x0960).to_vec();
        let some_val_0 = c.u16();
        let terrain_grid = c.take(0x2710).to_vec();
        let arena_amp: [u8; 240] = c.take(0x00F0).try_into().unwrap();
        let viewport_x = c.i32();
        let viewport_y = c.i32();
        let small_arr: [u8; 8] = c.take(0x0008).try_into().unwrap();
        let unit_info_raw = c.take(0x01F4).to_vec();
        let num_units_flag = c.u8();
        let d18f8_raw = c.take(0x00C8).to_vec();
        let d988ac = c.u32();
        let ai_threat_grid = c.take(0x7530).to_vec();
        let map_width = c.u32();
        let map_height = c.u32();
        let b8afe_raw = c.take(0x00C8).to_vec();
        let d96022 = c.u16();
        let d98b28 = c.u8();
        let time_of_day = c.u8();
        let board3_raw = c.take(0x00C8).to_vec();
        let d1470_raw = c.take(0x0064).to_vec();
        let d1656_raw: [u8; 5] = c.take(0x0005).try_into().unwrap();
        let d98540 = c.u8();
        let moves_remaining = c.i32();
        let moves_per_turn_limit = c.i32();
        let d15a3_raw = c.take(0x0096).to_vec();
        debug_assert_eq!(c.pos, GAM_FILE_SIZE);

        Ok(Self {
            occupancy_grid,
            trap_grid,
            orb_alive,
            units_raw,
            unit_idxs_raw,
            char_moves_left_raw,
            active_player,
            player_is_human,
            some_struct_arr,
            some_val_0,
            terrain_grid,
            arena_amp,
            viewport_x,
            viewport_y,
            small_arr,
            unit_info_raw,
            num_units_flag,
            d18f8_raw,
            d988ac,
            ai_threat_grid,
            map_width,
            map_height,
            b8afe_raw,
            d96022,
            d98b28,
            time_of_day,
            board3_raw,
            d1470_raw,
            d1656_raw,
            d98540,
            moves_remaining,
            moves_per_turn_limit,
            d15a3_raw,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(GAM_FILE_SIZE);
        out.extend_from_slice(&self.occupancy_grid);
        out.extend_from_slice(&self.trap_grid);
        out.extend_from_slice(&self.orb_alive[0].to_le_bytes());
        out.extend_from_slice(&self.orb_alive[1].to_le_bytes());
        out.extend_from_slice(&self.units_raw);
        out.extend_from_slice(&self.unit_idxs_raw);
        out.extend_from_slice(&self.char_moves_left_raw);
        out.extend_from_slice(&self.active_player.to_le_bytes());
        out.extend_from_slice(&self.player_is_human);
        out.extend_from_slice(&self.some_struct_arr);
        out.extend_from_slice(&self.some_val_0.to_le_bytes());
        out.extend_from_slice(&self.terrain_grid);
        out.extend_from_slice(&self.arena_amp);
        out.extend_from_slice(&self.viewport_x.to_le_bytes());
        out.extend_from_slice(&self.viewport_y.to_le_bytes());
        out.extend_from_slice(&self.small_arr);
        out.extend_from_slice(&self.unit_info_raw);
        out.push(self.num_units_flag);
        out.extend_from_slice(&self.d18f8_raw);
        out.extend_from_slice(&self.d988ac.to_le_bytes());
        out.extend_from_slice(&self.ai_threat_grid);
        out.extend_from_slice(&self.map_width.to_le_bytes());
        out.extend_from_slice(&self.map_height.to_le_bytes());
        out.extend_from_slice(&self.b8afe_raw);
        out.extend_from_slice(&self.d96022.to_le_bytes());
        out.push(self.d98b28);
        out.push(self.time_of_day);
        out.extend_from_slice(&self.board3_raw);
        out.extend_from_slice(&self.d1470_raw);
        out.extend_from_slice(&self.d1656_raw);
        out.push(self.d98540);
        out.extend_from_slice(&self.moves_remaining.to_le_bytes());
        out.extend_from_slice(&self.moves_per_turn_limit.to_le_bytes());
        out.extend_from_slice(&self.d15a3_raw);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn roundtrip_all_real_gam_and_qgm() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        if !game_dir.exists() {
            return;
        }
        let mut count = 0;
        for i in 0..10 {
            for ext in ["GAM", "QGM"] {
                let path = game_dir.join(format!("SLOT{i}.{ext}"));
                if path.exists() {
                    let bytes = std::fs::read(&path).unwrap();
                    let sav = SavedGame::parse(&bytes).unwrap();
                    assert!(sav.map_width <= 100 && sav.map_height <= 100);
                    assert_eq!(sav.to_bytes(), bytes, "roundtrip mismatch on {path:?}");
                    count += 1;
                }
            }
        }
        assert_eq!(count, 20);
    }
}

pub const ARM_FILE_SIZE: usize = 4_380;
pub const PLAYER_UNITS_SIZE: usize = 0x1118;
pub const SLOT_NAME_LEN: usize = 15;
pub const NUM_SLOTS: usize = 10;
pub const PREFS_FILE_SIZE: usize = 47;

/// 4,380-byte `SLOT0..9.ARM` saved army (`0x48754`, `0x48808`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedArmy {
    pub army_cost: i32,
    pub player_units_raw: Vec<u8>, // 0x1118 (4,376 B)
}

impl SavedArmy {
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() != ARM_FILE_SIZE {
            return Err(AssetError::InvalidSize {
                expected: ARM_FILE_SIZE,
                actual: bytes.len(),
            });
        }
        let army_cost = i32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let player_units_raw = bytes[4..].to_vec();
        Ok(Self {
            army_cost,
            player_units_raw,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(ARM_FILE_SIZE);
        out.extend_from_slice(&self.army_cost.to_le_bytes());
        out.extend_from_slice(&self.player_units_raw);
        out
    }

    pub fn num_units(&self) -> i32 {
        i32::from_le_bytes(self.player_units_raw[4..8].try_into().unwrap())
    }
}

/// `SAVES.ARM` / `QSTART.GAM` (150 B) or `SAVES.GAM` (152 B) slot name table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotNames {
    pub names: [String; NUM_SLOTS],
    pub trailing: Option<u16>,
}

impl SlotNames {
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        let base = NUM_SLOTS * SLOT_NAME_LEN;
        if bytes.len() != base && bytes.len() != base + 2 {
            return Err(AssetError::InvalidSize {
                expected: base,
                actual: bytes.len(),
            });
        }
        let names = std::array::from_fn(|i| {
            let slice = &bytes[i * SLOT_NAME_LEN..(i + 1) * SLOT_NAME_LEN];
            let end = slice.iter().position(|&b| b == 0).unwrap_or(SLOT_NAME_LEN);
            String::from_utf8_lossy(&slice[..end]).into_owned()
        });
        let trailing = if bytes.len() == base + 2 {
            Some(u16::from_le_bytes(bytes[base..base + 2].try_into().unwrap()))
        } else {
            None
        };
        Ok(Self { names, trailing })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(NUM_SLOTS * SLOT_NAME_LEN + 2);
        for name in &self.names {
            let mut slot = [0u8; SLOT_NAME_LEN];
            let bytes = name.as_bytes();
            let n = bytes.len().min(SLOT_NAME_LEN);
            slot[..n].copy_from_slice(&bytes[..n]);
            out.extend_from_slice(&slot);
        }
        if let Some(tr) = self.trailing {
            out.extend_from_slice(&tr.to_le_bytes());
        }
        out
    }
}

/// 47-byte `PREFS.SK` (`preferences_open` `0x5153C`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefs {
    pub control_1: u8,
    pub control_2: u8,
    pub music_volume: u8,
    pub sfx_volume: u8,
    pub raw: [u8; PREFS_FILE_SIZE],
}

impl Prefs {
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() != PREFS_FILE_SIZE {
            return Err(AssetError::InvalidSize {
                expected: PREFS_FILE_SIZE,
                actual: bytes.len(),
            });
        }
        Ok(Self {
            control_1: bytes[0],
            control_2: bytes[1],
            music_volume: bytes[4],
            sfx_volume: bytes[5],
            raw: bytes.try_into().unwrap(),
        })
    }
}

#[cfg(test)]
mod extra_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_real_arm_slots_and_prefs() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        if !game_dir.exists() {
            return;
        }
        let mut arm_count = 0;
        for i in 0..10 {
            let p = game_dir.join(format!("SLOT{i}.ARM"));
            if p.exists() {
                let bytes = std::fs::read(&p).unwrap();
                let arm = SavedArmy::parse(&bytes).unwrap();
                assert!(arm.num_units() >= 0);
                assert_eq!(arm.to_bytes(), bytes);
                arm_count += 1;
            }
        }
        assert_eq!(arm_count, 9);

        for name in ["SAVES.ARM", "QSTART.GAM", "SAVES.GAM"] {
            let p = game_dir.join(name);
            if p.exists() {
                let slots = SlotNames::parse(&std::fs::read(&p).unwrap()).unwrap();
                assert!(!slots.names[0].is_empty());
            }
        }

        let prefs_path = game_dir.join("PREFS.SK");
        if prefs_path.exists() {
            let prefs = Prefs::parse(&std::fs::read(&prefs_path).unwrap()).unwrap();
            assert!(prefs.music_volume <= 100 && prefs.sfx_volume <= 100);
        }
    }
}
