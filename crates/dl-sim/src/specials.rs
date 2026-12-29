//! Strategic-board character special ability preconditions and validation.
//!
//! Ported from `DL.EXE`:
//! - `char_use_special_0` (`0x35D5C`): top-level special dispatch & status guards
//! - `move_check` (`0x35BAA`): zombie / insane / illusion / frozen blocks
//! - `sub_4F2F4` (`0x4F2F4`): Wizard (`0`) HP > 10
//! - `sub_4FFC4` (`0x4FFC4`): Illusionist (`1`) HP >= 6, Conjurer (`2`) HP >= 11, max 50
//! - `sub_4F67C` (`0x4F67C`): Troll (`6`) HP > 10, not Orbkeeper
//! - `sub_4F4B8` (`0x4F4B8`): Templar (`8`) HP > 10
//! - `0x36029`: Water Elemental (`9`) must stand on water (`terrain_class == 3`)
//! - `sub_4F734` (`0x4F734`): Fire Elemental (`10`) Go Nova HP > 20
//! - `sub_4F854` (`0x4F854`): Thief (`11`) disarm trap HP > 10
//! - `sub_4FEE4` (`0x4FEE4`): Teleport/Fly (`12, 13`) HP > 11, not moved yet
//! - `sub_4FCB8` (`0x4FCB8`): Special (`14`) HP > 20
//! - `sub_4FD8C` (`0x4FD8C`): Shapeshifter (`15`) cannot morph on water (`terrain_class == 3`)

use crate::placement::{can_place_unit, new_unit, place_unit};
use crate::board::{StrategicBoard, BOARD_DIM, SEES_UNIT};
use crate::movement::{can_flying_enter_occupied, decode_unit_id, enter_tile, in_playable_bounds, remove_unit, MoveOutcome, terrain_class};
use crate::traps::apply_fire_trap;
use crate::templates::CHAR_TEMPLATES;
use crate::unit::{Unit, ROCKS};

/// Maximum illusions/conjurations allowed per player (`0x35E54`, `0x35F3A`).
pub const MAX_ILLUSIONS_PER_PLAYER: usize = 50;

/// Exact allowed flags & HP costs for `ui_run_special_or_spell_picker` (`0x4AD80..0x4AE3F`).
pub const CONJURE_ALLOWED: [bool; 16] = [
    false, false, false, false, false, true, true, false, false, true, true, false, true, true,
    true, false,
];
pub const CONJURE_COST: [u8; 16] = [
    0, 0, 0, 0, 0, 12, 10, 0, 0, 15, 15, 0, 20, 18, 20, 0,
];
pub const ILLUSION_ALLOWED: [bool; 16] = [
    true, true, true, true, true, false, true, true, true, true, true, true, true, true, true,
    false,
];
pub const ILLUSION_COST: [u8; 16] = [
    8, 5, 5, 8, 8, 10, 15, 5, 5, 10, 10, 5, 20, 12, 20, 0,
];
pub const SHAPESHIFT_ALLOWED: [bool; 16] = [
    true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, false,
];
pub const SHAPESHIFT_COST: [u8; 16] = [0; 16];

/// Returns `(allowed, costs)` tables for the `CON_SPEC.GIF` picker (`0x4AF00`).
pub fn picker_tables_for_char(char_type: u8) -> Option<(&'static [bool; 16], &'static [u8; 16])> {
    match char_type {
        1 => Some((&ILLUSION_ALLOWED, &ILLUSION_COST)),
        2 => Some((&CONJURE_ALLOWED, &CONJURE_COST)),
        15 => Some((&SHAPESHIFT_ALLOWED, &SHAPESHIFT_COST)),
        _ => None,
    }
}

/// Result of checking whether a unit can activate its strategic special ability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialCheck {
    Ready,
    IsZombie,
    IsInsane,
    IsIllusion,
    IsFrozen,
    InsufficientHp { min_required: u8 },
    MaxIllusionsReached,
    OrbkeeperForbidden,
    MustBeOnWater,
    CannotMorphOnWater,
    AlreadyMoved,
    /// There is no place left in it for another.
    ArmyFull,
    NoSpecialForType,
}

/// Checks status-effect blocks from `move_check` (`0x35BAA..0x35BF5`) and
/// per-character preconditions from `char_use_special_0` (`0x35D5C`) and its handlers.
pub fn check_special_preconditions(
    board: &StrategicBoard,
    player_idx: usize,
    slot_idx: usize,
) -> SpecialCheck {
    let Some(unit) = board.players.get(player_idx).and_then(|p| p.units.get(slot_idx)) else {
        return SpecialCheck::NoSpecialForType;
    };

    if unit.is_zombie() {
        return SpecialCheck::IsZombie;
    }
    if unit.is_insane() {
        return SpecialCheck::IsInsane;
    }
    if unit.is_illusion() {
        return SpecialCheck::IsIllusion;
    }
    if unit.is_frozen() {
        return SpecialCheck::IsFrozen;
    }

    let unit_id = if player_idx == 0 {
        (slot_idx + 1) as u16
    } else {
        (slot_idx + 101) as u16
    };

    let hp = unit.hp();
    // The power is that of the true type (`0x35D5C`).
    let ct = unit.true_type();
    let tile = board
        .terrain_at(unit.x().max(0) as usize, unit.y().max(0) as usize)
        .unwrap_or(0);
    let tclass = terrain_class(tile);

    match ct {
        0 => {
            if hp <= 10 {
                SpecialCheck::InsufficientHp { min_required: 11 }
            } else {
                SpecialCheck::Ready
            }
        }
        1 => {
            if made_by_magic(board, player_idx) >= MAX_ILLUSIONS_PER_PLAYER {
                SpecialCheck::MaxIllusionsReached
            } else if hp < 6 {
                SpecialCheck::InsufficientHp { min_required: 6 }
            } else if board.find_free_unit_slot(player_idx).is_none() {
                SpecialCheck::ArmyFull
            } else {
                SpecialCheck::Ready
            }
        }
        2 => {
            if made_by_magic(board, player_idx) >= MAX_ILLUSIONS_PER_PLAYER {
                SpecialCheck::MaxIllusionsReached
            } else if hp < 11 {
                SpecialCheck::InsufficientHp { min_required: 11 }
            } else if board.find_free_unit_slot(player_idx).is_none() {
                SpecialCheck::ArmyFull
            } else {
                SpecialCheck::Ready
            }
        }
        6 => {
            if hp <= 10 && !unit.is_rock() {
                SpecialCheck::InsufficientHp { min_required: 11 }
            } else if board.orb_alive[player_idx] == unit_id {
                SpecialCheck::OrbkeeperForbidden
            } else {
                SpecialCheck::Ready
            }
        }
        8 => {
            if hp <= 10 {
                SpecialCheck::InsufficientHp { min_required: 11 }
            } else {
                SpecialCheck::Ready
            }
        }
        9 => {
            if tclass != 3 {
                SpecialCheck::MustBeOnWater
            } else if hp <= 20 {
                SpecialCheck::InsufficientHp { min_required: 21 }
            } else {
                SpecialCheck::Ready
            }
        }
        10 => {
            if hp <= 20 {
                SpecialCheck::InsufficientHp { min_required: 21 }
            } else {
                SpecialCheck::Ready
            }
        }
        11 => {
            if hp <= 10 {
                SpecialCheck::InsufficientHp { min_required: 11 }
            } else {
                SpecialCheck::Ready
            }
        }
        12 | 13 => {
            if hp <= 11 {
                SpecialCheck::InsufficientHp { min_required: 12 }
            } else if unit.has_moved() {
                SpecialCheck::AlreadyMoved
            } else {
                SpecialCheck::Ready
            }
        }
        14 => {
            if hp <= 20 {
                SpecialCheck::InsufficientHp { min_required: 21 }
            } else {
                SpecialCheck::Ready
            }
        }
        15 => {
            if tclass == 3 {
                SpecialCheck::CannotMorphOnWater
            } else {
                SpecialCheck::Ready
            }
        }
        _ => SpecialCheck::NoSpecialForType,
    }
}

