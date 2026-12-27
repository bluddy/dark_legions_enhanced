//! The two fighters of a battle, and the arena grid.
//!
//! Ported from `DL.EXE`:
//! - `Combatant` (`0x66 = 102` bytes at `0xC9B48`, 2 entries)
//! - `combat_arena_init` (`0x23378`): initializes `is_illusion` (`+0x5B`) from `Unit`

use crate::unit::Unit;
use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};

/// Battle-mode combatant state (`Combatant` 102B struct at `0xC9B48`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Combatant {
    /// Fought by the remake's own balance (`design_decisions.md`, DD-7).
    pub new_balance: bool,
    /// Changes to the attacks, for trying out balance.
    pub tune: [Option<crate::tune::Tune>; 3],
    /// Frames from setting off to moving, if tuned.
    pub walk_start: Option<u8>,
    /// The shots let go to make way for the next, each with the power it was fired with.
    pub loosed: [Option<(crate::wizard::Shot, u8)>; crate::wizard::MOST_LOOSED],
    pub char_type: u16,
    pub x: i32,
    pub y: i32,
    pub center_off_x: i32,
    pub center_off_y: i32,
    pub hp: i32,
    pub max_hp: i32,
    pub stamina: i32,
    pub max_stamina: i32,
    pub stamina_regen_delay: u8,
    pub strength: i32,
    /// Pixels moved per tick on each axis (`raw[15]`, table `0x9855C`).
    pub speed: i32,
    pub facing: u8,
    pub is_illusion: bool,
    /// Drawn from the zombie's sheets (`0x1F99C`). A Conjurer has none.
    pub zombie: bool,
    /// State of the character handler.
    pub act: crate::fighter::Action,
}

impl Combatant {
    /// Center X coordinate used by `combat_melee_range_check` (`x + center_off_x`).
    pub fn center_x(&self) -> i32 {
        self.x + self.center_off_x
    }

    /// Every shot of this fighter's that is in the air or bursting.
    pub fn shots(&self) -> impl Iterator<Item = crate::wizard::Shot> + '_ {
        self.act.shot.into_iter().chain(self.loosed.iter().flatten().map(|&(shot, _)| shot))
    }

    /// Center Y coordinate used by `combat_melee_range_check` (`y + center_off_y`).
    pub fn center_y(&self) -> i32 {
        self.y + self.center_off_y
    }

    /// The two fighters of a battle, attacker first, with everything that depends on the
    /// opponent or the time of day applied (`0x2057C`, `0x1F99C`).
    pub fn pair(
        units: [&Unit; 2],
        at: [(i32, i32); 2],
        day_phase: u8,
        computer: [bool; 2],
        level: u8,
    ) -> [Self; 2] {
        let mut pair = [0, 1].map(|i| Self::from_unit(units[i], at[i].0, at[i].1, [3, 7][i]));
        let undead = [0, 1].map(|i| {
            units[i].is_zombie() || matches!(pair[i].char_type, 5 | 12 | 13)
        });
        for i in 0..2 {
            let c = &mut pair[i];
            c.act.ai.level = level;
            // The hardest level favours the computer's fighter.
            if computer[i] && level == 4 {
                c.speed = (c.speed + 2).min(7);
                c.strength += 4;
            }
            // Day helps the living and hurts the undead by one point; night the reverse.
            // Elementals do not care.
            if !matches!(c.char_type, 9 | 10) {
                let shift = match (day_phase, undead[i]) {
                    (1, false) | (3, true) => 1,
                    (1, true) | (3, false) => -1,
                    _ => 0,
                };
                // The shift starts from the unit's own strength, dropping any bonus.
                if shift != 0 {
                    c.strength = (units[i].strength() as i32 + shift).max(1);
                }
            }
            // The Templar hits harder against the undead.
            if c.char_type == 8 && undead[1 - i] {
                c.strength += 4;
            }
        }
        // Each side's protection comes off the other's strength.
        for i in 0..2 {
            pair[i].strength = (pair[i].strength - units[1 - i].raw[0x0C] as i32).max(1);
        }
        pair
    }

    /// One fighter as its unit record describes it, before [`Self::pair`]'s adjustments.
    pub fn from_unit(unit: &Unit, x: i32, y: i32, facing: u8) -> Self {
        let ct = unit.form() as u16;
        let hp = unit.hp().max(1) as i32;
        let max_hp = unit.max_hp().max(hp as u8) as i32;
        // Fighters start rested.
        let stamina = unit.raw[0x09].max(unit.stamina()).max(1) as i32;
        let strength = (unit.strength() as i8).max(1) as i32;
        Self {
            new_balance: false,
            tune: [None; 3],
            walk_start: None,
            loosed: Default::default(),
            char_type: ct,
            x,
            y,
            center_off_x: 12,
            center_off_y: 12,
            hp,
            max_hp,
            stamina,
            max_stamina: stamina,
            stamina_regen_delay: unit.stamina_regen_delay().max(1),
            strength,
            speed: unit.raw[0x0F].clamp(1, 7) as i32,
            facing,
            is_illusion: unit.is_illusion(),
            zombie: unit.is_zombie() && ct != 2,
            act: Default::default(),
        }
    }
}

