//! The Vampire's battle handler (`combat_vampire_update` `0x320BC`): paralysing eye beams, and a
//! tongue that drains life for as long as the button is held. The beam's flight is shared with the
//! Wizard.

use crate::battle::{dir_delta, move_fighter};
use crate::splash;
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{
    close, cue, heading, in_line, press_on_or_rest, regen, steer, towards, AiState, Controls,
};
use crate::wizard::{self, ShotKind};

/// Character type of the Vampire.
pub const VAMPIRE: u16 = 12;

/// Frames a dying Vampire takes to come apart (`0x99AD1`).
pub(crate) const DEATH_LENGTH: u8 = 32;

/// Sheet frames by step: on the wing (`0x99C4B`), and the tongue going out, draining and coming
/// back in (`0x99C5B`, `0x99C65`, `0x99C75`).
const HOVER: [u8; 16] = [1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8];
/// With the button let go this runs on into the next table, which is the last entry here.
const OUT: [u8; 11] = [9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14];
const DRAIN: [u8; 16] = [14, 14, 15, 15, 16, 16, 17, 17, 18, 18, 19, 19, 20, 20, 21, 21];
const IN: [u8; 9] = [22, 22, 23, 23, 24, 24, 25, 25, 26];

/// The tongue is out; `0` when it is not.
const TONGUE: u8 = 1;
/// Cost of the beam, and of each round of draining after the first (`0x99AA5`).
const BEAM_COST: i32 = 5;
/// With the new balance on the stun is dear and the draining cheap (DD-7).
const NEW_BEAM_COST: i32 = 12;
const NEW_DRAIN_COST: i32 = 2;
const NEW_DRAINED: i32 = 5;

fn beam_cost(c: &Combatant) -> i32 {
    if c.new_balance { NEW_BEAM_COST } else { BEAM_COST }
}
/// Frames between beams with the new balance on, as it has no casting to slow it (DD-7). About a second.
const BEAM_RELOAD: u8 = 16;
const DRAIN_COST: i32 = 4;
/// Stamina lost over an obstacle each time some would have come back.
const OVER_OBSTACLE: i32 = 1;
/// Life one round of draining takes, and gives.
const DRAINED: i32 = 10;
const GAINED: i32 = 8;
/// Marks the tongue as looking for someone to hold on to; it does no damage by itself.
const TONGUE_POWER: u8 = 1;
/// The lowest price in its table (`0x99AA8`), though nothing it can do costs this.
const CHEAP: i32 = 3;

pub(crate) fn death_frame(step: u8) -> u8 {
    match step {
        0..=25 => 28 + step / 2,
        26 => 41,
        27 | 28 => 42,
        _ => 43,
    }
}

pub(crate) fn update(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &mut Combatant,
    input: Controls,
) -> bool {
    let mut started = false;
    if c.act.stun == 0 {
        c.act.step += 1;
    }
    let pressed = (input.primary || input.secondary) && c.facing == c.act.wanted;
    if !pressed && c.act.cast == 0 {
        fly_or_turn(walk, c, foe, input.dir);
        if c.act.step > 15 {
            c.act.step = 0;
            c.act.cues |= cue::FLAP;
        }
        if c.act.stun == 0 {
            c.act.frame = HOVER[c.act.step as usize];
        }
    } else {
        if c.act.cast == 0 && c.act.shot.is_none() {
            started = begin(c, input);
        }
        if c.act.cast == TONGUE {
            lick(c, foe, input.secondary);
        } else {
            if !started {
                rest(walk, c, 1);
            }
            hover(c);
        }
    }
    wizard::fly(c);
    started
}

fn hover(c: &mut Combatant) {
    if c.act.step > 15 {
        c.act.step = 0;
    }
    c.act.frame = HOVER[c.act.step as usize];
}