/// Water Elemental water-teleport (`char_use_special` at `0x4FE80`) requires `moves_left >= 4`.
pub fn check_water_teleport_moves(moves_left: u8) -> bool {
    moves_left >= 4
}

/// Validates whether `sub_4FFC4` (`0x500C0..0x501C7`) allows spawning an illusion or
/// conjured unit of `spawn_char_type` at `(dest_x, dest_y)`.
///
/// Not on one's own trap. On an enemy's it can, and springs it: the original did nothing there,
/// which gave the trap away (BF-37).
pub fn can_spawn_at(board: &StrategicBoard, player: usize, dest_x: usize, dest_y: usize, spawn_char_type: u8) -> bool {
    if board.occupancy_at(dest_x, dest_y).unwrap_or(1) != 0 || board.object_at(dest_x as i16, dest_y as i16) {
        return false;
    }
    let trap = board.trap_at(dest_x, dest_y).unwrap_or(0);
    if trap != 0 && usize::from((trap & 0x20) >> 5) == player {
        return false;
    }
    let tile = board.terrain_at(dest_x, dest_y).unwrap_or(0);
    if terrain_class(tile) == 3 && spawn_char_type != 9 {
        return false;
    }
    true
}

/// How many illusions and conjured creatures a player has (`count_illusionists` `0x50FE0`).
fn made_by_magic(board: &StrategicBoard, player: usize) -> usize {
    let made = |unit: &&Unit| !unit.is_empty() && matches!(unit.state_flag_15(), 1 | 2);
    board.players[player].units.iter().filter(made).count()
}

/// Spawns an Illusion (`conjure = false`) or Conjured unit (`conjure = true`) at `(dest_x, dest_y)`
/// (`special_illusion_or_conjure` `0x4FFC4` at `0x503A3..0x5045A`).
///
/// - Deducts `hp_cost` from the caster.
/// - For Conjure (`conjure = true`): overrides `hp = 25` for type `13`, `90` for type `12`;
///   sets `revitalization = -(hp / 10)` and `state_flag_15 = 2`.
/// - For Illusion (`conjure = false`): sets `hp = 1`, `max_hp = 1`, `revitalization = 0`,
///   and `state_flag_15 = 1`.
/// Returns `Some(new_slot)` on success.
pub fn execute_illusion_or_conjure(
    board: &mut StrategicBoard,
    player_idx: usize,
    caster_slot: usize,
    spawn_char_type: u8,
    dest_x: usize,
    dest_y: usize,
    hp_cost: u8,
    conjure: bool,
) -> Option<usize> {
    if player_idx >= 2 || !can_spawn_at(board, player_idx, dest_x, dest_y, spawn_char_type) {
        return None;
    }
    let caster_hp = board.players[player_idx].units.get(caster_slot)?.hp();
    if caster_hp <= hp_cost {
        return None;
    }
    let new_slot = board.find_free_unit_slot(player_idx)?;
    let mut spawned = new_unit(spawn_char_type, spawn_char_type)?;
    spawned.set_x(dest_x as i16);
    spawned.set_y(dest_y as i16);

    if conjure {
        let decay = -((spawned.hp() as i32 / 10) as i8);
        spawned.set_revitalization(decay);
        spawned.set_state_flag_15(2);
    } else {
        spawned.set_hp(1);
        spawned.set_max_hp(1);
        spawned.set_revitalization(0);
        spawned.set_state_flag_15(1);
    }

    board.players[player_idx].units[caster_slot].set_hp(caster_hp - hp_cost);
    board.players[player_idx].units[new_slot] = spawned;
    let new_id = if player_idx == 0 {
        (new_slot + 1) as u16
    } else {
        (new_slot + 101) as u16
    };
    let idx = dest_x * 100 + dest_y;
    if idx < board.occupancy.len() {
        board.occupancy[idx] = new_id;
    }
    Some(new_slot)
}

/// What each kind of ground looks like burnt (`0x9B1EC`). A `0` does not change, nor does any
/// past the end.
#[rustfmt::skip]
const BURNT: [u8; 127] = [
    0, 0, 0, 0, 0, 152, 153, 0, 0, 0, 0, 0, 159, 160, 0, 147,
    0, 148, 149, 166, 167, 0, 161, 0, 0, 157, 173, 174, 162, 0, 0, 0,
    0, 0, 181, 163, 154, 155, 0, 156, 180, 188, 0, 190, 191, 192, 193, 194,
    195, 0, 0, 0, 0, 0, 158, 0, 0, 0, 164, 151, 0, 165, 0, 150,
    0, 171, 0, 0, 0, 0, 168, 169, 177, 0, 0, 0, 0, 175, 176, 0,
    185, 178, 189, 179, 0, 0, 172, 186, 187, 134, 191, 0, 0, 0, 182, 183,
    184, 145, 0, 0, 0, 0, 0, 0, 3, 170, 0, 0, 0, 0, 1, 2,
    64, 91, 0, 0, 0, 0, 117, 137, 143, 0, 0, 0, 0, 0, 140,
];

/// Whether a nova reaches this far: three tiles in all, not three each way (`0x15F84`).
fn nova_reaches(dx: i16, dy: i16) -> bool {
    dx.abs() + dy.abs() <= 3
}

