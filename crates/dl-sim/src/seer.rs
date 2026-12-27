//! The Seer's battle handler (`combat_seer_update` `0x2F670`): a staff and a spell that halves the
//! opponent's stamina and scrambles its directions until that stamina is full again.

use crate::battle::{dir_delta, move_fighter};
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{
    close, cue, heading, pick_attack, press_on_or_rest, regen, steer, towards, AiState, Controls,
};

/// Character type of the Seer.
pub const SEER: u16 = 7;

/// Frames a dying Seer takes to fall (`0x9A0DE`).
pub(crate) const DEATH_LENGTH: u8 = 33;
pub(crate) const IDLE_FRAME: u8 = 1;

/// The two swings and the spell, numbered from 1. Sheet frames by step (`0x9A085`). The last of
/// the spell's is frame 0 in the original, which is no frame at all.
const ATTACK_FRAMES: [&[u8]; 3] = [
    &[1, 2, 27, 28, 28, 29, 29, 30, 31, 32, 32, 33, 34, 35, 36, 1, 1],
    &[1, 2, 37, 38, 39, 39, 40, 41, 42, 42, 43, 44, 45, 46, 1, 1],
    &[1, 16, 17, 18, 19, 20, 20, 21, 22, 23, 24, 25, 26, 1, 1],
];
/// Frames for which the new balance's spell keeps its victim from seeing (DD-7).
pub const BLIND_FRAMES: u8 = 90;
/// Of those, the last ones over which sight comes back.
const RECOVERING: u8 = 60;

/// How dark it is for this fighter, from `0` to `255`.
pub fn darkness(c: &Combatant) -> u8 {
    (u16::from(c.act.blind.min(RECOVERING)) * 255 / u16::from(RECOVERING)) as u8
}

/// The swings under the new balance, with about half the frames (DD-7).
const QUICK_SWINGS: [&[u8]; 2] = [&[1, 28, 29, 30, 31, 32, 33, 35, 1], &[1, 38, 39, 40, 41, 42, 43, 45, 1]];
const SPELL: u8 = 3;
/// The frame on which the spell takes hold and the arena flashes.
const SPELL_FRAME: u8 = 20;
const SWING_COST: i32 = 1;
const SPELL_COST: i32 = 20;
/// The spell's cost with the new balance on (DD-7).
const NEW_SPELL_COST: i32 = 10;

fn spell_cost(c: &Combatant) -> i32 {
    if c.new_balance { NEW_SPELL_COST } else { SPELL_COST }
}
/// What the computer believes each attack costs (`0x99A4B`).
const COSTS: [i32; 9] = [SPELL_COST, 0, 0, SWING_COST, 0, 0, 0, SWING_COST, 0];
/// The step a walk winds down from.
const WIND_DOWN: u8 = 19;

/// What each direction becomes when scrambled (`0x98930`).
const SCRAMBLES: [[u8; 9]; 4] = [
    [0, 4, 7, 5, 1, 6, 8, 2, 3],
    [0, 3, 2, 5, 6, 1, 8, 7, 4],
    [0, 8, 7, 6, 5, 4, 3, 2, 1],
    [0, 4, 5, 6, 7, 8, 1, 3, 2],
];

/// The same under the new balance (DD-7): only up, right, down and left trade places, as a pad
/// has no more than those, and opposites stay opposite, so that a diagonal stays one. A quarter
/// turn either way, a half turn, and up for right with down for left.
const PAD_SCRAMBLES: [[u8; 9]; 4] = [
    [0, 3, 4, 5, 6, 7, 8, 1, 2],
    [0, 7, 8, 1, 2, 3, 4, 5, 6],
    [0, 5, 6, 7, 8, 1, 2, 3, 4],
    [0, 3, 2, 1, 8, 7, 6, 5, 4],
];

pub(crate) fn death_frame(step: u8) -> u8 {
    if step < 10 {
        47 + step / 2
    } else {
        42 + step
    }
}

/// Frames 1 to 15, two steps each (`0x9A067`).
fn walk_frame(step: u8) -> u8 {
    step / 2 + 1
}

