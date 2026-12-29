//! The Wraith's battle handler (`combat_wraith_update` `0x31B3C`): long-armed gropes that add
//! life to its own.

use crate::battle::{dir_delta, move_fighter};
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{cue, decide_standard, pick_attack, regen, steer, AiState, Controls};

/// Character type of the Wraith.
pub const WRAITH: u16 = 13;

/// Frames a dying Wraith takes to fade (`0x9A47A`).
pub(crate) const DEATH_LENGTH: u8 = 18;
const IDLE_FRAME: u8 = 1;

/// The walk by step (`0x9A338`): the arms go out, then steps 16 to 31 repeat. The rest brings the
/// arms back.
const WALK: [u8; 39] = [
    1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14, 15,
    15, 8, 8, 16, 16, 17, 17, 18, 18, 1,
];
const LOOP_START: u8 = 16;
const LOOP_END: u8 = 31;

/// A grope: the frames up to the strike, then those that follow a miss and a hit.
struct Grope {
    reach: &'static [u8],
    miss: &'static [u8],
    hit: &'static [u8],
    /// Life gained when it lands (`0x99AE3`).
    gain: i32,
}

/// One hand, the other, and both (`0x9A35F`, `0x9A3FE`, `0x9A39B`).
const GROPES: [Grope; 3] = [
    Grope {
        reach: &[1, 43, 44, 45, 46, 47, 48],
        miss: &[49, 49, 50, 50, 51, 51, 52, 52, 53, 53, 1, 1],
        hit: &[67, 67, 68, 68, 69, 69, 70, 70, 71, 71, 1, 1],
        gain: 3,
    },
    Grope {
        reach: &[1, 32, 33, 34, 35, 36, 37],
        miss: &[38, 38, 39, 39, 40, 40, 41, 41, 42, 42, 1, 1],
        hit: &[62, 62, 63, 63, 64, 64, 65, 65, 66, 66, 1, 1],
        gain: 3,
    },
    Grope {
        reach: &[1, 1, 2, 2, 19, 20, 21, 22, 23, 24],
        miss: &[25, 25, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 31, 31, 1],
        hit: &[54, 54, 55, 55, 56, 56, 57, 57, 58, 58, 59, 59, 60, 60, 1],
        gain: 12,
    },
];
const BOTH_HANDS: u8 = 3;
/// Every grope has the same power (`0x99AD2`).
const POWER: u8 = 3;
/// Costs by attack number, as the computer picks them (`0x99ADB`): 1 is both hands, 3 and 7 one.
const COSTS: [i32; 9] = [0, 12, 0, 3, 0, 0, 0, 3, 0];
const ONE_HAND_COST: i32 = 3;

pub(crate) fn death_frame(step: u8) -> u8 {
    (73 + step).min(90)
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
    let started = c.act.cast == 0 && begin(c, input.secondary);
    if c.act.cast == 0 {
        c.act.frame = IDLE_FRAME;
    } else {
        grope(c, foe);
    }
    started
}

fn begin(c: &mut Combatant, both_hands: bool) -> bool {
    c.act.interrupted = false;
    let cost = if both_hands { COSTS[1] } else { ONE_HAND_COST };
    if c.stamina <= cost {
        regen(c, 2);
        return false;
    }
    c.stamina -= cost;
    c.act.power = POWER;
    c.act.step = 0;
    c.act.fed = false;
    c.act.cast = if both_hands {
        BOTH_HANDS
    } else {
        c.act.alternate = !c.act.alternate;
        1 + u8::from(c.act.alternate)
    };
    true
}

