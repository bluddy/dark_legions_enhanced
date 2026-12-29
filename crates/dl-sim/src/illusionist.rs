//! The Illusionist's battle handler (`combat_illusionist_update` `0x2D390`): a bolt and a
//! teleport. The bolt's flight and the computer's decisions are shared with the Wizard.

use crate::battle::{dir_delta, fighters_overlap, move_fighter};
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{cue, in_line, regen, steer, AiState, Controls};
use crate::wizard::{self, ShotKind, WIZARD};

/// Character type of the Illusionist.
pub const ILLUSIONIST: u16 = 1;

/// Frames a dying Illusionist takes to fall (`0x99D67`).
pub(crate) const DEATH_LENGTH: u8 = 14;
pub(crate) const IDLE_FRAME: u8 = 10;

/// Sheet frames of the cast by step (`0x99D56`).
const CAST_FRAMES: [u8; 13] = [10, 10, 11, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20];
/// The step that releases the bolt (`0x99D66`).
const RELEASE_STEP: u8 = 10;
const CAST_COST: i32 = 3;
const CAST_POWER: u8 = 1;
const WALK_FRAMES: [u8; 20] =
    [10, 10, 9, 9, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8];
const HALT_FRAME: u8 = 11;
/// A teleport costs this much, paid when it ends, and needs more than it (`0x999E0`).
const WARP_COST: i32 = 10;
/// The teleport's steps: where the fighter moves, and where it ends.
const WARP_JUMP: u8 = 15;
const WARP_END: u8 = 28;
/// Offsets tried in turn when teleporting (`0x987E2`, `0x987F2`), each from the last.
const JUMPS: [(i32, i32); 8] = [
    (30, 20), (-300, 180), (250, -200), (-75, -15), (-100, 80), (2, 125), (-45, -90), (200, 10),
];
/// The computer's cheapest attack, to its reckoning.
const CHEAP: i32 = 1;

/// The fade used both for teleporting and for dying (`0x99D68`).
fn fade_frame(step: u8) -> u8 {
    if step <= 14 {
        20 + step
    } else {
        48 - step
    }
}

pub(crate) fn death_frame(step: u8) -> u8 {
    fade_frame(step)
}

pub(crate) fn update(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
    input: Controls,
) -> bool {
    let mut started = false;
    if !input.primary && c.act.cast == 0 {
        if input.secondary || c.act.warp > 0 {
            warp(walk, c, foe);
        } else {
            walk_or_turn(walk, c, foe, input.dir);
        }
    } else {
        if c.act.cast == 0 && c.act.shot.is_none() {
            c.act.interrupted = false;
            if c.stamina > CAST_COST {
                c.stamina -= CAST_COST;
                c.act.power = CAST_POWER;
                c.act.cast = 1;
                c.act.step = 0;
                c.act.cues |= cue::CAST_BOLT;
                started = true;
            }
        }
        advance_cast(c, foe);
    }
    wizard::fly(c);
    started
}

fn advance_cast(c: &mut Combatant, foe: &Combatant) {
    if c.act.cast == 0 {
        c.act.frame = IDLE_FRAME;
        return;
    }
    c.act.step += 1;
    if c.act.interrupted {
        (c.act.cast, c.act.step, c.act.interrupted) = (0, 0, false);
    } else {
        if c.act.step == RELEASE_STEP && c.act.shot.is_none() {
            wizard::launch(c, ShotKind::Illusion);
            wizard::meet_at_hand(c, foe);
        }
        if c.act.step as usize >= CAST_FRAMES.len() {
            (c.act.cast, c.act.step) = (0, 0);
        }
    }
    c.act.frame = CAST_FRAMES[c.act.step as usize];
}