/// Whether the arena is lit up by this fighter's spell (`0x9A0DF`).
pub fn flashing(c: &Combatant) -> bool {
    c.char_type == SEER && c.act.cast == SPELL && c.act.frame == SPELL_FRAME
}

/// The direction a person's fighter `i` is told to go when `dir` is held (`0x3E000`).
pub(crate) fn scrambled(fighters: [&Combatant; 2], i: usize, dir: u8) -> u8 {
    if !fighters[i].act.scrambled || dir > 8 {
        return dir;
    }
    if fighters[i].new_balance {
        return PAD_SCRAMBLES[fighters[i].act.scrambles as usize & 3][dir as usize];
    }
    // The original looks its table number up once too often, and so gets one of these.
    let table = match fighters[i].act.scrambles {
        n @ (0 | 1) => u8::from(fighters[n as usize].act.scrambled),
        n => fighters[n as usize - 2].act.scrambles,
    };
    SCRAMBLES[table as usize & 3][dir as usize]
}

/// Lifts the scrambling from whoever has recovered all their stamina.
pub(crate) fn lift(a: &mut Combatant, b: &mut Combatant) {
    let mut lifted = false;
    for c in [&mut *a, &mut *b] {
        if c.act.scrambled && c.stamina >= c.max_stamina {
            c.act.scrambled = false;
            lifted = true;
        }
    }
    if lifted {
        a.act.ai.slowed = false;
        b.act.ai.slowed = false;
    }
}

pub(crate) fn update(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &mut Combatant,
    input: Controls,
) -> bool {
    let again = std::mem::take(&mut c.act.again);
    let swing = input.primary || again;
    if !(swing || input.secondary) && c.act.cast == 0 {
        walk_or_turn(walk, c, foe, input.dir);
        return false;
    }
    let mut started = false;
    if c.act.cast == 0 {
        c.act.interrupted = false;
        let cost = if input.secondary { spell_cost(c) } else { SWING_COST };
        if c.stamina <= cost {
            regen(c, 2);
        } else {
            c.stamina -= cost;
            started = true;
            if input.secondary {
                c.act.power = 0;
                c.act.step = 0;
                c.act.cast = SPELL;
            } else {
                // The step is not reset, so a swing out of a walk starts part way through.
                // The new balance's staff does twice the harm.
                c.act.power = if c.new_balance { 2 } else { 1 };
                c.act.alternate = !c.act.alternate;
                c.act.cast = 1 + u8::from(c.act.alternate);
                // A short swing begun part way through would be over before it struck.
                if c.new_balance {
                    c.act.step = 0;
                }
            }
        }
    }
    if c.act.cast == 0 {
        c.act.frame = IDLE_FRAME;
        return started;
    }
    let frames = match c.act.cast {
        cast @ (1 | 2) if c.new_balance => QUICK_SWINGS[cast as usize - 1],
        cast => ATTACK_FRAMES[cast as usize - 1],
    };
    let end = frames.len() as u8 - 1;
    c.act.step += 1;
    if c.act.step == end - 3 {
        c.act.cues |= cue::SWISH;
    }
    if c.act.step > end || c.act.interrupted {
        // A swing that began past its own end is over at once. In the original the button is
        // still down on the next frame and swings again; here a press lasts one frame.
        c.act.again = started && !c.act.ai.driving;
        (c.act.cast, c.act.step, c.act.interrupted) = (0, 0, false);
    }
    c.act.frame = frames[c.act.step as usize];
    if flashing(c) {
        c.act.cues |= cue::SPELL;
        if !foe.act.scrambled {
            foe.act.scrambled = true;
            foe.act.scrambles = (foe.act.scrambles + 1) & 3;
            foe.stamina /= 2;
            if c.new_balance {
                foe.act.blind = BLIND_FRAMES;
            }
            if c.act.ai.driving {
                // Surely meant for the victim, but it is a computer Seer that this slows.
                c.act.ai.slowed = true;
                foe.act.ai.slowed = true;
            }
        }
    }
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
        if c.act.frame == IDLE_FRAME {
            c.act.step = 1;
        } else if c.act.frame > 4 {
            // The first frames of a walk only start the animation.
            let (dx, dy) = dir_delta(dir, c.speed);
            move_fighter(walk, c, foe, dx, dy);
        }
        c.act.step = if c.act.step > 17 { 11 } else { c.act.step + 1 };
        c.act.frame = walk_frame(c.act.step);
    } else if c.act.stun == 0 {
        // Wind down, coming to rest on frame 15.
        match c.act.frame {
            2..=9 => c.act.step = WIND_DOWN,
            10..=14 => c.act.step += 1,
            _ => return,
        }
        c.act.frame = walk_frame(c.act.step);
    }
}

