//! The Troll's battle handler (`combat_troll_update` `0x2F070`).

use crate::battle::{dir_delta, move_fighter};
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{
    cue, decide_standard, pick_attack, regen, steer, AiState, Controls,
};

/// Character type of the Troll.
pub const TROLL: u16 = 6;

/// Frames a dying Troll takes to fall (`0x9A066`).
pub(crate) const DEATH_LENGTH: u8 = 55;
pub(crate) const IDLE_FRAME: u8 = 1;

/// The attacks, numbered from 1: the first button, the second and both. Sheet frames by step
/// (`0x99FF8`). The original's rows each hold one more frame that it stops short of.
const ATTACK_FRAMES: [&[u8]; 3] = [
    &[1, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38],
    &[1, 2, 17, 17, 18, 18, 19, 20, 21, 22, 23, 24, 25, 26],
    &[1, 2, 40, 40, 41, 41, 42, 42, 43, 44, 45, 46, 47, 48, 49, 50],
];
const FIRST: u8 = 1;
const SECOND: u8 = 2;
const BOTH: u8 = 3;
/// What the computer believes each attack costs (`0x99A39`).
const COSTS: [i32; 9] = [0, 6, 0, 4, 0, 0, 0, 2, 0];
/// Cheapest attack, which the computer keeps in reserve.
const CHEAP: i32 = 2;
/// The step whose frame starts the wind-down from a walk.
const WIND_DOWN: u8 = 21;

pub(crate) fn death_frame(step: u8) -> u8 {
    (53 + step / 2).min(76)
}

/// Frames 1 to 12, two steps each (`0x99FDC`).
fn walk_frame(step: u8) -> u8 {
    step / 2 + 1
}

pub(crate) fn update(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
    input: Controls,
) -> bool {
    if !(input.primary || input.secondary) && c.act.cast == 0 {
        walk_or_turn(walk, c, foe, input.dir);
        return false;
    }
    let mut started = false;
    if c.act.cast == 0 {
        c.act.interrupted = false;
        // Each attack's power equals its cost.
        let (attack, cost) = match (input.primary, input.secondary) {
            (true, true) => (BOTH, 6u8),
            (true, false) => (FIRST, 2),
            _ => (SECOND, 4),
        };
        if c.stamina <= i32::from(cost) {
            regen(c, 2);
        } else {
            c.stamina -= i32::from(cost);
            c.act.power = cost;
            c.act.step = 0;
            c.act.cast = attack;
            started = true;
        }
    }
    if c.act.cast == 0 {
        c.act.frame = IDLE_FRAME;
        return started;
    }
    let frames = ATTACK_FRAMES[c.act.cast as usize - 1];
    let end = frames.len() as u8 - 1;
    c.act.step += 1;
    if c.act.step == end - 3 {
        c.act.cues |= cue::SWISH;
        if c.act.cast == BOTH {
            c.act.cues |= cue::SLAM;
        }
    }
    if c.act.step > end || c.act.interrupted {
        (c.act.cast, c.act.step, c.act.interrupted) = (0, 0, false);
    }
    c.act.frame = frames[c.act.step as usize];
    started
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
        if c.act.frame > 2 {
            let (dx, dy) = dir_delta(dir, c.speed);
            move_fighter(walk, c, foe, dx, dy);
        }
        c.act.step = if c.act.step > 22 { 6 } else { c.act.step + 1 };
        c.act.frame = walk_frame(c.act.step);
    } else if c.act.stun == 0 {
        // Wind down to standing.
        match c.act.frame {
            IDLE_FRAME => {}
            11 => (c.act.frame, c.act.step) = (12, WIND_DOWN),
            12 => (c.act.frame, c.act.step) = (IDLE_FRAME, 0),
            _ => (c.act.frame, c.act.step) = (walk_frame(WIND_DOWN), WIND_DOWN),
        }
    }
}

pub(crate) fn computer_controls(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
) -> Controls {
    let mut input = Controls::default();
    decide_standard(c, foe, CHEAP);
    if c.act.stun > 0 {
        return input;
    }
    if c.act.ai.state == AiState::Attack && c.act.cast == 0 {
        match pick_attack(c, COSTS) {
            1 => (input.primary, input.secondary) = (true, true),
            3 => input.secondary = true,
            7 => input.primary = true,
            _ => {}
        }
    }
    if c.act.cast == 0 && !(input.primary || input.secondary) {
        input.dir = match c.act.ai.state {
            AiState::Approach => steer(walk, c, foe, false),
            AiState::Retreat => steer(walk, c, foe, true),
            _ => 0,
        };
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

    fn open_floor() -> ArenaWalkability {
        ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] })
    }

    /// A Troll at the left facing east, and a second `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let unit = new_unit(6, 6).unwrap();
        let mut a = Combatant::from_unit(&unit, BATTLE_START[0].0, BATTLE_START[0].1, 3);
        let b = Combatant::from_unit(&unit, a.x + gap, a.y, 7);
        a.stamina = 30;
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
    fn each_attack_lands_once() {
        for (primary, secondary, power) in [(true, false, 2), (false, true, 4), (true, true, 6)] {
            let mut b = duel(55);
            run(&mut b, Controls { primary, secondary, ..Controls::default() }, 1);
            assert_eq!(b.c0.stamina, 30 - power);
            run(&mut b, Controls::default(), 16);
            assert_eq!((b.c0.act.cast, b.c0.act.frame), (0, IDLE_FRAME));
            assert_eq!(b.c1.hp, 200 - power * b.c0.strength);
        }
    }

    #[test]
    fn walking_starts_and_winds_down() {
        let mut b = duel(300);
        let start = b.c0.x;
        let east = Controls { dir: 3, ..Controls::default() };
        run(&mut b, east, 4);
        assert_eq!((b.c0.x, b.c0.act.frame), (start, 3));
        run(&mut b, east, 40);
        assert!(b.c0.x > start && (4..=12).contains(&b.c0.act.frame));
        run(&mut b, Controls::default(), 3);
        assert_eq!((b.c0.act.frame, b.c0.act.step), (IDLE_FRAME, 0));
    }

    #[test]
    fn a_dead_troll_takes_its_time_to_fall() {
        let mut b = duel(300);
        b.c0.hp = 0;
        run(&mut b, Controls::default(), DEATH_LENGTH as usize);
        assert_eq!((b.c0.act.frame, finished(&b.c0)), (76, false));
        run(&mut b, Controls::default(), 1);
        assert!(finished(&b.c0));
    }

    #[test]
    fn computer_troll_closes_and_fights() {
        let mut b = duel(300);
        b.c0.y += 90;
        let walk = open_floor();
        for _ in 0..400 {
            let input = crate::fighter::computer_controls(&walk, &mut b.c0, &b.c1);
            b.begin_tick(&walk, [None, None]);
            b.control(&walk, 0, input);
            b.end_tick(&walk);
        }
        assert!(b.c1.hp < 200);
    }
}