/// Fades out, jumps and fades back in.
fn warp(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant) {
    if c.stamina <= WARP_COST {
        return;
    }
    // `warp` is one past the step reached, so that 0 means none under way.
    let step = c.act.warp;
    if step == 0 {
        c.act.cues |= cue::WARP;
    }
    c.act.warp = step + 1;
    c.act.frame = fade_frame(step);
    if step == WARP_JUMP {
        if c.new_balance {
            jump_far(walk, c, foe);
        } else {
            jump(walk, c, foe);
        }
        c.act.cues |= cue::WARP;
    }
    if step == WARP_END {
        c.act.warp = 0;
        c.stamina -= WARP_COST;
    }
}

/// `combat_nudge_fighter_unblocked` (`0x32E60`): stays put if eight jumps all land badly.
fn jump(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant) {
    let from = (c.x, c.y);
    for _ in 0..8 {
        c.act.jump_spot = (c.act.jump_spot + 1) & 7;
        let (dx, dy) = JUMPS[c.act.jump_spot as usize];
        c.x += dx;
        c.y += dy;
        if !walk.is_fighter_blocked(c.char_type, c.center_x(), c.center_y())
            && !fighters_overlap(c, foe)
        {
            return;
        }
    }
    (c.x, c.y) = from;
}

/// The new balance's teleport (DD-7): to a free place far from both where it was and the foe.
fn jump_far(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant) {
    let from = (c.center_x(), c.center_y());
    let away = |(x, y): (i32, i32), (a, b): (i32, i32)| (x - a).pow(2) + (y - b).pow(2);
    let mut spot = c.clone();
    let places: Vec<((i32, i32), i32)> = (1..=9)
        .flat_map(|row| (1..=18).map(move |col| (col * 32 + 16, row * 32 + 16)))
        .filter_map(|(x, y)| {
            (spot.x, spot.y) = (x - spot.center_off_x, y - spot.center_off_y);
            let free = !walk.is_fighter_blocked(spot.char_type, x, y) && !fighters_overlap(&spot, foe);
            let score = away((x, y), from).min(away((x, y), (foe.center_x(), foe.center_y())));
            free.then_some(((spot.x, spot.y), score))
        })
        .collect();
    let best = places.iter().map(|&(_, score)| score).max().unwrap_or(0);
    // Any of the places nearly as far as the farthest, so that it is not always the same corner.
    let far: Vec<(i32, i32)> =
        places.iter().filter(|&&(_, score)| score >= best * 3 / 4).map(|&(at, _)| at).collect();
    c.act.jump_spot = (c.act.jump_spot + 1) & 7;
    if let Some(&at) = far.get(c.act.jump_spot as usize * far.len() / 8) {
        (c.x, c.y) = at;
    }
}

fn walk_or_turn(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant, dir: u8) {
    regen(c, if dir == 0 { 2 } else { 1 });
    if dir != 0 {
        c.act.wanted = dir;
    }
    if c.facing != c.act.wanted {
        // Turning takes a frame.
        c.act.frame = 1;
        c.facing = c.act.wanted;
        c.act.ai.hold = c.act.ai.hesitation();
    } else if dir != 0 {
        if c.act.frame == IDLE_FRAME {
            c.act.frame = 1;
        } else if c.act.frame < 9 {
            let (dx, dy) = dir_delta(dir, c.speed);
            c.act.ai.cooldown = 0;
            move_fighter(walk, c, foe, dx, dy);
        }
        c.act.step = if c.act.step > 18 { 4 } else { c.act.step + 1 };
        c.act.frame = WALK_FRAMES[c.act.step as usize];
    } else if c.act.stun == 0 {
        if (1..8).contains(&c.act.frame) {
            (c.act.frame, c.act.step) = (HALT_FRAME, 0);
        } else {
            c.act.step = c.act.step.wrapping_add(1);
        }
        if c.act.step == 0 && c.act.frame < 30 {
            c.act.frame = IDLE_FRAME;
        }
    }
}

/// Whether to teleport out of the way of a Wizard's freeze (`0x4E9E0`).
fn dodges(c: &Combatant, foe: &Combatant) -> bool {
    let freezing = foe.char_type == WIZARD
        && (foe.act.cast == 2 || foe.shots().any(|s| s.kind == ShotKind::Freeze));
    c.stamina > WARP_COST && freezing && in_line(foe, c)
}

