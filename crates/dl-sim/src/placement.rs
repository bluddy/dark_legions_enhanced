//! Army placement rules for traps and characters (`place_pieces` at `0x39050`).
//!
//! Ported from `DL.EXE`:
//! - `0x399C5..0x399D5`: traps cannot be placed on water (`terrain_class == 3`) or void/mountain (`6`)
//! - `0x399F2..0x39A01`: trap byte encoded as `(player_idx << 5) + (trap_type as u8)`
//! - `0x39AF6..0x39B28`: units cannot be placed on void/mountain (`6`), and water (`3`)
//!   allows only Water Elemental (`9`) or Shapeshifter (`15`) morphed as `9`

use crate::board::StrategicBoard;
use crate::specials::take_form;
use crate::board_ext::clear_unit_slot;
use crate::movement::{decode_unit_id, in_playable_bounds, terrain_class};
use crate::templates::CHAR_TEMPLATES;
use crate::traps::TrapType;
use crate::unit::{Unit, UNIT_SIZE};

/// Scales starting AI credits by the OG `CREDITS` / `COMPUTER LEVEL` option (`setup_credits_scale` `0x40CF4`).
/// `0 -> 50%`, `1 -> 75%`, `2 -> 100%`, `3 -> 150%`, `4 -> 200%`.
pub fn setup_credits_scale(base_credits: i32, level: u8) -> i32 {
    match level {
        0 => (base_credits * 50) / 100,
        1 => (base_credits * 75) / 100,
        3 => (base_credits * 150) / 100,
        4 => base_credits * 2,
        _ => base_credits,
    }
}

/// Whether a player may place something on row `y` before the game (`0x39050`): traps on their half
/// of the board, units only on the last quarter. Player 0 is at the bottom.
pub fn is_in_placement_zone(player_idx: usize, y: usize, height: usize, trap: bool) -> bool {
    let (half, quarter) = (height / 2, height / 4);
    match player_idx {
        0 => y > half && (trap || y + quarter + 1 >= height),
        1 => y + 1 < half && (trap || y <= quarter),
        _ => false,
    }
}

/// Returns `true` if a trap can be placed at `(x, y)` (`0x399C5..0x399D5`).
pub fn can_place_trap(board: &StrategicBoard, x: usize, y: usize) -> bool {
    if !in_playable_bounds(board, x as i16, y as i16) {
        return false;
    }
    if board.occupancy_at(x, y).unwrap_or(1) != 0 || board.object_at(x as i16, y as i16) {
        return false;
    }
    if board.trap_at(x, y).unwrap_or(1) != 0 {
        return false;
    }
    let tile = board.terrain_at(x, y).unwrap_or(0);
    let class = terrain_class(tile);
    class != 3 && class != 6
}

/// Places a trap owned by `player_idx` at `(x, y)` (`0x399F2..0x39A01`).
pub fn place_trap(
    board: &mut StrategicBoard,
    player_idx: usize,
    trap_type: TrapType,
    x: usize,
    y: usize,
) -> bool {
    if player_idx >= 2 || !can_place_trap(board, x, y) {
        return false;
    }
    let idx = x * 100 + y;
    if idx >= board.traps.len() {
        return false;
    }
    board.traps[idx] = ((player_idx as u8) << 5) + (trap_type as u8);
    true
}

/// Returns `true` if a unit of `char_type` (with `effective_type` for Shapeshifter `15`)
/// can be placed at `(x, y)` (`0x39AF6..0x39B28`).
pub fn can_place_unit(
    board: &StrategicBoard,
    char_type: u8,
    effective_type: u8,
    x: usize,
    y: usize,
) -> bool {
    if !in_playable_bounds(board, x as i16, y as i16) {
        return false;
    }
    if board.occupancy_at(x, y).unwrap_or(1) != 0 || board.object_at(x as i16, y as i16) {
        return false;
    }
    if board.trap_at(x, y).unwrap_or(1) != 0 {
        return false;
    }
    let tile = board.terrain_at(x, y).unwrap_or(0);
    let class = terrain_class(tile);
    if class == 6 {
        return false;
    }
    if class == 3 {
        let is_water_elem = char_type == 9;
        let is_water_morph = char_type == 15 && effective_type == 9;
        if !is_water_elem && !is_water_morph {
            return false;
        }
    }
    true
}

/// A freshly recruited unit of `char_type` (`board_create_unit` `0x565EC`). `effective_type` is the
/// form a Shape Shifter starts in (`0x39050`), and the same type for everyone else.
pub fn new_unit(char_type: u8, effective_type: u8) -> Option<Unit> {
    let tmpl = CHAR_TEMPLATES.get(char_type as usize)?;
    let mut raw = [0u8; UNIT_SIZE];
    raw[0x00] = char_type;
    raw[0x01] = char_type;
    raw[0x05] = tmpl.max_life_force;
    raw[0x06] = tmpl.max_life_force;
    raw[0x07] = tmpl.revitalization as u8;
    raw[0x08] = tmpl.stamina;
    raw[0x09] = tmpl.stamina;
    raw[0x0A] = tmpl.stamina_regen_delay;
    raw[0x0B] = tmpl.strength;
    raw[0x0F] = tmpl.agility; // battle speed class
    raw[0x10] = tmpl.move_points;
    match char_type {
        // Vampires and Wraiths start below their maximum lifeforce.
        12 => raw[0x05] = 90,
        13 => raw[0x05] = 25,
        15 => raw[0x02] = 1,
        _ => {}
    }
    let mut unit = Unit::from_bytes(&raw).ok()?;
    if effective_type != char_type && take_form(&mut unit, effective_type, false) && effective_type == 13 {
        unit.set_hp(25);
    }
    Some(unit)
}

