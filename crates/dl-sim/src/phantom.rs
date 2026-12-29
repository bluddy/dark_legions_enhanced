//! The Phantom's battle handler (`combat_phantom_update` `0x2CD40`).

use crate::battle::{dir_delta, move_fighter};
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{
    cue, decide_standard, pick_attack, regen, steer, AiState, Controls,
};
use crate::seer::SEER;

/// Character type of the Phantom.
pub const PHANTOM: u16 = 5;

/// Frames a dying Phantom takes to fall (`0x99C95`).
pub(crate) const DEATH_LENGTH: u8 = 16;
pub(crate) const IDLE_FRAME: u8 = 1;

/// The attacks, numbered from 1: the second button's pair, both buttons, and the first
/// button's pair. Sheet frames by step (`0x99BEC`).
const ATTACK_FRAMES: [&[u8]; 5] = [
    &[1, 1, 18, 19, 20, 21, 27, 28, 29, 29, 30, 31, 32, 33, 34, 34, 35, 35, 1],
    &[1, 1, 44, 45, 46, 47, 53, 61, 54, 54, 55, 56, 57, 58, 59, 59, 60, 60, 1],
    &[1, 1, 1, 1, 36, 36, 37, 38, 39, 40, 41, 41, 41, 42, 43],
    &[1, 1, 1, 18, 18, 19, 20, 21, 22, 23, 24, 25, 26, 1],
    &[1, 1, 1, 44, 44, 45, 46, 47, 48, 49, 50, 51, 52, 1],
];
const SECOND_PAIR: u8 = 1;
const BOTH: u8 = 3;
const FIRST_PAIR: u8 = 4;
/// What the computer believes each attack costs (`0x99A27`). Some name no attack at all.
const COSTS: [i32; 9] = [0, 3, 3, 2, 1, 0, 1, 2, 3];
/// Cheapest attack, which the computer keeps in reserve.
const CHEAP: i32 = 1;

pub(crate) fn death_frame(step: u8) -> u8 {
    61 + step
}

/// Whether a Phantom is hidden from its opponent (`0x209AC`): until it attacks or dies, unless
/// the opponent is a real Seer.
pub fn unseen(c: &Combatant, foe: &Combatant) -> bool {
    c.char_type == PHANTOM
        && c.act.cast == 0
        && c.hp > 0
        && (foe.char_type != SEER || foe.is_illusion)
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
        let cost: u8 = match (input.primary, input.secondary) {
            (true, true) => 3,
            (true, false) => 1,
            _ => 2,
        };
        if c.stamina <= i32::from(cost) {
            regen(c, 2);
        } else {
            c.stamina -= i32::from(cost);
            c.act.power = cost;
            c.act.step = 0;
            c.act.cast = if input.primary && input.secondary {
                BOTH
            } else {
                c.act.alternate = !c.act.alternate;
                let pair = if input.primary { FIRST_PAIR } else { SECOND_PAIR };
                pair + u8::from(c.act.alternate)
            };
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
        if c.act.frame > 3 {
            let (dx, dy) = dir_delta(dir, c.speed);
            move_fighter(walk, c, foe, dx, dy);
        }
        // Frames 1 to 15, two steps each (`0x99BCE`), looping from step 16.
        c.act.step = if c.act.step > 28 { 16 } else { c.act.step + 1 };
        c.act.frame = c.act.step / 2 + 1;
    } else if c.act.stun == 0 {
        // Wind down to standing.
        match c.act.frame {
            2..=15 => (c.act.frame, c.act.step) = (16, 1),
            16 => (c.act.frame, c.act.step) = (17, 2),
            17 => (c.act.frame, c.act.step) = (1, 0),
            _ => {}
        }
        if c.act.step == 0 && c.act.frame < 30 {
            c.act.frame = IDLE_FRAME;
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
            3 | 7 => input.secondary = true,
            4 | 6 => input.primary = true,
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

    /// A Phantom at the left facing east, and a second `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let unit = new_unit(5, 5).unwrap();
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
    fn every_attack_lands_once_and_slows_recovery() {
        // Each button twice, for both of its swings.
        for (primary, secondary, power) in [(true, false, 1), (false, true, 2), (true, true, 3)] {
            let mut b = duel(37);
            let delay = b.c1.stamina_regen_delay;
            let hp = b.c0.hp;
            for swing in 1..=2 {
                run(&mut b, Controls { primary, secondary, ..Controls::default() }, 1);
                run(&mut b, Controls::default(), 19);
                assert_eq!((b.c0.act.cast, b.c0.act.power), (0, 0), "power {power}");
                assert_eq!(b.c1.hp, 200 - swing * power * b.c0.strength);
                assert_eq!(b.c1.stamina_regen_delay, delay + (swing * power) as u8);
            }
            assert_eq!(b.c0.hp, hp);
        }
        let mut b = duel(37);
        b.c1.stamina_regen_delay = 98;
        run(&mut b, Controls { primary: true, secondary: true, ..Controls::default() }, 20);
        assert_eq!(b.c1.stamina_regen_delay, 99);
    }

    #[test]
    fn only_attacking_dying_or_a_seer_reveals_it() {
        let mut b = duel(150);
        assert!(unseen(&b.c0, &b.c1));
        b.c1.char_type = SEER;
        assert!(!unseen(&b.c0, &b.c1));
        b.c1.is_illusion = true;
        assert!(unseen(&b.c0, &b.c1));
        run(&mut b, Controls { primary: true, ..Controls::default() }, 1);
        assert!(!unseen(&b.c0, &b.c1));
        run(&mut b, Controls::default(), 20);
        assert!(unseen(&b.c0, &b.c1));
        b.c0.hp = 0;
        assert!(!unseen(&b.c0, &b.c1));
    }

    #[test]
    fn walking_starts_and_winds_down() {
        let mut b = duel(300);
        let start = b.c0.x;
        let east = Controls { dir: 3, ..Controls::default() };
        run(&mut b, east, 6);
        assert_eq!((b.c0.x, b.c0.act.frame), (start, 4));
        run(&mut b, east, 60);
        assert!(b.c0.x > start && (9..=15).contains(&b.c0.act.frame));
        run(&mut b, Controls::default(), 3);
        assert_eq!((b.c0.act.frame, b.c0.act.step), (IDLE_FRAME, 0));
    }

    #[test]
    fn computer_phantom_closes_and_fights() {
        let mut b = duel(300);
        // Someone it can see.
        b.c1.char_type = crate::troll::TROLL;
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