/// Executes Fire Elemental Go Nova (`sub_1C674` at `0x1C674`): removes the caster, burns the
/// ground (`0x4F7CC`) and applies Fire Trap splash (`25` base dmg) to all units within three steps.
/// Returns `Some(winner_player_idx)` if an Orbkeeper was killed.
pub fn execute_fire_elemental_nova(
    board: &mut StrategicBoard,
    player_idx: usize,
    caster_slot: usize,
) -> Option<usize> {
    let (cx, cy) = {
        let u = board.players.get(player_idx)?.units.get(caster_slot)?;
        if u.true_type() != 10 || u.hp() <= 20 {
            return None;
        }
        (u.x(), u.y())
    };

    let caster_id = if player_idx == 0 {
        (caster_slot + 1) as u16
    } else {
        (caster_slot + 101) as u16
    };
    let mut winner = remove_unit(board, caster_id);

    let w = board.width as i16;
    let h = board.height as i16;
    // Trees around it are left charred (`0x1D598`).
    for (x, y, kind) in &mut board.neutral_objects {
        if nova_reaches(*x as i16 - cx, *y as i16 - cy) && (90..95).contains(kind) {
            *kind += 11;
        }
    }
    for dx in -3i16..=3 {
        let nx = cx + dx;
        if nx < 0 || nx >= w {
            continue;
        }
        for dy in -3i16..=3 {
            let ny = cy + dy;
            if ny < 0 || ny >= h || !nova_reaches(dx, dy) {
                continue;
            }
            let ground = &mut board.terrain[nx as usize * BOARD_DIM + ny as usize];
            if let Some(&burnt) = BURNT.get(*ground as usize).filter(|&&burnt| burnt != 0) {
                *ground = burnt;
            }
            let occ = board.occupancy_at(nx as usize, ny as usize).unwrap_or(0);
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
            // Ice and rock do not burn.
            let died = board.players[owner]
                .units
                .get_mut(slot)
                .filter(|u| u.char_type() < 16)
                .map(|u| apply_fire_trap(u, false))
                .unwrap_or(false);
            if died {
                if let Some(w_idx) = remove_unit(board, occ) {
                    winner = Some(w_idx);
                }
            }
        }
    }
    winner
}

/// Heals the unit at `(x, y)` (`board_heal_unit_at_xy` `0x3CC9C`): cures poison and restores
/// three times the unit's natural revitalization (rings excluded), up to `max_hp`. Units that do
/// not revitalize cannot be healed. Returns `true` if healed or cured.
pub fn heal_unit_at_xy(board: &mut StrategicBoard, x: usize, y: usize) -> bool {
    let Some(occ) = board.occupancy_at(x, y) else {
        return false;
    };
    if occ == 0 {
        return false;
    }
    let (owner, slot) = if occ <= 100 {
        (0usize, (occ - 1) as usize)
    } else {
        (1usize, (occ - 101) as usize)
    };
    let Some(u) = board.players.get_mut(owner).and_then(|p| p.units.get_mut(slot)) else {
        return false;
    };
    let regen = u.revitalization() as i32;
    if regen <= 0 {
        return false;
    }
    let mut changed = false;
    let cur = u.hp();
    let max_hp = u.max_hp();
    if cur < max_hp {
        let heal = (regen - u.rings()[4] as i32).max(0) * 3;
        u.set_hp((cur as i32 + heal).min(max_hp as i32) as u8);
        changed = true;
    }
    if u.upkeep_damage() != 0 {
        u.raw[0x0D] = 0;
        changed = true;
    }
    changed
}

/// Applies non-lethal Chebyshev-scaled AoE damage (`12 - 2*d`, reduced by `resist/10`, clamped >= 1)
/// to enemy units (`char_type < 16`) within `[-3..+3]` (`board_apply_aoe_nonlethal_damage_radius3` `0x3D394`).
pub fn apply_aoe_nonlethal_radius3(
    board: &mut StrategicBoard,
    cx: i32,
    cy: i32,
    caster_player: usize,
) -> usize {
    let min_x = 3;
    let min_y = 3;
    let max_x = (board.width as i32).saturating_sub(4);
    let max_y = (board.height as i32).saturating_sub(4);
    let mut hit_count = 0usize;

    for dy in -3..=3 {
        let ny = cy + dy;
        if ny < min_y || ny > max_y {
            continue;
        }
        for dx in -3..=3 {
            let nx = cx + dx;
            if nx < min_x || nx > max_x {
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
            } else {
                (1usize, (occ - 101) as usize)
            };
            if owner == caster_player {
                continue;
            }
            if let Some(u) = board.players.get_mut(owner).and_then(|p| p.units.get_mut(slot)) {
                if u.char_type() >= 16 || u.hp() == 0 {
                    continue;
                }
                let d = dx.abs().max(dy.abs());
                let mut dmg = 12 - 2 * d;
                let resist = u.raw[0x19] as i32; // protection
                if resist != 0 {
                    dmg -= (dmg * resist) / 10;
                }
                let cur = u.hp() as i32;
                u.set_hp(if cur > dmg { (cur - dmg).max(1) as u8 } else { 1 });
                hit_count += 1;
            }
        }
    }
    hit_count
}

/// Executes Demon Scream of Terror (`special_type14_cast` `0x4FCB8`):
/// deducts `20` HP from the Demon and calls `apply_aoe_nonlethal_radius3` (`0x3D394`).
pub fn execute_demon_scream(
    board: &mut StrategicBoard,
    player_idx: usize,
    caster_slot: usize,
) -> Option<usize> {
    let (cx, cy, hp) = {
        let u = board.players.get(player_idx)?.units.get(caster_slot)?;
        if u.true_type() != 14 || u.hp() <= 20 {
            return None;
        }
        (u.x() as i32, u.y() as i32, u.hp())
    };
    board.players[player_idx].units[caster_slot].set_hp(hp - 20);
    Some(apply_aoe_nonlethal_radius3(board, cx, cy, player_idx))
}

