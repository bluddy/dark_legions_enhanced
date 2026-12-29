use crate::unit::{PlayerUnits, PLAYER_UNITS_SIZE};
use dl_assets::map::StrategicMap;
use dl_assets::save::SavedGame;
use dl_assets::AssetError;

pub const BOARD_DIM: usize = 100;
pub const BOARD_CELLS: usize = BOARD_DIM * BOARD_DIM; // 10,000

/// Bits of the visibility grid: a unit is seen there, and a Seer sees all there.
pub const SEES_UNIT: u8 = 0x02;
pub const TRUE_SIGHT: u8 = 0x08;

/// Strategic board state decoded from `DL.EXE` (`docs/architecture/board_and_units.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrategicBoard {
    pub width: u32,
    pub height: u32,
    /// `100 x 100` `u16` occupancy IDs (`byte_AE2AE`, col-major `x * 100 + y`).
    pub occupancy: Vec<u16>,
    /// `100 x 100` `u8` terrain tile indices (`byte_BC6E8`, col-major `x * 100 + y`).
    pub terrain: Vec<u8>,
    /// `100 x 100` `u8` trap grid (`board?`, `(player << 5) | trap_id`).
    pub traps: Vec<u8>,
    pub players: [PlayerUnits; 2],
    /// Neutral board objects (`owner == 2` in `unit_idxs`, e.g. rocks/boulders `ct 91..=99`): `(x, y, char_type)`.
    pub neutral_objects: Vec<(u16, u16, u8)>,
    pub orb_alive: [u16; 2],
    pub active_player: u16,
    pub time_of_day: u8,
    /// Difficulty of the computer player, `0..=4`.
    pub computer_level: u8,
}

impl StrategicBoard {
    /// Phase of day, `0..=3` = dawn, day, dusk, night (`byte_9B2ED[clock >> 1]`).
    pub fn day_phase(&self) -> u8 {
        [0, 1, 1, 1, 2, 3, 3, 3][((self.time_of_day & 0xF) >> 1) as usize]
    }

    pub fn from_saved_game(sav: &SavedGame) -> Result<Self, AssetError> {
        if sav.occupancy_grid.len() != BOARD_CELLS * 2 {
            return Err(AssetError::InvalidSize {
                expected: BOARD_CELLS * 2,
                actual: sav.occupancy_grid.len(),
            });
        }
        if sav.terrain_grid.len() != BOARD_CELLS || sav.trap_grid.len() != BOARD_CELLS {
            return Err(AssetError::InvalidSize {
                expected: BOARD_CELLS,
                actual: sav.terrain_grid.len(),
            });
        }
        // Decode OG indirected occupancy handles via `unit_idxs_raw` (`401 x (owner: u16, slot: u16)`)
        // into canonical `1..=100` (P0) / `101..=200` (P1) IDs; neutral/scenery handles (`owner == 2`)
        // map to `0` so they are never misrendered as player units.
        let decode_handle = |h: u16| -> u16 {
            if h == 0 {
                return 0;
            }
            let off = (h as usize) * 4;
            if off + 4 > sav.unit_idxs_raw.len() {
                return 0;
            }
            let owner = u16::from_le_bytes([sav.unit_idxs_raw[off], sav.unit_idxs_raw[off + 1]]);
            let slot = u16::from_le_bytes([sav.unit_idxs_raw[off + 2], sav.unit_idxs_raw[off + 3]]);
            match (owner, slot) {
                (0, 0..100) => slot + 1,
                (1, 0..100) => slot + 101,
                _ => 0,
            }
        };
        let mut neutral_objects = Vec::new();
        let p2_units_base = 2 * PLAYER_UNITS_SIZE;
        let occupancy: Vec<u16> = sav
            .occupancy_grid
            .chunks_exact(2)
            .enumerate()
            .map(|(idx, c)| {
                let h = u16::from_le_bytes([c[0], c[1]]);
                if h == 0 {
                    return 0;
                }
                let off = (h as usize) * 4;
                if off + 4 > sav.unit_idxs_raw.len() {
                    return 0;
                }
                let owner = u16::from_le_bytes([sav.unit_idxs_raw[off], sav.unit_idxs_raw[off + 1]]);
                let slot = u16::from_le_bytes([sav.unit_idxs_raw[off + 2], sav.unit_idxs_raw[off + 3]]);
                match (owner, slot) {
                    (0, 0..100) => slot + 1,
                    (1, 0..100) => slot + 101,
                    // HUGE02 has one more than a hundred.
                    (2, 0..=100) => {
                        let uoff = p2_units_base + 8 + (slot as usize) * 43;
                        let ct = sav.units_raw.get(uoff).copied().unwrap_or(96);
                        let x = (idx / BOARD_DIM) as u16;
                        let y = (idx % BOARD_DIM) as u16;
                        neutral_objects.push((x, y, ct));
                        0
                    }
                    _ => 0,
                }
            })
            .collect();
        let orb_alive = [decode_handle(sav.orb_alive[0]), decode_handle(sav.orb_alive[1])];
        let p0 = PlayerUnits::from_bytes(&sav.units_raw[0..PLAYER_UNITS_SIZE])?;
        let p1 = PlayerUnits::from_bytes(&sav.units_raw[PLAYER_UNITS_SIZE..2 * PLAYER_UNITS_SIZE])?;
        Ok(Self {
            width: sav.map_width,
            height: sav.map_height,
            occupancy,
            terrain: sav.terrain_grid.clone(),
            traps: sav.trap_grid.clone(),
            players: [p0, p1],
            neutral_objects,
            orb_alive,
            active_player: sav.active_player,
            time_of_day: sav.time_of_day,
            computer_level: sav.d98b28.min(4),
        })
    }