/// Writes surviving HP and stamina_regen_delay back to strategic `Unit` (`combat_sync_to_unit` `0x20768`).
pub fn combat_sync_to_unit(c: &Combatant, unit: &mut Unit) {
    unit.set_hp(c.hp.clamp(0, 255) as u8);
    unit.raw[0x0A] = c.stamina_regen_delay;
}

/// Which of a terrain's ten arenas is fought on, for an attack on the square `(x, y)`. The
/// original takes `(x + y) % 6` (`0x387C5`), so never sees maps 6 to 9 (BF-35).
pub fn arena_variant(x: i16, y: i16) -> u8 {
    ((x.unsigned_abs() + y.unsigned_abs()) % 10) as u8
}

/// Maps OG terrain index (`0..=5`, from `check_aura_or_terrain`) + variant (`0..=9`)
/// to `(amp_filename, barren_gif_1_to_4, remap_kind)` (`combat_arena_amp_read` `0x22AF0`, `off_1F640`, `off_1F658`, `byte_97FE4`).
pub fn arena_assets_for_terrain(terrain_idx: u8, variant: u8) -> (String, usize, usize) {
    const PREFIXES: [&str; 6] = ["DES", "GRA", "WAT", "BUR", "ROC", "FOR"];
    const BARREN_NUM: [usize; 6] = [3, 2, 1, 4, 3, 2];
    const REMAP_KIND: [usize; 6] = [2, 1, 0, 3, 2, 1];
    let idx = (terrain_idx as usize).min(5);
    let var = (variant % 10) as usize;
    (
        format!("{}0{}.AMP", PREFIXES[idx], var),
        BARREN_NUM[idx],
        REMAP_KIND[idx],
    )
}

/// 2-bit combat exit status returned by `combat_loop` (`0x222D9..0x222F5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatOutcome {
    /// `0`: both combatants survived (draw / aborted).
    Draw,
    /// `1`: combatant 0 died; combatant 1 wins.
    Player1Wins,
    /// `2`: combatant 1 died; combatant 0 wins.
    Player0Wins,
    /// `3`: both combatants died.
    MutualKill,
}

/// Computes the `CombatOutcome` from the two combatants' final HP (`0x222D9..0x222F5`).
pub fn resolve_combat_outcome(c0: &Combatant, c1: &Combatant) -> CombatOutcome {
    let c0_dead = c0.hp <= 0;
    let c1_dead = c1.hp <= 0;
    match (c0_dead, c1_dead) {
        (false, false) => CombatOutcome::Draw,
        (true, false) => CombatOutcome::Player1Wins,
        (false, true) => CombatOutcome::Player0Wins,
        (true, true) => CombatOutcome::MutualKill,
    }
}

/// Packs battle input into the 1-byte wire format from `combat_loop` (`0x20D4A..0x20DB4`):
/// `(primary << 6) | (secondary << 7) | (dir & 0x0F)`.
pub fn encode_battle_input(dir: u8, primary: bool, secondary: bool) -> u8 {
    ((primary as u8) << 6) | ((secondary as u8) << 7) | (dir & 0x0F)
}

