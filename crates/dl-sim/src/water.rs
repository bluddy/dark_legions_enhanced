//! The Water Elemental's battle handler (`combat_water_elem_update` `0x302C8`): a ball of water and
//! a tidal wave that carries it across the arena. The ball's flight is shared with the Wizard.

use crate::thief;
use crate::battle::{dir_delta, fighters_overlap, move_fighter};
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{
    cue, hurt, in_line, pick_attack, press_on_or_rest, regen, steer, AiState, Controls,
};
use crate::templates::CHAR_TEMPLATES;
use crate::wizard::{self, ShotKind};

/// Character type of the Water Elemental.
pub const WATER: u16 = 9;

/// Frames a dying Water Elemental takes to fall (`0x9A1BF`).
pub(crate) const DEATH_LENGTH: u8 = 23;
pub(crate) const IDLE_FRAME: u8 = 1;

/// The ball and the wave, numbered from 1. Sheet frames by step (`0x9A170`).
const ATTACK_FRAMES: [&[u8]; 2] = [
    &[1, 12, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 1],
    &[
        1, 12, 13, 14, 15, 16, 17, 18, 45, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
        33, 12, 1,
    ],
];
const BALL: u8 = 1;
const WAVE: u8 = 2;
/// The step that releases the ball (`0x9A1A6`).
const RELEASE_STEP: u8 = 9;
/// The wave stays on this frame until it meets something.
const RIDING_FRAME: u8 = 45;
/// The wave moves once past this step, and jumps to the other when it is over.
const WAVE_BUILT: u8 = 6;
const WAVE_BREAKS: u8 = 10;
/// How much faster than a walk the wave is.
pub(crate) const WAVE_SPEED: i32 = 16;
/// Cost and power of the ball and the wave (`0x99A6F`, `0x99A66`).
const PRICES: [(i32, u8); 2] = [(4, 2), (12, 4)];
const COSTS: [i32; 9] = [0, 4, 12, 0, 0, 0, 0, 0, 0];
/// Cheapest attack, which the computer keeps in reserve.
const CHEAP: i32 = 4;
/// Sheet frames by walking step (`0x9A156`); from step 22 on, the wind-down.
const WALK_FRAMES: [u8; 26] = [
    1, 1, 2, 2, 3, 3, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 4, 4, 5, 5, 11, 11, 12, 12, 1, 1,
];
const HALT_FRAME: u8 = 12;

pub(crate) fn death_frame(step: u8) -> u8 {
    46 + step / 2
}

pub(crate) fn update(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &mut Combatant,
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
        } else {
            attack(walk, c, foe);
        }
    }
    wizard::fly(c);
    started
}

fn begin(c: &mut Combatant, input: Controls) -> bool {
    c.act.interrupted = false;
    // Both buttons make a wave, but at the ball's price and power.
    let (cost, power) = PRICES[usize::from(!input.primary)];
    if c.stamina <= cost {
        regen(c, 1);
        return false;
    }
    c.stamina -= cost;
    c.act.power = power;
    c.act.step = 0;
    if input.secondary {
        c.act.cast = WAVE;
        c.speed += WAVE_SPEED;
        c.act.charge = Some(dir_delta(c.facing, c.speed));
        c.act.cues |= cue::CHARGE;
    } else {
        c.act.cast = BALL;
    }
    true
}

fn attack(walk: &ArenaWalkability, c: &mut Combatant, foe: &mut Combatant) {
    ride(walk, c, foe);
    if c.act.frame != RIDING_FRAME {
        c.act.step += 1;
    }
    let frames = ATTACK_FRAMES[c.act.cast as usize - 1];
    if c.act.interrupted {
        (c.act.cast, c.act.step, c.act.interrupted) = (0, 0, false);
        stop(c);
    } else if c.act.cast == BALL && c.act.step == RELEASE_STEP {
        wizard::launch(c, ShotKind::Water);
        c.act.cues |= cue::CAST_BOLT;
    }
    if c.act.step as usize >= frames.len() {
        (c.act.cast, c.act.step) = (0, 0);
    }
    c.act.frame = frames[c.act.step as usize];
}

/// Ends the wave's run.
fn stop(c: &mut Combatant) {
    if c.act.charge.take().is_some() {
        c.speed = CHAR_TEMPLATES[WATER as usize].agility as i32;
    }
}

