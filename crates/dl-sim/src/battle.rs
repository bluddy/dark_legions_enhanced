//! Deterministic battle tick (`combat_loop` at `0x209AC`).
//!
//! Everything here is integer state advanced only by its inputs, so two network peers that
//! feed it the same inputs get the same fight, and any tick can be re-run from a saved copy.

use std::sync::Arc;

use crate::art::HitArt;
use crate::fighter::{self, Controls};
use crate::seer;
use crate::wizard;
use crate::combat::{decode_battle_input, encode_battle_input, ArenaWalkability, Combatant};

/// Input bit for the third attack button, which the original does not have. Together with the
/// second button's bit it means the fourth one, as the byte is full.
pub const INPUT_THIRD: u8 = 0x20;

/// Input bits that describe something held down, as opposed to a button press.
pub const INPUT_HELD_MASK: u8 = 0x0F;

/// Builds one tick of input from axis values (`-1..=1`) and button states.
pub fn battle_input(
    ix: i32,
    iy: i32,
    primary: bool,
    secondary: bool,
    third: bool,
    fourth: bool,
) -> u8 {
    let dir = match (ix.signum(), iy.signum()) {
        (0, -1) => 1,
        (1, -1) => 2,
        (1, 0) => 3,
        (1, 1) => 4,
        (0, 1) => 5,
        (-1, 1) => 6,
        (-1, 0) => 7,
        (-1, -1) => 8,
        _ => 0,
    };
    encode_battle_input(dir, primary && !fourth, secondary || fourth)
        | if third || fourth { INPUT_THIRD } else { 0 }
}

/// Offset of one step of length `step` in direction `dir` (`1..=8`).
pub fn dir_delta(dir: u8, step: i32) -> (i32, i32) {
    match dir {
        1 => (0, -step),
        2 => (step, -step),
        3 => (step, 0),
        4 => (step, step),
        5 => (0, step),
        6 => (-step, step),
        7 => (-step, 0),
        8 => (-step, -step),
        _ => (0, 0),
    }
}

/// Where the two fighters start, as the top-left of their boxes: centres `(88, 112)` and
/// `(528, 252)` (`0x1F99C`).
pub const BATTLE_START: [(i32, i32); 2] = [(76, 100), (516, 240)];

/// Half the side of each character's collision square (`byte_97A5E`).
const HALF_WIDTHS: [i32; 16] = [10, 10, 10, 14, 14, 18, 18, 10, 15, 15, 10, 10, 7, 10, 18, 0];

/// Whether two fighters' collision squares overlap (`combat_check_fighter_overlap` `0x22304`).
pub fn fighters_overlap(a: &Combatant, b: &Combatant) -> bool {
    let reach = HALF_WIDTHS[a.char_type as usize & 15] + HALF_WIDTHS[b.char_type as usize & 15];
    (a.center_x() - b.center_x()).abs() < reach && (a.center_y() - b.center_y()).abs() < reach
}

/// Moves `c` by `(dx, dy)`. A step into the other fighter or a blocked tile is refused whole.
pub fn move_fighter(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant, dx: i32, dy: i32) {
    let from = (c.x, c.y);
    c.x += dx;
    c.y += dy;
    if fighters_overlap(c, foe) || walk.is_fighter_blocked(c.char_type, c.center_x(), c.center_y()) {
        (c.x, c.y) = from;
    }
}

/// The whole of a fight in progress. Index `0` is the attacker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BattleState {
    pub c0: Combatant,
    pub c1: Combatant,
    pub tick: u32,
    /// What is drawn, if hits go by that and not by the original's boxes.
    art: Option<Arc<HitArt>>,
}

impl BattleState {
    pub fn new(c0: Combatant, c1: Combatant) -> Self {
        Self {
            c0,
            c1,
            tick: 0,
            art: None,
        }
    }

    /// Judges hits by the drawn frames, or with `None` by the original's boxes.
    pub fn with_art(mut self, art: Option<Arc<HitArt>>) -> Self {
        self.art = art;
        self
    }

    /// The remake's own battle balance, all of it (DD-7).
    pub fn with_new_balance(mut self, on: bool) -> Self {
        self.c0.new_balance = on;
        self.c1.new_balance = on;
        self
    }

    /// A fight is frozen once someone dies, so later ticks cannot revive them.
    pub fn is_over(&self) -> bool {
        [&self.c0, &self.c1]
            .iter()
            .any(|c| fighter::finished(c))
    }

    /// One full tick. `None` means the fighter is not driven by an input.
    pub fn step(&mut self, walk: &ArenaWalkability, inputs: [Option<u8>; 2]) {
        self.begin_tick(walk, inputs);
        self.end_tick(walk);
    }

    /// Applies inputs. A computer fighter acts between this and
    /// [`Self::end_tick`].
    pub fn begin_tick(&mut self, walk: &ArenaWalkability, inputs: [Option<u8>; 2]) {
        if self.is_over() {
            return;
        }
        self.tick = self.tick.wrapping_add(1);
        for c in [&mut self.c0, &mut self.c1] {
            c.act.cues = 0;
            c.act.shove = (0, 0);
        }
        // The defender updates first, as in the original loop.
        for (i, input) in inputs.iter().enumerate().rev() {
            if let Some(input) = *input {
                self.drive(walk, i, input);
            }
        }
    }