/// Unpacks a 1-byte battle input into `(dir, primary, secondary)` (`0x20D4A..0x20D68`).
pub fn decode_battle_input(byte: u8) -> (u8, bool, bool) {
    (byte & 0x0F, (byte & 0x40) != 0, (byte & 0x80) != 0)
}

/// Arena obstacle walkability helper backed by a `20x12` `.AMP` map (`combat_build_walkability`).
#[derive(Debug, Clone)]
pub struct ArenaWalkability {
    pub map: ArenaObstacleMap,
}

impl ArenaWalkability {
    pub fn new(map: ArenaObstacleMap) -> Self {
        Self { map }
    }

    /// Walkability for an arena as loaded from disk. The `.AMP` holds picture tile numbers, which
    /// the OG converts to blocked/open flags per terrain (`combat_amp_remap_terrain_tiles` `0x2042C`).
    pub fn from_tiles(amp: &ArenaObstacleMap, remap_kind: usize) -> Self {
        let mut tiles = remap_amp_terrain_tiles(&amp.tiles, remap_kind);
        for (flag, &picture) in tiles.iter_mut().zip(&amp.tiles) {
            if *flag != 0 && is_rock(remap_kind, picture) {
                *flag = ROCK;
            }
        }
        Self::new(ArenaObstacleMap { tiles })
    }

    /// Whether the tile under `(cx, cy)` is a rock, which can be jumped, unlike a tree.
    pub fn is_rock_at(&self, cx: i32, cy: i32) -> bool {
        cx >= 0 && cy >= 0 && self.map.tile((cx >> 5) as usize, (cy >> 5) as usize) == Some(ROCK)
    }

    /// Returns `true` if arena pixel `(px, py)` (in `640x368` space, `32x32` tiles) is walkable.
    pub fn is_pixel_walkable(&self, px: i32, py: i32) -> bool {
        if px < 0 || py < 0 {
            return false;
        }
        let tx = (px as usize) >> 5;
        let ty = (py as usize) >> 5;
        if tx >= AMP_COLS || ty >= AMP_ROWS {
            return false;
        }
        self.map.tile(tx, ty).unwrap_or(1) == 0
    }

    /// Whether a fighter centred at `(cx, cy)` is on a blocked tile. The outer ring of tiles is
    /// always closed; Vampires (`12`) fly over everything else (`0x1F754`).
    pub fn is_fighter_blocked(&self, char_type: u16, cx: i32, cy: i32) -> bool {
        let (col, row) = (cx >> 5, cy >> 5);
        col < 1
            || row < 1
            || col > 18
            || row > 9
            || (char_type != 12 && self.map.tile(col as usize, row as usize).unwrap_or(1) != 0)
    }

    /// Moves a fighter whose start position is blocked, searching outwards in tile steps
    /// (`combat_snap_to_walkable` `0x1F824`).
    pub fn place_fighter(&self, c: &mut Combatant) {
        let free = |x: i32, y: i32| {
            !self.is_fighter_blocked(c.char_type, x + c.center_off_x, y + c.center_off_y)
        };
        if free(c.x, c.y) {
            return;
        }
        let (mut x0, mut x1, mut y0, mut y1) = (c.x - 32, c.x + 32, c.y - 32, c.y + 32);
        for _ in 0..10 {
            for x in (x0..=x1).step_by(32) {
                for y in (y0..=y1).step_by(32) {
                    if x > 32 && x < 608 && y > 32 && y < 352 && free(x, y) {
                        (c.x, c.y) = (x, y);
                        return;
                    }
                }
            }
            (x0, x1, y0, y1) = (x0 - 64, x1 + 64, y0 - 64, y1 + 64);
        }
    }

    /// Returns `true` if projectile at `(x_px, y_px)` is out of `[0..=19] x [0..=10]`
    /// or hits a blocked obstacle tile (`combat_check_proj_blocked` `0x1F7AC`).
    pub fn is_projectile_blocked(&self, x_px: i32, y_px: i32) -> bool {
        let tx = x_px >> 5;
        let ty = y_px >> 5;
        if tx < 0 || ty < 0 || tx > 19 || ty > 10 {
            return true;
        }
        self.map.tile(tx as usize, ty as usize).unwrap_or(1) != 0
    }