pub(crate) fn computer_controls(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
) -> Controls {
    let mut input = Controls::default();
    wizard::decide(c, foe, CHEAP);
    c.act.ai.cooldown = c.act.ai.cooldown.saturating_sub(1);
    if c.act.ai.state == AiState::Attack && c.act.stun == 0 && c.act.ai.cooldown == 0 {
        input.primary = true;
    }
    input.secondary = dodges(c, foe);
    if c.act.stun == 0 && c.act.cast == 0 && !input.primary && !input.secondary {
        input.dir = match c.act.ai.state {
            AiState::Approach => wizard::approach(walk, c, foe),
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

    /// An Illusionist at the left facing east, and a second `gap` pixels to its right.
    fn duel(gap: i32) -> BattleState {
        let unit = new_unit(1, 1).unwrap();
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

    /// The hand strikes before the illusion leaves it, which then has nothing left to do.
    #[test]
    fn the_hand_strikes_one_who_stands_against_it() {
        let mut battle = duel(34);
        run(&mut battle, BOLT, 1);
        run(&mut battle, Controls::default(), 8);
        assert_eq!((battle.c0.act.frame, battle.c0.act.power), (17, 0));
        assert_eq!(battle.c1.hp, 200 - battle.c0.strength);
        run(&mut battle, Controls::default(), 1);
        assert_eq!(battle.c0.act.shot.map(|s| s.bursting), Some(true));
        run(&mut battle, Controls::default(), 30);
        assert_eq!(battle.c1.hp, 200 - battle.c0.strength);
    }

    #[test]
    fn an_illusion_cast_at_one_at_hand_lands() {
        for gap in [30, 60, 120] {
            let mut battle = duel(gap);
            run(&mut battle, BOLT, 1);
            run(&mut battle, Controls::default(), 40);
            assert!(battle.c1.hp < 200, "{gap} apart");
        }
    }

    #[test]
    fn with_the_new_balance_the_teleport_goes_far() {
        let mut battle = duel(60);
        battle.c0.new_balance = true;
        let apart = |a: (i32, i32), b: (i32, i32)| (a.0 - b.0).abs().max((a.1 - b.1).abs());
        for _ in 0..8 {
            battle.c0.stamina = 30;
            let from = (battle.c0.x, battle.c0.y);
            run(&mut battle, Controls { secondary: true, ..Default::default() }, 1);
            run(&mut battle, Controls::default(), WARP_END as usize + 2);
            let to = (battle.c0.x, battle.c0.y);
            assert!(apart(from, to) >= 150, "from {from:?} to {to:?}");
            assert!(apart((battle.c1.x, battle.c1.y), to) >= 150);
        }
    }

    const BOLT: Controls = Controls { dir: 0, primary: true, secondary: false, third: false, fourth: false };
    const WARP: Controls = Controls { dir: 0, primary: false, secondary: true, third: false, fourth: false };

    #[test]
    fn bolt_flies_and_hits() {
        let mut b = duel(200);
        run(&mut b, BOLT, 1);
        run(&mut b, Controls::default(), 30);
        assert_eq!(b.c1.hp, 200 - b.c0.strength);
    }

    #[test]
    fn one_press_teleports_and_is_paid_for_at_the_end() {
        let mut b = duel(200);
        let from = (b.c0.x, b.c0.y);
        run(&mut b, WARP, 1);
        run(&mut b, Controls::default(), 27);
        assert_eq!(b.c0.stamina, 30);
        assert_ne!((b.c0.x, b.c0.y), from);
        run(&mut b, Controls::default(), 1);
        assert_eq!((b.c0.stamina, b.c0.act.warp, b.c0.act.frame), (20, 0, 20));
    }

    #[test]
    fn computer_illusionist_closes_and_shoots() {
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
