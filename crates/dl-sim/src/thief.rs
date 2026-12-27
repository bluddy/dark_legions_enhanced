//! The Thief's battle handler (`combat_thief_update` `0x311F4`): a thrown knife, a somersault that
//! ends in a stab, and a back-flip. The knife's flight is shared with the Wizard.

use crate::battle::{dir_delta, fighters_overlap, move_fighter};
use crate::splash;
use crate::combat::{ArenaWalkability, Combatant};
use crate::demon::DEMON;
use crate::{orc, water};
use crate::fighter::{close, cue, heading, in_line, regen, steer, threatens, towards, AiState, Controls};
use crate::troll::TROLL;
use crate::wizard::{self, ShotKind};

/// Character type of the Thief.
pub const THIEF: u16 = 11;

/// Frames a dying Thief takes to fall (`0x9A337`).
pub(crate) const DEATH_LENGTH: u8 = 15;

/// The throw, the somersault and the back-flip, numbered from 1. Sheet frames by step (`0x9A269`).
const ATTACK_FRAMES: [&[u8]; 3] = [
    &[1, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28],
    &[
        1, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 39, 40, 45, 46, 47, 48, 49, 50, 51,
        52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74,
        1,
    ],
    &[1, 34, 35, 36, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74],
];
/// The new balance's own (DD-7): the somersault's double stab by itself.
const STAB_FRAMES: &[u8] = &[1, 48, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 1];
const THROW: u8 = 1;
const SOMERSAULT: u8 = 2;
const FLIP: u8 = 3;
const STAB: u8 = 4;
/// Cost and power of each (`0x99A93`, `0x99A8A`).
const PRICES: [(i32, u8); 3] = [(3, 2), (6, 10), (5, 0)];
/// Cost and power of the stab.
const STAB_PRICE: (i32, u8) = (6, 6);
/// The step that releases the knife (`0x9A326`).
const RELEASE_STEP: u8 = 12;
/// The somersault runs into whoever is in its way on this frame, and its knife falls on the other.
const LANDING_FRAME: u8 = 48;
const STAB_FRAME: u8 = 50;
/// From here on the somersault goes back the way it came.
const RETURN_FRAME: u8 = 60;
/// Sheet frames by walking step (`0x9A24D`); from step 22 on, the wind-down.
const WALK_FRAMES: [u8; 28] = [
    1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 1, 1,
];
const IDLE_FRAME: u8 = 1;
const HALT_FRAME: u8 = 12;

pub(crate) fn death_frame(step: u8) -> u8 {
    (74 + step).min(86)
}

/// The pictures of an attack.
fn frames(cast: u8) -> Option<&'static [u8]> {
    match cast {
        1..=3 => Some(ATTACK_FRAMES[cast as usize - 1]),
        STAB => Some(STAB_FRAMES),
        _ => None,
    }
}

/// Whether a Thief is in the middle of the new balance's roll, over whatever it passes.
pub fn airborne(c: &Combatant) -> bool {
    c.new_balance && c.char_type == THIEF && c.act.cast == FLIP
}

/// Whether the new balance's roll has this Thief above what `by` does: the Orc's running attack
/// and the Water Elemental's wave pass underneath while it is off the ground.
pub(crate) fn hops(c: &Combatant, by: &Combatant) -> bool {
    airborne(c)
        && matches!(c.act.frame, 35 | 36 | 61..=70)
        && (orc::charging(by) || water::surfing(by))
}

/// The new balance's stab has struck: it bleeds and sounds as the somersault's did.
pub(crate) fn stabbed(c: &mut Combatant, foe: &Combatant) {
    if c.char_type == THIEF && c.act.cast == STAB {
        c.act.cues |= cue::STAB;
        splash::start(c, splash::STAB, (foe.center_x(), foe.center_y()));
    }
}