fn grope(c: &mut Combatant, foe: &Combatant) {
    let Grope { reach, miss, hit, gain } = GROPES[c.act.cast as usize - 1];
    c.act.step += 1;
    let step = c.act.step as usize;
    if step == reach.len() - 3 {
        c.act.cues |= cue::SWISH;
    }
    let frame = if step < reach.len() {
        Some(reach[step])
    } else {
        // Landing uses the power up.
        let landed = c.act.power == 0;
        if landed && !c.act.fed {
            c.act.fed = true;
            c.act.cues |= cue::DRINK;
            // The dead have nothing to give.
            if foe.hp > 0 {
                c.hp = (c.hp + gain).min(c.max_hp);
            }
        }
        if landed { hit } else { miss }.get(step - reach.len()).copied()
    };
    match frame {
        Some(frame) if !c.act.interrupted => c.act.frame = frame,
        _ => {
            (c.act.cast, c.act.step, c.act.interrupted) = (0, 0, false);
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
        if c.act.frame == IDLE_FRAME {
            c.act.step = 3;
        } else if c.act.frame > 4 {
            // It goes nowhere until its arms are out.
            let (dx, dy) = dir_delta(dir, c.speed);
            move_fighter(walk, c, foe, dx, dy);
        }
        c.act.step = if c.act.step >= LOOP_END { LOOP_START } else { c.act.step + 1 };
        c.act.frame = WALK[c.act.step as usize];
    } else if c.act.stun == 0 && c.act.frame != IDLE_FRAME {
        c.act.step = if c.act.step < LOOP_END { LOOP_END } else { c.act.step + 1 };
        c.act.frame = WALK.get(c.act.step as usize).copied().unwrap_or(IDLE_FRAME);
    }
}

pub(crate) fn computer_controls(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
) -> Controls {
    let mut input = Controls::default();
    decide_standard(c, foe, ONE_HAND_COST);
    if c.act.stun > 0 || c.act.cast != 0 {
        return input;
    }
    match c.act.ai.state {
        AiState::Attack => match pick_attack(c, COSTS) {
            1 => input.secondary = true,
            3 | 7 => input.primary = true,
            _ => {}
        },
        AiState::Approach => input.dir = steer(walk, c, foe, false),
        AiState::Retreat => input.dir = steer(walk, c, foe, true),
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

    const REST: Controls =
        Controls { dir: 0, primary: false, secondary: false, third: false, fourth: false };
    const ONE: Controls = Controls { primary: true, ..REST };
    const BOTH: Controls = Controls { secondary: true, ..REST };
    const EAST: Controls = Controls { dir: 3, ..REST };

    /// A Wraith at the left facing east, and an Orc `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let (x, y) = BATTLE_START[0];
        let a = Combatant::from_unit(&new_unit(13, 13).unwrap(), x, y, 3);
        let b = Combatant::from_unit(&new_unit(3, 3).unwrap(), x + gap, y, 7);
        let mut battle = BattleState::new(a, b);
        battle.c1.hp = 200;
        battle
    }

    fn run_both(battle: &mut BattleState, input: Controls, foe: Controls, frames: usize) {
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        for _ in 0..frames {
            battle.begin_tick(&walk, [None, None]);
            battle.control(&walk, 1, foe);
            battle.control(&walk, 0, input);
            battle.end_tick(&walk);
        }
    }

    fn run(battle: &mut BattleState, input: Controls, frames: usize) {
        run_both(battle, input, REST, frames);
    }

    #[test]
    fn both_hands_hurt_the_same_but_give_four_times_the_life() {
        let mut b = duel(40);
        for (input, cost, gain) in [(ONE, 3, 3), (ONE, 3, 3), (BOTH, 12, 12)] {
            (b.c0.hp, b.c1.hp, b.c0.stamina) = (25, 200, 30);
            run(&mut b, input, 1);
            assert_eq!(b.c0.stamina, 30 - cost);
            run(&mut b, REST, 25);
            assert_eq!((b.c0.act.cast, b.c0.act.power), (0, 0));
            assert_eq!(b.c1.hp, 200 - 3 * b.c0.strength);
            assert_eq!(b.c0.hp, 25 + gain);
        }
    }

    /// On the frames of `0x9AF22`: the last before the hands come back.
    #[test]
    fn it_strikes_with_its_arms_all_the_way_out() {
        let mut b = duel(40);
        for (input, steps, frame) in [(ONE, 6, 37), (ONE, 6, 48), (BOTH, 9, 24)] {
            (b.c1.hp, b.c0.stamina) = (200, 30);
            run(&mut b, input, 1);
            run(&mut b, REST, steps - 2);
            assert_eq!(b.c1.hp, 200);
            run(&mut b, REST, 1);
            assert_eq!((b.c0.act.frame, b.c1.hp), (frame, 200 - 3 * b.c0.strength));
            run(&mut b, REST, 25);
        }
    }

    #[test]
    fn life_stops_at_its_most() {
        let mut b = duel(40);
        b.c0.hp = b.c0.max_hp - 5;
        run(&mut b, BOTH, 1);
        run(&mut b, REST, 25);
        assert_eq!((b.c0.hp, b.c0.max_hp), (100, 100));
    }

    #[test]
    fn a_miss_or_a_killing_blow_gives_nothing() {
        for (gap, life) in [(200, 200), (40, 1)] {
            let mut b = duel(gap);
            b.c1.hp = life;
            run(&mut b, BOTH, 1);
            run(&mut b, REST, 25);
            assert_eq!((b.c0.act.cast, b.c0.hp), (0, 25));
            assert_eq!(b.c1.hp == 0, gap == 40);
        }
    }

    #[test]
    fn a_parry_gives_it_nothing() {
        let parry = Controls { third: true, ..REST };
        // The blades are only up for part of a parry, so try each lead.
        let mut parries = 0;
        for lead in 0..12 {
            let mut b = duel(40);
            run_both(&mut b, REST, parry, 1);
            run(&mut b, REST, lead);
            run(&mut b, ONE, 1);
            let mut parried = false;
            for _ in 0..25 {
                run(&mut b, REST, 1);
                parried |= b.c1.act.cues & cue::PARRY != 0;
            }
            let hit = 3 * b.c0.strength;
            assert_eq!((b.c0.hp, b.c1.hp), if parried { (25, 200) } else { (28, 200 - hit) });
            parries += u8::from(parried);
        }
        assert!(parries > 0);
    }

    #[test]
    fn a_hit_stops_the_grope() {
        let mut b = duel(40);
        run(&mut b, BOTH, 4);
        b.c0.act.interrupted = true;
        run(&mut b, REST, 1);
        assert_eq!((b.c0.act.cast, b.c0.act.frame), (0, IDLE_FRAME));
        run(&mut b, REST, 20);
        assert_eq!(b.c1.hp, 200);
    }

    #[test]
    fn the_arms_go_out_before_it_moves_and_come_back_after() {
        let mut b = duel(400);
        let start = b.c0.x;
        run(&mut b, EAST, 5);
        assert_eq!((b.c0.x, b.c0.act.frame), (start, 5));
        run(&mut b, EAST, 1);
        assert_eq!(b.c0.x, start + 7);
        run(&mut b, EAST, 30);
        assert!((8..=15).contains(&b.c0.act.frame));
        run(&mut b, REST, 8);
        assert_eq!(b.c0.act.frame, IDLE_FRAME);
        run(&mut b, REST, 8);
        assert_eq!(b.c0.act.frame, IDLE_FRAME);
    }

    #[test]
    fn a_dead_wraith_fades() {
        let mut b = duel(200);
        b.c0.hp = 0;
        run(&mut b, REST, DEATH_LENGTH as usize);
        assert_eq!((b.c0.act.frame, finished(&b.c0)), (90, false));
        run(&mut b, REST, 1);
        assert!(finished(&b.c0));
    }

    #[test]
    fn the_computer_closes_and_feeds() {
        for level in 0..3 {
            let mut b = duel(300);
            b.c0.y += 90;
            b.c0.act.ai.level = level;
            let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
            for _ in 0..400 {
                let input = crate::fighter::computer_controls(&walk, &mut b.c0, &b.c1);
                run(&mut b, input, 1);
            }
            assert!(b.c1.hp < 200 && b.c0.hp > 25, "level {level}");
        }
    }
}
