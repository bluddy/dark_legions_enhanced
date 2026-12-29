//! Turn-start upkeep, HP regeneration, movement calculation, and Templar healing aura.
//!
//! Ported from `DL.EXE`:
//! - `0x3C484`: what illusions and conjured creatures cost each turn
//! - `sub_3BC44` (`0x3BC44`): per-unit upkeep, freeze countdown, and HP regeneration
//! - `sub_352FC` (`0x352FC`): turn-start movement points reset & wounded (<20% HP) halving
//! - `sub_3CDC4` (`0x3CDC4`) + `sub_3CE24` (`0x3CE24`): Templar 5x5 healing aura

use crate::board::StrategicBoard;
use crate::board_ext::area_banish_or_kill_petrified;
use crate::movement::{decode_unit_id, remove_unit};
use crate::specials::{IllusionTracker, ILLUSION_COST};
use crate::templates::CHAR_TEMPLATES;
use crate::unit::Unit;

/// Character type ID for Templar (`sub_3CDC4` checks `char_type == 8`).
const CHAR_TYPE_TEMPLAR: u8 = 8;
const CHAR_TYPE_TROLL: u8 = 6;
/// Offset added to `char_type` while a unit is frozen (`sub_3BC44` subtracts `0x1E = 30` on thaw).
const FROZEN_CHAR_TYPE_OFFSET: u8 = 30;

/// Makes a player pay for the creatures made by magic (`0x3C484`): an Illusionist a fifth of what
/// each illusion cost to make, and a conjured creature a tenth of the life it started with. Those
/// that cannot be paid for vanish. Nobody pays for the frozen.
pub fn pay_for_creatures(board: &mut StrategicBoard, illusions: &IllusionTracker, player: usize) {
    for &(maker, illusion) in &illusions.entries {
        let (Some((owner, maker)), Some((_, made))) = (decode_unit_id(maker), decode_unit_id(illusion)) else { continue };
        let units = &mut board.players[owner].units;
        if owner != player || !units[made].is_illusion() || units[made].is_frozen() {
            continue;
        }
        let fee = ILLUSION_COST[usize::from(units[made].true_type()) & 15] / 5;
        let life = units[maker].hp();
        if life > fee {
            units[maker].set_hp(life - fee);
        } else {
            remove_unit(board, illusion);
        }
    }
    for slot in 0..board.players[player].units.len().min(100) {
        let unit = &mut board.players[player].units[slot];
        if unit.is_empty() || unit.state_flag_15() != 2 || unit.is_frozen() {
            continue;
        }
        // A conjured Vampire's zombies make up for some of it.
        if change_life(unit, unit.revitalization()) == 0 {
            remove_unit(board, (player * 100 + slot + 1) as u16);
        }
    }
}

fn change_life(unit: &mut Unit, by: i8) -> u8 {
    let life = if by < 0 {
        unit.hp().saturating_sub(by.unsigned_abs())
    } else {
        unit.hp().saturating_add(by as u8).min(unit.max_hp())
    };
    unit.set_hp(life);
    life
}

/// Lets a player's units recover, thaw or suffer, one after the other (`0x3BC44`). Before its own
/// turn comes, the Orb Holder looks for company, and a Seer sees through illusions.
/// Returns the slots of those who died.
pub fn recover_units(board: &mut StrategicBoard, illusions: &mut IllusionTracker, player: usize) -> Vec<usize> {
    let mut dead = Vec::new();
    for slot in 0..board.players[player].units.len().min(100) {
        let id = (player * 100 + slot + 1) as u16;
        if board.players[player].units[slot].is_empty() {
            continue;
        }
        if board.orb_alive[player] == id {
            apply_orb_keeper_solo_check(board, player);
        }
        let unit = &board.players[player].units[slot];
        if unit.char_type() == 7 && !unit.is_illusion() && unit.state_flag_02() == 0 {
            area_banish_or_kill_petrified(board, unit.x(), unit.y(), player);
        }
        if recover_unit(&mut board.players[player].units[slot]) == 0 {
            dead.push(slot);
            remove_unit(board, id);
            // What it made may go with it.
            illusions.prune(board);
        }
    }
    illusions.prune(board);
    dead
}

