//! The Fire Elemental's battle handler (`combat_fire_elem_update` `0x30B18`): a ball of fire and a
//! small nova around itself. The ball's flight is shared with the Wizard.

use crate::battle::{dir_delta, move_fighter};
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{
    close, cue, in_line, regen, steer, threatens, towards, AiState, Controls,
};
use crate::templates::CHAR_TEMPLATES;
use crate::wizard::{self, ShotKind};

/// Character type of the Fire Elemental.
pub const FIRE: u16 = 10;

/// Frames a dying Fire Elemental takes to burn out (`0x9A24C`).
pub(crate) const DEATH_LENGTH: u8 = 28;

/// The ball and the nova, numbered from 1. Sheet frames by step (`0x9A1D0`); the first of each
/// is never seen.
const ATTACK_FRAMES: [&[u8]; 2] = [
    &[9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 1],
    &[21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38],
];
const BALL: u8 = 1;
const NOVA: u8 = 2;
/// The step that releases the ball (`0x9A22E`).
const RELEASE_STEP: u8 = 8;
/// The nova burns anyone near once past this step.
const NOVA_BUILT: u8 = 11;
const NOVA_REACH: i32 = 40;
/// Cost and power of the ball and the nova (`0x99A81`, `0x99A78`).
const BALL_PRICE: (i32, u8) = (6, 3);
const NOVA_PRICE: (i32, u8) = (12, 5);
/// Sheet frames by step (`0x9A1C0`). It never stands still.
const HOVER_FRAMES: [u8; 16] = [1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8];
const IDLE_FRAME: u8 = 1;

pub(crate) fn death_frame(step: u8) -> u8 {
    47 + step
}

pub(crate) fn update(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
    input: Controls,
) -> bool {
    let mut started = false;
    let pressed = (input.primary || input.secondary) && c.facing == c.act.wanted;
    if !pressed && c.act.cast == 0 {
        move_or_turn(walk, c, foe, input.dir);
    } else {
        if c.act.cast == 0 && c.act.shot.is_none() {
            started = begin(c, input);
        }
        if c.act.cast != 0 {
            attack(c, foe);
        }
        if c.act.cast == 0 {
            hover(c);
        }
    }
    wizard::fly(c);
    started
}

fn hover(c: &mut Combatant) {
    c.act.step = if c.act.step > 14 { 0 } else { c.act.step + 1 };
    c.act.frame = HOVER_FRAMES[c.act.step as usize];
}

fn begin(c: &mut Combatant, input: Controls) -> bool {
    c.act.interrupted = false;
    let (cost, power) = if input.secondary { NOVA_PRICE } else { BALL_PRICE };
    if c.stamina <= cost {
        regen(c, 1);
        return false;
    }
    c.stamina -= cost;
    c.act.power = power;
    c.act.step = 0;
    if input.secondary {
        c.act.cast = NOVA;
        c.act.cues |= cue::NOVA;
    } else {
        c.act.cast = BALL;
        c.act.cues |= cue::CAST_BOLT;
    }
    true
}

fn attack(c: &mut Combatant, foe: &Combatant) {
    // In the original a nova that reached nobody also burns during a later ball (BF-3).
    if c.act.cast == NOVA && c.act.step > NOVA_BUILT && near(c, foe) {
        c.speed = CHAR_TEMPLATES[FIRE as usize].agility as i32;
        // Lands once, as that uses up the power.
        c.act.rammed = true;
    }
    c.act.step += 1;
    // Only the ball can be interrupted.
    if c.act.interrupted && c.act.cast == BALL {
        (c.act.cast, c.act.step, c.act.interrupted) = (0, 0, false);
        return;
    }
    if c.act.cast == BALL && c.act.step == RELEASE_STEP && c.act.shot.is_none() {
        wizard::launch(c, ShotKind::Fire);
    }
    let frames = ATTACK_FRAMES[c.act.cast as usize - 1];
    match frames.get(c.act.step as usize) {
        Some(&frame) => c.act.frame = frame,
        None => (c.act.cast, c.act.step) = (0, 0),
    }
}

