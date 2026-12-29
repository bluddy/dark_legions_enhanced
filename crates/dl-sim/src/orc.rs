//! The Orc's battle handler (`combat_orc_update` `0x2E6D0`).

use crate::thief;
use crate::battle::{dir_delta, fighters_overlap, move_fighter};
use crate::splash;
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{
    cue, heading, hurt, in_line, pick_attack, regen, steer, threatens, towards, close, AiState, Controls,
    PARRY_COST,
};
use crate::templates::CHAR_TEMPLATES;

/// Character type of the Orc.
pub const ORC: u16 = 3;

/// Frames a dying Orc takes to fall (`0x99FDB`), and which it shows (`0x99FC5`).
pub(crate) const DEATH_LENGTH: u8 = 21;
const DEATH_FRAMES: [u8; 22] =
    [47, 48, 49, 50, 51, 52, 53, 54, 55, 55, 56, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66];

/// The attacks, numbered from 1: thrust, the two swings, a rammed charge and a charge under
/// way; then the parry, which the original never plays (`0x99FB6`). Sheet frames by step (`0x99F07`), padded with the idle frame.
const ATTACK_FRAMES: [&[u8]; 6] = [
    &[1, 13, 13, 14, 14, 15, 15, 16, 17, 18, 19, 20, 13, 1, 1],
    &[1, 21, 21, 22, 22, 23, 23, 24, 25, 26, 27, 28, 21, 1, 1],
    &[1, 33, 33, 33, 34, 34, 34, 35, 35, 36, 36, 37, 37, 38, 39, 1, 1],
    &[
        1, 33, 33, 34, 34, 40, 40, 41, 41, 42, 42, 43, 43, 44, 44, 41, 41, 42, 42, 43, 43, 44, 44,
        45, 45, 46, 38, 39, 1,
    ],
    &[
        1, 33, 33, 34, 34, 40, 40, 41, 41, 42, 42, 43, 43, 44, 44, 41, 41, 42, 42, 43, 43, 44, 44,
        36, 36, 37, 37, 38, 38, 39, 1, 1,
    ],
    &[1, 29, 29, 30, 31, 31, 31, 31, 32, 31, 29, 1],
];
/// How much faster than a walk the charge is.
pub(crate) const CHARGE_SPEED: i32 = 8;
/// The first swing's number (`1` and `2`), the thrust and the charge.
const SWING: u8 = 1;
const THRUST: u8 = 3;
const RECOIL: u8 = 4;
const CHARGE: u8 = 5;
const PARRY: u8 = 6;
const WALK_FRAMES: [u8; 27] = [
    1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 1, 1, 1,
];
/// Frame shown while turning.
const TURN_FRAME: u8 = 12;
/// Cheapest attack, which the computer keeps in reserve (`0x9A510`).
const CHEAP: i32 = 1;
/// What the computer picks from when it is close (`0x9A510`): 1 thrusts, 3 and 7 swing. The charge is
/// not among them, as that is decided apart.
const COSTS: [i32; 9] = [0, 1, 0, 2, 0, 0, 0, 2, 0];

pub(crate) fn death_frame(step: u8) -> u8 {
    DEATH_FRAMES[(step as usize).min(DEATH_FRAMES.len() - 1)]
}

/// Whether a parry under way has the blades crossed.
pub(crate) fn blades_up(c: &Combatant) -> bool {
    c.act.cast == PARRY && matches!(c.act.frame, 31 | 32)
}

fn blocked(walk: &ArenaWalkability, c: &Combatant) -> bool {
    walk.is_fighter_blocked(c.char_type, c.center_x(), c.center_y())
}

/// Whether the opponent is far enough along the line of facing to charge (`0x4EA60`).
fn room_to_charge(c: &Combatant, foe: &Combatant) -> bool {
    let (dx, dy) = towards(c, foe);
    match c.facing {
        1 | 5 => dy.abs() > 60,
        3 | 7 => dx.abs() > 60,
        _ => dx.abs() > 60 || dy.abs() > 60,
    }
}