pub(crate) fn update(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
    input: Controls,
) -> bool {
    let mut started = false;
    if !(input.primary || input.secondary) && c.act.cast == 0 {
        walk_or_turn(walk, c, foe, input.dir);
    } else {
        if c.act.cast == 0 && c.act.shot.is_none() {
            started = begin(c, input);
        }
        if c.act.cast == 0 {
            c.act.frame = IDLE_FRAME;
        } else if airborne(c) {
            jump(walk, c, foe);
            advance(c);
            if !airborne(c) {
                settle(walk, c, foe);
            }
        } else {
            leap(walk, c, foe);
            advance(c);
        }
    }
    wizard::fly(c);
    started
}

fn begin(c: &mut Combatant, input: Controls) -> bool {
    c.act.interrupted = false;
    let cast = match (input.primary, input.secondary) {
        (true, true) => FLIP,
        (false, _) if c.new_balance => STAB,
        (false, _) => SOMERSAULT,
        _ => THROW,
    };
    let (cost, power) = if cast == STAB { STAB_PRICE } else { PRICES[cast as usize - 1] };
    if c.stamina <= cost {
        regen(c, 1);
        return false;
    }
    c.stamina -= cost;
    c.act.power = power;
    c.act.cast = cast;
    c.act.step = 0;
    c.act.ground = (c.x, c.y);
    let (vx, vy) = dir_delta(c.facing, c.speed);
    c.act.charge = match cast {
        SOMERSAULT => Some((vx, vy)),
        FLIP => Some((-vx, -vy)),
        _ => None,
    };
    true
}

/// Whether a fighter could stand at `at`.
fn free(walk: &ArenaWalkability, c: &Combatant, foe: &Combatant, at: (i32, i32)) -> bool {
    let mut there = c.clone();
    (there.x, there.y) = at;
    !walk.is_fighter_blocked(c.char_type, there.center_x(), there.center_y())
        && !fighters_overlap(&there, foe)
}

/// Whether a roll can pass over `at`: open ground, a rock, or a foe that is not too big.
fn passable(walk: &ArenaWalkability, c: &Combatant, foe: &Combatant, at: (i32, i32)) -> bool {
    let mut there = c.clone();
    (there.x, there.y) = at;
    let (cx, cy) = (there.center_x(), there.center_y());
    // The outer ring of the arena is closed, whatever stands there.
    let inside = (1..=18).contains(&(cx >> 5)) && (1..=9).contains(&(cy >> 5));
    inside
        && (!walk.is_fighter_blocked(c.char_type, cx, cy) || walk.is_rock_at(cx, cy))
        && !(matches!(foe.char_type, TROLL | DEMON) && fighters_overlap(&there, foe))
}

/// Moves a roll on by a frame. It goes into what it can pass over only if there is still open
/// ground to come down on.
fn jump(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant) {
    let Some((vx, vy)) = c.act.charge else {
        return;
    };
    let moving = |f: &&u8| (31..=LANDING_FRAME).contains(*f) || **f >= RETURN_FRAME;
    if !moving(&&c.act.frame) {
        return;
    }
    // This frame's step and those to come.
    let left = frames(c.act.cast).map_or(0, |f| f[c.act.step as usize..].iter().filter(moving).count());
    let ahead = |k: i32| (c.x + vx * k, c.y + vy * k);
    let next = ahead(1);
    if free(walk, c, foe, next) {
        (c.x, c.y) = next;
        c.act.ground = next;
        return;
    }
    let lands = (1..=left as i32)
        .take_while(|&k| passable(walk, c, foe, ahead(k)))
        .any(|k| free(walk, c, foe, ahead(k)));
    if lands {
        (c.x, c.y) = next;
    } else {
        settle(walk, c, foe);
        c.act.charge = None;
    }
}

/// Comes down: where it is if it can stand there, or else at the nearest open ground along the
/// line of the roll, or else where it last stood.
fn settle(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant) {
    if free(walk, c, foe, (c.x, c.y)) {
        return;
    }
    let (vx, vy) = dir_delta(c.facing, c.speed);
    let along = |k: i32| (c.x + vx * k, c.y + vy * k);
    let spot = (1..=12).flat_map(|k| [-k, k]).find(|&k| {
        free(walk, c, foe, along(k))
            && (1..=k.abs()).all(|i| passable(walk, c, foe, along(i * k.signum())))
    });
    (c.x, c.y) = spot.map_or(c.act.ground, along);
}