/// `combat_check_point_near_fighter` (`0x31178`).
fn near(c: &Combatant, foe: &Combatant) -> bool {
    let (dx, dy) = towards(c, foe);
    dx.abs() <= NOVA_REACH && dy.abs() <= NOVA_REACH
}

fn move_or_turn(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant, dir: u8) {
    regen(c, if dir == 0 { 2 } else { 1 });
    if dir != 0 {
        c.act.wanted = dir;
    }
    if c.facing != c.act.wanted {
        // Turning takes a frame.
        c.act.frame = IDLE_FRAME;
        c.facing = c.act.wanted;
        c.act.ai.hold = c.act.ai.hesitation();
        c.act.ai.cooldown = 0;
    } else if dir != 0 {
        // The original hangs in place for as long as the first frame shows, which comes round
        // again and again on the way (BF-26).
        let (dx, dy) = dir_delta(dir, c.speed);
        move_fighter(walk, c, foe, dx, dy);
        c.act.ai.cooldown = 0;
        hover(c);
    } else if c.act.stun == 0 {
        hover(c);
    }
}

/// `battle_ai_decide_state_type_4` (`0x4EC94`).
fn decide(c: &mut Combatant, foe: &Combatant) {
    let brain = c.act.ai;
    let (dx, dy) = towards(c, foe);
    let far = dx.abs() >= 110 || dy.abs() >= 110;
    let cheap = BALL_PRICE.0;
    let come_on = if c.act.shot.is_some() { AiState::Wait } else { AiState::Approach };
    c.act.ai.state = if brain.hold > 0 {
        c.act.ai.hold -= 1;
        AiState::Wait
    } else if !far && c.stamina > NOVA_PRICE.0 {
        c.act.ai.hold = brain.hesitation();
        AiState::Charge
    } else if in_line(c, foe) && !matches!(brain.state, AiState::Wait | AiState::Retreat) {
        c.act.ai.hold = brain.hesitation();
        if c.stamina >= cheap {
            AiState::Attack
        } else {
            AiState::Retreat
        }
    } else if !far {
        if c.stamina <= cheap {
            AiState::Retreat
        } else {
            come_on
        }
    } else if c.stamina >= cheap {
        come_on
    } else if !threatens(foe) || !in_line(foe, c) || brain.level == 0 {
        AiState::Wait
    } else {
        AiState::Retreat
    };
}