fn begin(c: &mut Combatant, input: Controls) -> bool {
    c.act.interrupted = false;
    if !input.primary {
        c.act.cast = TONGUE;
        c.act.power = TONGUE_POWER;
        return true;
    }
    if c.stamina <= beam_cost(c) || c.act.reload > 0 {
        return false;
    }
    // The beam leaves at once.
    c.stamina -= beam_cost(c);
    wizard::launch(c, ShotKind::Beam);
    if c.new_balance {
        c.act.reload = BEAM_RELOAD;
    }
    c.act.cues |= cue::CAST_BOLT;
    true
}

/// Works the tongue. Nothing interrupts it.
fn lick(c: &mut Combatant, foe: &mut Combatant, held: bool) {
    match c.act.frame {
        // It waits for the wings to come round.
        1 if c.stamina > 0 => show(c, 0, &OUT),
        1 => {
            c.act.cast = 0;
            hover(c);
        }
        2..=8 => hover(c),
        9..=13 if c.act.step == 9 && held => show(c, 0, &DRAIN),
        9..=13 => show(c, c.act.step, &OUT),
        14..=21 => {
            // Touching someone uses the power up, so none left means it has hold of them.
            let holding = c.act.power == 0;
            c.act.power = TONGUE_POWER;
            if c.act.step < 16 {
                show(c, c.act.step, &DRAIN);
            } else if !held || c.stamina == 0 {
                show(c, 0, &IN);
                c.act.cues |= cue::RETRACT;
            } else {
                let tongue = c.tune[1];
                let (cost, drained) = if c.new_balance { (NEW_DRAIN_COST, NEW_DRAINED) } else { (DRAIN_COST, DRAINED) };
                let cost = tongue.map_or(cost, |t| t.cost.into());
                let drained = tongue.map_or(drained, |t| t.power.into());
                c.stamina = (c.stamina - cost).max(0);
                if holding && foe.hp > 0 {
                    c.hp = (c.hp + drained * GAINED / DRAINED).min(c.max_hp);
                    foe.hp = (foe.hp - drained).max(0);
                    if let Some(at) = c.act.landed {
                        splash::start(c, splash::DRAIN, at);
                    }
                }
                show(c, 0, &DRAIN);
            }
        }
        _ if c.act.step > 8 => {
            (c.act.cast, c.act.step) = (0, 0);
            hover(c);
        }
        _ => show(c, c.act.step, &IN),
    }
}

fn show(c: &mut Combatant, step: u8, frames: &[u8]) {
    c.act.step = step;
    c.act.frame = frames[step as usize];
}

fn fly_or_turn(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant, dir: u8) {
    rest(walk, c, if dir == 0 { 2 } else { 1 });
    if dir != 0 {
        c.act.wanted = dir;
    }
    if c.facing != c.act.wanted {
        // Turning takes a frame.
        c.facing = c.act.wanted;
        c.act.ai.hold = c.act.ai.hesitation();
    } else if dir != 0 {
        c.act.ai.cooldown = 0;
        let (dx, dy) = dir_delta(dir, c.speed);
        move_fighter(walk, c, foe, dx, dy);
    }
}

/// Gets stamina back, except that with the new balance on, hanging over an obstacle costs some
/// instead, at the same pace (DD-7).
fn rest(walk: &ArenaWalkability, c: &mut Combatant, amount: i32) {
    let over = c.new_balance && !walk.is_pixel_walkable(c.center_x(), c.center_y());
    regen(c, if over { -OVER_OBSTACLE } else { amount });
    c.stamina = c.stamina.max(0);
}