/// Moves a somersault or a back-flip on, by what the last frame showed.
fn leap(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant) {
    let Some((mut vx, mut vy)) = c.act.charge else {
        return;
    };
    let from = (c.x, c.y);
    let frame = c.act.frame;
    if frame == RETURN_FRAME {
        (vx, vy) = (-vx, -vy);
        c.act.charge = Some((vx, vy));
    }
    if (31..=LANDING_FRAME).contains(&frame) || frame >= RETURN_FRAME {
        c.x += vx;
        c.y += vy;
    }
    let overlap = fighters_overlap(c, foe);
    let spent = c.act.power == 0;
    if overlap || spent {
        if frame == LANDING_FRAME || (spent && frame == STAB_FRAME) {
            c.act.rammed = true;
            c.act.cues |= cue::STAB;
            splash::start(c, splash::STAB, (foe.center_x(), foe.center_y()));
        }
        // Once it has struck, the somersault bounces back.
        if c.act.cast == SOMERSAULT || overlap {
            c.x -= vx;
            c.y -= vy;
        }
    }
    // The original steps back a second time here, which drives a bouncing Thief into the wall
    // behind (BF-4).
    if walk.is_fighter_blocked(c.char_type, c.center_x(), c.center_y()) {
        (c.x, c.y) = from;
    }
}

fn advance(c: &mut Combatant) {
    if matches!(c.act.frame, 40 | 50 | 60 | 70) {
        c.act.cues |= cue::SWISH;
    }
    c.act.step += 1;
    // With the new balance a blow does not stop the roll.
    if airborne(c) {
        c.act.interrupted = false;
    }
    if c.act.interrupted {
        (c.act.cast, c.act.interrupted) = (0, false);
    } else if c.act.cast == THROW && c.act.step == RELEASE_STEP {
        wizard::launch(c, ShotKind::Knife);
        c.act.cues |= cue::CAST_BOLT;
    }
    let frame = frames(c.act.cast).and_then(|f| f.get(c.act.step as usize));
    match frame {
        Some(&frame) => c.act.frame = frame,
        None => {
            (c.act.cast, c.act.step, c.act.charge) = (0, 0, None);
            c.act.frame = IDLE_FRAME;
        }
    }
}

fn walk_or_turn(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant, dir: u8) {
    regen(c, if dir == 0 { 2 } else { 1 });
    if dir != 0 {
        c.act.wanted = dir;
    }
    if c.facing != c.act.wanted {
        // Turning takes a frame.
        c.act.frame = IDLE_FRAME;
        c.facing = c.act.wanted;
        c.act.ai.hold = c.act.ai.hesitation();
    } else if dir != 0 {
        if c.act.frame != IDLE_FRAME {
            c.act.ai.cooldown = 0;
        }
        // The first frames of a walk only start the animation.
        if c.act.frame > 3 {
            let (dx, dy) = dir_delta(dir, c.speed);
            move_fighter(walk, c, foe, dx, dy);
        }
        c.act.step = if c.act.step > 20 { 8 } else { c.act.step + 1 };
        c.act.frame = WALK_FRAMES[c.act.step as usize];
    } else if c.act.stun == 0 {
        match c.act.frame {
            HALT_FRAME => {
                c.act.step = (c.act.step + 1).min(27);
                c.act.frame = WALK_FRAMES[c.act.step as usize];
            }
            // Frames 11 and 13 are left standing.
            2..=10 => (c.act.frame, c.act.step) = (HALT_FRAME, 23),
            _ => {}
        }
    }
}