pub(crate) fn computer_controls(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
) -> Controls {
    let mut input = Controls::default();
    decide(c, foe);
    c.act.ai.cooldown = c.act.ai.cooldown.saturating_sub(1);
    if c.act.stun > 0 {
        return input;
    }
    let idle = c.act.cast == 0;
    match c.act.ai.state {
        AiState::Attack => input.primary = c.act.ai.cooldown == 0,
        // It closes in until the nova will reach.
        AiState::Charge if close(c, foe) => input.secondary = true,
        AiState::Charge if idle => input.dir = steer(walk, c, foe, false),
        AiState::Approach if idle => input.dir = wizard::approach(walk, c, foe),
        AiState::Retreat if idle => input.dir = steer(walk, c, foe, true),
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
    const NOVA_BUTTON: Controls = Controls { primary: false, secondary: true, ..BALL_BUTTON };

    /// A Fire Elemental at the left facing east, and a Troll `(dx, dy)` away.
    fn duel(dx: i32, dy: i32) -> BattleState {
        let (x, y) = BATTLE_START[0];
        let a = Combatant::from_unit(&new_unit(10, 10).unwrap(), x + 100, y + 50, 3);
        let b = Combatant::from_unit(&new_unit(6, 6).unwrap(), x + 100 + dx, y + 50 + dy, 7);
        let mut battle = BattleState::new(a, b);
        battle.c1.hp = 200;
        battle
    }

    fn run(battle: &mut BattleState, input: Controls, frames: usize) {
        let walk =
            ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        for _ in 0..frames {
            battle.begin_tick(&walk, [None, None]);
            battle.control(&walk, 0, input);
            battle.end_tick(&walk);
        }
    }

    #[test]
    fn the_ball_leaves_on_its_step_and_hits_once() {
        let mut b = duel(250, 0);
        let full = b.c0.stamina;
        run(&mut b, BALL_BUTTON, 1);
        assert_eq!(b.c0.stamina, full - 6);
        run(&mut b, Controls::default(), 6);
        assert!(b.c0.act.shot.is_none());
        run(&mut b, Controls::default(), 1);
        assert_eq!(b.c0.act.shot.map(|s| s.kind), Some(ShotKind::Fire));
        run(&mut b, Controls::default(), 50);
        assert!(b.c0.act.shot.is_none());
        assert_eq!(b.c1.hp, 200 - 3 * b.c0.strength);
    }

    #[test]
    fn the_nova_burns_on_every_side_but_only_near() {
        for (dx, dy) in [(36, 0), (-36, 0), (0, 36), (0, -36), (36, 36), (-36, -36)] {
            let mut b = duel(dx, dy);
            run(&mut b, NOVA_BUTTON, 1);
            run(&mut b, Controls::default(), 25);
            assert_eq!(b.c1.hp, 200 - 5 * b.c0.strength, "at {dx},{dy}");
        }
        let mut b = duel(130, 0);
        run(&mut b, NOVA_BUTTON, 1);
        run(&mut b, Controls::default(), 25);
        assert_eq!((b.c1.hp, b.c0.act.cast), (200, 0));
    }

    /// The original burns them with the ball's power (`bug_fix.md`, BF-3).
    #[test]
    fn a_missed_nova_does_not_burn_during_a_later_ball() {
        let mut b = duel(130, 0);
        run(&mut b, NOVA_BUTTON, 1);
        run(&mut b, Controls::default(), 25);
        // Right behind it, out of the ball's way.
        b.c1.x = b.c0.x - 36;
        b.c0.stamina = 20;
        run(&mut b, BALL_BUTTON, 1);
        assert_eq!(b.c0.act.cast, BALL);
        run(&mut b, Controls::default(), 50);
        assert_eq!(b.c1.hp, 200);
    }

    #[test]
    fn a_blow_stops_the_ball_but_not_the_nova() {
        for (button, cast) in [(BALL_BUTTON, 0), (NOVA_BUTTON, NOVA)] {
            let mut b = duel(130, 0);
            run(&mut b, button, 3);
            b.c0.act.interrupted = true;
            run(&mut b, Controls::default(), 1);
            assert_eq!(b.c0.act.cast, cast);
        }
    }

    #[test]
    fn it_hovers_when_left_alone() {
        let mut b = duel(250, 0);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..16 {
            run(&mut b, Controls::default(), 1);
            seen.insert(b.c0.act.frame);
        }
        assert_eq!(seen, (1..=8).collect());
    }

    #[test]
    fn a_dead_elemental_burns_out() {
        let mut b = duel(250, 0);
        b.c0.hp = 0;
        run(&mut b, Controls::default(), DEATH_LENGTH as usize);
        assert_eq!((b.c0.act.frame, finished(&b.c0)), (75, false));
        run(&mut b, Controls::default(), 1);
        assert!(finished(&b.c0));
    }

    #[test]
    fn computer_elemental_throws_from_afar_and_flares_up_close() {
        let walk =
            ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        for (level, gap, attack) in [(0, 300, BALL), (2, 300, BALL), (0, 90, NOVA), (2, 90, NOVA)] {
            let mut b = duel(gap, 40);
            b.c0.act.ai.level = level;
            b.c1.hp = 250;
            let mut used = [false; 3];
            for _ in 0..1500 {
                let input = crate::fighter::computer_controls(&walk, &mut b.c0, &b.c1);
                run(&mut b, input, 1);
                used[b.c0.act.cast as usize] = true;
            }
            assert!(used[attack as usize], "level {level} at {gap}");
            assert!(b.c1.hp < 250);
        }
    }
}
