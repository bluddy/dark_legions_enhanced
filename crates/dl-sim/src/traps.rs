//! Strategic board trap trigger resolution.
//!
//! Ported from `DL.EXE`:
//! - `unit_step_and_check_combat` (`0x38C0F`): `trap_type = trap_byte & 0x1F`
//! - `sub_3AA84` (`0x3AA84`): dispatches trap types `16..=22` and checks `dword_32F1C` susceptibility
//! - `sub_235D0` (`0x235D0`): Fire Trap (`50` dmg, `25` half; `rings[3]` reduces by `10%` per point; Fire Elemental `10` immune)
//! - `sub_239F8` (`0x239F8`): Void Trap (`hp = 0`)

use crate::board::StrategicBoard;
use crate::movement::{in_playable_bounds, terrain_class};
use crate::unit::Unit;

/// Trap IDs encoded in the low 5 bits (`trap_byte & 0x1F`) of `board.traps`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrapType {
    Fire = 16,
    Void = 17,
    Poison = 18,
    Insanity = 19,
    Stone = 20,
    Slow = 21,
    Teleport = 22,
}

impl TrapType {
    pub fn from_trap_byte(trap_byte: u8) -> Option<Self> {
        match trap_byte & 0x1F {
            16 => Some(Self::Fire),
            17 => Some(Self::Void),
            18 => Some(Self::Poison),
            19 => Some(Self::Insanity),
            20 => Some(Self::Stone),
            21 => Some(Self::Slow),
            22 => Some(Self::Teleport),
            _ => None,
        }
    }
}

/// 15-entry susceptibility mask from `dword_32F1C` (`sub_3AA84` at `0x3AC3E`).
pub const MIND_TRAP_SUSCEPTIBLE: [bool; 15] = [
    true,  // 0
    true,  // 1
    true,  // 2
    true,  // 3
    true,  // 4
    false, // 5
    true,  // 6
    true,  // 7
    true,  // 8
    false, // 9
    false, // 10
    true,  // 11
    false, // 12
    false, // 13
    true,  // 14
];

/// Returns `true` if `char_type` is susceptible to Poison and Insanity traps (`sub_3AA84`).
pub fn is_mind_trap_susceptible(unit: &Unit) -> bool {
    if unit.is_zombie() {
        return false;
    }
    MIND_TRAP_SUSCEPTIBLE
        .get(unit.char_type() as usize)
        .copied()
        .unwrap_or(false)
}

/// Applies Fire Trap (`sub_235D0` at `0x235D0`):
/// - Base damage: `50` (`direct = true`) or `25` (`direct = false`).
/// - Fire Resistance ring (`unit.rings()[3]`? Note: `units+0x21` = `Unit.raw[0x19]`, which is `rings()[3]`)
///   reduces damage by `(dmg * resist) / 10`.
/// - Fire Elemental (`char_type == 10`) is immune.
/// Returns `true` if the unit died (`hp == 0`).
pub fn apply_fire_trap(unit: &mut Unit, direct: bool) -> bool {
    if unit.char_type() == 10 {
        return false;
    }
    let base_dmg: i32 = if direct { 50 } else { 25 };
    let resist = unit.rings().get(3).copied().unwrap_or(0) as i32;
    let dmg = if resist > 0 {
        (base_dmg - (resist * base_dmg) / 10).max(0)
    } else {
        base_dmg
    };
    let hp = unit.hp() as i32;
    if hp > dmg {
        unit.set_hp((hp - dmg) as u8);
        false
    } else {
        unit.set_hp(0);
        true
    }
}

/// Applies Void Trap (`sub_239F8` at `0x23AD4`): sets `hp = 0` and returns `true` (dead).
pub fn apply_void_trap(unit: &mut Unit) -> bool {
    unit.set_hp(0);
    true
}

/// Applies Slow Trap (`sub_24A60` at `0x24B15..0x24B24`):
/// decrements `unit.move_points` by `1` if `move_points > 1`.
pub fn apply_slow_trap(unit: &mut Unit) {
    let mp = unit.move_points();
    if mp > 1 {
        unit.set_move_points(mp - 1);
    }
}

/// Applies Poison Trap (`0x25260`): 20 damage, less a tenth per protection point, and
/// 1 HP lost every turn until a Templar cures it. Returns `true` if the unit died.
pub fn apply_poison_trap(unit: &mut Unit) -> bool {
    if !is_mind_trap_susceptible(unit) {
        return false;
    }
    unit.raw[0x0D] = 1;
    let protection = unit.rings()[3] as i32;
    let damage = (20 - 20 * protection / 10).max(0) as u8;
    unit.set_hp(unit.hp().saturating_sub(damage));
    unit.hp() == 0
}

