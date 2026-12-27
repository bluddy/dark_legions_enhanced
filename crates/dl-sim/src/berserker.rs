//! The Berserker's battle handler (`combat_berserker_update` `0x2C680`).

use crate::battle::{dir_delta, move_fighter};
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{
    angle, cue, decide_standard, facing_angle, pick_attack, regen, steer, AiState, Controls,
    PARRY_COST,
};

/// Character type of the Berserker.
pub const BERSERKER: u16 = 4;

/// Frames a dying Berserker takes to fall (`0x99D3D`).
pub(crate) const DEATH_LENGTH: u8 = 22;
pub(crate) const IDLE_FRAME: u8 = 12;

/// The attacks, numbered from 1: the two swings, the thrust and the spin; then parries
/// to either side, which the original never plays (`0x99D0C`, `0x99D16`). Sheet frames by step
/// (`0x99CAA`).
const ATTACK_FRAMES: [&[u8]; 6] = [
    &[12, 13, 14, 15, 16, 17, 18, 19, 20, 12],
    &[12, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 12],
    &[12, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 12],
    &[12, 13, 14, 15, 15, 15, 15, 15, 16, 16, 17, 18, 18, 19],
    &[12, 44, 43, 43, 43, 43, 43, 43, 43],
    &[12, 46, 47, 47, 47, 47, 47, 47, 47],
];
/// Each attack's last step (`0x99CFD`, `0x99D20`).
const ATTACK_LENGTH: [u8; 6] = [9, 11, 11, 13, 8, 8];
const SWING: u8 = 1;
const THRUST: u8 = 3;
pub(crate) const SPIN: u8 = 4;
const PARRY: u8 = 5;
/// A wind-up of two frames either side, then the loop from step 4.
const WALK_FRAMES: [u8; 20] =
    [51, 51, 52, 52, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8];
/// What the computer believes each attack costs (`0x9A510`); 5 is the spin.
const COSTS: [i32; 9] = [0, 3, 0, 2, 0, 20, 0, 2, 0];
/// Cheapest attack, which the computer keeps in reserve.
const CHEAP: i32 = 2;

pub(crate) fn death_frame(step: u8) -> u8 {
    54 + step
}

/// Whether a parry under way has the sword across the body.
pub(crate) fn blades_up(c: &Combatant) -> bool {
    c.act.cast >= PARRY && matches!(c.act.frame, 43 | 47)
}

pub(crate) fn update(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
    input: Controls,
) -> bool {
    if !(input.primary || input.secondary || input.third) && c.act.cast == 0 {
        walk_or_turn(walk, c, foe, input.dir);
        return false;
    }
    let mut started = false;
    if c.act.cast == 0 {
        c.act.interrupted = false;
        // The first button thrusts, the second swings, both spin.
        let (cost, power) = match (input.primary, input.secondary) {
            (true, true) => (20, 7),
            (true, false) => (3, 3),
            (false, true) => (2, 2),
            (false, false) => (PARRY_COST, 0),
        };
        if c.stamina <= cost {
            regen(c, 2);
        } else {
            c.stamina -= cost;
            c.act.power = power;
            c.act.step = 0;
            started = true;
            match (input.primary, input.secondary) {
                (true, true) => {
                    c.act.cast = SPIN;
                    c.act.spin_to = Some(angle(c));
                }
                (true, false) => c.act.cast = THRUST,
                (false, pressed) => {
                    c.act.alternate = !c.act.alternate;
                    let first = if pressed { SWING } else { PARRY };
                    c.act.cast = first + u8::from(c.act.alternate);
                }
            }
        }
    }
    if c.act.cast == 0 {
        c.act.frame = IDLE_FRAME;
        return started;
    }
    spin(c);
    let attack = c.act.cast as usize - 1;
    let end = ATTACK_LENGTH[attack];
    c.act.step += 1;
    if c.act.step == end - 3 && c.act.cast < PARRY {
        c.act.cues |= cue::SWISH;
    }
    if c.act.step > end || c.act.interrupted {
        c.act.step = 0;
        c.act.cast = 0;
        c.act.interrupted = false;
        // A spin cut short leaves the body where it is until the next turn.
        c.act.spin_to = None;
    }
    c.act.frame = ATTACK_FRAMES[attack][c.act.step as usize];
    started
}

