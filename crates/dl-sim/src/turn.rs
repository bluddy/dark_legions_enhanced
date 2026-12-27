//! Turn-start upkeep, HP regeneration, movement calculation, and Templar healing aura.
//!
//! Ported from `DL.EXE`:
//! - `sub_3BC44` (`0x3BC44`): per-unit upkeep, freeze countdown, and HP regeneration
//! - `sub_352FC` (`0x352FC`): turn-start movement points reset & wounded (<20% HP) halving
//! - `sub_3CDC4` (`0x3CDC4`) + `sub_3CE24` (`0x3CE24`): Templar 5x5 healing aura

use crate::board::StrategicBoard;
use crate::movement::remove_unit;
use crate::templates::CHAR_TEMPLATES;
use crate::unit::{PlayerUnits, Unit};

/// Character type ID for Templar (`sub_3CDC4` checks `char_type == 8`).
const CHAR_TYPE_TEMPLAR: u8 = 8;
const CHAR_TYPE_TROLL: u8 = 6;
/// Offset added to `char_type` while a unit is frozen (`sub_3BC44` subtracts `0x1E = 30` on thaw).
const FROZEN_CHAR_TYPE_OFFSET: u8 = 30;

/// Applies one turn of upkeep, freeze countdown, and HP regeneration to all active units
/// in `player_units` (`sub_3BC44` at `0x3BC44`).
///
/// Returns the 0-based indices of units whose HP reached `0` and should be removed.
pub fn apply_unit_upkeep_and_regen(player_units: &mut PlayerUnits) -> Vec<usize> {
    let mut dead_slots = Vec::new();

    for (slot, unit) in player_units.units.iter_mut().enumerate().take(100) {
        if unit.is_empty() {
            continue;
        }

        // `sub_3BC44` at `0x3BCDA`: upkeep/curse damage byte at Unit+0x0D.
        let upkeep_dmg = unit.upkeep_damage();
        if upkeep_dmg != 0 {
            unit.set_hp(unit.hp().saturating_sub(upkeep_dmg));
        } else if unit.frozen_turns() != 0 {
            // `sub_3BC44` at `0x3BCFD`: freeze countdown.
            let frozen = unit.frozen_turns();
            if frozen == 1 {
                unit.set_frozen_turns(0);
                unit.set_char_type(unit.char_type().saturating_sub(FROZEN_CHAR_TYPE_OFFSET));
            } else {
                unit.set_frozen_turns(frozen - 1);
            }
        } else {
            // `0x3BD1A`: neither rocks nor conjured creatures (`2`) heal or wane.
            let rock = unit.true_type() == CHAR_TYPE_TROLL && unit.char_type() != CHAR_TYPE_TROLL;
            if !rock && unit.state_flag_15() != 2 {
                let regen = unit.revitalization();
                if regen < 0 {
                    unit.set_hp(unit.hp().saturating_sub((-regen) as u8));
                } else {
                    let healed = unit.hp().saturating_add(regen as u8).min(unit.max_hp());
                    unit.set_hp(healed);
                }
            }
        }

        if unit.hp() == 0 {
            dead_slots.push(slot);
        }
    }

    dead_slots
}

/// Computes turn-start movement points for a single `Unit` (`sub_352FC` at `0x352FC`).
///
/// - Frozen units (`is_frozen()`) get `0` movement points.
/// - Non-character entries (`char_type() >= 16`) get `0`.
/// - Wounded characters (`hp * 100 / max_hp < 20`) have their movement halved.
pub fn compute_unit_turn_moves(unit: &Unit) -> u8 {
    if unit.is_frozen() || unit.char_type() >= 16 {
        return 0;
    }

    let mut moves = unit.move_points();
    if unit.max_hp() > 0 {
        let hp_pct = (unit.hp() as i32 * 100) / (unit.max_hp() as i32);
        if hp_pct < 20 {
            moves /= 2;
        }
    }
    moves
}