    /// Tries up to 8 OG spiral offsets to nudge a fighter out of a blocked tile or
    /// fighter overlap (`combat_nudge_fighter_unblocked` `0x32E60`).
    /// Reverts `(x, y)` to its original value if all 8 nudges remain blocked/overlapping.
    pub fn nudge_fighter_unblocked(
        &self,
        x: &mut i32,
        y: &mut i32,
        other_x: i32,
        other_y: i32,
        spiral_idx: &mut usize,
    ) -> bool {
        const NUDGE_DX: [i32; 8] = [30, -300, 250, -75, -100, 2, -45, 200];
        const NUDGE_DY: [i32; 8] = [20, 180, -200, -15, 80, 125, -90, 10];
        let orig_x = *x;
        let orig_y = *y;
        for _ in 0..8 {
            let idx = (*spiral_idx + 1) & 7;
            *spiral_idx = idx;
            *x += NUDGE_DX[idx];
            *y += NUDGE_DY[idx];
            let blocked = !self.is_pixel_walkable(*x, *y);
            let overlap = (*x - other_x).abs() < 24 && (*y - other_y).abs() < 24;
            if !blocked && !overlap {
                return true;
            }
        }
        *x = orig_x;
        *y = orig_y;
        false
    }
}

/// An obstacle that is a rock, as marked in [`ArenaWalkability`]. Any other value but `0` blocks.
pub const ROCK: u8 = 2;

/// Whether an obstacle's picture is a rock, going by the four tile sheets (`BARREN01..04.GIF`):
/// all of them in the water and on stony ground, three boulders each among the trees.
fn is_rock(remap_kind: usize, picture: u8) -> bool {
    match remap_kind.min(3) {
        1 => matches!(picture, 18 | 41 | 43),
        3 => matches!(picture, 14 | 29 | 56),
        _ => true,
    }
}

/// OG `byte_97EF4` (`4 x 60` = 240B) terrain tile remap table (`combat_amp_remap_terrain_tiles` `0x2042C`).
#[rustfmt::skip]
const AMP_TERRAIN_REMAP_LUT: [u8; 240] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1,
    0, 0, 0, 0, 0, 1, 1, 1, 0, 1, 0, 1, 1, 1, 0, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 0, 1, 1,
    1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0,
    1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0,
    0, 1, 0, 0, 0, 0, 0, 0, 1, 1, 0, 1, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 0, 1, 1, 0, 0, 0, 1, 1, 0, 0, 1, 0, 0, 0,
];

/// Remaps `20x12` `.AMP` tile IDs into walkability/render flags (`combat_amp_remap_terrain_tiles` `0x2042C`).
pub fn remap_amp_terrain_tiles(amp_tiles: &[u8; AMP_COLS * AMP_ROWS], terrain_kind: usize) -> [u8; AMP_COLS * AMP_ROWS] {
    let mut out = [0u8; AMP_COLS * AMP_ROWS];
    let base = (terrain_kind.min(3)) * 60;
    for col in 0..AMP_COLS {
        for row in 0..11 {
            let idx = 12 * col + row;
            let tile_id = (amp_tiles[idx] as usize).min(59);
            out[idx] = AMP_TERRAIN_REMAP_LUT[base + tile_id];
        }
    }
    out
}

/// Rotates 2D point `(x, y)` around `(cx, cy)` by `angle_deg` using OG 14-bit fixed-point
/// sin/cos tables (`vec2_rotate_point` `0x12CD4`).
pub fn rotate_point_deg(x: i32, y: i32, angle_deg: usize, cx: i32, cy: i32) -> (i32, i32) {
    let rad = ((angle_deg % 360) as f64).to_radians();
    let cos_fp = (rad.cos() * 16384.0).round() as i32;
    let sin_fp = (rad.sin() * 16384.0).round() as i32;
    let dx = x - cx;
    let dy = y - cy;
    let nx = cx + ((dx * cos_fp - dy * sin_fp) >> 14);
    let ny = cy + ((sin_fp * dx + cos_fp * dy) >> 14);
    (nx, ny)
}