/// `battle_ai_decide_state_type_5` (`0x4EE8C`).
fn decide(c: &mut Combatant, foe: &Combatant) {
    let [(cheap, _), (somersault, _), (flip, _)] = PRICES;
    let brain = c.act.ai;
    let (dx, dy) = towards(c, foe);
    let far = dx.abs() >= 110 || dy.abs() >= 110;
    let engaged = !matches!(brain.state, AiState::Wait | AiState::Retreat);
    c.act.ai.state = if brain.hold > 0 {
        c.act.ai.hold -= 1;
        AiState::Wait
    } else if !far && c.new_balance && can_stab(c, foe) {
        AiState::Charge
    } else if !far {
        if c.stamina <= flip {
            AiState::Retreat
        } else {
            AiState::Dodge
        }
    } else if in_line(c, foe) && engaged {
        c.act.ai.hold = brain.hesitation();
        if c.stamina <= cheap {
            AiState::Retreat
        } else if in_somersault_range(c, foe) && c.stamina > somersault && !c.new_balance {
            AiState::Charge
        } else {
            AiState::Attack
        }
    // BF-25: with just the price of a knife it cannot throw one, so it does not go on.
    } else if c.stamina > cheap {
        AiState::Approach
    } else if !threatens(foe) || !in_line(foe, c) || brain.level == 0 {
        AiState::Wait
    } else {
        AiState::Retreat
    };
}

/// Whether the new balance's stab would reach, and can be had.
fn can_stab(c: &Combatant, foe: &Combatant) -> bool {
    let (dx, dy) = towards(c, foe);
    close(c, foe) && c.facing == heading(dx, dy) && c.stamina > STAB_PRICE.0
}

/// Whether the opponent, known to be straight ahead, is within 130 pixels (`0x4F03C`).
fn in_somersault_range(c: &Combatant, foe: &Combatant) -> bool {
    let (dx, dy) = towards(c, foe);
    match c.facing {
        1 | 5 => dy.abs() < 130,
        3 | 7 => dx.abs() < 130,
        _ => dx.abs() < 130 && dy.abs() < 130,
    }
}