pub(crate) fn update(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &mut Combatant,
    input: Controls,
) -> bool {
    if !(input.primary || input.secondary || input.third) && c.act.cast == 0 {
        walk_or_turn(walk, c, foe, input.dir);
        return false;
    }
    let mut started = false;
    if c.act.cast == 0 {
        c.act.interrupted = false;
        // Both buttons charge; the first alone thrusts, the second alone swings.
        let (cost, power) = match (input.primary, input.secondary) {
            (true, true) => (8, 6),
            (true, false) => (1, 1),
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
                (true, false) => c.act.cast = THRUST,
                (false, false) => c.act.cast = PARRY,
                (false, true) => {
                    c.act.alternate = !c.act.alternate;
                    c.act.cast = SWING + u8::from(c.act.alternate);
                }
                (true, true) if room_to_charge(c, foe) => {
                    let (x, y) = dir_delta(c.facing, c.speed + CHARGE_SPEED);
                    c.act.charge = Some((x, y));
                    c.act.cast = CHARGE;
                    c.speed += CHARGE_SPEED;
                    c.act.cues |= cue::CHARGE;
                }
                // Too near to charge.
                _ => {
                    c.stamina += cost;
                    started = false;
                }
            }
        }
    }
    if c.act.cast == 0 {
        c.act.frame = 1;
        return started;
    }
    run_charge(walk, c, foe);
    let attack = c.act.cast;
    let frames = ATTACK_FRAMES[attack as usize - 1];
    let last = frames.len() as u8 - 1;
    // `0x99FB0` is each attack's last step.
    let end = [14, 14, 16, 28, 31, 11][attack as usize - 1];
    c.act.step += 1;
    if c.act.step == end - 3 && attack != PARRY {
        c.act.cues |= cue::SWISH;
    }
    if c.act.step > end || c.act.interrupted {
        if attack == CHARGE {
            restore_speed(c);
        }
        c.act.step = 0;
        c.act.cast = 0;
        c.act.interrupted = false;
        c.act.charge = None;
    }
    c.act.frame = frames[c.act.step.min(last) as usize];
    started
}

/// Whether this Orc is running at someone.
pub(crate) fn charging(c: &Combatant) -> bool {
    c.char_type == ORC && c.act.cast == CHARGE
}

fn restore_speed(c: &mut Combatant) {
    c.speed = CHAR_TEMPLATES[ORC as usize].agility as i32;
}

/// Carries a charge forward: half speed at first, shoving whatever it meets.
fn run_charge(walk: &ArenaWalkability, c: &mut Combatant, foe: &mut Combatant) {
    let Some((vx, vy)) = c.act.charge else {
        return;
    };
    let halve = i32::from(c.act.step <= 6);
    c.x += vx >> halve;
    c.y += vy >> halve;
    if fighters_overlap(c, foe) && !thief::hops(foe, c) {
        if c.act.cast == CHARGE {
            restore_speed(c);
        }
        c.act.cast = RECOIL;
        c.act.step = 23;
        c.x -= vx;
        c.y -= vy;
        foe.x += 2 * vx;
        foe.y += 2 * vy;
        hurt(foe);
        // Pinned against a wall, the victim takes double.
        if blocked(walk, foe) {
            c.act.power = c.act.power.saturating_mul(2);
            foe.x -= 2 * vx;
            foe.y -= 2 * vy;
        }
        c.act.charge = None;
        c.act.rammed = true;
        c.act.shove = (vx, vy);
        let at = (foe.center_x(), foe.center_y());
        c.act.landed = Some(at);
        splash::start(c, splash::CHARGE, at);
    }
    if blocked(walk, c) {
        c.x -= vx;
        c.y -= vy;
        if c.act.cast == CHARGE {
            restore_speed(c);
        }
        c.act.step = 23;
        c.act.charge = None;
        c.act.shove = (0, 0);
    }
}

