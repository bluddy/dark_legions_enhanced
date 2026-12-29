//! The Demon's battle handler (`combat_demon_update` `0x32848`): swings of either arm and a
//! breath of fire, none of which a blow can stop.

use crate::battle::{dir_delta, move_fighter};
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{cue, decide_standard, pick_attack, regen, steer, AiState, Controls};
use crate::fire::FIRE;

/// Character type of the Demon.
pub const DEMON: u16 = 14;

/// Frames a dying Demon takes to fall (`0x9A50D`).
pub(crate) const DEATH_LENGTH: u8 = 27;
const IDLE_FRAME: u8 = 1;

/// One arm, the other, and the breath, numbered from 1. Sheet frames by step (`0x9A497`).
const ATTACK_FRAMES: [&[u8]; 3] = [
    &[1, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 1],
    &[1, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 1],
    &[
        1, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 25, 26, 26, 27, 28, 29, 30, 31, 32, 1, 1,
    ],
];
pub(crate) const BREATH: u8 = 3;
/// Steps on which each kind of attack is heard.
const SWING_HEARD: u8 = 2;
const BREATH_HEARD: u8 = 10;
/// Costs by attack number, as the computer picks them (`0x99AF0`): 1 is the breath, 3 and 7 swings.
const COSTS: [i32; 9] = [0, 9, 0, 6, 0, 0, 0, 6, 0];
/// Cost and power (`0x99AE7`).
const SWING_PRICE: (i32, u8) = (6, 2);
const BREATH_PRICE: (i32, u8) = (9, 3);
/// The breath's cost with the new balance on (DD-7).
const NEW_BREATH_COST: i32 = 12;

/// [`COSTS`], with the breath's as the balance has it.
fn costs(c: &Combatant) -> [i32; 9] {
    let mut costs = COSTS;
    if c.new_balance {
        costs[1] = NEW_BREATH_COST;
    }
    costs
}

/// The walk shows each frame for two steps (`0x9A47B`) and repeats from here.
const LOOP_START: u8 = 6;
const LOOP_END: u8 = 23;
/// The step that begins winding down, and its frame.
const HALT: (u8, u8) = (21, 11);

pub(crate) fn death_frame(step: u8) -> u8 {
    54 + step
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
    let started = c.act.cast == 0 && begin(c, foe, input.secondary);
    if c.act.cast == 0 {
        c.act.frame = IDLE_FRAME;
        return started;
    }
    let frames = ATTACK_FRAMES[c.act.cast as usize - 1];
    c.act.step += 1;
    if c.act.cast == BREATH {
        if c.act.step == BREATH_HEARD {
            c.act.cues |= cue::CAST_BOLT;
        }
    } else if c.act.step == SWING_HEARD {
        c.act.cues |= cue::SWISH;
    }
    // A blow on the way does not stop it.
    if c.act.step as usize >= frames.len() {
        (c.act.cast, c.act.step, c.act.interrupted) = (0, 0, false);
    }
    c.act.frame = frames[c.act.step as usize];
    started
}

fn begin(c: &mut Combatant, foe: &Combatant, breath: bool) -> bool {
    c.act.interrupted = false;
    let (mut cost, power) = if breath { BREATH_PRICE } else { SWING_PRICE };
    if breath && c.new_balance {
        cost = NEW_BREATH_COST;
    }
    if c.stamina <= cost {
        regen(c, 2);
        return false;
    }
    c.stamina -= cost;
    c.act.power = power;
    c.act.step = 0;
    c.act.cast = if breath {
        if foe.char_type == FIRE {
            c.act.power /= 2;
        }
        BREATH
    } else {
        c.act.alternate = !c.act.alternate;
        1 + u8::from(c.act.alternate)
    };
    true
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
            let (dx, dy) = dir_delta(dir, c.speed);
            move_fighter(walk, c, foe, dx, dy);
        }
        c.act.step = if c.act.step >= LOOP_END { LOOP_START } else { c.act.step + 1 };
        c.act.frame = c.act.step / 2 + 1;
    } else if c.act.stun == 0 {
        match c.act.frame {
            IDLE_FRAME => {}
            11 => (c.act.step, c.act.frame) = (HALT.0, 12),
            12 => (c.act.step, c.act.frame) = (0, IDLE_FRAME),
            _ => (c.act.step, c.act.frame) = HALT,
        }
    }
}