/// Applies the Templar 5x5 healing aura for `player_idx` (`sub_3CDC4` + `sub_3CE24`).
///
/// Each active, non-illusion/zombie (`state_flag_15 != 1`, `state_flag_02 == 0`) Templar
/// heals friendly units within Chebyshev distance 2 (excluding itself):
/// - Chebyshev distance 1 (adjacent 3x3): `+2` HP
/// - Chebyshev distance 2 (outer 5x5 ring): `+1` HP
/// Clamped to each target unit's `max_hp`.
///
/// Note: `board.occupancy` stores 1-based global unit IDs where `1..=100` belong to
/// player 0 (slot `id - 1`) and `101..=200` belong to player 1 (slot `id - 101`),
/// matching `unit_idxs` in `DL.EXE`.
pub fn apply_templar_aura(board: &mut StrategicBoard, player_idx: usize) {
    if player_idx >= 2 {
        return;
    }

    let templar_coords: Vec<(i16, i16)> = board.players[player_idx]
        .units
        .iter()
        .filter(|u| {
            u.char_type() == CHAR_TYPE_TEMPLAR
                && u.state_flag_15() != 1
                && u.state_flag_02() == 0
        })
        .map(|u| (u.x(), u.y()))
        .collect();

    let w = board.width as i16;
    let h = board.height as i16;

    for (tx, ty) in templar_coords {
        for dx in -2i16..=2 {
            let nx = tx + dx;
            if nx <= 0 || nx >= w {
                continue;
            }
            for dy in -2i16..=2 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let ny = ty + dy;
                if ny <= 0 || ny >= h {
                    continue;
                }

                let Some(occ) = board.occupancy_at(nx as usize, ny as usize) else {
                    continue;
                };
                if occ == 0 {
                    continue;
                }

                let (owner, slot) = if occ <= 100 {
                    (0usize, (occ - 1) as usize)
                } else if occ <= 200 {
                    (1usize, (occ - 101) as usize)
                } else {
                    continue;
                };

                if owner != player_idx {
                    continue;
                }

                if let Some(target) = board.players[owner].units.get_mut(slot) {
                    let heal = if dx.abs() < 2 && dy.abs() < 2 { 2 } else { 1 };
                    let new_hp = target.hp().saturating_add(heal).min(target.max_hp());
                    target.set_hp(new_hp);
                }
            }
        }
    }
}

/// Checks Orb Keeper solo decay (`unit_check_invisibility_or_solo` at `0x3BDB4`).
///
/// Counts living, non-zombie, non-illusion allies other than the Orb Keeper:
/// - If `0`, sets `orb_keeper.revitalization = -5` (`0xFB`).
/// - Otherwise restores `revitalization` from `CHAR_TEMPLATES[true_type]`.
pub fn apply_orb_keeper_solo_check(board: &mut StrategicBoard, player_idx: usize) {
    if player_idx >= 2 {
        return;
    }
    let orb_id = board.orb_alive[player_idx];
    if orb_id == 0 {
        return;
    }
    let orb_slot = if player_idx == 0 {
        orb_id.checked_sub(1).map(|v| v as usize)
    } else {
        orb_id.checked_sub(101).map(|v| v as usize)
    };
    let Some(orb_slot) = orb_slot else {
        return;
    };
    let units = &board.players[player_idx].units;
    if orb_slot >= units.len() || units[orb_slot].hp() == 0 {
        return;
    }
    let mut other_real_allies = 0usize;
    for (slot, u) in units.iter().enumerate().take(100) {
        if slot == orb_slot {
            continue;
        }
        if u.hp() > 0 && !u.is_zombie() && u.state_flag_15() == 0 {
            other_real_allies += 1;
        }
    }
    let orb_u = &mut board.players[player_idx].units[orb_slot];
    if other_real_allies == 0 {
        orb_u.set_revitalization(-5);
    } else if let Some(tmpl) = CHAR_TEMPLATES.get(orb_u.true_type() as usize) {
        orb_u.set_revitalization(tmpl.revitalization);
    }
}