/// Executes Wizard ranged Freeze/Attack spell (`special_wizard_cast` `0x4F2F4` -> `board_cast_attack_spell` `0x1B450`).
///
/// - Deducts `10` HP from the casting Wizard (requires `hp > 10`).
/// - Base damage is `10`, reduced by target resistance (`units+0x21` = `raw[0x19]`): `dmg = 10 - resist`.
/// - If `target.hp <= dmg`: kills and removes target from board (returns `Ok(true)`).
/// - If `target.hp > dmg`: subtracts `dmg` and freezes target (`frozen_turns = 2` if `0`, else `+= 1`;
///   adds `30` to `char_type` if not already in `30..=45`).
pub fn execute_wizard_freeze_spell(
    board: &mut StrategicBoard,
    player_idx: usize,
    caster_slot: usize,
    target_x: usize,
    target_y: usize,
) -> Option<bool> {
    let caster_hp = board.players.get(player_idx)?.units.get(caster_slot)?.hp();
    if caster_hp <= 10 {
        return None;
    }
    let occ = board.occupancy_at(target_x, target_y)?;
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
    if owner == player_idx {
        return None;
    }

    board.players[player_idx].units[caster_slot].set_hp(caster_hp - 10);

    let killed = {
        let target = board.players.get_mut(owner)?.units.get_mut(slot)?;
        let resist = target.raw[0x19] as i32;
        let dmg = if resist != 0 {
            (10 - (resist * 10) / 10).max(0)
        } else {
            10
        };
        let hp = target.hp() as i32;
        if hp <= dmg {
            target.set_hp(0);
            true
        } else {
            target.set_hp((hp - dmg) as u8);
            let ft = target.frozen_turns();
            target.set_frozen_turns(if ft == 0 { 2 } else { ft.saturating_add(1) });
            let ct = target.char_type();
            if !(30..=45).contains(&ct) {
                target.set_char_type(ct.saturating_add(30));
            }
            false
        }
    };

    if killed {
        let _ = remove_unit(board, occ);
    }
    Some(killed)
}

/// Transforms a Troll (`6`) into a rock for `10` HP, or back (`0x4F67C`, `0x1CF88`).
/// The original picks one of the six rocks at random.
pub fn execute_troll_rock_toggle(
    board: &mut StrategicBoard,
    player_idx: usize,
    caster_slot: usize,
) -> Option<bool> {
    let uid = if player_idx == 0 {
        (caster_slot + 1) as u16
    } else {
        (caster_slot + 101) as u16
    };
    if board.orb_alive[player_idx] == uid {
        return None;
    }
    let u = board.players.get_mut(player_idx)?.units.get_mut(caster_slot)?;
    let ct = u.char_type();
    if ct == 6 {
        if u.hp() <= 10 {
            return None;
        }
        u.set_hp(u.hp() - 10);
        u.set_char_type(ROCKS.start() + (caster_slot % 6) as u8);
        Some(true)
    } else if u.is_rock() {
        u.set_char_type(6);
        Some(false)
    } else {
        None
    }
}

/// Turns a Shape Shifter into `form`, with that form's figures (`0x1D2FC`, `0x504F4`). Its
/// maximum life and its healing stay its own, but life above the form's maximum is lost.
/// Rings and the Orb count again on the new figures.
pub fn take_form(unit: &mut Unit, form: u8, holds_orb: bool) -> bool {
    let (Some(tmpl), 15) = (CHAR_TEMPLATES.get(form as usize), unit.true_type()) else {
        return false;
    };
    let own = &CHAR_TEMPLATES[15];
    let rings: [u8; 6] = unit.raw[0x16..0x1C].try_into().unwrap();
    let life = tmpl.max_life_force as u16 * if rings[5] != 0 { 3 } else { 2 } / 2;
    unit.set_hp((unit.hp() as u16).min(life) as u8);
    let capped = |base: u8, rings: u8, cap: u8| base.saturating_add(rings).min(cap);
    let delay = tmpl.stamina_regen_delay;
    unit.raw[0x00] = form;
    unit.raw[0x08] = tmpl.stamina;
    unit.raw[0x09] = tmpl.stamina;
    unit.raw[0x0F] = tmpl.agility;
    if holds_orb {
        unit.raw[0x07] = own.revitalization as u8;
        unit.raw[0x0A] = if delay > 5 { delay - 5 } else { delay };
        unit.raw[0x0B] = tmpl.strength + 2;
        unit.raw[0x0C] = 2;
        unit.raw[0x10] = tmpl.move_points;
    } else {
        unit.raw[0x07] = capped(own.revitalization as u8, rings[4], 10);
        unit.raw[0x0A] = delay.saturating_sub(5 * rings[2]).max(5);
        unit.raw[0x0B] = capped(tmpl.strength, rings[1], 10);
        unit.raw[0x0C] = rings[3].min(10);
        unit.raw[0x10] = capped(tmpl.move_points, rings[0], 6);
    }
    true
}

/// Finds valid 3x3 adjacent target tiles (`board_find_adjacent_target_tiles_3x3` `0x3CA3C`).
pub fn find_adjacent_target_tiles_3x3(
    board: &StrategicBoard,
    cx: i32,
    cy: i32,
    player: usize,
    empty_mode: bool,
) -> Vec<(i16, i16)> {
    let mut out = Vec::new();
    let max_x = (board.width as i32).saturating_sub(4);
    let max_y = (board.height as i32).saturating_sub(4);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let nx = cx + dx;
            let ny = cy + dy;
            if nx < 3 || nx > max_x || ny < 3 || ny > max_y {
                continue;
            }
            let tile = board.terrain_at(nx as usize, ny as usize).unwrap_or(0);
            if terrain_class(tile) == 6 {
                continue;
            }
            let occ = board.occupancy_at(nx as usize, ny as usize).unwrap_or(0);
            if empty_mode {
                let trap = board.trap_at(nx as usize, ny as usize).unwrap_or(0);
                let trap_blocks = trap != 0 && ((trap & 0x20) >> 5) as usize == player;
                if occ == 0 && !trap_blocks && !board.object_at(nx as i16, ny as i16) {
                    out.push((nx as i16, ny as i16));
                }
            } else if occ != 0 {
                let owner = if occ <= 100 { 0 } else { 1 };
                if owner == player && !(dx == 0 && dy == 0) {
                    out.push((nx as i16, ny as i16));
                }
            }
        }
    }
    out
}

/// Where a Thief at `(x, y)` can feel for a trap: any tile next to it that nobody stands on, with
/// or without a trap, and it may be one of its own side's (`0x4F854`).
pub fn thief_targets(board: &StrategicBoard, (x, y): (i16, i16)) -> Vec<(i16, i16)> {
    (-1..=1)
        .flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy)))
        .filter(|&at| at != (x, y) && in_playable_bounds(board, at.0, at.1) && !board.object_at(at.0, at.1))
        .filter(|&(x, y)| board.occupancy_at(x as usize, y as usize) == Some(0))
        .collect()
}