/// Applies Insanity Trap (`sub_25608` at `0x257D6..0x2580F`):
/// sets `is_insane = true` if unit is susceptible and not zombie/insane/illusion.
pub fn apply_insanity_trap(unit: &mut Unit) {
    if is_mind_trap_susceptible(unit)
        && !unit.is_zombie()
        && !unit.is_insane()
        && !unit.is_illusion()
    {
        unit.set_is_insane(true);
    }
}

/// Applies Stone Trap (`0x24644`): 20 damage, less a tenth per protection point, but none to a Troll.
/// Returns `true` if the unit died.
pub fn apply_stone_trap(unit: &mut Unit) -> bool {
    if unit.char_type() == 6 {
        return false;
    }
    let protection = unit.rings()[3] as i32;
    let damage = (20 - 20 * protection / 10).max(0) as u8;
    unit.set_hp(unit.hp().saturating_sub(damage));
    unit.hp() == 0
}

/// Where a Teleport Trap at `from` sends a unit (`0x24CBC`): any free tile without a trap in the
/// square from 10 tiles before it to 9 after. Only a Water Elemental can land on water.
/// `None` if there is no such tile.
pub fn teleport_destination(
    board: &StrategicBoard,
    from: (i16, i16),
    char_type: u8,
    chance: u32,
) -> Option<(i16, i16)> {
    let mut free = Vec::new();
    for x in from.0 - 10..from.0 + 10 {
        for y in from.1 - 10..from.1 + 10 {
            if !in_playable_bounds(board, x, y) {
                continue;
            }
            let (ux, uy) = (x as usize, y as usize);
            let class = terrain_class(board.terrain_at(ux, uy).unwrap_or(0));
            if board.occupancy_at(ux, uy) == Some(0) && !board.object_at(x, y)
                && board.trap_at(ux, uy) == Some(0)
                && class != 6
                && (class != 3 || char_type == 9)
            {
                free.push((x, y));
            }
        }
    }
    (!free.is_empty()).then(|| free[chance as usize % free.len()])
}

/// Dispatches `trap_byte` against `unit` (`sub_3AA84`). Returns `true` if `unit` died.
pub fn resolve_trap_on_unit(unit: &mut Unit, trap_byte: u8) -> bool {
    match TrapType::from_trap_byte(trap_byte) {
        Some(TrapType::Fire) => apply_fire_trap(unit, true),
        Some(TrapType::Void) => apply_void_trap(unit),
        Some(TrapType::Slow) => {
            apply_slow_trap(unit);
            false
        }
        Some(TrapType::Poison) => apply_poison_trap(unit),
        Some(TrapType::Insanity) => {
            apply_insanity_trap(unit);
            false
        }
        Some(TrapType::Stone) => apply_stone_trap(unit),
        Some(TrapType::Teleport) | None => false,
    }
}

/// Out of a hundred, how many symbols of a trap's lock are given away, from Fire to Teleport (`0x526C0`).
const LOCK_EASE: [u8; 7] = [20, 15, 25, 35, 25, 40, 45];

/// The three symbols that may follow each one: the arrows of the map on the screen (`0x526DC`).
const NEXT_SYMBOL: [[u8; 3]; 6] = [[3, 1, 5], [0, 3, 4], [2, 3, 4], [5, 0, 1], [4, 5, 2], [2, 0, 5]];

/// A trap's lock, which a Thief opens by guessing its ten symbols (`0x52720`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrapDecryptPuzzle {
    pub sequence: [u8; 10],
    pub revealed: [bool; 10],
    pub cursor: usize,
    pub attempts_left: u8,
    /// See [`LOCK_EASE`].
    pub ease: u8,
}