pub(crate) fn computer_controls(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
) -> Controls {
    let mut input = Controls::default();
    decide_standard(c, foe, SWING_PRICE.0);
    if c.act.stun > 0 || c.act.cast != 0 {
        return input;
    }
    match c.act.ai.state {
        AiState::Attack => match pick_attack(c, costs(c)) {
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
    const SWING: Controls = Controls { primary: true, ..REST };
    const BREATHE: Controls = Controls { secondary: true, ..REST };
    const EAST: Controls = Controls { dir: 3, ..REST };

    fn open_floor() -> ArenaWalkability {
        ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] })
    }

    /// A Demon at the left facing east, and a fighter of type `foe` `gap` pixels to its right.
    fn duel(foe: u8, gap: i32) -> BattleState {
        let (x, y) = BATTLE_START[0];
        let a = Combatant::from_unit(&new_unit(14, 14).unwrap(), x, y, 3);
        let b = Combatant::from_unit(&new_unit(foe, foe).unwrap(), x + gap, y, 7);
        let mut battle = BattleState::new(a, b);
        battle.c1.hp = 200;
        battle
    }

    fn run(battle: &mut BattleState, input: Controls, foe: Controls, frames: usize) {
        let walk = open_floor();
        for _ in 0..frames {
            battle.begin_tick(&walk, [None, None]);
            battle.control(&walk, 1, foe);
            battle.control(&walk, 0, input);
            battle.end_tick(&walk);
        }
    }

    #[test]
    fn both_arms_and_the_breath_land_once() {
        let mut b = duel(3, 45);
        for (input, cost, power) in [(SWING, 6, 2), (SWING, 6, 2), (BREATHE, 9, 3)] {
            (b.c1.hp, b.c0.stamina) = (200, 30);
            run(&mut b, input, REST, 1);
            assert_eq!(b.c0.stamina, 30 - cost);
            run(&mut b, REST, REST, 25);
            assert_eq!((b.c0.act.cast, b.c0.act.power), (0, 0));
            assert_eq!(b.c1.hp, 200 - power * b.c0.strength);
        }
    }

    /// On the frames of `0x9AFF4`.
    #[test]
    fn it_strikes_on_the_originals_frames() {
        let mut b = duel(3, 45);
        for (input, frames) in [(SWING, 37..=39), (SWING, 48..=50), (BREATHE, 24..=29)] {
            (b.c1.hp, b.c0.stamina) = (200, 30);
            run(&mut b, input, REST, 1);
            while b.c1.hp == 200 && b.c0.act.cast != 0 {
                run(&mut b, REST, REST, 1);
            }
            assert!(frames.contains(&b.c0.act.frame), "{} not in {frames:?}", b.c0.act.frame);
            run(&mut b, REST, REST, 25);
        }
    }

    #[test]
    fn a_fire_elemental_shrugs_off_most_of_the_breath() {
        for (input, power) in [(BREATHE, 1), (SWING, 2)] {
            let mut b = duel(10, 45);
            run(&mut b, input, REST, 1);
            run(&mut b, REST, REST, 25);
            assert_eq!(b.c1.hp, 200 - power * b.c0.strength);
        }
    }

    #[test]
    fn a_blow_does_not_stop_it() {
        for input in [SWING, BREATHE] {
            let mut b = duel(3, 45);
            run(&mut b, input, REST, 2);
            b.c0.act.interrupted = true;
            run(&mut b, REST, REST, 25);
            assert!(b.c1.hp < 200 && !b.c0.act.interrupted);
        }
    }

    /// The remake's parry is against weapons, not fire.
    #[test]
    fn a_parry_stops_an_arm_but_not_the_breath() {
        let parry = Controls { third: true, ..REST };
        let parried = |input| {
            (0..24).any(|lead| {
                let mut b = duel(3, 45);
                run(&mut b, input, if lead == 0 { parry } else { REST }, 1);
                let mut seen = false;
                for t in 1..25 {
                    run(&mut b, REST, if t == lead { parry } else { REST }, 1);
                    seen |= b.c1.act.cues & cue::PARRY != 0;
                }
                assert_eq!(seen, b.c1.hp == 200);
                seen
            })
        };
        assert!(parried(SWING) && !parried(BREATHE));
    }

    #[test]
    fn walking_starts_and_winds_down() {
        let mut b = duel(3, 400);
        let start = b.c0.x;
        run(&mut b, EAST, REST, 2);
        assert_eq!((b.c0.x, b.c0.act.frame), (start, 2));
        run(&mut b, EAST, REST, 40);
        assert_eq!(b.c0.x, start + 40 * 7);
        assert!((4..=12).contains(&b.c0.act.frame));
        run(&mut b, REST, REST, 3);
        assert_eq!((b.c0.act.frame, b.c0.act.step), (IDLE_FRAME, 0));
    }

    #[test]
    fn a_dead_demon_falls() {
        let mut b = duel(3, 200);
        b.c0.hp = 0;
        run(&mut b, REST, REST, DEATH_LENGTH as usize);
        assert_eq!((b.c0.act.frame, finished(&b.c0)), (81, false));
        run(&mut b, REST, REST, 1);
        assert!(finished(&b.c0));
    }

    #[test]
    fn the_computer_closes_and_fights() {
        for level in 0..3 {
            let mut b = duel(3, 300);
            b.c0.y += 90;
            b.c0.act.ai.level = level;
            let walk = open_floor();
            for _ in 0..400 {
                let input = crate::fighter::computer_controls(&walk, &mut b.c0, &b.c1);
                run(&mut b, input, REST, 1);
            }
            assert!(b.c1.hp < 200, "level {level}");
        }
    }
}