/// Finds the enemies a Wizard can freeze: those it sees in the `[-6..+6]` ring excluding the inner
/// `5x5` (`board_find_ranged_targets_ring_3_to_6` `0x3CF2C`).
pub fn find_ranged_targets_ring_3_to_6(
    board: &StrategicBoard,
    cx: i32,
    cy: i32,
    player: usize,
) -> Vec<(i16, i16)> {
    let mut out = Vec::new();
    let sight = board.compute_visibility_grid(player);
    let w = board.width as i32;
    let h = board.height as i32;
    for dy in -6..=6 {
        for dx in -6..=6 {
            if (-2..=2).contains(&dx) && (-2..=2).contains(&dy) {
                continue;
            }
            let nx = cx + dx;
            let ny = cy + dy;
            if nx < 3 || nx >= w - 3 || ny < 3 || ny >= h - 3 {
                continue;
            }
            let occ = board.occupancy_at(nx as usize, ny as usize).unwrap_or(0);
            if occ == 0 {
                continue;
            }
            let (owner, slot) = if occ <= 100 {
                (0, (occ - 1) as usize)
            } else {
                (1, (occ - 101) as usize)
            };
            if owner == player || sight[nx as usize * BOARD_DIM + ny as usize] & SEES_UNIT == 0 {
                continue;
            }
            let is_wall = board
                .players
                .get(owner)
                .and_then(|p| p.units.get(slot))
                .map(|u| u.is_rock())
                .unwrap_or(false);
            if !is_wall {
                out.push((nx as i16, ny as i16));
            }
        }
    }
    out
}

/// Tiles in `(x, y)` order that `player`'s unit at `(cx, cy)` can teleport to: free ones, and enemies
/// that are neither frozen nor rock. The computer keeps off traps it knows of.
fn landing_tiles(
    board: &StrategicBoard,
    player: usize,
    (cx, cy): (i32, i32),
    computer: bool,
    ground: impl Fn(u8, i32) -> bool,
) -> Vec<(i16, i16)> {
    let mut out = Vec::new();
    for y in 3..board.height.saturating_sub(2) as usize {
        for x in 3..board.width.saturating_sub(2) as usize {
            let distance = (x as i32 - cx).abs() + (y as i32 - cy).abs();
            let class = terrain_class(board.terrain_at(x, y).unwrap_or(0));
            let unit = board.occupancy_at(x, y).unwrap_or(1);
            let trap = board.trap_at(x, y).unwrap_or(0);
            if distance != 0
                && ground(class, distance)
                && !board.object_at(x as i16, y as i16)
                && (unit == 0 || can_flying_enter_occupied(board, unit, player))
                && (trap == 0
                    || usize::from(trap & 0x20 != 0) != player && !(computer && trap & 0x40 != 0))
            {
                out.push((x as i16, y as i16));
            }
        }
    }
    out
}

/// Where a Water Elemental can teleport to: any water
/// (`board_find_all_water_target_tiles` `0x50884`).
pub fn find_all_water_target_tiles(
    board: &StrategicBoard,
    player: usize,
    at: (i32, i32),
    computer: bool,
) -> Vec<(i16, i16)> {
    landing_tiles(board, player, at, computer, |class, _| class == 3)
}

/// Where a Vampire or Wraith can fly to: land within `radius` steps
/// (`board_find_land_targets_manhattan` `0x50AE4`).
pub fn find_land_targets_manhattan(
    board: &StrategicBoard,
    player: usize,
    at: (i32, i32),
    radius: i32,
    computer: bool,
) -> Vec<(i16, i16)> {
    landing_tiles(board, player, at, computer, |class, distance| class != 3 && class != 6 && distance <= radius)
}

/// Where a player's unit can teleport to with its special power, given the life it has.
pub fn teleport_targets(board: &StrategicBoard, player: usize, slot: usize) -> Vec<(i16, i16)> {
    let Some(u) = board.players[player].units.get(slot) else {
        return Vec::new();
    };
    let at = (u.x() as i32, u.y() as i32);
    match u.true_type() {
        9 if u.hp() > 20 => find_all_water_target_tiles(board, player, at, false),
        // It always has the life to pay for the distance.
        12 | 13 => find_land_targets_manhattan(board, player, at, u.hp() as i32 - 11, false),
        _ => Vec::new(),
    }
}

/// Teleports a unit to one of its [`teleport_targets`]. It costs a Water Elemental 20 life, and a
/// Vampire or Wraith 10 and one more for each step (`0x36F2C`).
pub fn execute_teleport(board: &mut StrategicBoard, player: usize, slot: usize, x: i16, y: i16) -> MoveOutcome {
    if !teleport_targets(board, player, slot).contains(&(x, y)) {
        return MoveOutcome::Invalid;
    }
    let u = &mut board.players[player].units[slot];
    let cost = match u.true_type() {
        9 => 20,
        _ => 10 + (u.x() - x).unsigned_abs() + (u.y() - y).unsigned_abs(),
    };
    u.set_hp(u.hp() - cost as u8);
    enter_tile(board, player, slot, x, y)
}

/// Tracks active illusion/summon clones (`0x562C0`, `0x565B8`, `0x56878`, `0x569B0`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IllusionTracker {
    pub entries: Vec<(u16, u16)>, // (parent_unit_id, clone_unit_id)
}

impl IllusionTracker {
    pub fn append(&mut self, parent_id: u16, clone_id: u16) {
        self.entries.push((parent_id, clone_id));
    }

    /// Drops entries for clones that have died, then removes the clones of dead parents.
    ///
    /// Run after anything that can kill a unit, before its slot can be reused.
    pub fn prune(&mut self, board: &mut StrategicBoard) -> usize {
        let alive = |board: &StrategicBoard, id: u16| {
            unit_by_id(board, id).is_some_and(|u| u.max_hp() > 0 && u.hp() > 0)
        };
        self.entries.retain(|&(parent, clone)| {
            let lives = alive(board, clone);
            // A Vampire heals less for each zombie it loses (`0x56878`).
            if !lives {
                if let Some(u) = unit_by_id_mut(board, parent).filter(|u| u.true_type() == 12 && !u.is_empty()) {
                    u.set_revitalization(u.revitalization().wrapping_sub(1));
                }
            }
            lives
        });
        let dead: Vec<u16> = self
            .entries
            .iter()
            .map(|&(parent, _)| parent)
            .filter(|&parent| !alive(board, parent))
            .collect();
        dead.into_iter().map(|parent| self.remove_for_parent(board, parent)).sum()
    }

    pub fn remove_for_parent(&mut self, board: &mut StrategicBoard, parent_id: u16) -> usize {
        let mut removed = 0usize;
        let clones: Vec<u16> = self
            .entries
            .iter()
            .filter(|&&(p, _)| p == parent_id)
            .map(|&(_, c)| c)
            .collect();
        for clone_id in clones {
            let _ = remove_unit(board, clone_id);
            removed += 1;
        }
        self.entries.retain(|&(p, _)| p != parent_id);
        removed
    }