pub(crate) fn computer_controls(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
) -> Controls {
    let mut input = Controls::default();
    decide(c, foe);
    if c.act.stun > 0 {
        return input;
    }
    c.act.ai.cooldown = c.act.ai.cooldown.saturating_sub(1);
    let idle = c.act.cast == 0;
    match c.act.ai.state {
        AiState::Attack => input.primary = c.act.ai.cooldown == 0,
        AiState::Charge => input.secondary = true,
        AiState::Dodge => (input.primary, input.secondary) = (true, true),
        AiState::Approach if idle => input.dir = wizard::approach(walk, c, foe),
        AiState::Retreat if idle => input.dir = steer(walk, c, foe, true),
        _ => {}
    }
    input
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::{BattleState, BATTLE_START};
    use crate::fighter::finished;
    use crate::placement::new_unit;
    use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};

    const KNIFE: Controls =
        Controls { dir: 0, primary: true, secondary: false, third: false, fourth: false };
    const ROLL: Controls = Controls { primary: false, secondary: true, ..KNIFE };
    const BACK: Controls = Controls { secondary: true, ..KNIFE };

    fn open_floor() -> ArenaWalkability {
        ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] })
    }

    /// A Thief facing east with room behind, and a Troll `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let (x, y) = (BATTLE_START[0].0 + 150, BATTLE_START[0].1);
        let a = Combatant::from_unit(&new_unit(11, 11).unwrap(), x, y, 3);
        let b = Combatant::from_unit(&new_unit(6, 6).unwrap(), x + gap, y, 7);
        let mut battle = BattleState::new(a, b);
        battle.c1.hp = 200;
        battle
    }

    fn run(battle: &mut BattleState, input: Controls, frames: usize) {
        let walk = open_floor();
        for _ in 0..frames {
            battle.begin_tick(&walk, [None, None]);
            battle.control(&walk, 0, input);
            battle.end_tick(&walk);
        }
    }

    #[test]
    fn the_knife_leaves_on_its_step_and_hits_once() {
        let mut b = duel(250);
        let full = b.c0.stamina;
        run(&mut b, KNIFE, 1);
        run(&mut b, Controls::default(), 10);
        assert!(b.c0.act.shot.is_none());
        assert_eq!(b.c0.stamina, full - 3);
        run(&mut b, Controls::default(), 1);
        assert_eq!(b.c0.act.shot.map(|s| s.kind), Some(ShotKind::Knife));
        run(&mut b, Controls::default(), 30);
        assert!(b.c0.act.shot.is_none());
        assert_eq!(b.c1.hp, 200 - 2 * b.c0.strength);
    }

    #[test]
    fn the_somersault_hits_once_wherever_it_meets_someone() {
        for gap in [30, 70, 120, 150] {
            let mut b = duel(gap);
            run(&mut b, ROLL, 1);
            run(&mut b, Controls::default(), 60);
            assert_eq!(b.c1.hp, 200 - 10 * b.c0.strength, "gap {gap}");
            assert_eq!((b.c0.act.cast, b.c0.speed), (0, 7));
        }
        let mut b = duel(300);
        run(&mut b, ROLL, 1);
        run(&mut b, Controls::default(), 60);
        assert_eq!(b.c1.hp, 200);
    }

    #[test]
    fn the_back_flip_goes_backwards_and_harms_nobody() {
        let mut b = duel(30);
        let (x, stamina) = (b.c0.x, b.c0.stamina);
        run(&mut b, BACK, 1);
        assert_eq!(b.c0.stamina, stamina - 5);
        run(&mut b, Controls::default(), 30);
        assert_eq!((b.c0.x, b.c1.hp), (x - 17 * 7, 200));
    }

    /// The original can end up inside the wall for good (`bug_fix.md`, BF-4).
    #[test]
    fn a_stab_with_a_wall_behind_never_enters_it() {
        let walk = open_floor();
        for from_wall in 0..100 {
            let mut b = duel(0);
            b.c0.x = 32 - b.c0.center_off_x + from_wall;
            b.c1.x = b.c0.x + 30;
            for t in 0..60 {
                run(&mut b, if t == 0 { ROLL } else { Controls::default() }, 1);
                assert!(!walk.is_fighter_blocked(11, b.c0.center_x(), b.c0.center_y()));
            }
            assert_eq!(b.c1.hp, 200 - 10 * b.c0.strength);
        }
    }

    /// The new balance's Thief facing east with its back to a foe of type `foe`, `gap` pixels
    /// behind, and obstacles of the given kind on these columns.
    fn nimble(foe: u8, gap: i32, obstacle: u8, columns: &[usize]) -> (BattleState, ArenaWalkability) {
        let mut tiles = [0; AMP_COLS * AMP_ROWS];
        for &col in columns {
            (0..11).for_each(|row| tiles[12 * col + row] = obstacle);
        }
        let a = Combatant::from_unit(&new_unit(11, 11).unwrap(), 350, 150, 3);
        let b = Combatant::from_unit(&new_unit(foe, foe).unwrap(), 350 - gap, 150, 3);
        let mut battle = BattleState::new(a, b).with_new_balance(true);
        battle.c1.hp = 200;
        (battle, ArenaWalkability::new(ArenaObstacleMap { tiles }))
    }

    fn play((battle, walk): &mut (BattleState, ArenaWalkability), input: Controls) {
        for t in 0..30 {
            battle.begin_tick(walk, [None, None]);
            battle.control(walk, 0, if t == 0 { input } else { Controls::default() });
            battle.end_tick(walk);
            let (cx, cy) = (battle.c0.center_x(), battle.c0.center_y());
            assert!(airborne(&battle.c0) || !walk.is_fighter_blocked(11, cx, cy), "came down on {cx}");
        }
    }

    #[test]
    fn a_roll_goes_over_a_chasing_foe_ready_to_stab_its_back() {
        let mut fight = nimble(3, 50, 0, &[]);
        let stamina = fight.0.c0.stamina;
        play(&mut fight, BACK);
        assert!(fight.0.c0.x < fight.0.c1.x, "over it");
        assert_eq!((fight.0.c0.facing, fight.0.c1.hp), (3, 200));
        assert!(fight.0.c0.stamina >= stamina - 5);
        // Close up, as the roll carries it well past.
        fight.0.c0.x = fight.0.c1.x - 30;
        fight.0.c0.stamina = fight.0.c0.max_stamina;
        play(&mut fight, ROLL);
        assert!(fight.0.c1.hp < 200);
    }

    #[test]
    fn a_roll_does_not_go_over_a_troll_or_a_demon() {
        for big in [6, 14] {
            let mut fight = nimble(big, 60, 0, &[]);
            play(&mut fight, BACK);
            assert!(fight.0.c0.x > fight.0.c1.x, "{big}");
        }
    }

    #[test]
    fn a_roll_clears_a_rock_but_not_a_tree() {
        // A column of obstacles just behind the Thief.
        let behind = (nimble(3, 300, 0, &[]).0.c0.center_x() as usize >> 5) - 1;
        for (obstacle, over) in [(crate::combat::ROCK, true), (1, false)] {
            let mut fight = nimble(3, 300, obstacle, &[behind]);
            play(&mut fight, BACK);
            assert_eq!((fight.0.c0.center_x() as usize >> 5) < behind, over, "{obstacle}");
        }
    }

    #[test]
    fn a_blow_does_not_stop_the_roll() {
        let mut fight = nimble(3, 300, 0, &[]);
        fight.0.control(&fight.1, 0, BACK);
        fight.0.c0.act.interrupted = true;
        fight.0.control(&fight.1, 0, Controls::default());
        assert!(airborne(&fight.0.c0));
    }

    /// Whether a roll begun `wait` frames after the foe sets off gets the Thief by unharmed.
    fn dodges(foe: u8, attack: Controls, wait: Option<usize>) -> bool {
        let mut fight = nimble(foe, 150, 0, &[]);
        let hp = fight.0.c0.hp;
        for t in 0..50 {
            fight.0.begin_tick(&fight.1, [None, None]);
            let roll = if wait == Some(t) { BACK } else { Controls::default() };
            fight.0.control(&fight.1, 0, roll);
            fight.0.control(&fight.1, 1, if t == 0 { attack } else { Controls::default() });
            fight.0.end_tick(&fight.1);
        }
        fight.0.c0.hp == hp
    }

    #[test]
    fn a_well_timed_roll_hops_the_charge_and_the_wave() {
        // The Orc charges with both buttons, the Water Elemental waves with the second.
        for (foe, attack) in [(3, BACK), (9, ROLL)] {
            assert!(!dodges(foe, attack, None), "{foe} misses anyway");
            let good: Vec<_> = (0..30).filter(|&t| dodges(foe, attack, Some(t))).collect();
            assert!(!good.is_empty() && good.len() < 20, "{foe}: {good:?}");
            println!("{foe} hopped when rolling on frames {good:?}");
        }
    }

    #[test]
    fn a_dead_thief_falls() {
        let mut b = duel(250);
        b.c0.hp = 0;
        run(&mut b, Controls::default(), DEATH_LENGTH as usize);
        assert_eq!((b.c0.act.frame, finished(&b.c0)), (86, false));
        run(&mut b, Controls::default(), 1);
        assert!(finished(&b.c0));
    }

    #[test]
    fn computer_thief_throws_rolls_and_backs_away() {
        let walk = open_floor();
        for (gap, attack) in [(250, THROW), (120, SOMERSAULT), (60, FLIP)] {
            let mut b = duel(gap);
            b.c0.act.ai.level = 2;
            // Already coming on, so that it need not approach first.
            b.c0.act.ai.state = AiState::Approach;
            let input = crate::fighter::computer_controls(&walk, &mut b.c0, &b.c1);
            run(&mut b, input, 1);
            assert_eq!(b.c0.act.cast, attack, "gap {gap}");
        }
    }
}