impl TrapDecryptPuzzle {
    pub fn new(trap_type: TrapType, mut seed: u32) -> Self {
        let mut rand = |n: u32| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            (seed >> 16) % n
        };
        let ease = LOCK_EASE[trap_type as usize - 16];
        let mut sequence = [rand(6) as u8; 10];
        let mut revealed = [false; 10];
        // The first is never given away.
        for i in 1..10 {
            sequence[i] = NEXT_SYMBOL[sequence[i - 1] as usize][rand(3) as usize];
            revealed[i] = rand(101) < ease as u32;
        }
        Self { sequence, revealed, cursor: 0, attempts_left: 10, ease }
    }

    pub fn is_solved(&self) -> bool {
        self.cursor >= 10
    }

    pub fn is_failed(&self) -> bool {
        self.attempts_left == 0 && !self.is_solved()
    }

    pub fn guess(&mut self, rune: u8) -> bool {
        if self.is_solved() || self.is_failed() {
            return false;
        }
        if self.sequence[self.cursor] == rune {
            self.revealed[self.cursor] = true;
            while self.cursor < 10 && self.revealed[self.cursor] {
                self.cursor += 1;
            }
            true
        } else {
            self.attempts_left = self.attempts_left.saturating_sub(1);
            false
        }
    }

    /// Leaves it to luck, with a roll from 1 to 100 (`0x52997`).
    pub fn auto_disarm(&mut self, roll: u8) -> bool {
        if roll < self.ease + 20 {
            self.revealed = [true; 10];
            self.cursor = 10;
            true
        } else {
            self.attempts_left = 0;
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::UNIT_SIZE;

    #[test]
    fn trap_decrypt_puzzle_guess_and_auto_disarm() {
        let mut p = TrapDecryptPuzzle::new(TrapType::Void, 42);
        assert_eq!((p.ease, p.cursor, p.revealed[0]), (15, 0, false));
        for pair in p.sequence.windows(2) {
            assert!(NEXT_SYMBOL[pair[0] as usize].contains(&pair[1]));
        }
        if !p.is_solved() {
            let expected = p.sequence[p.cursor];
            let wrong = (expected + 1) % 6;
            assert!(!p.guess(wrong));
            assert_eq!(p.attempts_left, 9);
            assert!(p.guess(expected));
        }
        assert!(p.auto_disarm(5));
        assert!(p.is_solved());
    }

    fn mk_unit(char_type: u8, hp: u8, fire_res: u8) -> Unit {
        let mut raw = [0u8; UNIT_SIZE];
        raw[0x00] = char_type;
        raw[0x01] = char_type;
        raw[0x05] = hp;
        raw[0x06] = hp;
        raw[0x19] = fire_res;
        Unit::from_bytes(&raw).unwrap()
    }

    #[test]
    fn fire_trap_damage_immunity_and_ring_reduction() {
        // Fire Elemental (10) is immune
        let mut fe = mk_unit(10, 40, 0);
        assert!(!apply_fire_trap(&mut fe, true));
        assert_eq!(fe.hp(), 40);

        // Normal unit with 2 fire resistance: 50 - (2 * 50 / 10) = 40 dmg
        let mut ork = mk_unit(3, 60, 2);
        assert!(!apply_fire_trap(&mut ork, true));
        assert_eq!(ork.hp(), 20);

        // Half-damage (25) kills 20 HP unit
        assert!(apply_fire_trap(&mut ork, false));
        assert_eq!(ork.hp(), 0);
    }

    #[test]
    fn trap_type_and_mind_susceptibility_match_og() {
        assert_eq!(TrapType::from_trap_byte(0x40 | 16), Some(TrapType::Fire));
        assert_eq!(TrapType::from_trap_byte(17), Some(TrapType::Void));
        let wiz = mk_unit(0, 30, 0);
        let demon = mk_unit(5, 30, 0);
        assert!(is_mind_trap_susceptible(&wiz));
        assert!(!is_mind_trap_susceptible(&demon));
    }

    #[test]
    fn poison_trap_damages_and_sets_upkeep_damage() {
        let mut ork = mk_unit(3, 40, 0);
        assert!(!resolve_trap_on_unit(&mut ork, 18));
        assert_eq!((ork.hp(), ork.upkeep_damage(), ork.is_insane()), (20, 1, false));
        assert!(resolve_trap_on_unit(&mut ork, 18));
    }

    #[test]
    fn slow_insanity_and_stone_traps_apply_og_effects() {
        let mut ork = mk_unit(3, 40, 0);
        ork.set_move_points(4);
        apply_slow_trap(&mut ork);
        assert_eq!(ork.move_points(), 3);

        apply_insanity_trap(&mut ork);
        assert!(ork.is_insane());

        // Stone hurts, but freezes nobody.
        assert!(!apply_stone_trap(&mut ork));
        assert_eq!((ork.hp(), ork.frozen_turns(), ork.char_type()), (20, 0, 3));
        assert!(apply_stone_trap(&mut ork));
        let mut troll = mk_unit(6, 10, 0);
        assert!(!apply_stone_trap(&mut troll));
        assert_eq!(troll.hp(), 10);
    }
}