    /// Runs fighter `i`'s handler for this frame.
    pub fn drive(&mut self, walk: &ArenaWalkability, i: usize, input: u8) {
        let (dir, primary, secondary) = decode_battle_input(input);
        let dir = seer::scrambled([&self.c0, &self.c1], i, dir);
        let controls = if input & INPUT_THIRD != 0 {
            Controls { dir, third: !secondary, fourth: secondary, ..Controls::default() }
        } else {
            Controls { dir, primary, secondary, ..Controls::default() }
        };
        self.control(walk, i, controls);
    }

    /// Runs fighter `i`'s handler with these controls.
    pub fn control(&mut self, walk: &ArenaWalkability, i: usize, input: Controls) {
        let (c, foe) = if i == 0 {
            (&mut self.c0, &mut self.c1)
        } else {
            (&mut self.c1, &mut self.c0)
        };
        fighter::update_drawn(walk, self.art.as_deref(), c, foe, input);
    }

    pub fn end_tick(&mut self, walk: &ArenaWalkability) {
        if self.is_over() {
            return;
        }
        // Contact hits, then shots, attacker first.
        let art = self.art.as_deref();
        fighter::contact_hit(art, &mut self.c0, &mut self.c1);
        fighter::contact_hit(art, &mut self.c1, &mut self.c0);
        wizard::shots_hit(walk, art, &mut self.c0, &mut self.c1);
        wizard::shots_hit(walk, art, &mut self.c1, &mut self.c0);
        seer::lift(&mut self.c0, &mut self.c1);
        for c in [&mut self.c0, &mut self.c1] {
            c.act.stun = c.act.stun.saturating_sub(1);
            c.act.blind = c.act.blind.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conjurer::CONJURER;
    use crate::placement::new_unit;
    use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};

    /// Frames without moving after a walking fighter turns a corner.
    fn stall_at_a_corner(ct: u8, new_balance: bool) -> usize {
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        let unit = |ct| new_unit(ct, ct).unwrap();
        let a = Combatant::from_unit(&unit(ct), 64, 40, 3);
        let b = Combatant::from_unit(&unit(3), 500, 250, 7);
        let mut battle = BattleState::new(a, b).with_new_balance(new_balance);
        let mut go = |dir: u8| {
            battle.begin_tick(&walk, [None, None]);
            let controls = crate::fighter::Controls { dir, ..Default::default() };
            battle.control(&walk, 0, controls);
            battle.end_tick(&walk);
            (battle.c0.x, battle.c0.y)
        };
        let mut at = (0, 0);
        for _ in 0..30 {
            at = go(3);
        }
        (0..30).take_while(|_| std::mem::replace(&mut at, go(5)) == at || at.1 == 40).count()
    }

    #[test]
    fn with_the_new_balance_walking_fighters_turn_without_starting_over() {
        for ct in 0..15 {
            let (old, new) = (stall_at_a_corner(ct, false), stall_at_a_corner(ct, true));
            assert!(new <= 2 && new <= old, "type {ct}: {old} frames, then {new}");
        }
        // The Seer and the Wraith have the longest to wait in the original.
        assert!(stall_at_a_corner(7, false) > 4 && stall_at_a_corner(13, false) > 4);
    }

    /// The original cancels this attack and keeps the stamina (`bug_fix.md`, BF-1).
    #[test]
    fn an_attack_right_after_a_hit_goes_ahead() {
        let walk =
            ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        for ct in 0..15 {
            let unit = new_unit(ct as u8, ct as u8).unwrap();
            let [(ax, ay), (bx, by)] = BATTLE_START;
            let mut battle = BattleState::new(
                Combatant::from_unit(&unit, ax, ay, 3),
                Combatant::from_unit(&unit, bx, by, 7),
            );
            battle.c0.stamina = 30;
            battle.c0.act.interrupted = true;
            let press = battle_input(0, 0, true, false, false, false);
            battle.step(&walk, [Some(press), None]);
            // The Vampire's beam leaves at once.
            let attacking = battle.c0.act.cast != 0 || battle.c0.act.shot.is_some();
            assert!(attacking && !battle.c0.act.interrupted, "type {ct}");
        }
    }

    /// Each button's attack comes out of the input byte as itself.
    #[test]
    fn every_button_survives_the_input_byte() {
        let walk =
            ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        let unit = new_unit(CONJURER as u8, CONJURER as u8).unwrap();
        for ([p, s, t, f], cast) in [
            ([true, true, false, false], 1),
            ([true, false, false, false], 2),
            ([false, true, false, false], 3),
            ([false, false, true, false], 4),
            ([false, false, false, true], 5),
        ] {
            let [(ax, ay), (bx, by)] = BATTLE_START;
            let mut battle = BattleState::new(
                Combatant::from_unit(&unit, ax, ay, 3),
                Combatant::from_unit(&unit, bx, by, 7),
            );
            battle.c0.stamina = 30;
            battle.step(&walk, [Some(battle_input(0, 0, p, s, t, f)), None]);
            assert_eq!(battle.c0.act.cast, cast);
        }
    }
}