    /// Raises `victim`, killed at `(x, y)` by unit `winner`, as a zombie on the nearest free tile,
    /// if the winner is a Vampire (`0x3D4F8`, `0x562C0`). The zombie falls with the Vampire, which
    /// heals one more a turn while it lasts.
    pub fn raise_zombie(
        &mut self,
        board: &mut StrategicBoard,
        winner: u16,
        victim: &Unit,
        (x, y): (i16, i16),
    ) -> Option<usize> {
        let vampire = unit_by_id(board, winner)?;
        let form = victim.char_type();
        if vampire.char_type() != 12
            || vampire.is_illusion()
            || vampire.true_type() == 15
            || victim.is_zombie()
            || victim.state_flag_15() != 0
            || form > 14
            || matches!(form, 5 | 9 | 10 | 12 | 13)
        {
            return None;
        }
        let owner = usize::from(winner > 100);
        let (zx, zy) = (1..100i16)
            .flat_map(|r| (-r..=r).flat_map(move |dx| (-r..=r).map(move |dy| (dx, dy))))
            .map(|(dx, dy)| (x + dx, y + dy))
            .find(|&(tx, ty)| {
                tx >= 0 && ty >= 0 && (tx, ty) != (x, y)
                    && can_place_unit(board, form, form, tx as usize, ty as usize)
            })?;
        let slot = place_unit(board, owner, form, form, zx as usize, zy as usize)?;
        let zombie = &mut board.players[owner].units[slot];
        zombie.set_revitalization(0);
        zombie.raw[0x14] = 1;
        let vampire = unit_by_id_mut(board, winner)?;
        vampire.set_revitalization(vampire.revitalization().wrapping_add(1));
        self.append(winner, [1, 101][owner] + slot as u16);
        Some(slot)
    }
}

fn unit_by_id(board: &StrategicBoard, id: u16) -> Option<&Unit> {
    let (player, slot) = decode_unit_id(id)?;
    board.players[player].units.get(slot)
}

fn unit_by_id_mut(board: &mut StrategicBoard, id: u16) -> Option<&mut Unit> {
    let (player, slot) = decode_unit_id(id)?;
    board.players[player].units.get_mut(slot)
}

#[cfg(test)]
mod tests {
    use crate::unit::UNIT_SIZE;
    use super::*;
    use crate::unit::{PlayerUnits, PLAYER_UNITS_SIZE};

    fn board_with_unit(char_type: u8, hp: u8, tile_id: u8) -> StrategicBoard {
        let raw = vec![0u8; PLAYER_UNITS_SIZE];
        let mut p0 = PlayerUnits::from_bytes(&raw).unwrap();
        let p1 = PlayerUnits::from_bytes(&raw).unwrap();

        let mut u_raw = [0u8; UNIT_SIZE];
        u_raw[0] = char_type;
        u_raw[1] = char_type;
        u_raw[5] = hp;
        u_raw[6] = 50;
        u_raw[0x1C..0x1E].copy_from_slice(&5i16.to_le_bytes());
        u_raw[0x20..0x22].copy_from_slice(&5i16.to_le_bytes());
        p0.units[0] = Unit::from_bytes(&u_raw).unwrap();

        let mut terrain = vec![4u8; 100 * 100];
        terrain[5 * 100 + 5] = tile_id;

        StrategicBoard {
            width: 20,
            height: 20,
            occupancy: vec![0u16; 100 * 100],
            terrain,
            traps: vec![0u8; 100 * 100],
            players: [p0, p1],
            neutral_objects: Vec::new(),
            orb_alive: [99, 101],
            active_player: 0,
            time_of_day: 0,
            computer_level: 2,
        }
    }

    #[test]
    fn special_preconditions_match_og_thresholds() {
        // Illusionist (1): requires HP >= 6
        let b_low = board_with_unit(1, 5, 4);
        assert_eq!(
            check_special_preconditions(&b_low, 0, 0),
            SpecialCheck::InsufficientHp { min_required: 6 }
        );
        let b_ok = board_with_unit(1, 6, 4);
        assert_eq!(
            check_special_preconditions(&b_ok, 0, 0),
            SpecialCheck::Ready
        );

        // Water Elemental (9): must stand on water (tile 1 => class 3) and have HP > 20
        let b_land = board_with_unit(9, 25, 4);
        assert_eq!(
            check_special_preconditions(&b_land, 0, 0),
            SpecialCheck::MustBeOnWater
        );
        let b_water_low = board_with_unit(9, 20, 1);
        assert_eq!(
            check_special_preconditions(&b_water_low, 0, 0),
            SpecialCheck::InsufficientHp { min_required: 21 }
        );
        let b_water = board_with_unit(9, 21, 1);
        assert_eq!(
            check_special_preconditions(&b_water, 0, 0),
            SpecialCheck::Ready
        );
        assert!(!check_water_teleport_moves(3));
        assert!(check_water_teleport_moves(4));

        // Shapeshifter (15): cannot morph on water
        let b_ss_water = board_with_unit(15, 20, 1);
        assert_eq!(
            check_special_preconditions(&b_ss_water, 0, 0),
            SpecialCheck::CannotMorphOnWater
        );

        // Teleport/Fly (12): cannot use if already moved
        let mut b_moved = board_with_unit(12, 20, 4);
        b_moved.players[0].units[0].set_moved(true);
        assert_eq!(
            check_special_preconditions(&b_moved, 0, 0),
            SpecialCheck::AlreadyMoved
        );
    }

    #[test]
    fn spawn_water_restriction_allows_only_water_elemental() {
        let board = board_with_unit(1, 20, 1); // (5, 5) has water tile 1
        assert!(!can_spawn_at(&board, 0, 5, 5, 3));
        assert!(can_spawn_at(&board, 0, 5, 5, 9));
    }

    #[test]
    fn teleports_cost_life_and_can_attack_or_spring_traps() {
        let mut board = board_with_unit(12, 20, 4);
        board.occupancy[5 * 100 + 5] = 1;
        // 9 steps is as far as 20 life goes.
        let targets = teleport_targets(&board, 0, 0);
        assert!(targets.contains(&(10, 9)) && !targets.contains(&(10, 10)));
        assert_eq!(execute_teleport(&mut board, 0, 0, 10, 10), MoveOutcome::Invalid);
        assert_eq!(board.players[0].units[0].hp(), 20);

        let foe = place_unit(&mut board, 1, 3, 3, 7, 5).unwrap();
        let fight = MoveOutcome::EnteredCombat { defender_unit_id: 101 + foe as u16 };
        assert_eq!(execute_teleport(&mut board, 0, 0, 7, 5), fight);
        assert_eq!((board.players[0].units[0].hp(), board.players[0].units[0].x()), (8, 5));

        board.players[0].units[0].set_hp(20);
        board.traps[6 * 100 + 5] = 16;
        assert!(!teleport_targets(&board, 0, 0).contains(&(6, 5)), "its own trap");
        board.traps[6 * 100 + 5] = 0x20 + 16;
        assert_eq!(execute_teleport(&mut board, 0, 0, 6, 5), MoveOutcome::TriggeredTrap { trap_byte: 48 });
        assert_eq!((board.players[0].units[0].hp(), board.occupancy_at(6, 5)), (9, Some(1)));

        let mut board = board_with_unit(9, 21, 1);
        board.terrain[8 * 100 + 9] = 1;
        assert_eq!(teleport_targets(&board, 0, 0), [(8, 9)]);
        assert_eq!(execute_teleport(&mut board, 0, 0, 8, 9), MoveOutcome::Moved);
        assert_eq!(board.players[0].units[0].hp(), 1);
        assert!(teleport_targets(&board, 0, 0).is_empty());
    }