/// Returns `true` if opponent `(opp_x, opp_y)` is within `+-40px` of `(px, py)`
/// (`combat_check_point_near_fighter` `0x31178`).
pub fn is_point_near_fighter(px: i32, py: i32, opp_x: i32, opp_y: i32) -> bool {
    opp_x >= px - 40 && opp_x <= px + 40 && opp_y >= py - 40 && opp_y <= py + 40
}

/// Computes OG 8-way facing from relative delta `(dx, dy)` with `[-5..=5]` deadzone
/// (`battle_calc_fighter_facing` `0x4D9D8` using `ai_dir_lut`).
pub fn calc_fighter_facing(dx: i32, dy: i32) -> u8 {
    const AI_DIR_LUT: [u8; 16] = [9, 1, 5, 0, 3, 2, 4, 0, 7, 8, 6, 0, 0, 0, 255, 255];
    let mut mask = 0usize;
    if dx < -5 {
        mask = 8;
    } else if dx > 5 {
        mask = 4;
    }
    if dy < -5 {
        mask += 1;
    } else if dy > 5 {
        mask += 2;
    }
    AI_DIR_LUT[mask]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn make_combatant(char_type: u16, x: i32, y: i32) -> Combatant {
        Combatant {
            new_balance: false,
            tune: [None; 3],
            walk_start: None,
            loosed: Default::default(),
            char_type,
            x,
            y,
            center_off_x: 16,
            center_off_y: 16,
            hp: 30,
            max_hp: 30,
            stamina: 20,
            max_stamina: 20,
            stamina_regen_delay: 0,
            strength: 10,
            speed: 4,
            facing: 1,
            is_illusion: false,
            zombie: false,
            act: Default::default(),
        }
    }

    #[test]
    fn every_arena_of_a_terrain_is_fought_on() {
        let seen: std::collections::BTreeSet<u8> = (0..10).map(|x| arena_variant(x, 3)).collect();
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), (0..10).collect::<Vec<_>>());
    }

    #[test]
    fn only_a_zombie_looks_like_one_on_either_side() {
        // An Orc and a Conjurer, who has no zombie's sheets.
        for kind in [3, 2] {
            let living = crate::placement::new_unit(kind, kind).unwrap();
            let mut dead = living.clone();
            dead.raw[0x14] = 1;
            let pair = Combatant::pair([&dead, &living], [(64, 96), (224, 96)], 0, [false; 2], 0);
            assert_eq!([pair[0].zombie, pair[1].zombie], [kind == 3, false]);
        }
    }

    #[test]
    fn arena_walkability_loads_real_amp() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game/BUR00.AMP");
        let data = std::fs::read(&path).expect("read BUR00.AMP");
        let amp = ArenaObstacleMap::parse(&data).expect("parse BUR00.AMP");
        let walk = ArenaWalkability::new(amp);
        assert!(!walk.is_pixel_walkable(-1, 10));
        assert!(!walk.is_pixel_walkable(320, 10));
    }

    #[test]
    fn outcome_and_input_packing() {
        let ork = make_combatant(3, 100, 100);
        let mut wiz = make_combatant(0, 120, 100);
        assert_eq!(resolve_combat_outcome(&ork, &wiz), CombatOutcome::Draw);
        wiz.hp = 0;
        assert_eq!(resolve_combat_outcome(&ork, &wiz), CombatOutcome::Player0Wins);
        let packed = encode_battle_input(3, true, false);
        assert_eq!(decode_battle_input(packed), (3, true, false));
    }

    #[test]
    fn blocked_start_positions_move_to_open_floor() {
        let mut tiles = [0u8; AMP_COLS * AMP_ROWS];
        tiles[12 * 2 + 3] = 1;
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles });
        let at = |ct| {
            let mut c = make_combatant(ct, 76, 100);
            (c.center_off_x, c.center_off_y) = (12, 12);
            walk.place_fighter(&mut c);
            c
        };
        let walker = at(3);
        assert!(!walk.is_fighter_blocked(3, walker.center_x(), walker.center_y()));
        assert_ne!((walker.x, walker.y), (76, 100));
        let flyer = at(12);
        assert_eq!((flyer.x, flyer.y), (76, 100));
    }

    #[test]
    fn battle_geometry_facing_and_nudge_match_og() {
        assert_eq!(rotate_point_deg(10, 0, 90, 0, 0), (0, 10));
        assert_eq!(rotate_point_deg(10, 0, 180, 0, 0), (-10, 0));

        assert!(is_point_near_fighter(100, 100, 140, 60));
        assert!(!is_point_near_fighter(100, 100, 141, 100));

        assert_eq!(calc_fighter_facing(0, 0), 9);
        assert_eq!(calc_fighter_facing(10, 0), 3);
        assert_eq!(calc_fighter_facing(-10, -10), 8);

        let mut amp_tiles = [0u8; AMP_COLS * AMP_ROWS];
        amp_tiles[12 * 2 + 3] = 37;
        let remapped = remap_amp_terrain_tiles(&amp_tiles, 0);
        assert_eq!(remapped[12 * 2 + 3], 1);

        amp_tiles[0] = 24;
        let amp = ArenaObstacleMap::parse(&amp_tiles).unwrap();
        let walk = ArenaWalkability::new(amp);
        assert!(walk.is_projectile_blocked(-1, 0));
        assert!(walk.is_projectile_blocked(0, 0));
        assert!(!walk.is_projectile_blocked(64, 64));

        let mut fx = 300;
        let mut fy = 80;
        let mut spiral = 0usize;
        assert!(walk.nudge_fighter_unblocked(&mut fx, &mut fy, 200, 200, &mut spiral));
        assert_eq!((fx, fy), (0, 260));
    }

    #[test]
    fn combat_unit_bridge_and_arena_assets_match_og() {
        let mut raw = [0u8; 43];
        raw[0x00] = 3; // Ork
        raw[0x01] = 3; // true type
        raw[0x05] = 24; // hp
        raw[0x06] = 30; // max_hp
        raw[0x08] = 18; // stamina
        raw[0x0B] = 4; // strength
        raw[0x15] = 1; // is_illusion
        let mut u = crate::unit::Unit::from_bytes(&raw).unwrap();

        let mut c = Combatant::from_unit(&u, 64, 96, 3);
        assert_eq!(c.char_type, 3);
        assert_eq!(c.hp, 24);
        assert_eq!(c.max_hp, 30);
        assert_eq!(c.stamina, 18);
        assert_eq!(c.strength, 4);
        assert!(c.is_illusion);

        c.hp = 15;
        combat_sync_to_unit(&c, &mut u);
        assert_eq!(u.hp(), 15);

        let (amp, barren, remap) = arena_assets_for_terrain(0, 0);
        assert_eq!(amp, "DES00.AMP");
        assert_eq!(barren, 3);
        assert_eq!(remap, 2);

        let (amp1, barren1, remap1) = arena_assets_for_terrain(1, 0);
        assert_eq!(amp1, "GRA00.AMP");
        assert_eq!(barren1, 2);
        assert_eq!(remap1, 1);

        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        assert!(game_dir.join("DES00.AMP").exists());
        assert!(game_dir.join("BUR00.AMP").exists());

    }

    #[test]
    fn pair_applies_time_of_day_phantom_bonus_and_protection() {
        let unit = |ct, strength, protection| {
            let mut u = crate::placement::new_unit(ct, ct).unwrap();
            u.raw[0x0B] = strength;
            u.raw[0x0C] = protection;
            u
        };
        let (phantom, vampire) = (unit(8, 5, 1), unit(12, 5, 2));
        let at = [(0, 0), (100, 0)];
        // Day: phantom 5+1+4-2, vampire 5-1-1.
        let day = Combatant::pair([&phantom, &vampire], at, 1, [false; 2], 2);
        assert_eq!((day[0].strength, day[1].strength), (8, 3));
        // Night: phantom 5-1+4-2, vampire 5+1-1.
        let night = Combatant::pair([&phantom, &vampire], at, 3, [false; 2], 2);
        assert_eq!((night[0].strength, night[1].strength), (6, 5));
        assert_eq!(day[1].speed, 5);
    }
}
