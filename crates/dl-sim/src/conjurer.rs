//! The Conjurer's battle handler (`combat_conjurer_update` `0x2D968`).

use crate::battle::{dir_delta, move_fighter};
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{
    cue, decide_standard, pick_attack, regen, steer, AiState, Controls,
};

/// Character type of the Conjurer.
pub const CONJURER: u16 = 2;

/// Frames a dying Conjurer takes to fall (`0x99EA3`).
pub(crate) const DEATH_LENGTH: u8 = 16;
pub(crate) const IDLE_FRAME: u8 = 9;

/// The attacks, numbered from 1: both buttons, the first and the second. Sheet frames by step
/// (`0x99E28`).
const ATTACK_FRAMES: [[u8; 21]; 3] = [
    [9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 9],
    [9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 29, 30, 31, 32, 33, 25, 26, 27, 28, 9],
    [9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 34, 35, 36, 37, 38, 25, 26, 27, 28, 9],
];
/// An attack nothing in the original starts; here the third button does. It strikes once, on
/// frame 39, then replays its second half slowly, one way if it missed and another if it
/// landed (`0x99E67`, `0x99EA5`, `0x99EC8`).
const UNUSED: u8 = 4;
const UNUSED_STRIKE: [u8; 22] =
    [9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 39, 40, 41, 42, 43, 25, 26, 27, 28, 9, 9];
const UNUSED_MISSED: [u8; 13] = [40, 40, 41, 41, 42, 42, 43, 43, 25, 26, 27, 28, 9];
const UNUSED_LANDED: [u8; 13] = [49, 49, 50, 50, 51, 51, 52, 52, 25, 26, 27, 28, 9];
/// A second attack nothing starts, on the fourth button here. Only its frames (`0x99E7C`) and
/// strike points exist; it plays like the first three.
const UNUSED_SWING: u8 = 5;
const UNUSED_SWING_FRAMES: [u8; 21] =
    [9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 44, 45, 46, 47, 48, 25, 26, 27, 28, 9];
/// Every other attack's last step (`0x99E91`).
const ATTACK_LENGTH: u8 = 19;
/// A wind-up, the loop from step 4, and from step 20 a wind-down.
const WALK_FRAMES: [u8; 24] = [
    9, 9, 10, 10, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 10, 10, 9, 9,
];
/// What the computer believes each attack costs (`0x9A510`). Some name no attack at all.
const COSTS: [i32; 9] = [0, 16, 4, 8, 2, 3, 1, 1, 1];
const CHEAP: i32 = 1;

pub(crate) fn death_frame(step: u8) -> u8 {
    53 + step
}

pub(crate) fn update(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
    input: Controls,
) -> bool {
    if !(input.primary || input.secondary || input.third || input.fourth) && c.act.cast == 0 {
        walk_or_turn(walk, c, foe, input.dir);
        return false;
    }
    let mut started = false;
    if c.act.cast == 0 {
        c.act.interrupted = false;
        let (attack, cost, power) = match (input.primary, input.secondary) {
            (true, true) => (1, 16, 5),
            (true, false) => (2, 8, 3),
            (false, true) => (3, 2, 2),
            // A guess: these are the two entries of the cost and power tables that name no attack.
            (false, false) if input.third => (UNUSED, 4, 2),
            (false, false) => (UNUSED_SWING, 3, 2),
        };
        if c.stamina <= cost {
            regen(c, 2);
        } else {
            c.stamina -= cost;
            c.act.power = power;
            c.act.step = 0;
            c.act.cast = attack;
            c.act.cues |= cue::CAST_BOLT;
            started = true;
        }
    }
    if c.act.cast == 0 {
        c.act.frame = IDLE_FRAME;
        return started;
    }
    if c.act.cast == UNUSED {
        unused_attack(c);
        return started;
    }
    let frames = match c.act.cast {
        UNUSED_SWING => &UNUSED_SWING_FRAMES,
        cast => &ATTACK_FRAMES[cast as usize - 1],
    };
    c.act.step += 1;
    if c.act.interrupted {
        (c.act.cast, c.act.step, c.act.interrupted) = (0, 0, false);
    } else if c.act.step > ATTACK_LENGTH {
        c.act.cast = 0;
    }
    c.act.frame = frames[c.act.step as usize];
    started
}