/// `battle_ai_decide_state_type_6` (`0x4F120`).
fn decide(c: &mut Combatant, foe: &Combatant) {
    let brain = c.act.ai;
    let (dx, dy) = towards(c, foe);
    let engaged = !matches!(brain.state, AiState::Wait | AiState::Retreat);
    c.act.ai.state = if brain.hold > 0 {
        c.act.ai.hold -= 1;
        AiState::Wait
    } else if foe.act.stun == 0 && in_line(c, foe) && engaged {
        c.act.ai.hold = brain.hesitation();
        if c.stamina > CHEAP {
            AiState::Attack
        } else {
            AiState::Retreat
        }
    } else if close(c, foe) && c.facing == heading(dx, dy) && engaged {
        if c.stamina >= beam_cost(c) {
            AiState::Charge
        } else {
            AiState::Retreat
        }
    } else {
        press_on_or_rest(c, foe, CHEAP, c.max_stamina / 2)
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
    let (idle, ready) = (c.act.cast == 0, c.act.ai.cooldown == 0);
    match c.act.ai.state {
        AiState::Attack => input.primary = ready,
        AiState::Charge => input.secondary = ready,
        AiState::Approach if idle => input.dir = steer(walk, c, foe, false),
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
    use crate::tune::Tune;
    use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};

    const BEAM: Controls =
        Controls { dir: 0, primary: true, secondary: false, third: false, fourth: false };
    const LICK: Controls = Controls { primary: false, secondary: true, ..BEAM };

    fn open_floor() -> ArenaWalkability {
        ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] })
    }

    /// A Vampire at the left facing east, and a Berserker `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let (x, y) = BATTLE_START[0];
        let a = Combatant::from_unit(&new_unit(12, 12).unwrap(), x, y, 3);
        let b = Combatant::from_unit(&new_unit(4, 4).unwrap(), x + gap, y, 7);
        let mut battle = BattleState::new(a, b);
        battle.c1.hp = 200;
        battle
    }

    fn run(battle: &mut BattleState, input: Controls, frames: usize) {
        let walk = open_floor();
        for _ in 0..frames {
            battle.begin_tick(&walk, [None, None]);
            battle.control(&walk, 1, Controls::default());
            battle.control(&walk, 0, input);
            battle.end_tick(&walk);
        }
    }

    #[test]
    fn with_the_new_balance_hanging_over_an_obstacle_tires() {
        for new_balance in [false, true] {
            let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [1; AMP_COLS * AMP_ROWS] });
            let mut b = duel(200);
            (b.c0.new_balance, b.c0.stamina) = (new_balance, 20);
            (0..60).for_each(|_| {
                b.control(&walk, 0, Controls::default());
            });
            assert_eq!(b.c0.stamina < 20, new_balance);
            assert_eq!(b.c0.stamina > 20, !new_balance);
        }
    }

    #[test]
    fn with_the_new_balance_strength_shortens_the_stun_only_so_far() {
        for (strength, usual, new) in [(1, 110, 110), (6, 60, 60), (10, 20, 60), (14, 0, 60)] {
            for (new_balance, expected) in [(false, usual), (true, new)] {
                let mut b = duel(200);
                (b.c0.new_balance, b.c1.strength) = (new_balance, strength);
                run(&mut b, BEAM, 1);
                let longest = (0..20).map(|_| {
                    run(&mut b, Controls::default(), 1);
                    b.c1.act.stun
                });
                // Seen at the end of the frame it lands on, which has already counted one.
                assert_eq!(longest.max().unwrap(), u16::saturating_sub(expected, 1), "{strength} {new_balance}");
            }
        }
    }

    #[test]
    fn a_tuned_tongue_takes_and_costs_as_told_each_round() {
        let mut b = duel(34);
        b.c0.hp = 50;
        b.c0.tune[1] = Some(Tune { cost: 7, power: 20, windup: 100, recovery: 300, firm: false });
        let stamina = b.c0.stamina;
        // As `holding_on_drains_life_round_by_round`, the rounds coming no slower.
        run(&mut b, LICK, 10 + 16 * 3 + 5);
        assert_eq!((b.c0.stamina, b.c1.hp, b.c0.hp), (stamina - 21, 140, 98));
    }

    #[test]
    fn the_beam_paralyses_without_harm() {
        let mut b = duel(200);
        let stamina = b.c0.stamina;
        run(&mut b, BEAM, 1);
        assert_eq!(b.c0.stamina, stamina - 5);
        assert_eq!(b.c0.act.shot.map(|s| s.kind), Some(ShotKind::Beam));
        let pose = b.c1.act.frame;
        run(&mut b, Controls::default(), 12);
        assert!(b.c1.act.stun > 60);
        assert_eq!((b.c1.hp, b.c1.act.frame), (200, pose));
    }

    #[test]
    fn holding_on_drains_life_round_by_round() {
        let mut b = duel(34);
        b.c0.hp = 50;
        let stamina = b.c0.stamina;
        // Out in ten frames, the wings being ready, then a round every sixteen.
        run(&mut b, LICK, 10 + 16 * 3 + 5);
        let rounds = 3;
        assert_eq!(b.c1.hp, 200 - 10 * rounds);
        assert_eq!((b.c0.hp, b.c0.stamina), (50 + 8 * rounds, stamina - 4 * rounds));
        run(&mut b, Controls::default(), 40);
        assert_eq!(b.c0.act.cast, 0);
        assert_eq!(b.c1.hp, 200 - 10 * rounds);
    }

    #[test]
    fn a_tap_only_flicks_the_tongue() {
        let mut b = duel(34);
        run(&mut b, LICK, 1);
        run(&mut b, Controls::default(), 60);
        assert_eq!((b.c0.act.cast, b.c1.hp), (0, 200));
    }

    #[test]
    fn with_new_balance_on_beams_come_no_faster_than_the_reload() {
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        let unit = |ct| crate::placement::new_unit(ct, ct).unwrap();
        let mut a = Combatant::from_unit(&unit(12), 40, 180, 3);
        let mut b = Combatant::from_unit(&unit(3), 560, 180, 7);
        (a.new_balance, a.stamina, a.max_stamina) = (true, 80, 80);
        let held = Controls { primary: true, ..Controls::default() };
        let fired: Vec<usize> = (0..60)
            .filter(|_| {
                let before = a.stamina;
                crate::fighter::update(&walk, &mut a, &mut b, held);
                a.stamina < before
            })
            .collect();
        assert!(fired.len() > 2);
        assert!(fired.windows(2).all(|w| w[1] - w[0] == usize::from(BEAM_RELOAD)), "{fired:?}");
    }

    #[test]
    fn a_miss_costs_stamina_but_gives_no_life() {
        let mut b = duel(200);
        b.c0.hp = 50;
        run(&mut b, LICK, 80);
        assert_eq!((b.c0.hp, b.c1.hp), (50, 200));
        assert!(b.c0.stamina < 30);
    }

    #[test]
    fn a_blow_does_not_stop_the_tongue() {
        let mut b = duel(200);
        run(&mut b, LICK, 20);
        b.c0.act.interrupted = true;
        run(&mut b, LICK, 1);
        assert_eq!(b.c0.act.cast, TONGUE);
    }

    /// The remake's parry is against weapons.
    #[test]
    fn the_tongue_goes_past_a_parry() {
        let mut b = duel(34);
        run(&mut b, LICK, 25);
        let hold = Controls { third: true, ..Controls::default() };
        let walk = open_floor();
        let mut met = false;
        for _ in 0..60 {
            b.begin_tick(&walk, [None, None]);
            b.control(&walk, 1, hold);
            b.control(&walk, 0, LICK);
            b.end_tick(&walk);
            met |= crate::berserker::blades_up(&b.c1);
        }
        assert!(met && b.c1.hp < 200);
    }

    #[test]
    fn a_dead_vampire_comes_apart() {
        let mut b = duel(200);
        b.c0.hp = 0;
        run(&mut b, Controls::default(), DEATH_LENGTH as usize);
        assert_eq!((b.c0.act.frame, finished(&b.c0)), (43, false));
        run(&mut b, Controls::default(), 1);
        assert!(finished(&b.c0));
    }

    #[test]
    fn computer_vampire_paralyses_then_drains() {
        let walk = open_floor();
        for level in [0, 2] {
            let mut b = duel(300);
            b.c0.act.ai.level = level;
            b.c0.hp = 50;
            let mut stunned = false;
            for _ in 0..1500 {
                let input = crate::fighter::computer_controls(&walk, &mut b.c0, &b.c1);
                run(&mut b, input, 1);
                stunned |= b.c1.act.stun > 0;
            }
            assert!(stunned && b.c1.hp < 200, "level {level}");
        }
    }
}