    /// As a rock it could not be attacked at all, so the game could not be lost.
    #[test]
    fn a_troll_with_the_orb_stays_a_troll() {
        let mut board = board_with_unit(6, 90, 4);
        board.orb_alive[0] = 1;
        assert_eq!(check_special_preconditions(&board, 0, 0), SpecialCheck::OrbkeeperForbidden);
        assert_eq!(execute_troll_rock_toggle(&mut board, 0, 0), None);
        assert_eq!((board.players[0].units[0].char_type(), board.players[0].units[0].hp()), (6, 90));
    }

    fn put(board: &mut StrategicBoard, player: usize, slot: usize, char_type: u8, (x, y): (i16, i16)) {
        let mut unit = new_unit(char_type, char_type).unwrap();
        unit.set_x(x);
        unit.set_y(y);
        board.players[player].units[slot] = unit;
        board.occupancy[x as usize * BOARD_DIM + y as usize] = [1, 101][player] + slot as u16;
    }

    #[test]
    fn a_wizard_only_aims_at_what_it_sees() {
        let mut board = board_with_unit(0, 50, 4);
        put(&mut board, 1, 0, 3, (9, 5));
        put(&mut board, 1, 1, 5, (5, 9));
        assert_eq!(find_ranged_targets_ring_3_to_6(&board, 5, 5, 0), [(9, 5)]);
        // A Seer shows it the Phantom.
        put(&mut board, 0, 1, 7, (6, 6));
        assert_eq!(find_ranged_targets_ring_3_to_6(&board, 5, 5, 0), [(9, 5), (5, 9)]);
    }

    #[test]
    fn a_thief_feels_all_around() {
        let mut board = board_with_unit(11, 50, 4);
        put(&mut board, 1, 0, 3, (6, 5));
        board.traps[4 * BOARD_DIM + 4] = 16;
        board.traps[4 * BOARD_DIM + 5] = 16 | 0x20;
        let targets = thief_targets(&board, (5, 5));
        assert_eq!(targets.len(), 7);
        assert!(targets.contains(&(4, 4)) && targets.contains(&(4, 5)) && !targets.contains(&(6, 5)));
    }

    #[test]
    fn a_vampire_raises_what_it_kills() {
        let mut board = board_with_unit(12, 90, 4);
        board.occupancy[5 * 100 + 5] = 1;
        let mut tracker = IllusionTracker::default();
        let mut raise = |board: &mut StrategicBoard, victim: &Unit| tracker.raise_zombie(board, 1, victim, (6, 5));
        for ct in [5, 9, 10, 12, 13] {
            assert_eq!(raise(&mut board, &new_unit(ct, ct).unwrap()), None);
        }
        let mut illusion = new_unit(3, 3).unwrap();
        illusion.set_state_flag_15(1);
        assert_eq!(raise(&mut board, &illusion), None);
        // A Shape Shifter rises as what it was at the time.
        let slot = raise(&mut board, &new_unit(15, 6).unwrap()).unwrap();
        let zombie = board.players[0].units[slot].clone();
        assert_eq!((zombie.char_type(), zombie.true_type(), zombie.hp()), (6, 6, 90));
        assert!(zombie.is_zombie() && zombie.revitalization() == 0);
        assert!((zombie.x() - 6).abs() <= 1 && (zombie.y() - 5).abs() <= 1);
        assert_eq!(raise(&mut board, &zombie), None);
        assert_eq!(board.players[0].units[0].revitalization(), 1);
        let second = raise(&mut board, &new_unit(0, 0).unwrap()).unwrap();
        remove_unit(&mut board, slot as u16 + 1);
        tracker.prune(&mut board);
        assert_eq!(board.players[0].units[0].revitalization(), 1);
        // The other falls with the Vampire.
        remove_unit(&mut board, 1);
        tracker.prune(&mut board);
        assert!(board.players[0].units[second].is_empty());
    }

    #[test]
    fn a_shape_shifter_fights_with_the_figures_of_its_form() {
        let mut u = new_unit(15, 14).unwrap();
        assert_eq!((u.char_type(), u.true_type(), u.hp(), u.max_hp()), (14, 15, 50, 50));
        assert_eq!((u.strength(), u.raw[0x0F], u.revitalization()), (10, 7, 2));
        let fighter = crate::combat::Combatant::from_unit(&u, 0, 0, 1);
        assert_eq!((fighter.char_type, fighter.hp, fighter.strength), (14, 50, 10));
        // A Seer's 20 life is all it can keep, and it does not come back with the next form.
        assert!(take_form(&mut u, 7, false));
        assert_eq!((u.char_type(), u.hp(), u.strength(), u.is_true_seer()), (7, 20, 1, false));
        assert!(take_form(&mut u, 6, false));
        assert_eq!((u.hp(), u.max_hp(), u.strength()), (20, 50, 6));
        // Rings count on top of the new form, and the Orb instead of them.
        u.raw[0x17] = 2;
        u.raw[0x19] = 1;
        take_form(&mut u, 3, false);
        assert_eq!((u.strength(), u.raw[0x0C], u.stamina_regen_delay()), (5, 1, 20));
        take_form(&mut u, 3, true);
        assert_eq!((u.strength(), u.raw[0x0C], u.stamina_regen_delay()), (5, 2, 15));
        assert_eq!(new_unit(15, 13).unwrap().hp(), 25);
        assert!(!take_form(&mut new_unit(3, 3).unwrap(), 4, false));
        // Frozen, it is still what it was.
        u.set_frozen_turns(2);
        u.set_char_type(33);
        assert_eq!(u.form(), 3);
    }