/// One turn of poison, frost or recovery. Returns the life that is left.
pub fn recover_unit(unit: &mut Unit) -> u8 {
    // Poison (`0x3BCDA`) stops all recovery. In the original it also kept the frozen from thawing
    // for as long as it lasted (BF-42).
    let poison = unit.upkeep_damage();
    if poison != 0 {
        unit.set_hp(unit.hp().saturating_sub(poison));
    }
    if unit.is_frozen() {
        // `0x3BCFD`
        if unit.frozen_turns() == 1 {
            unit.set_char_type(unit.char_type().saturating_sub(FROZEN_CHAR_TYPE_OFFSET));
        }
        unit.set_frozen_turns(unit.frozen_turns() - 1);
    } else if poison == 0 {
        // `0x3BD1A`: neither rocks nor conjured creatures (`2`) heal. The latter have paid already.
        let rock = unit.true_type() == CHAR_TYPE_TROLL && unit.char_type() != CHAR_TYPE_TROLL;
        if !rock && unit.state_flag_15() != 2 {
            change_life(unit, unit.revitalization());
        }
    }
    unit.hp()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::{PlayerUnits, PLAYER_UNITS_SIZE, UNIT_SIZE};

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

        let left = [0, 1, 2].map(|slot| recover_unit(&mut pu.units[slot]));
        assert_eq!(pu.units[0].hp(), 13);
        assert_eq!(pu.units[1].hp(), 0);
        assert_eq!(left, [13, 0, 10]);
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
        board.players[0].units[1].raw[0x02] = 1;
        recover_units(&mut board, &mut IllusionTracker::default(), 0);
        assert_eq!(board.occupancy_at(14, 10), Some(101), "an imitation of a Seer");
        board.players[0].units[1].raw[0x02] = 0;
        recover_units(&mut board, &mut IllusionTracker::default(), 0);
        assert_eq!(board.occupancy_at(14, 10), Some(0));
    }

    /// A board with these units of the first player, one beside the other.
    fn row(units: Vec<Unit>) -> StrategicBoard {
        let none = PlayerUnits::from_bytes(&vec![0u8; PLAYER_UNITS_SIZE]).unwrap();
        let mut board = StrategicBoard {
            width: 40,
            height: 40,
            occupancy: vec![0; 100 * 100],
            terrain: vec![4; 100 * 100],
            traps: vec![0; 100 * 100],
            players: [none.clone(), none],
            neutral_objects: Vec::new(),
            orb_alive: [0; 2],
            active_player: 0,
            time_of_day: 0,
            computer_level: 2,
        };
        for (slot, mut unit) in units.into_iter().enumerate() {
            unit.set_x(5 + slot as i16);
            unit.set_y(5);
            board.occupancy[(5 + slot) * 100 + 5] = slot as u16 + 1;
            board.players[0].units[slot] = unit;
        }
        board
    }

    #[test]
    fn the_poisoned_thaw_too() {
        let mut unit = make_unit(33, 20, 50, 2, 4);
        unit.set_frozen_turns(2);
        unit.raw[0x0D] = 1;
        assert_eq!((recover_unit(&mut unit), unit.frozen_turns(), unit.char_type()), (19, 1, 33));
        assert_eq!((recover_unit(&mut unit), unit.frozen_turns(), unit.char_type()), (18, 0, 3));
        // It still does not heal.
        assert_eq!(recover_unit(&mut unit), 17);
    }

    #[test]
    fn creatures_made_by_magic_cost_life_every_turn() {
        let illusion = |form| {
            let mut unit = make_unit(form, 1, 1, 0, 3);
            unit.set_state_flag_15(1);
            unit
        };
        let conjured = |form, life: u8| {
            let mut unit = make_unit(form, life, life, -(life as i8 / 10), 3);
            unit.set_state_flag_15(2);
            unit
        };
        // A Vampire costs 4 a turn, a Troll 3 and a Wizard 1.
        let mut board = row(vec![make_unit(1, 12, 40, 2, 3), illusion(12), illusion(6), illusion(0), conjured(13, 25), conjured(9, 65)]);
        let mut illusions = IllusionTracker { entries: vec![(1, 2), (1, 3), (1, 4)] };
        let life = |board: &StrategicBoard| [0, 1, 2, 3, 4, 5].map(|slot: usize| board.players[0].units[slot].hp());
        pay_for_creatures(&mut board, &illusions, 1);
        assert_eq!(life(&board), [12, 1, 1, 1, 25, 65], "it is not their turn");
        pay_for_creatures(&mut board, &illusions, 0);
        assert_eq!(life(&board), [4, 1, 1, 1, 23, 59]);
        // Not enough for the Vampire any more, but for the others, which leaves nothing for the last.
        board.players[0].units[5].set_frozen_turns(3);
        pay_for_creatures(&mut board, &illusions, 0);
        assert_eq!(life(&board), [1, 0, 1, 0, 21, 59]);
        assert_eq!((board.occupancy[6 * 100 + 5], board.occupancy[7 * 100 + 5]), (0, 3));
        recover_units(&mut board, &mut illusions, 0);
        assert_eq!(illusions.entries, [(1, 3)]);
        assert_eq!(life(&board)[4], 21, "they do not pay twice");
        for _ in 0..11 {
            pay_for_creatures(&mut board, &illusions, 0);
        }
        assert!(board.players[0].units[4].is_empty());
    }

    #[test]
    fn a_holder_whose_last_ally_dies_first_is_alone_at_once() {
        for (slot, holder_life) in [(0u16, 32), (1, 25)] {
            let mut units = vec![make_unit(0, 30, 40, 2, 3); 2];
            units[1 - slot as usize].set_hp(1);
            units[1 - slot as usize].raw[0x0D] = 1;
            let mut board = row(units);
            board.orb_alive[0] = slot + 1;
            assert_eq!(recover_units(&mut board, &mut IllusionTracker::default(), 0), [1 - slot as usize]);
            assert_eq!(board.players[0].units[slot as usize].hp(), holder_life);
        }
    }
}