/// `battle_ai_decide_state` (`0x4E2F8`): casts whenever it can, and fights in between.
fn decide(c: &mut Combatant, foe: &Combatant) {
    let brain = c.act.ai;
    let (dx, dy) = towards(c, foe);
    c.act.ai.state = if brain.hold > 0 {
        c.act.ai.hold -= 1;
        AiState::Wait
    } else if !foe.act.scrambled && c.stamina > spell_cost(c) {
        c.act.ai.hold = brain.hesitation();
        AiState::Spell
    } else if close(c, foe) && c.facing == heading(dx, dy) {
        c.act.ai.hold = brain.hesitation();
        if !foe.act.scrambled || c.stamina > SWING_COST {
            AiState::Attack
        } else {
            AiState::Wait
        }
    } else {
        press_on_or_rest(c, foe, SWING_COST, c.max_stamina / 2)
    };
}

pub(crate) fn computer_controls(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
) -> Controls {
    let mut input = Controls::default();
    decide(c, foe);
    if c.act.stun > 0 || c.act.cast != 0 {
        return input;
    }
    match c.act.ai.state {
        AiState::Spell => input.secondary = true,
        AiState::Attack => input.primary = matches!(pick_attack(c, COSTS), 3 | 7),
        AiState::Approach => input.dir = steer(walk, c, foe, false),
        AiState::Retreat => input.dir = steer(walk, c, foe, true),
        _ => {}
    }
    input
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::{battle_input, BattleState, BATTLE_START};
    use crate::fighter::finished;
    use crate::placement::new_unit;
    use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};

    const SWING: Controls =
        Controls { dir: 0, primary: true, secondary: false, third: false, fourth: false };
    const CAST: Controls = Controls { primary: false, secondary: true, ..SWING };

    fn open_floor() -> ArenaWalkability {
        ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] })
    }

    /// A Seer at the left facing east, and a Berserker `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let seer = Combatant::from_unit(
            &new_unit(7, 7).unwrap(),
            BATTLE_START[0].0,
            BATTLE_START[0].1,
            3,
        );
        let foe = Combatant::from_unit(&new_unit(4, 4).unwrap(), seer.x + gap, seer.y, 7);
        let mut battle = BattleState::new(seer, foe);
        battle.c0.stamina = battle.c0.max_stamina;
        battle.c1.stamina = battle.c1.max_stamina;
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
    fn both_swings_land_once() {
        let mut b = duel(38);
        for blow in 1..=2 {
            run(&mut b, SWING, 1);
            run(&mut b, Controls::default(), 17);
            assert_eq!(b.c0.act.cast, 0);
            assert_eq!(b.c1.hp, 200 - blow * b.c0.strength);
        }
    }

    #[test]
    fn a_press_after_a_walk_still_swings() {
        let mut b = duel(300);
        run(&mut b, Controls { dir: 3, ..Controls::default() }, 30);
        run(&mut b, Controls::default(), 20);
        assert_eq!((b.c0.act.frame, b.c0.act.step), (15, 28));
        run(&mut b, SWING, 1);
        assert_eq!((b.c0.act.cast, b.c0.act.step), (0, 0));
        run(&mut b, Controls::default(), 1);
        assert_eq!(b.c0.act.step, 1);
        assert_ne!(b.c0.act.cast, 0);
    }

    #[test]
    fn the_spell_scrambles_until_stamina_is_full() {
        let walk = open_floor();
        let mut b = duel(300);
        let max = b.c1.max_stamina;
        run(&mut b, CAST, 1);
        run(&mut b, Controls::default(), 4);
        assert!(flashing(&b.c0) && b.c1.act.scrambled);
        assert_eq!((b.c0.stamina, b.c1.stamina), (b.c0.max_stamina - 20, max / 2));
        // Up now means right for the second fighter, the first time.
        b.step(&walk, [None, Some(battle_input(0, -1, false, false, false, false))]);
        assert_eq!(b.c1.facing, 3);
        // Only the person's controls are scrambled, and only the victim's.
        assert_eq!(scrambled([&b.c0, &b.c1], 0, 1), 1);
        b.c1.stamina = max;
        run(&mut b, Controls::default(), 1);
        assert!(!b.c1.act.scrambled);
    }

    #[test]
    fn every_scramble_is_a_shuffle() {
        for table in SCRAMBLES.into_iter().chain(PAD_SCRAMBLES) {
            let mut seen = table;
            seen.sort();
            assert_eq!(seen, [0, 1, 2, 3, 4, 5, 6, 7, 8]);
        }
    }

    #[test]
    fn with_the_new_balance_the_spell_blinds_for_a_while_and_the_staff_hurts_more() {
        let mut b = duel(300);
        b.c0.new_balance = true;
        run(&mut b, CAST, 1);
        run(&mut b, Controls::default(), 4);
        assert_eq!(darkness(&b.c1), 255);
        run(&mut b, Controls::default(), BLIND_FRAMES as usize - 20);
        assert!((1..255).contains(&darkness(&b.c1)), "coming back");
        run(&mut b, Controls::default(), 30);
        assert_eq!((darkness(&b.c1), darkness(&b.c0)), (0, 0));
        b.c0.stamina = b.c0.max_stamina;
        run(&mut b, SWING, 1);
        assert_eq!(b.c0.act.power, 4);
    }

    #[test]
    fn with_the_new_balance_the_swing_is_quick_even_out_of_a_walk() {
        let mut b = duel(300);
        b.c0.new_balance = true;
        // Deep in a walk, past the last step of a short swing.
        b.c0.act.step = 15;
        run(&mut b, SWING, 1);
        assert_ne!(b.c0.act.cast, 0);
        run(&mut b, Controls::default(), 8);
        assert_eq!(b.c0.act.cast, 0);
    }

    #[test]
    fn a_pads_scramble_keeps_to_the_pad() {
        for table in PAD_SCRAMBLES {
            for dir in [1, 3, 5, 7] {
                assert!(table[dir] % 2 == 1 && table[dir] != dir as u8, "{table:?}");
            }
            // A diagonal is where its two neighbours have gone, together.
            for dir in 1..=8usize {
                let turned = |d: usize| dir_delta(table[(d + 7) % 8 + 1], 1);
                if dir % 2 == 0 {
                    let (a, b) = (turned(dir - 1), turned(dir + 1));
                    assert_eq!(dir_delta(table[dir], 1), (a.0 + b.0, a.1 + b.1), "{table:?}");
                }
            }
        }
    }

    #[test]
    fn a_dead_seer_falls() {
        let mut b = duel(300);
        b.c0.hp = 0;
        run(&mut b, Controls::default(), DEATH_LENGTH as usize);
        assert_eq!((b.c0.act.frame, finished(&b.c0)), (75, false));
        run(&mut b, Controls::default(), 1);
        assert!(finished(&b.c0));
    }

    #[test]
    fn computer_seer_casts_then_fights() {
        let mut b = duel(300);
        let walk = open_floor();
        let mut cast = false;
        for _ in 0..600 {
            let input = crate::fighter::computer_controls(&walk, &mut b.c0, &b.c1);
            b.begin_tick(&walk, [None, None]);
            b.control(&walk, 0, input);
            b.end_tick(&walk);
            cast |= flashing(&b.c0);
        }
        assert!(cast && b.c1.hp < 200);
    }
}