/// Places a unit from `CHAR_TEMPLATES` into `board` for `player_idx` at `(x, y)` (`0x39B2E..0x39BEF`).
pub fn place_unit(
    board: &mut StrategicBoard,
    player_idx: usize,
    char_type: u8,
    effective_type: u8,
    x: usize,
    y: usize,
) -> Option<usize> {
    if player_idx >= 2 || !can_place_unit(board, char_type, effective_type, x, y) {
        return None;
    }
    let slot = board.find_free_unit_slot(player_idx)?;
    let mut unit = new_unit(char_type, effective_type)?;
    unit.set_x(x as i16);
    unit.set_y(y as i16);

    board.players[player_idx].units[slot] = unit;
    let unit_id = if player_idx == 0 {
        (slot + 1) as u16
    } else {
        (slot + 101) as u16
    };
    let occ_idx = x * 100 + y;
    if occ_idx < board.occupancy.len() {
        board.occupancy[occ_idx] = unit_id;
    }
    Some(slot)
}

/// Takes a unit back off the board while the armies are being placed (`0x39050`).
/// Returns its type and its rings, for the player to place again.
pub fn take_back_unit(board: &mut StrategicBoard, unit_id: u16) -> Option<(u8, [u8; 6])> {
    let (player, slot) = decode_unit_id(unit_id)?;
    let unit = board.players[player].units.get_mut(slot)?;
    let taken = (unit.true_type(), std::array::from_fn(|r| unit.rings()[r]));
    let (x, y) = (unit.x() as usize, unit.y() as usize);
    clear_unit_slot(unit);
    if let Some(tile) = board.occupancy.get_mut(x * 100 + y) {
        *tile = 0;
    }
    if board.orb_alive[player] == unit_id {
        board.orb_alive[player] = 0;
    }
    Some(taken)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::{PlayerUnits, PLAYER_UNITS_SIZE};

    fn empty_board() -> StrategicBoard {
        let raw = vec![0u8; PLAYER_UNITS_SIZE];
        let mut terrain = vec![4u8; 100 * 100]; // class 1 (land)
        terrain[6 * 100 + 6] = 1; // class 3 (water)
        terrain[7 * 100 + 7] = 0; // class 6 (void/mountain)
        StrategicBoard {
            width: 20,
            height: 20,
            occupancy: vec![0u16; 100 * 100],
            terrain,
            traps: vec![0u8; 100 * 100],
            players: [
                PlayerUnits::from_bytes(&raw).unwrap(),
                PlayerUnits::from_bytes(&raw).unwrap(),
            ],
            neutral_objects: Vec::new(),
            orb_alive: [0, 0],
            active_player: 0,
            time_of_day: 0,
            computer_level: 2,
        }
    }

    #[test]
    fn trap_and_unit_placement_enforce_og_terrain_rules() {
        let mut b = empty_board();

        // Traps cannot go on water (6,6) or void (7,7)
        assert!(!place_trap(&mut b, 0, TrapType::Fire, 6, 6));
        assert!(!place_trap(&mut b, 0, TrapType::Fire, 7, 7));
        assert!(place_trap(&mut b, 1, TrapType::Fire, 5, 5));
        assert_eq!(b.trap_at(5, 5), Some((1 << 5) + 16));

        // Land unit (Ork 3) cannot be placed on water (6,6); Water Elemental (9) can
        assert!(place_unit(&mut b, 0, 3, 3, 6, 6).is_none());
        let slot = place_unit(&mut b, 0, 9, 9, 6, 6).expect("water elemental on water");
        assert_eq!(b.occupancy_at(6, 6), Some((slot + 1) as u16));
    }

    #[test]
    fn wizards_keep_their_slots() {
        let mut b = empty_board();
        assert_eq!(place_unit(&mut b, 0, 0, 0, 6, 7), Some(0));
        assert_eq!(place_unit(&mut b, 0, 0, 0, 8, 7), Some(1));
        b.players[0].units[0].set_hp(5);
        crate::turn::apply_unit_upkeep_and_regen(&mut b.players[0]);
        assert_eq!(b.players[0].units[0].hp(), 7);
    }

    #[test]
    fn new_units_match_original_records() {
        // Field values of the same types in the shipped saves.
        let water = new_unit(9, 9).unwrap();
        assert_eq!(water.raw[5..12], [65, 65, 6, 30, 30, 20, 6]);
        assert_eq!((water.raw[0x0F], water.raw[0x10]), (6, 4));
        assert_eq!(new_unit(12, 12).unwrap().hp(), 90);
        assert_eq!(new_unit(13, 13).unwrap().hp(), 25);
    }
}