    /// Initializes a blank `StrategicBoard` from a parsed `.MAP` file (`setup_game_l2` `0x407FC`).
    pub fn from_map(map: &StrategicMap) -> Result<Self, AssetError> {
        if map.terrain.len() != BOARD_CELLS {
            return Err(AssetError::InvalidSize {
                expected: BOARD_CELLS,
                actual: map.terrain.len(),
            });
        }
        let empty = [0u8; PLAYER_UNITS_SIZE];
        let p0 = PlayerUnits::from_bytes(&empty)?;
        let p1 = PlayerUnits::from_bytes(&empty)?;
        // The trees and rocks: an object of kind `t` is the thing numbered `t + 89`, nobody's
        // (`0x436F4`, which takes a `0` for a `1`). None stands on water or on another (`0x5679C`).
        let mut neutral_objects: Vec<(u16, u16, u8)> = Vec::new();
        for o in &map.objects {
            let inside = (0..map.width as i32).contains(&o.x.into()) && (0..map.height as i32).contains(&o.y.into());
            let (x, y) = (o.x as u16, o.y as u16);
            if inside
                && crate::movement::terrain_class(map.terrain[x as usize * BOARD_DIM + y as usize]) != 3
                && !neutral_objects.iter().any(|&(ox, oy, _)| (ox, oy) == (x, y))
            {
                neutral_objects.push((x, y, (o.obj_type.max(1) + 89) as u8));
            }
        }
        Ok(Self {
            width: map.width,
            height: map.height,
            occupancy: vec![0u16; BOARD_CELLS],
            terrain: map.terrain.clone(),
            traps: vec![0u8; BOARD_CELLS],
            players: [p0, p1],
            neutral_objects,
            orb_alive: [0, 0],
            active_player: 0,
            time_of_day: 0,
            computer_level: 2,
        })
    }

    /// Whether a tree or a rock stands there. They belong to nobody and are not in `occupancy`.
    pub fn object_at(&self, x: i16, y: i16) -> bool {
        self.neutral_objects.iter().any(|&(ox, oy, _)| (ox as i16, oy as i16) == (x, y))
    }

    pub fn occupancy_at(&self, x: usize, y: usize) -> Option<u16> {
        if x < self.width as usize && y < self.height as usize {
            Some(self.occupancy[x * BOARD_DIM + y])
        } else {
            None
        }
    }