fn blocked(walk: &ArenaWalkability, c: &Combatant) -> bool {
    walk.is_fighter_blocked(c.char_type, c.center_x(), c.center_y())
}

/// Whether this Water Elemental is riding its wave.
pub(crate) fn surfing(c: &Combatant) -> bool {
    c.char_type == WATER && c.act.cast == WAVE
}

/// Carries the wave forward until it breaks on the opponent, shoving them, or on a wall.
fn ride(walk: &ArenaWalkability, c: &mut Combatant, foe: &mut Combatant) {
    let Some((vx, vy)) = c.act.charge else {
        return;
    };
    if c.act.step <= WAVE_BUILT {
        return;
    }
    c.x += vx;
    c.y += vy;
    let struck = fighters_overlap(c, foe) && !thief::hops(foe, c);
    if struck {
        foe.x += 2 * vx;
        foe.y += 2 * vy;
        hurt(foe);
        // Pinned against a wall, the victim takes double.
        if blocked(walk, foe) {
            c.act.power = c.act.power.saturating_mul(2);
            foe.x -= 2 * vx;
            foe.y -= 2 * vy;
        }
        c.act.rammed = true;
        c.act.shove = (vx, vy);
        c.act.cues |= cue::CRASH;
    }
    // One that has struck goes back to where it was free to stand.
    let walled = !struck && blocked(walk, c);
    if walled {
        c.act.shove = (0, 0);
    }
    if struck || walled {
        c.x -= vx;
        c.y -= vy;
        c.act.step = WAVE_BREAKS;
        stop(c);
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
                c.act.step = (c.act.step + 1).min(25);
                c.act.frame = WALK_FRAMES[c.act.step as usize];
            }
            // Frame 11 is left standing.
            2..=10 => (c.act.frame, c.act.step) = (HALT_FRAME, 23),
            _ => {}
        }
    }
}