fn unused_attack(c: &mut Combatant) {
    c.act.step += 1;
    let step = c.act.step as usize;
    let ending = if c.act.power > 0 { UNUSED_MISSED } else { UNUSED_LANDED };
    let frame = match step.checked_sub(UNUSED_STRIKE.len()) {
        None if c.act.interrupted => None,
        None => Some(UNUSED_STRIKE[step]),
        Some(late) => ending.get(late).copied(),
    };
    if frame.is_none() {
        (c.act.cast, c.act.step, c.act.interrupted) = (0, 0, false);
    }
    c.act.frame = frame.unwrap_or(IDLE_FRAME);
}

fn walk_or_turn(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant, dir: u8) {
    regen(c, if dir == 0 { 2 } else { 1 });
    if dir != 0 {
        c.act.wanted = dir;
    }
    if c.facing != c.act.wanted {
        // Turning takes a frame.
        c.act.frame = 1;
        c.facing = c.act.wanted;
        c.act.ai.hold = c.act.ai.hesitation();
    } else if dir != 0 {
        if c.act.frame == IDLE_FRAME {
            c.act.frame = 1;
        } else if c.act.frame < 9 {
            let (dx, dy) = dir_delta(dir, c.speed);
            move_fighter(walk, c, foe, dx, dy);
        }
        c.act.step = if c.act.step > 18 { 4 } else { c.act.step + 1 };
        c.act.frame = WALK_FRAMES[c.act.step as usize];
    } else if c.act.stun == 0 {
        match c.act.frame {
            IDLE_FRAME => {}
            8 | 10 => {
                c.act.step = (c.act.step + 1).min(23);
                c.act.frame = WALK_FRAMES[c.act.step as usize];
            }
            _ => (c.act.frame, c.act.step) = (8, 20),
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
            3 | 7 => input.primary = true,
            4 | 6 => input.secondary = true,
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
    use crate::placement::new_unit;
    use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};

    fn open_floor() -> ArenaWalkability {
        ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] })
    }

    /// A Conjurer at the left facing east, and a second `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let unit = new_unit(2, 2).unwrap();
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
    fn an_attack_lands_on_one_at_hand() {
        for gap in [24, 32, 40, 60] {
            for (primary, secondary) in [(true, false), (false, true), (true, true)] {
                let mut battle = duel(gap);
                run(&mut battle, Controls { primary, secondary, ..Default::default() }, 1);
                run(&mut battle, Controls::default(), 25);
                assert!(battle.c1.hp < 200, "{gap} apart, buttons {primary} {secondary}");
            }
        }
    }

    #[test]
    fn the_strike_reaches_far_and_hits_once() {
        let mut b = duel(70);
        let first = Controls { dir: 0, primary: true, secondary: false, third: false, fourth: false };
        run(&mut b, first, 1);
        run(&mut b, Controls::default(), 20);
        assert_eq!((b.c0.stamina, b.c0.act.cast, b.c0.act.frame), (22, 0, IDLE_FRAME));
        assert_eq!(b.c1.hp, 200 - 3 * b.c0.strength);
    }

    #[test]
    fn the_unused_attack_ends_by_whether_it_landed() {
        let third = Controls { third: true, ..Controls::default() };
        for (gap, ending, dealt) in [(62, 49, 2), (300, 40, 0)] {
            let mut b = duel(gap);
            run(&mut b, third, 1);
            assert_eq!((b.c0.stamina, b.c0.act.cast), (26, UNUSED));
            run(&mut b, Controls::default(), 21);
            assert_eq!(b.c0.act.frame, ending);
            assert_eq!(b.c1.hp, 200 - dealt * b.c0.strength);
            run(&mut b, Controls::default(), 13);
            assert_eq!((b.c0.act.cast, b.c0.act.frame), (0, IDLE_FRAME));
        }
    }

    #[test]
    fn the_unused_swing_hits_once() {
        let mut b = duel(70);
        run(&mut b, Controls { fourth: true, ..Controls::default() }, 1);
        run(&mut b, Controls::default(), 20);
        assert_eq!((b.c0.stamina, b.c0.act.cast, b.c0.act.frame), (27, 0, IDLE_FRAME));
        assert_eq!(b.c1.hp, 200 - 2 * b.c0.strength);
    }

    #[test]
    fn computer_conjurer_closes_and_fights() {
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