    pub fn terrain_at(&self, x: usize, y: usize) -> Option<u8> {
        if x < self.width as usize && y < self.height as usize {
            Some(self.terrain[x * BOARD_DIM + y])
        } else {
            None
        }
    }

    pub fn trap_at(&self, x: usize, y: usize) -> Option<u8> {
        if x < self.width as usize && y < self.height as usize {
            Some(self.traps[x * BOARD_DIM + y])
        } else {
            None
        }
    }

    /// Recomputes the 100x100 visibility grid (`byte_B3C40`, `0x3DC78` & `0x3DE28`):
    /// - `0x01`: visible tile
    /// - `0x02`: visible unit
    /// - `0x04`: own or detected trap/ring
    /// - `0x08`: true-sight aura (`[-6..+6]` around active Seer `char_type == 7`)
    pub fn compute_visibility_grid(&self, player: usize) -> Vec<u8> {
        let mut vis = vec![0u8; BOARD_CELLS];
        if player >= 2 {
            return vis;
        }
        let min_x = 3isize;
        let min_y = 3isize;
        let max_x = (self.width as isize).saturating_sub(4);
        let max_y = (self.height as isize).saturating_sub(4);

        for unit in &self.players[player].units {
            if unit.hp() == 0 {
                continue;
            }
            let ux = unit.x() as isize;
            let uy = unit.y() as isize;
            // A frozen Seer still sees (`37`), and the original forgets to ask whether that one is
            // an imitation.
            let true_sight = unit.is_true_seer() || unit.is_frozen() && unit.char_type() == 37;

            for y in (uy - 6).max(min_y)..=(uy + 6).min(max_y) {
                for x in (ux - 6).max(min_x)..=(ux + 6).min(max_x) {
                    let xy_idx = (x as usize) * BOARD_DIM + (y as usize);
                    if true_sight {
                        vis[xy_idx] |= TRUE_SIGHT;
                    }
                    let occ = self.occupancy[xy_idx];
                    if occ != 0 {
                        let (occ_owner, occ_slot) = if occ <= 100 {
                            (0usize, (occ - 1) as usize)
                        } else {
                            (1usize, (occ - 101) as usize)
                        };
                        let is_phantom = self
                            .players
                            .get(occ_owner)
                            .and_then(|p| p.units.get(occ_slot))
                            .map(|u| u.char_type() == 5)
                            .unwrap_or(false);
                        if !is_phantom || true_sight || occ_owner == player {
                            vis[xy_idx] |= SEES_UNIT;
                        }
                    }
                    let trap = self.traps[xy_idx];
                    if trap != 0 && (((trap & 0x20) >> 5) as usize == player || true_sight) {
                        vis[xy_idx] |= 0x04;
                    }
                    vis[xy_idx] |= 0x01;
                }
            }
        }
        // Rocks are drawn wherever they are, and a Troll among them must look like the others. One
        // knows one's own traps, too (`0x3DC78`).
        for unit in self.players.iter().flat_map(|p| &p.units).filter(|unit| unit.is_rock()) {
            if let Some(seen) = vis.get_mut(unit.x() as usize * BOARD_DIM + unit.y() as usize) {
                *seen |= SEES_UNIT;
            }
        }
        for (seen, trap) in vis.iter_mut().zip(&self.traps) {
            if *trap != 0 && usize::from((trap & 0x20) >> 5) == player {
                *seen |= 0x04;
            }
        }
        vis
    }

    /// Returns a reference to the `Unit` at `(x, y)` if occupied.
    pub fn unit_at(&self, x: usize, y: usize) -> Option<&crate::unit::Unit> {
        let occ = self.occupancy_at(x, y)?;
        if occ == 0 {
            return None;
        }
        let (owner, slot) = if occ <= 100 {
            (0usize, (occ - 1) as usize)
        } else if occ <= 200 {
            (1usize, (occ - 101) as usize)
        } else {
            return None;
        };
        self.players[owner].units.get(slot)
    }