/// A full turn, thirty degrees a frame.
fn spin(c: &mut Combatant) {
    let Some(to) = c.act.spin_to else {
        return;
    };
    let next = (angle(c) + 330) % 360;
    c.act.angle = Some(next);
    if next == to {
        c.act.spin_to = None;
        if to == facing_angle(c.facing) {
            c.act.angle = None;
        }
    }
}

fn walk_or_turn(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant, dir: u8) {
    regen(c, if dir == 0 { 2 } else { 1 });
    if dir != 0 {
        c.act.wanted = dir;
    }
    if c.facing != c.act.wanted || c.act.angle.is_some() {
        // Turning takes a frame.
        c.act.frame = IDLE_FRAME;
        c.facing = c.act.wanted;
        c.act.angle = None;
        c.act.ai.hold = c.act.ai.hesitation();
    } else if dir != 0 {
        // The first frame of a walk only starts the animation.
        if c.act.frame != IDLE_FRAME && c.act.frame < 52 {
            let (dx, dy) = dir_delta(dir, c.speed);
            move_fighter(walk, c, foe, dx, dy);
        }
        c.act.step = if c.act.step > 18 { 4 } else { c.act.step + 1 };
        c.act.frame = WALK_FRAMES[c.act.step as usize];
    } else if c.act.stun == 0 {
        // Wind down to standing.
        match c.act.frame {
            1..=8 | 51 => (c.act.frame, c.act.step) = (52, 1),
            52 | 53 => (c.act.frame, c.act.step) = (1, 0),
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
            1 => input.primary = true,
            3 | 7 => input.secondary = true,
            5 => (input.primary, input.secondary) = (true, true),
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

    /// A Berserker at the left facing east, and a second `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let unit = new_unit(4, 4).unwrap();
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
    fn both_buttons_spin_a_full_circle() {
        let mut b = duel(150);
        let both = Controls { dir: 0, primary: true, secondary: true, third: false, fourth: false };
        run(&mut b, both, 1);
        assert_eq!((b.c0.stamina, angle(&b.c0)), (10, 60));
        run(&mut b, Controls::default(), 11);
        assert_eq!((b.c0.act.angle, angle(&b.c0)), (None, 90));
        run(&mut b, Controls::default(), 2);
        assert_eq!((b.c0.act.cast, b.c0.act.frame), (0, IDLE_FRAME));
    }

    #[test]
    fn computer_berserker_mixes_in_the_spin() {
        let mut c = duel(40).c0;
        let picks: Vec<u8> = (0..16).map(|_| pick_attack(&mut c, COSTS)).collect();
        assert!([1, 3, 5].iter().all(|a| picks.contains(a)), "{picks:?}");
        c.stamina = 20;
        assert!((0..16).all(|_| pick_attack(&mut c, COSTS) != 5));
    }

    #[test]
    fn computer_berserker_closes_and_fights() {
        let mut b = duel(300);
        b.c0.y += 90;
        let walk = open_floor();
        for _ in 0..300 {
            let input = crate::fighter::computer_controls(&walk, &mut b.c0, &b.c1);
            b.begin_tick(&walk, [None, None]);
            b.control(&walk, 0, input);
            b.end_tick(&walk);
        }
        assert!(b.c1.hp < 200);
    }

    #[test]
    fn a_parry_guards_to_either_side_and_ends() {
        let mut b = duel(300);
        b.c0.stamina = 30;
        let mut sides = vec![];
        for _ in 0..2 {
            run(&mut b, Controls { third: true, ..Controls::default() }, 1);
            assert!(!blades_up(&b.c0));
            run(&mut b, Controls::default(), 1);
            assert!(blades_up(&b.c0));
            sides.push(b.c0.act.frame);
            run(&mut b, Controls::default(), 7);
            assert_eq!((b.c0.act.cast, b.c0.act.frame), (0, IDLE_FRAME));
        }
        sides.sort();
        assert_eq!((sides, b.c0.stamina), (vec![43, 47], 26));
    }
}
