//! The Templar's battle handler (`combat_templar_update` `0x2FD0C`).

use crate::battle::{dir_delta, move_fighter};
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{
    cue, decide_standard, pick_attack, regen, steer, AiState, Controls,
};

/// Character type of the Templar.
pub const TEMPLAR: u16 = 8;

/// Frames a dying Templar takes to fall (`0x9A155`).
pub(crate) const DEATH_LENGTH: u8 = 26;
pub(crate) const IDLE_FRAME: u8 = 1;

/// The attacks, numbered from 1: the first button's two swings and the second's "destroy life
/// force". Sheet frames by step (`0x9A104`).
const ATTACK_FRAMES: [&[u8]; 3] = [
    &[1, 1, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 1],
    &[1, 1, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 1],
    &[1, 1, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 1],
];
const SWING: u8 = 1;
const DESTROY: u8 = 3;
/// Stamina and power of a swing (entry 3 of `0x99A5D` and `0x99A54`) and of the other (entry 5).
const SWING_COST: i32 = 5;
const SWING_POWER: u8 = 2;
const DESTROY_COST: i32 = 20;
const DESTROY_POWER: u8 = 5;
/// What the computer believes each attack costs (`0x99A5D`).
const COSTS: [i32; 9] = [0, 0, 0, SWING_COST, 0, DESTROY_COST, 0, SWING_COST, 0];
/// Cheapest attack, which the computer keeps in reserve.
const CHEAP: i32 = SWING_COST;
/// The step a walk winds down from.
const WIND_DOWN: u8 = 24;

pub(crate) fn death_frame(step: u8) -> u8 {
    52 + step
}

/// Frames 1 to 16, two steps each (`0x9A0E4`).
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
        // The second button wins if both are down.
        let (cost, power) = if input.secondary {
            (DESTROY_COST, DESTROY_POWER)
        } else {
            (SWING_COST, SWING_POWER)
        };
        if c.stamina <= cost {
            regen(c, 2);
        } else {
            c.stamina -= cost;
            c.act.power = power;
            c.act.step = 0;
            c.act.cast = if input.secondary {
                DESTROY
            } else {
                c.act.alternate = !c.act.alternate;
                SWING + u8::from(c.act.alternate)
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
        if c.act.frame > 4 {
            let (dx, dy) = dir_delta(dir, c.speed);
            move_fighter(walk, c, foe, dx, dy);
        }
        c.act.step = if c.act.step > 24 { 9 } else { c.act.step + 1 };
        c.act.frame = walk_frame(c.act.step);
    } else if c.act.stun == 0 {
        // Wind down, coming to rest on frame 16.
        match c.act.frame {
            2..=11 => c.act.step = WIND_DOWN,
            12..=15 => c.act.step += 1,
            _ => return,
        }
        c.act.frame = walk_frame(c.act.step);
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
            3 | 7 => input.primary = true,
            5 => input.secondary = true,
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

    /// A Templar at the left facing east, and a second `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let unit = new_unit(8, 8).unwrap();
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
        for (primary, secondary, alternate, cost, power) in [
            (true, false, false, 5, 2),
            (true, false, true, 5, 2),
            (false, true, false, 20, 5),
            (true, true, false, 20, 5),
        ] {
            let mut b = duel(40);
            b.c0.act.alternate = alternate;
            run(&mut b, Controls { primary, secondary, ..Controls::default() }, 1);
            assert_eq!(b.c0.stamina, 30 - cost);
            run(&mut b, Controls::default(), 14);
            assert_eq!((b.c0.act.cast, b.c0.act.frame), (0, IDLE_FRAME));
            assert_eq!(b.c1.hp, 200 - power * b.c0.strength);
        }
    }

    #[test]
    fn walking_starts_and_winds_down() {
        let mut b = duel(300);
        let start = b.c0.x;
        let east = Controls { dir: 3, ..Controls::default() };
        run(&mut b, east, 8);
        assert_eq!((b.c0.x, b.c0.act.frame), (start, 5));
        run(&mut b, east, 25);
        assert!(b.c0.x > start && (5..=13).contains(&b.c0.act.frame));
        run(&mut b, Controls::default(), 10);
        assert_eq!((b.c0.act.frame, b.c0.act.step), (16, 30));
    }

    #[test]
    fn a_dead_templar_falls() {
        let mut b = duel(300);
        b.c0.hp = 0;
        run(&mut b, Controls::default(), DEATH_LENGTH as usize);
        assert_eq!((b.c0.act.frame, finished(&b.c0)), (78, false));
        run(&mut b, Controls::default(), 1);
        assert!(finished(&b.c0));
    }

    #[test]
    fn computer_templar_closes_and_fights() {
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