    /// Returns `Unit.hp()` at `(x, y)` or `0` if empty (`board_get_unit_hp` at `0x3C2E8`).
    pub fn unit_hp_at(&self, x: usize, y: usize) -> u8 {
        self.unit_at(x, y).map(|u| u.hp()).unwrap_or(0)
    }

    /// Returns `Unit.true_type()` at `(x, y)` or `0` if empty (`board_get_unit_display_type` at `0x3C434`).
    pub fn unit_true_type_at(&self, x: usize, y: usize) -> u8 {
        self.unit_at(x, y).map(|u| u.true_type()).unwrap_or(0)
    }

    /// Finds the first unused unit slot (`0..100`) for `player_idx` (`units_get_num` at `0x56B10`).
    pub fn find_free_unit_slot(&self, player_idx: usize) -> Option<usize> {
        let units = &self.players.get(player_idx)?.units;
        units
            .iter()
            .take(100)
            .position(|u| u.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn no_scenery_stands_on_water() {
        let maps = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game/MAPS");
        for (name, left_out) in [("LARGE01.MAP", 4), ("MEDIUM04.MAP", 1), ("TINY01.MAP", 0)] {
            let map = StrategicMap::parse(&std::fs::read(maps.join(name)).unwrap()).unwrap();
            let board = StrategicBoard::from_map(&map).unwrap();
            assert_eq!(map.objects.len() - board.neutral_objects.len(), left_out, "{name}");
        }
    }

    #[test]
    fn load_board_from_real_qgm_saves() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        if !game_dir.exists() {
            return;
        }
        for i in 0..10 {
            let p = game_dir.join(format!("SLOT{i}.QGM"));
            if !p.exists() {
                continue;
            }
            let sav = SavedGame::parse(&std::fs::read(&p).unwrap()).unwrap();
            let board = StrategicBoard::from_saved_game(&sav).unwrap();
            assert!(board.width > 0 && board.width <= BOARD_DIM as u32);
            assert!(board.height > 0 && board.height <= BOARD_DIM as u32);
            assert!(board.occupancy_at(0, 0).is_some());
            assert!(board.terrain_at(0, 0).is_some());
            assert!(board.trap_at(0, 0).is_some());
        }
    }

    #[test]
    fn rocks_and_ones_own_traps_are_seen_from_afar_and_a_frozen_seer_sees() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game/SLOT0.QGM");
        let saved = SavedGame::parse(&std::fs::read(path).unwrap()).unwrap();
        let mut board = StrategicBoard::from_saved_game(&saved).unwrap();
        (board.width, board.height) = (100, 100);
        board.occupancy.fill(0);
        board.traps.fill(0);
        for player in &mut board.players {
            player.units.iter_mut().for_each(crate::board_ext::clear_unit_slot);
        }
        let mut put = |player: usize, form: u8, x: i16| {
            let unit = &mut board.players[player].units[0];
            (unit.raw[0], unit.raw[1], unit.raw[5], unit.raw[6]) = (form, form, 20, 20);
            unit.set_x(x);
            unit.set_y(40);
            board.occupancy[x as usize * BOARD_DIM + 40] = player as u16 * 100 + 1;
        };
        put(0, 7, 20);
        put(1, 6, 60);
        let at = |x: usize| x * BOARD_DIM + 40;
        (board.traps[at(70)], board.traps[at(71)]) = (17, 17 | 0x20);
        let sight = |board: &StrategicBoard| board.compute_visibility_grid(0);
        assert_eq!([60, 70, 71].map(|x| sight(&board)[at(x)]), [0, 4, 0]);
        board.players[1].units[0].set_char_type(97);
        assert_eq!(sight(&board)[at(60)], SEES_UNIT);
        board.players[0].units[0].set_char_type(37);
        board.players[0].units[0].set_frozen_turns(3);
        assert_ne!(sight(&board)[at(22)] & TRUE_SIGHT, 0);
        // Any other does not.
        board.players[0].units[0].set_char_type(33);
        assert_eq!(sight(&board)[at(22)] & TRUE_SIGHT, 0);
    }
}