/// `battle_ai_decide_state_type_3` (`0x4EB3C`).
fn decide(c: &mut Combatant, foe: &Combatant) {
    let brain = c.act.ai;
    let engaged = matches!(brain.state, AiState::Approach | AiState::Attack | AiState::Charge);
    c.act.ai.state = if brain.hold > 0 {
        c.act.ai.hold -= 1;
        AiState::Wait
    } else if in_line(c, foe) && engaged {
        c.act.ai.hold = brain.hesitation();
        if c.stamina <= CHEAP {
            AiState::Retreat
        } else if pick_attack(c, COSTS) == WAVE {
            AiState::Charge
        } else {
            AiState::Attack
        }
    } else {
        press_on_or_rest(c, foe, CHEAP, 4 * CHEAP)
    };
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
    match c.act.ai.state {
        AiState::Attack => input.primary = true,
        AiState::Charge => input.secondary = true,
        AiState::Approach if c.act.cast == 0 => input.dir = wizard::approach(walk, c, foe),
        AiState::Retreat if c.act.cast == 0 => input.dir = steer(walk, c, foe, true),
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

    const BALL_BUTTON: Controls =
        Controls { dir: 0, primary: true, secondary: false, third: false, fourth: false };
    const WAVE_BUTTON: Controls = Controls { primary: false, secondary: true, ..BALL_BUTTON };

    fn open_floor() -> ArenaWalkability {
        ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] })
    }

    /// A Water Elemental at the left facing east, and a Troll `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let (x, y) = BATTLE_START[0];
        let a = Combatant::from_unit(&new_unit(9, 9).unwrap(), x, y, 3);
        let b = Combatant::from_unit(&new_unit(6, 6).unwrap(), x + gap, y, 7);
        let mut battle = BattleState::new(a, b);
        battle.c0.stamina = 30;
        battle.c1.hp = 200;
        battle
    }

    fn run(battle: &mut BattleState, side: usize, input: Controls, frames: usize) {
        let walk = open_floor();
        for _ in 0..frames {
            battle.begin_tick(&walk, [None, None]);
            battle.control(&walk, side, input);
            battle.end_tick(&walk);
        }
    }

    #[test]
    fn the_ball_leaves_on_its_step_and_hits_once() {
        let mut b = duel(250);
        run(&mut b, 0, BALL_BUTTON, 8);
        assert!(b.c0.act.shot.is_none());
        run(&mut b, 0, Controls::default(), 1);
        assert_eq!(b.c0.act.shot.map(|s| (s.kind, s.bursting)), Some((ShotKind::Water, false)));
        run(&mut b, 0, Controls::default(), 40);
        assert!(b.c0.act.shot.is_none());
        assert_eq!((b.c0.stamina, b.c1.hp), (28, 200 - 2 * b.c0.strength));
    }

    #[test]
    fn a_throw_that_strikes_up_close_leaves_no_ball_to_fly() {
        let mut b = duel(34);
        run(&mut b, 0, BALL_BUTTON, 1);
        run(&mut b, 0, Controls::default(), 8);
        assert_eq!(b.c0.act.shot.map(|s| s.bursting), Some(true));
        run(&mut b, 0, Controls::default(), 20);
        assert_eq!(b.c1.hp, 200 - 2 * b.c0.strength);
    }

    #[test]
    fn the_wave_rides_until_it_strikes() {
        let mut b = duel(350);
        let (speed, foe) = (b.c0.speed, b.c1.x);
        run(&mut b, 0, WAVE_BUTTON, 1);
        assert_eq!(b.c0.stamina, 18);
        run(&mut b, 0, Controls::default(), 50);
        assert_eq!(b.c1.x, foe + 2 * (speed + WAVE_SPEED));
        assert_eq!(b.c1.hp, 200 - 4 * b.c0.strength);
        assert_eq!((b.c0.speed, b.c0.act.cast), (speed, 0));
    }

    /// Whether it struck someone by a wall or not, the wave falls back and shows this frame first.
    #[test]
    fn the_wave_starts_to_break_from_its_first_frame() {
        for x in [450, 560] {
            let mut b = duel(0);
            b.c1.x = x;
            run(&mut b, 0, WAVE_BUTTON, 1);
            while b.c1.hp == 200 && b.c0.act.cast != 0 {
                run(&mut b, 0, Controls::default(), 1);
            }
            assert!(b.c1.hp < 200);
            assert_eq!((b.c0.act.step, b.c0.act.frame), (WAVE_BREAKS, 20));
            assert_ne!(b.c0.act.shove, (0, 0));
        }
    }

    #[test]
    fn the_wave_breaks_on_a_wall_from_either_side() {
        let walk = open_floor();
        for side in 0..2 {
            let mut b = duel(200);
            if side == 1 {
                std::mem::swap(&mut b.c0, &mut b.c1);
            }
            let me = |b: &BattleState| if side == 0 { b.c0.clone() } else { b.c1.clone() };
            // Away from the opponent, across the whole arena.
            {
                let c = if side == 0 { &mut b.c0 } else { &mut b.c1 };
                (c.x, c.facing, c.act.wanted) = (560, 7, 7);
                let foe = if side == 0 { &mut b.c1 } else { &mut b.c0 };
                foe.y += 120;
            }
            run(&mut b, side, WAVE_BUTTON, 1);
            run(&mut b, side, Controls::default(), 60);
            let c = me(&b);
            assert_eq!((c.speed, c.act.cast), (6, 0));
            assert!(c.x < 60 && !blocked(&walk, &c), "side {side} stopped at {}", c.x);
        }
    }

    #[test]
    fn both_buttons_make_a_cheap_weak_wave() {
        let mut b = duel(350);
        run(&mut b, 0, Controls { primary: true, ..WAVE_BUTTON }, 1);
        assert_eq!((b.c0.stamina, b.c0.act.cast, b.c0.act.power), (26, WAVE, 2));
    }

    #[test]
    fn a_dead_elemental_falls() {
        let mut b = duel(300);
        b.c0.hp = 0;
        run(&mut b, 0, Controls::default(), DEATH_LENGTH as usize);
        assert_eq!((b.c0.act.frame, finished(&b.c0)), (57, false));
        run(&mut b, 0, Controls::default(), 1);
        assert!(finished(&b.c0));
    }

    #[test]
    fn computer_elemental_uses_both_attacks() {
        let mut b = duel(300);
        b.c0.y += 90;
        b.c1.hp = 250;
        let walk = open_floor();
        let mut used = [false; 3];
        for _ in 0..1500 {
            let input = crate::fighter::computer_controls(&walk, &mut b.c0, &b.c1);
            b.begin_tick(&walk, [None, None]);
            b.control(&walk, 0, input);
            b.end_tick(&walk);
            used[b.c0.act.cast as usize] = true;
        }
        assert_eq!(used, [true; 3]);
        assert!(b.c1.hp < 250);
    }
}