    /// 25 tiles.
    #[test]
    fn a_nova_burns_what_is_within_three_steps() {
        let mut board = board_with_unit(10, 60, 4);
        let (cx, cy) = (board.players[0].units[0].x(), board.players[0].units[0].y());
        let (kind, burnt) = (5, BURNT[5]);
        board.terrain.fill(kind);
        put(&mut board, 0, 1, 3, (cx + 2, cy + 1));
        put(&mut board, 0, 2, 3, (cx + 2, cy + 2));
        let before = board.players[0].units[2].hp();
        execute_fire_elemental_nova(&mut board, 0, 0);
        assert_eq!(board.terrain.iter().filter(|&&t| t == burnt).count(), 25);
        assert!(board.players[0].units[1].hp() < before);
        assert_eq!(board.players[0].units[2].hp(), before);
    }

    #[test]
    fn execute_illusion_conjure_and_nova() {
        let mut board = board_with_unit(1, 30, 4);
        board.occupancy[5 * 100 + 5] = 1;

        // Illusionist (slot 0) spawns Illusion of Ork (3) at (6, 5)
        let slot = execute_illusion_or_conjure(&mut board, 0, 0, 3, 6, 5, 6, false)
            .expect("spawn illusion");
        assert_eq!(board.players[0].units[0].hp(), 24);
        assert_eq!(board.players[0].units[slot].hp(), 1);
        assert!(board.players[0].units[slot].is_illusion());

        // Conjured type 12 gets hp=90, decay=-9, flag_15=2
        let c_slot = execute_illusion_or_conjure(&mut board, 0, 0, 12, 7, 5, 11, true)
            .expect("conjure");
        assert_eq!(board.players[0].units[c_slot].hp(), 90);
        assert_eq!(board.players[0].units[c_slot].revitalization(), -9);
        assert_eq!(board.players[0].units[c_slot].state_flag_15(), 2);

        // Fire Elemental (10) at (8, 5) goes Nova, removing itself and hitting (7, 5) for 25 dmg
        let mut fe_raw = [0u8; UNIT_SIZE];
        fe_raw[0] = 10;
        fe_raw[1] = 10;
        fe_raw[5] = 30;
        fe_raw[6] = 30;
        fe_raw[0x1C..0x1E].copy_from_slice(&8i16.to_le_bytes());
        fe_raw[0x20..0x22].copy_from_slice(&5i16.to_le_bytes());
        let fe_slot = board.find_free_unit_slot(0).unwrap();
        board.players[0].units[fe_slot] = Unit::from_bytes(&fe_raw).unwrap();
        board.occupancy[8 * 100 + 5] = (fe_slot + 1) as u16;

        execute_fire_elemental_nova(&mut board, 0, fe_slot);
        assert_eq!(board.occupancy_at(8, 5), Some(0));
        assert_eq!(board.players[0].units[c_slot].hp(), 65);
        let mut tracker = IllusionTracker::default();
        tracker.append(1, 2);
        assert_eq!(tracker.entries.len(), 1);
        assert_eq!(tracker.remove_for_parent(&mut board, 1), 1);
        assert!(tracker.entries.is_empty());

        let adj = find_adjacent_target_tiles_3x3(&board, 5, 5, 0, true);
        assert!(!adj.is_empty());
        let land = find_land_targets_manhattan(&board, 0, (5, 5), 2, false);
        assert!(!land.is_empty());

        let _ = apply_aoe_nonlethal_radius3(&mut board, 5, 5, 0);
        let _ = heal_unit_at_xy(&mut board, 5, 5);

        let mut troll_raw = [0u8; UNIT_SIZE];
        troll_raw[0] = 6;
        troll_raw[1] = 6;
        troll_raw[5] = 40;
        troll_raw[6] = 90;
        let troll_slot = board.find_free_unit_slot(0).unwrap();
        board.players[0].units[troll_slot] = Unit::from_bytes(&troll_raw).unwrap();
        assert_eq!(execute_troll_rock_toggle(&mut board, 0, troll_slot), Some(true));
        assert!(board.players[0].units[troll_slot].is_rock());
        assert_eq!(board.players[0].units[troll_slot].true_type(), 6);
        assert_eq!(board.players[0].units[troll_slot].hp(), 30);
        assert_eq!(execute_troll_rock_toggle(&mut board, 0, troll_slot), Some(false));
        assert_eq!(board.players[0].units[troll_slot].char_type(), 6);

        let mut demon_raw = [0u8; UNIT_SIZE];
        demon_raw[0] = 14;
        demon_raw[1] = 14;
        demon_raw[5] = 60;
        demon_raw[6] = 60;
        demon_raw[0x1C..0x1E].copy_from_slice(&10i16.to_le_bytes());
        demon_raw[0x20..0x22].copy_from_slice(&10i16.to_le_bytes());
        let demon_slot = board.find_free_unit_slot(0).unwrap();
        board.players[0].units[demon_slot] = Unit::from_bytes(&demon_raw).unwrap();

        let mut enemy_raw = [0u8; UNIT_SIZE];
        enemy_raw[0] = 3;
        enemy_raw[5] = 30;
        enemy_raw[6] = 30;
        board.players[1].units[0] = Unit::from_bytes(&enemy_raw).unwrap();
        board.occupancy[13 * 100 + 10] = 101;
        assert_eq!(execute_demon_scream(&mut board, 0, demon_slot), Some(1));
        assert_eq!(board.players[0].units[demon_slot].hp(), 40);
        assert_eq!(board.players[1].units[0].hp(), 24);

        // Wizard freeze spell (`0x1B450`): deducts 10 HP, deals 10 dmg, freezes target (`char_type += 30`).
        let mut wiz_raw = [0u8; UNIT_SIZE];
        wiz_raw[0] = 0;
        wiz_raw[1] = 0;
        wiz_raw[5] = 30;
        wiz_raw[6] = 30;
        let wiz_slot = board.find_free_unit_slot(0).unwrap();
        board.players[0].units[wiz_slot] = Unit::from_bytes(&wiz_raw).unwrap();
        assert_eq!(execute_wizard_freeze_spell(&mut board, 0, wiz_slot, 13, 10), Some(false));
        assert_eq!(board.players[0].units[wiz_slot].hp(), 20);
        assert_eq!(board.players[1].units[0].hp(), 14);
        assert_eq!(board.players[1].units[0].frozen_turns(), 2);
        assert_eq!(board.players[1].units[0].char_type(), 33);

        // Exact CON_SPEC.GIF picker tables (`0x4AD80..0x4AE3F`)
        assert!(!CONJURE_ALLOWED[3]);
        assert!(CONJURE_ALLOWED[12] && CONJURE_COST[12] == 20);
        assert_eq!(CONJURE_COST[13], 18);
        assert!(!ILLUSION_ALLOWED[5] && ILLUSION_COST[3] == 8);
        assert!(SHAPESHIFT_ALLOWED[5] && SHAPESHIFT_COST[5] == 0);
    }
}