/// Dispels enemy illusions within Chebyshev distance `6` of each non-illusion, non-zombie
/// Seer (`7`) belonging to `player_idx` (`board_area_banish_or_kill_petrified` at `0x50E2C`).
/// Returns the number of enemy illusions removed.
pub fn apply_seer_dispel_illusions(board: &mut StrategicBoard, player_idx: usize) -> usize {
    if player_idx >= 2 {
        return 0;
    }
    let enemy = 1 - player_idx;
    let seer_coords: Vec<(i16, i16)> = board.players[player_idx]
        .units
        .iter()
        .take(100)
        .filter(|u| u.char_type() == 7 && u.state_flag_15() != 1 && u.state_flag_02() == 0 && u.hp() > 0)
        .map(|u| (u.x(), u.y()))
        .collect();

    let max_x = (board.width as i16).saturating_sub(4);
    let max_y = (board.height as i16).saturating_sub(4);
    let mut to_remove = Vec::new();

    for (sx, sy) in seer_coords {
        let x0 = (sx - 6).max(3);
        let y0 = (sy - 6).max(3);
        let x1 = (sx + 6).min(max_x);
        let y1 = (sy + 6).min(max_y);
        for cx in x0..=x1 {
            for cy in y0..=y1 {
                let occ = board.occupancy_at(cx as usize, cy as usize).unwrap_or(0);
                if occ == 0 {
                    continue;
                }
                let (owner, slot) = if occ <= 100 {
                    (0usize, (occ - 1) as usize)
                } else if occ <= 200 {
                    (1usize, (occ - 101) as usize)
                } else {
                    continue;
                };
                if owner != enemy {
                    continue;
                }
                let is_ill = board.players[owner]
                    .units
                    .get(slot)
                    .map(|u| u.state_flag_15() == 1)
                    .unwrap_or(false);
                if is_ill && !to_remove.contains(&occ) {
                    to_remove.push(occ);
                }
            }
        }
    }

    let count = to_remove.len();
    for uid in to_remove {
        let _ = remove_unit(board, uid);
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::{PLAYER_UNITS_SIZE, UNIT_SIZE};

    fn make_unit(char_type: u8, hp: u8, max_hp: u8, regen: i8, moves: u8) -> Unit {
        let mut raw = [0u8; UNIT_SIZE];
        raw[0x00] = char_type;
        raw[0x01] = char_type;
        raw[0x05] = hp;
        raw[0x06] = max_hp;
        raw[0x07] = regen as u8;
        raw[0x10] = moves;
        Unit::from_bytes(&raw).unwrap()
    }

    fn make_unit_at(char_type: u8, hp: u8, max_hp: u8, x: i16, y: i16) -> Unit {
        let mut raw = [0u8; UNIT_SIZE];
        raw[0x00] = char_type;
        raw[0x01] = char_type;
        raw[0x05] = hp;
        raw[0x06] = max_hp;
        raw[0x1C..0x1E].copy_from_slice(&x.to_le_bytes());
        raw[0x20..0x22].copy_from_slice(&y.to_le_bytes());
        Unit::from_bytes(&raw).unwrap()
    }

    #[test]
    fn upkeep_regen_and_freeze_countdown() {
        let raw = vec![0u8; PLAYER_UNITS_SIZE];
        let mut pu = PlayerUnits::from_bytes(&raw).unwrap();

        // Slot 0: normal regen (10 + 3 = 13 <= 20)
        pu.units[0] = make_unit(1, 10, 20, 3, 5);
        // Slot 1: negative regen (2 - 4 => 0, dies)
        pu.units[1] = make_unit(2, 2, 20, -4, 5);
        // Slot 2: frozen for 1 turn (char_type = 1 + 30 = 31) => thaws to 1
        let mut frozen = make_unit(31, 10, 20, 5, 5);
        frozen.set_frozen_turns(1);
        pu.units[2] = frozen;

        let dead = apply_unit_upkeep_and_regen(&mut pu);
        assert_eq!(pu.units[0].hp(), 13);
        assert_eq!(pu.units[1].hp(), 0);
        assert_eq!(dead, vec![1]);
        assert_eq!(pu.units[2].frozen_turns(), 0);
        assert_eq!(pu.units[2].char_type(), 1);
        // Thawing turn skips regen in sub_3BC44
        assert_eq!(pu.units[2].hp(), 10);
    }

    #[test]
    fn movement_halved_below_20_percent_and_zero_when_frozen() {
        let healthy = make_unit(1, 20, 100, 0, 8);
        assert_eq!(compute_unit_turn_moves(&healthy), 8);

        let wounded = make_unit(1, 19, 100, 0, 8);
        assert_eq!(compute_unit_turn_moves(&wounded), 4);

        let mut frozen = make_unit(31, 100, 100, 0, 8);
        frozen.set_frozen_turns(2);
        assert_eq!(compute_unit_turn_moves(&frozen), 0);
    }

    #[test]
    fn templar_aura_heals_adjacent_and_outer_ring() {
        let raw = vec![0u8; PLAYER_UNITS_SIZE];
        let mut p0 = PlayerUnits::from_bytes(&raw).unwrap();
        let p1 = PlayerUnits::from_bytes(&raw).unwrap();

        // Slot 0: Templar at (5, 5)
        p0.units[0] = make_unit_at(CHAR_TYPE_TEMPLAR, 10, 20, 5, 5);
        // Slot 1: Friendly unit at (6, 5) -> distance 1 (+2 HP)
        p0.units[1] = make_unit_at(1, 10, 20, 6, 5);
        // Slot 2: Friendly unit at (7, 5) -> distance 2 (+1 HP)
        p0.units[2] = make_unit_at(1, 10, 20, 7, 5);

        let mut occupancy = vec![0u16; 100 * 100];
        occupancy[5 * 100 + 5] = 1; // slot 0
        occupancy[5 * 100 + 6] = 2; // slot 1
        occupancy[5 * 100 + 7] = 3; // slot 2

        let mut board = StrategicBoard {
            width: 20,
            height: 20,
            occupancy,
            terrain: vec![0u8; 100 * 100],
            traps: vec![0u8; 100 * 100],
            players: [p0, p1],
            neutral_objects: Vec::new(),
            orb_alive: [1, 1],
            active_player: 0,
            time_of_day: 0,
            computer_level: 2,
        };

        apply_templar_aura(&mut board, 0);
        assert_eq!(board.players[0].units[0].hp(), 10); // Templar does not heal self
        assert_eq!(board.players[0].units[1].hp(), 12); // +2 HP
        assert_eq!(board.players[0].units[2].hp(), 11); // +1 HP
    }

    #[test]
    fn orb_keeper_solo_and_seer_dispel_match_og() {
        let raw = vec![0u8; PLAYER_UNITS_SIZE];
        let mut p0 = PlayerUnits::from_bytes(&raw).unwrap();
        let mut p1 = PlayerUnits::from_bytes(&raw).unwrap();

        // P0 Orb Keeper (Wizard 0) solo -> regen becomes -5
        p0.units[0] = make_unit_at(0, 30, 30, 5, 5);
        p0.units[0].set_revitalization(2);
        // P0 Seer (7) at (10, 10)
        p0.units[1] = make_unit_at(7, 30, 30, 10, 10);
        // P1 Illusion at (14, 10) (distance 4 from Seer)
        let mut ill = make_unit_at(3, 1, 1, 14, 10);
        ill.set_state_flag_15(1);
        p1.units[0] = ill;

        let mut occupancy = vec![0u16; 100 * 100];
        occupancy[5 * 100 + 5] = 1;
        occupancy[10 * 100 + 10] = 2;
        occupancy[14 * 100 + 10] = 101;

        let mut board = StrategicBoard {
            width: 20,
            height: 20,
            occupancy,
            terrain: vec![4u8; 100 * 100],
            traps: vec![0u8; 100 * 100],
            players: [p0, p1],
            neutral_objects: Vec::new(),
            orb_alive: [1, 102],
            active_player: 0,
            time_of_day: 0,
            computer_level: 2,
        };

        // P0 has another real ally (Seer), so Orb Keeper keeps template regen
        apply_orb_keeper_solo_check(&mut board, 0);
        assert_eq!(board.players[0].units[0].revitalization(), CHAR_TEMPLATES[0].revitalization);

        // Removing the Seer makes Orb Keeper solo -> regen -5
        board.players[0].units[1].clear();
        apply_orb_keeper_solo_check(&mut board, 0);
        assert_eq!(board.players[0].units[0].revitalization(), -5);

        // Re-add Seer and verify enemy illusion within radius 6 is dispelled
        board.players[0].units[1] = make_unit_at(7, 30, 30, 10, 10);
        assert_eq!(apply_seer_dispel_illusions(&mut board, 0), 1);
        assert_eq!(board.occupancy_at(14, 10), Some(0));
    }
}