fn walk_or_turn(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant, dir: u8) {
    regen(c, if dir == 0 { 2 } else { 1 });
    if dir != 0 {
        c.act.wanted = dir;
    }
    if c.facing != c.act.wanted {
        // Turning takes a frame.
        c.act.frame = TURN_FRAME;
        c.facing = c.act.wanted;
        c.act.ai.hold = c.act.ai.hesitation();
    } else if dir != 0 {
        if c.act.frame == 1 {
            // The first frame of a walk only starts the animation.
        } else if c.act.frame < 52 {
            let (dx, dy) = dir_delta(dir, c.speed);
            move_fighter(walk, c, foe, dx, dy);
        }
        c.act.step = if c.act.step > 20 { 5 } else { c.act.step + 1 };
        c.act.frame = WALK_FRAMES[c.act.step as usize];
    } else if c.act.stun == 0 {
        // Settle back to standing.
        match c.act.frame {
            1 => {}
            11 => {
                c.act.frame = 12;
                c.act.step = 21;
            }
            12 => {
                c.act.frame = 1;
                c.act.step = 0;
            }
            _ => {
                c.act.step = 21;
                c.act.frame = WALK_FRAMES[21];
            }
        }
    }
}

/// `battle_ai_decide_state_type_1` (`0x4E134`).
fn decide(c: &mut Combatant, foe: &Combatant) {
    let brain = c.act.ai;
    let (dx, dy) = towards(c, foe);
    let engaged = matches!(brain.state, AiState::Approach | AiState::Attack | AiState::Charge);
    c.act.ai.state = if brain.hold > 0 {
        c.act.ai.hold -= 1;
        AiState::Wait
    } else if close(c, foe) && c.facing == heading(dx, dy) && engaged {
        c.act.ai.hold = brain.hesitation();
        if c.stamina > CHEAP {
            AiState::Attack
        } else {
            AiState::Retreat
        }
    } else if !(c.stamina >= CHEAP && engaged) && c.stamina < c.max_stamina / 2 {
        // Winded: rest if there is room to, else back off.
        let far = dx.abs() >= 110 || dy.abs() >= 110;
        if far && (!threatens(foe) || !in_line(foe, c) || brain.level == 0) {
            AiState::Wait
        } else {
            AiState::Retreat
        }
    } else if in_line(c, foe) && room_to_charge(c, foe) {
        if c.stamina > 8 {
            AiState::Charge
        } else {
            brain.state
        }
    } else {
        AiState::Approach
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
        AiState::Charge => (input.primary, input.secondary) = (true, true),
        // The original always takes the dearest it can pay for (`0x4E8F0`, BF-48).
        AiState::Attack if c.act.cast == 0 => match pick_attack(c, COSTS) {
            1 => input.primary = true,
            3 | 7 => input.secondary = true,
            _ => {}
        },
        _ => {}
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

    /// An Orc at the left facing east, and a second `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let unit = new_unit(3, 3).unwrap();
        let mut a = Combatant::from_unit(&unit, BATTLE_START[0].0, BATTLE_START[0].1, 3);
        let b = Combatant::from_unit(&unit, a.x + gap, a.y, 7);
        (a.stamina, a.hp) = (30, 200);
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

    const SWING_BUTTON: Controls = Controls { dir: 0, primary: false, secondary: true, third: false, fourth: false };
    const BOTH: Controls = Controls { dir: 0, primary: true, secondary: true, third: false, fourth: false };

    #[test]
    fn a_swing_hits_once_on_its_frame() {
        let mut b = duel(34);
        run(&mut b, SWING_BUTTON, 7);
        assert_eq!((b.c0.stamina, b.c1.hp), (28, 200));
        run(&mut b, SWING_BUTTON, 6);
        assert_eq!(b.c1.hp, 200 - 2 * b.c0.strength);
    }

    #[test]
    fn a_charge_shoves_the_victim_and_hits_hard() {
        let mut b = duel(150);
        let (speed, start) = (b.c0.speed, b.c1.x);
        run(&mut b, BOTH, 1);
        run(&mut b, Controls::default(), 30);
        assert!(b.c1.x > start);
        assert_eq!(b.c1.hp, 200 - 6 * b.c0.strength);
        assert_eq!((b.c0.speed, b.c0.act.cast), (speed, 0));
    }

    /// A Berserker swings at an Orc that has the parry button down.
    fn swing_at_a_parry(facing: u8, both: bool, parry: bool) -> (i32, u32) {
        let orc = new_unit(3, 3).unwrap();
        let foe = new_unit(4, 4).unwrap();
        let (x, y) = BATTLE_START[0];
        let mut b = BattleState::new(
            Combatant::from_unit(&orc, x, y, facing),
            Combatant::from_unit(&foe, x + 44, y, 7),
        );
        (b.c0.hp, b.c0.stamina, b.c1.stamina) = (200, 30, 30);
        let walk = open_floor();
        let mut cues = 0;
        for t in 0..20 {
            b.begin_tick(&walk, [None, None]);
            b.control(&walk, 0, Controls { third: parry && t >= 2, ..Controls::default() });
            let swing = Controls { primary: both, secondary: true, ..Controls::default() };
            b.control(&walk, 1, if t == 0 { swing } else { Controls::default() });
            b.end_tick(&walk);
            cues |= b.c0.act.cues;
        }
        (200 - b.c0.hp, cues & cue::PARRY)
    }

    #[test]
    fn a_parry_stops_a_swing_from_the_front_only() {
        let (hurt, _) = swing_at_a_parry(3, false, false);
        assert!(hurt > 0);
        assert_eq!(swing_at_a_parry(3, false, true), (0, cue::PARRY));
        assert_eq!(swing_at_a_parry(7, false, true), (hurt, 0));
    }

    #[test]
    fn a_spin_goes_through_a_parry() {
        let (hurt, cues) = swing_at_a_parry(3, true, true);
        assert!(hurt > 0 && cues == 0);
    }

    #[test]
    fn a_parry_ends_by_itself() {
        let mut b = duel(150);
        run(&mut b, Controls { third: true, ..Controls::default() }, 1);
        assert_eq!((b.c0.stamina, b.c0.act.cast), (28, PARRY));
        run(&mut b, Controls::default(), 11);
        assert_eq!((b.c0.act.cast, b.c0.act.frame), (0, 1));
    }

    #[test]
    fn no_charge_from_close_up() {
        let mut b = duel(40);
        run(&mut b, BOTH, 1);
        assert_eq!((b.c0.stamina, b.c0.act.cast), (30, 0));
    }

    /// BF-48.
    #[test]
    fn the_computers_orc_both_thrusts_and_swings() {
        let mut b = duel(34);
        let mut seen = [false; 5];
        for _ in 0..600 {
            (b.c0.stamina, b.c1.hp) = (30, 200);
            let input = crate::fighter::computer_controls(&open_floor(), &mut b.c0, &b.c1);
            run(&mut b, input, 1);
            seen[b.c0.act.cast.min(4) as usize] = true;
        }
        assert!(seen[THRUST as usize] && seen[SWING as usize] && seen[SWING as usize + 1]);
    }

    /// The computer takes a moment before it does anything (`0x209AC`), but not at the higher levels.
    #[test]
    fn a_fight_starts_with_the_computer_waiting() {
        for (level, wait) in [(0, 32), (1, 16), (2, 0)] {
            let mut b = duel(150);
            b.c0.act.ai.level = level;
            let mut frames = 0;
            while crate::fighter::computer_controls(&open_floor(), &mut b.c0, &b.c1) == Controls::default() {
                frames += 1;
                assert!(frames < 100);
            }
            assert_eq!(frames, wait, "level {level}");
        }
    }

    /// A weapon goes through one who is falling, and draws no more blood.
    #[test]
    fn the_falling_are_not_struck() {
        for falling in [false, true] {
            let mut b = duel(34);
            if falling {
                b.c1.hp = 0;
                b.c1.act.dying = 1;
            }
            run(&mut b, SWING_BUTTON, 13);
            assert_eq!(b.c0.act.power == 0, !falling);
        }
    }

    #[test]
    fn computer_orc_closes_and_fights() {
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
}
