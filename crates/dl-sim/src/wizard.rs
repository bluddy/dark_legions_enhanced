//! The Wizard's battle handler (`combat_wizard_update` `0x2DFA0`).

use crate::battle::move_fighter;
use crate::splash;
use crate::combat::{ArenaWalkability, Combatant};
use crate::art::HitArt;
use crate::fighter::{
    body_box, can_step, close, update_lead, cue, damage, frozen_frame, heading, hurt, in_line, overlaps, regen, steer, threatens,
    towards, AiState, Controls,
};
use crate::hit_tables::SPRITE_CENTERS;

/// Frames a dying Wizard takes to fall (`0x99E0F`).
pub(crate) const DEATH_LENGTH: u8 = 66;
/// Cheapest cast, which the computer keeps in reserve (`0x9A510`).
const CHEAP: i32 = 4;
/// The freeze's cost with the new balance on (DD-7).
const NEW_DEAR: i32 = 13;

/// The stamina the bolt and the freeze take.
fn costs(c: &Combatant) -> [i32; 2] {
    [COST[0], if c.new_balance { NEW_DEAR } else { COST[1] }]
}

/// Character type of the Wizard.
pub const WIZARD: u16 = 0;

/// Sheet frames of the two casts (`0x99DA5`, `0x99DB5`), indexed by animation step.
const CAST_FRAMES: [&[u8]; 2] = [
    &[1, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 1],
    &[1, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 24, 25, 26, 1],
];
/// Animation step at which each cast releases its shot (`0x99DCA`).
const RELEASE_STEP: [u8; 2] = [12, 14];
/// Stamina cost (`0x999CC`) and hit power (`0x999C3`) of each cast.
const COST: [i32; 2] = [4, 15];
const POWER: [u8; 2] = [6, 1];
const WALK_FRAMES: [u8; 16] = [1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8];
/// Frame shown when a walk stops.
const HALT_FRAME: u8 = 11;

/// Where each shot's sprite appears, from the caster's centre, per facing.
const BOLT_MUZZLE: [(i32, i32); 8] =
    [(12, -50), (45, -29), (50, 12), (28, 45), (-12, 50), (-45, 28), (-51, -12), (-30, -45)];
const FREEZE_MUZZLE: [(i32, i32); 8] =
    [(9, -70), (55, -42), (68, 9), (42, 55), (-10, 70), (-55, 42), (-69, -9), (-43, -55)];
const WATER_MUZZLE: [(i32, i32); 8] =
    [(-5, -60), (40, -50), (60, -5), (50, 40), (5, 60), (-40, 50), (-60, 5), (-48, -40)];
const FIRE_MUZZLE: [(i32, i32); 8] =
    [(0, -43), (30, -30), (43, 0), (30, 30), (-1, 43), (-29, 30), (-43, 0), (-35, -35)];
const KNIFE_MUZZLE: [(i32, i32); 8] =
    [(6, -39), (32, -23), (39, 6), (24, 32), (-6, 40), (-28, 20), (-40, -6), (-24, -34)];
/// The most strength that shortens a freeze or the beam's stun with the new balance on.
const STUN_STRENGTH_CAP: i32 = 6;
/// Places a shot is tried at in each frame of flight, close enough together that its box misses
/// nothing between them.
const SWEEP: i32 = 4;
const BEAM_MUZZLE: [(i32, i32); 8] =
    [(0, -3), (0, 0), (3, 0), (0, 0), (0, 3), (0, 0), (-3, 0), (0, 0)];
/// Shot boxes `[x, y, w, h]` per facing (`0x97A26`).
const BOLT_BOXES: [[i32; 4]; 8] = [
    [76, 77, 10, 10], [76, 76, 10, 10], [79, 74, 10, 10], [79, 76, 10, 10],
    [78, 77, 10, 10], [77, 80, 10, 10], [76, 78, 10, 10], [74, 75, 10, 10],
];
const ILLUSION_BOXES: [[i32; 4]; 8] = [
    [43, 41, 10, 10], [47, 40, 10, 10], [47, 43, 10, 10], [47, 45, 10, 10],
    [46, 46, 10, 10], [44, 46, 10, 10], [42, 45, 10, 10], [42, 44, 10, 10],
];
const FREEZE_BOXES: [[i32; 4]; 8] = [
    [73, 70, 10, 10], [80, 70, 10, 10], [80, 74, 10, 10], [85, 80, 10, 10],
    [82, 85, 10, 10], [75, 85, 10, 10], [75, 80, 10, 10], [70, 75, 10, 10],
];

const WATER_BOXES: [[i32; 4]; 8] = [
    [71, 70, 10, 15], [73, 71, 15, 15], [76, 72, 15, 10], [75, 73, 15, 15],
    [72, 76, 10, 15], [71, 74, 15, 15], [70, 72, 15, 10], [70, 71, 15, 15],
];

const FIRE_BOXES: [[i32; 4]; 8] = [
    [46, 46, 16, 16], [48, 46, 16, 16], [50, 46, 16, 16], [48, 47, 16, 16],
    [49, 48, 16, 16], [45, 48, 16, 16], [46, 49, 16, 16], [46, 47, 16, 16],
];

const KNIFE_BOXES: [[i32; 4]; 8] = [
    [38, 30, 10, 20], [42, 33, 10, 10], [38, 35, 20, 10], [43, 40, 10, 10],
    [39, 37, 10, 20], [34, 42, 10, 10], [29, 37, 20, 10], [32, 32, 10, 10],
];

const BEAM_BOXES: [[i32; 4]; 8] = [
    [50, 50, 10, 10], [56, 48, 10, 10], [54, 50, 10, 10], [56, 56, 10, 10],
    [54, 52, 10, 10], [49, 56, 10, 10], [50, 53, 10, 10], [48, 49, 10, 10],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotKind {
    Bolt,
    Freeze,
    /// The Illusionist's.
    Illusion,
    /// The Water Elemental's.
    Water,
    /// The Fire Elemental's.
    Fire,
    /// The Thief's.
    Knife,
    /// The Vampire's, which paralyses.
    Beam,
}

impl ShotKind {
    /// Pixels per frame on each axis (`0x9B0DE`).
    fn speed(self) -> i32 {
        match self {
            Self::Bolt => 15,
            Self::Freeze => 23,
            Self::Illusion => 17,
            Self::Water => 22,
            Self::Fire | Self::Knife => 18,
            Self::Beam => 20,
        }
    }

    /// First sprite frame, and the frame after which its explosion ends (`0x9B0E6`).
    fn frames(self) -> (u8, u8) {
        match self {
            Self::Bolt => (0, 11),
            Self::Freeze => (13, 28),
            Self::Illusion => (0, 6),
            Self::Water => (0, 5),
            Self::Fire => (0, 16),
            Self::Knife | Self::Beam => (0, 0),
        }
    }
}

/// The most shots let go that are followed. Stamina runs out well before.
pub const MOST_LOOSED: usize = 7;

/// With the new balance on, sets the shot in the air aside once its attack is over, so that the fighter
/// can fire again. It flies and lands as before.
pub(crate) fn loose(c: &mut Combatant) {
    let Some(shot) = c.act.shot.filter(|_| c.new_balance && c.act.cast == 0) else {
        return;
    };
    if let Some(free) = c.loosed.iter_mut().find(|s| s.is_none()) {
        *free = Some((shot, c.act.power));
        c.act.shot = None;
        c.act.power = 0;
    }
}

/// Runs `step` on each shot set aside as if it were the one in hand.
fn each_loosed(c: &mut Combatant, mut step: impl FnMut(&mut Combatant)) {
    for i in 0..MOST_LOOSED {
        let Some((shot, power)) = c.loosed[i] else { continue };
        let (held, held_power) = (c.act.shot.replace(shot), c.act.power);
        c.act.power = power;
        step(c);
        c.loosed[i] = c.act.shot.map(|shot| (shot, c.act.power));
        (c.act.shot, c.act.power) = (held, held_power);
    }
}

/// Moves the shots set aside.
pub(crate) fn fly_loosed(c: &mut Combatant) {
    each_loosed(c, fly);
}

/// A shot in flight or bursting. A Wizard has at most one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shot {
    pub kind: ShotKind,
    pub facing: u8,
    /// Centre of the shot's sprite.
    pub x: i32,
    pub y: i32,
    /// Sprite frame; advances only once the shot bursts.
    pub frame: u8,
    pub bursting: bool,
}

/// Runs the Wizard for one frame. Returns `true` when a cast starts.
pub(crate) fn update(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant, input: Controls) -> bool {
    let fire = input.primary || input.secondary;
    let mut started = false;

    if c.act.cast == 0 && (!fire || c.facing != c.act.wanted) {
        walk_or_turn(walk, c, foe, input.dir);
    } else {
        if c.act.shot.is_some() {
            regen(c, 2);
        } else if c.act.cast == 0 {
            let which = usize::from(!input.primary);
            if c.stamina > costs(c)[which] {
                c.stamina -= costs(c)[which];
                c.act.power = POWER[which];
                c.act.cast = which as u8 + 1;
                c.act.step = 0;
                c.act.interrupted = false;
                c.act.cues |= [cue::CAST_BOLT, cue::CAST_FREEZE][which];
                started = true;
            } else {
                regen(c, 2);
            }
        }
        advance_cast(c, foe);
    }

    fly(c);
    started
}

/// A shot's movement per frame.
fn flight(facing: u8, speed: i32) -> (i32, i32) {
    let x = match facing {
        2..=4 => speed,
        6..=8 => -speed,
        _ => 0,
    };
    let y = match facing {
        8 | 1 | 2 => -speed,
        4..=6 => speed,
        _ => 0,
    };
    (x, y)
}

/// Moves the shot on, or plays out its burst.
pub(crate) fn fly(c: &mut Combatant) {
    let Some(shot) = c.act.shot.as_mut() else {
        return;
    };
    if shot.bursting {
        let (first, last) = shot.kind.frames();
        // The knife is heard as it disappears, the rest as they start to burst.
        if shot.frame == first + u8::from(shot.kind == ShotKind::Knife) {
            c.act.cues |= match shot.kind {
                ShotKind::Freeze => cue::BURST_FREEZE,
                ShotKind::Beam => 0,
                _ => cue::BURST_BOLT,
            };
        }
        let done = shot.frame > last;
        shot.frame += 1;
        if done {
            c.act.shot = None;
        }
    } else {
        let (x, y) = flight(shot.facing, shot.kind.speed());
        shot.x += x;
        shot.y += y;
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
        c.act.ai.cooldown = 0;
    } else if dir != 0 {
        if c.act.frame == 1 {
            // The first frame of a walk only starts the animation.
        } else if c.act.frame < 9 {
            let (dx, dy) = crate::battle::dir_delta(dir, c.speed);
            c.act.ai.cooldown = 0;
            move_fighter(walk, c, foe, dx, dy);
        }
        c.act.step = if c.act.step > 12 { 6 } else { c.act.step + 1 };
        c.act.frame = WALK_FRAMES[c.act.step as usize];
    } else if c.act.stun == 0 {
        if (1..8).contains(&c.act.frame) {
            c.act.step = 0;
            c.act.frame = HALT_FRAME;
        } else {
            c.act.step = c.act.step.wrapping_add(1);
        }
        if c.act.step == 0 && c.act.frame != 1 && c.act.frame < 30 {
            c.act.frame = 1;
        }
    }
}

fn advance_cast(c: &mut Combatant, foe: &Combatant) {
    let Some(which) = (c.act.cast as usize).checked_sub(1) else {
        c.act.frame = 1;
        return;
    };
    c.act.step += 1;
    if c.act.interrupted {
        c.act.interrupted = false;
        c.act.cast = 0;
        c.act.step = 0;
        c.act.frame = 1;
        return;
    }
    if c.act.step == RELEASE_STEP[which] && c.act.shot.is_none() {
        launch(c, if which == 0 { ShotKind::Bolt } else { ShotKind::Freeze });
        // The staff has struck already: the shot bursts on the foe instead of starting beyond
        // them (BF-24).
        let at = (foe.center_x(), foe.center_y());
        if let Some(shot) = c.act.shot.as_mut().filter(|_| c.act.power == 0) {
            (shot.x, shot.y) = at;
            shot.bursting = true;
        }
    }
    let frames = CAST_FRAMES[which];
    if c.act.step as usize >= frames.len() {
        c.act.cast = 0;
        c.act.step = 0;
    }
    c.act.frame = frames[c.act.step as usize];
}

pub(crate) fn launch(c: &mut Combatant, kind: ShotKind) {
    let muzzle = muzzle(c, kind);
    c.act.shot = Some(Shot {
        kind,
        facing: c.facing,
        x: c.center_x() + muzzle.0,
        y: c.center_y() + muzzle.1,
        frame: kind.frames().0,
        // A ball whose power went into a blow up close is spent already.
        bursting: matches!(kind, ShotKind::Illusion | ShotKind::Water | ShotKind::Fire | ShotKind::Knife)
            && c.act.power == 0,
    });
}

/// Where a shot starts, from the middle of its caster.
fn muzzle(c: &Combatant, kind: ShotKind) -> (i32, i32) {
    let i = c.facing.clamp(1, 8) as usize - 1;
    match kind {
        ShotKind::Bolt => BOLT_MUZZLE[i],
        ShotKind::Freeze => FREEZE_MUZZLE[i],
        ShotKind::Water => WATER_MUZZLE[i],
        ShotKind::Fire => FIRE_MUZZLE[i],
        ShotKind::Knife => KNIFE_MUZZLE[i],
        ShotKind::Beam => BEAM_MUZZLE[i],
        // Three flights' worth ahead of the caster.
        ShotKind::Illusion => {
            let (x, y) = flight(c.facing, kind.speed());
            (3 * x, 3 * y)
        }
    }
}

/// Whether something stands in the way of a shot fired at `foe` now: it would burst on it before
/// getting as far as they are.
pub(crate) fn shot_blocked(walk: &ArenaWalkability, c: &Combatant, foe: &Combatant, kind: ShotKind) -> bool {
    let from = muzzle(c, kind);
    let (mut x, mut y) = (c.center_x() + from.0, c.center_y() + from.1);
    let (dx, dy) = flight(c.facing, kind.speed());
    // As in flight: move, see whether the foe is met, and only then whether a wall is.
    for _ in 0..80 {
        (x, y) = (x + dx, y + dy);
        if (foe.center_x() - x) * dx + (foe.center_y() - y) * dy <= 0 {
            return false;
        }
        if walk.is_projectile_blocked(x, y) {
            return true;
        }
    }
    false
}

/// An illusion appears well ahead of its caster. One whose foe is nearer than that, and in its
/// way, starts on them instead of beyond them (BF-29).
pub(crate) fn meet_at_hand(c: &mut Combatant, foe: &Combatant) {
    let from = (c.center_x(), c.center_y());
    let ct = (c.char_type as usize).min(14);
    let Some(shot) = c.act.shot.as_mut() else {
        return;
    };
    let [bx, by, w, h] = ILLUSION_BOXES[shot.facing.clamp(1, 8) as usize - 1];
    let (x, y) = flight(shot.facing, shot.kind.speed());
    // The flights short of where it appears.
    let met = (0..3).map(|k| (from.0 + k * x, from.1 + k * y)).find(|&(x, y)| {
        overlaps((x - SPRITE_CENTERS[ct] + bx, y - SPRITE_CENTERS[ct] + by, w, h), body_box(foe))
    });
    if let Some(at) = met {
        (shot.x, shot.y) = at;
    }
}

/// Lands the attacker's shots, or bursts them against a wall.
pub fn shots_hit(
    walk: &ArenaWalkability,
    art: Option<&HitArt>,
    attacker: &mut Combatant,
    victim: &mut Combatant,
) {
    each_loosed(attacker, |attacker| shot_hit(walk, art, attacker, victim));
    shot_hit(walk, art, attacker, victim);
}

fn shot_hit(
    walk: &ArenaWalkability,
    art: Option<&HitArt>,
    attacker: &mut Combatant,
    victim: &mut Combatant,
) {
    let Some(mut shot) = attacker.act.shot else {
        return;
    };
    let ct = (attacker.char_type as usize).min(14);
    let i = shot.facing.clamp(1, 8) as usize - 1;
    let [bx, by, w, h] = match shot.kind {
        ShotKind::Bolt => BOLT_BOXES[i],
        ShotKind::Freeze => FREEZE_BOXES[i],
        ShotKind::Illusion => ILLUSION_BOXES[i],
        ShotKind::Water => WATER_BOXES[i],
        ShotKind::Fire => FIRE_BOXES[i],
        ShotKind::Knife => KNIFE_BOXES[i],
        ShotKind::Beam => BEAM_BOXES[i],
    };
    let touches = |(x, y): (i32, i32)| {
        let area = (x - SPRITE_CENTERS[ct] + bx, y - SPRITE_CENTERS[ct] + by, w, h);
        match art {
            Some(art) => art.covers(victim, area),
            None => overlaps(area, body_box(victim)),
        }
    };
    // A shot in flight is tried all along the way it came this frame, nearest the caster first: the
    // faster ones leap further than they are wide, and passed by what was in their path (BF-34).
    let (dx, dy) = if shot.bursting { (0, 0) } else { flight(shot.facing, shot.kind.speed()) };
    let met = (0..=SWEEP)
        .rev()
        .map(|back| (shot.x - dx * back / SWEEP, shot.y - dy * back / SWEEP))
        .find(|&at| touches(at));
    if let Some(at) = met {
        (shot.x, shot.y) = at;
        // A fighter teleporting guards itself.
        let guarded = victim.act.warp > 0 && victim.facing == (attacker.facing + 3) % 8 + 1;
        if victim.is_illusion {
            victim.hp = 0;
        } else if guarded {
            // The shot bursts against the guard.
        } else if !matches!(shot.kind, ShotKind::Freeze | ShotKind::Beam) {
            damage(attacker, victim);
            if shot.kind == ShotKind::Knife {
                splash::start(attacker, splash::KNIFE, (victim.center_x(), victim.center_y()));
            } else if attacker.act.power != 0 {
                // A shot already spent hurts nobody, however long it goes on bursting.
                splash::start_extra(attacker, (victim.center_x(), victim.center_y()));
            }
        } else {
            hurt(victim);
            // With the new balance on, strength past a point no longer shortens it (DD-7).
            let strength = if attacker.new_balance { victim.strength.min(STUN_STRENGTH_CAP) } else { victim.strength };
            victim.act.stun = 10 * (12 - strength).max(0) as u16;
            // The beam leaves them as they are.
            if shot.kind == ShotKind::Freeze {
                victim.act.frame = frozen_frame(victim.char_type);
            }
        }
        victim.act.ai.cooldown = 0;
        attacker.act.power = 0;
        shot.bursting = true;
    } else if walk.is_projectile_blocked(shot.x, shot.y) {
        shot.bursting = true;
        attacker.act.ai.cooldown = 15;
    }
    attacker.act.shot = Some(shot);
}

/// `0x4DFE0`.
pub(crate) fn decide(c: &mut Combatant, foe: &Combatant, cheap: i32) {
    let brain = c.act.ai;
    c.act.ai.state = if brain.hold > 0 {
        c.act.ai.hold -= 1;
        AiState::Wait
    } else if in_line(c, foe) && matches!(brain.state, AiState::Approach | AiState::Attack) {
        c.act.ai.hold = brain.hesitation();
        if c.stamina > cheap {
            AiState::Attack
        } else {
            AiState::Retreat
        }
    // BF-25: the original goes on with just the price of an attack, which is not enough to make
    // one, and so turns to and fro.
    } else if c.stamina > cheap {
        AiState::Approach
    } else if !threatens(foe) || !in_line(foe, c) || brain.level == 0 {
        AiState::Wait
    } else {
        AiState::Retreat
    };
}

/// `0x4DC34`: closes in, stopping once facing the opponent along one of the eight lines.
pub(crate) fn approach(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant) -> u8 {
    update_lead(c);
    let (mut dx, mut dy) = towards(c, foe);
    let facing_foe = c.facing == heading(dx, dy);
    if foe.shots().next().is_some() && !close(c, foe) {
        dx += c.act.ai.lead.0;
        dy += c.act.ai.lead.1;
    }
    let off_line = dx.abs() > 5 && dy.abs() > 5 && (dx.abs() - dy.abs()).abs() > 5;
    if !off_line && facing_foe {
        return 0;
    }
    let first = heading(dx, dy).clamp(1, 8);
    (0..8)
        .map(|turn| (first - 1 + turn) % 8 + 1)
        .find(|&dir| can_step(walk, c, foe, dir))
        .unwrap_or(0)
}

/// The controls the computer holds this frame.
pub(crate) fn computer_controls(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant) -> Controls {
    let mut input = Controls::default();
    decide(c, foe, CHEAP);
    c.act.ai.cooldown = c.act.ai.cooldown.saturating_sub(1);
    if c.act.stun > 0 {
        return input;
    }
    if c.act.ai.state == AiState::Attack && c.act.ai.cooldown == 0 {
        input.primary = c.stamina <= costs(c)[1];
        input.secondary = !input.primary;
    }
    let busy = c.act.cast != 0;
    let turning = c.facing != c.act.wanted;
    if !busy && (turning || !(input.primary || input.secondary)) {
        input.dir = match c.act.ai.state {
            AiState::Approach => approach(walk, c, foe),
            AiState::Retreat => steer(walk, c, foe, true),
            _ => 0,
        };
    }
    input
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fighter::{computer_controls, contact_hit, update};
    use crate::battle::BATTLE_START;
    use crate::placement::new_unit;
    use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};

    fn open_floor() -> ArenaWalkability {
        ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] })
    }

    /// A Wizard at the left facing east, and a target `gap` pixels to its right.
    fn duel(gap: i32) -> (Combatant, Combatant) {
        let wizard = new_unit(0, 0).unwrap();
        let orc = new_unit(3, 3).unwrap();
        let mut c = Combatant::from_unit(&wizard, BATTLE_START[0].0, BATTLE_START[0].1, 3);
        let foe = Combatant::from_unit(&orc, c.x + gap, c.y, 7);
        c.stamina = 30;
        (c, foe)
    }

    fn fight(c: &mut Combatant, foe: &mut Combatant, input: Controls, frames: usize) {
        let walk = open_floor();
        for _ in 0..frames {
            update(&walk, c, foe, input);
            contact_hit(None, c, foe);
            shots_hit(&walk, None, c, foe);
        }
    }

    const BOLT: Controls = Controls { dir: 0, primary: true, secondary: false, third: false, fourth: false };

    /// The computer aims off a foe whose shot is in the air, unless they are close (`0x4DC34`),
    /// which of those that shoot only the Fire Elemental ever thinks they are.
    #[test]
    fn the_computer_aims_off_a_shooting_foe_only_from_afar() {
        for (gap, stays) in [(250, false), (45, true)] {
            let (mut c, mut foe) = duel(gap);
            c.char_type = crate::fire::FIRE;
            (c.facing, c.act.ai.lead) = (3, (40, 40));
            (c.x, foe.x) = (300, 300 + gap);
            assert_eq!(approach(&open_floor(), &mut c, &foe), 0);
            launch(&mut foe, ShotKind::Bolt);
            assert_eq!(approach(&open_floor(), &mut c, &foe) == 0, stays, "{gap} apart");
        }
    }

    /// BF-24: facing east with the foe at hand, where the shot would start beyond them.
    #[test]
    fn a_shot_after_the_staff_has_struck_bursts_on_the_foe() {
        for primary in [true, false] {
            let (mut c, mut foe) = duel(40);
            let life = foe.hp;
            let input = Controls { primary, secondary: !primary, ..BOLT };
            let mut burst = None;
            for _ in 0..40 {
                fight(&mut c, &mut foe, input, 1);
                if let Some(shot) = c.act.shot {
                    assert!(shot.bursting, "it flew on");
                    burst = Some((shot.x, shot.y));
                }
                if burst.is_some() {
                    break;
                }
            }
            assert_eq!(burst, Some((foe.center_x(), foe.center_y())));
            assert!(foe.hp < life);
            assert_eq!(foe.act.stun > 0, !primary, "the freeze spell takes hold as well");
            fight(&mut c, &mut foe, Controls::default(), 40);
            assert!(c.act.shot.is_none());
        }
    }

    #[test]
    fn with_new_balance_on_the_next_bolt_does_not_wait_for_the_last() {
        for new_balance in [false, true] {
            let (mut c, mut foe) = duel(2000);
            c.new_balance = new_balance;
            let walk = open_floor();
            let mut most = 0;
            for _ in 0..30 {
                update(&walk, &mut c, &mut foe, Controls::default());
                loose(&mut c);
                fly_loosed(&mut c);
                update(&walk, &mut c, &mut foe, BOLT);
                shots_hit(&walk, None, &mut c, &mut foe);
                most = most.max(c.shots().count());
            }
            assert_eq!(most > 1, new_balance, "{most} in the air");
        }
    }

    #[test]
    fn a_shot_set_aside_keeps_its_own_power() {
        let (mut c, mut foe) = duel(200);
        c.new_balance = true;
        launch(&mut c, ShotKind::Bolt);
        c.act.power = 9;
        loose(&mut c);
        assert_eq!((c.act.shot, c.act.power), (None, 0));
        let (walk, life) = (open_floor(), foe.hp);
        for _ in 0..30 {
            fly_loosed(&mut c);
            shots_hit(&walk, None, &mut c, &mut foe);
        }
        assert!(foe.hp < life);
        assert_eq!(c.shots().count(), 0);
    }

    /// BF-25.
    #[test]
    fn a_computer_wizard_with_just_the_price_of_a_bolt_does_not_turn_to_and_fro() {
        let walk = open_floor();
        let (mut c, mut foe) = duel(200);
        (c.stamina, c.stamina_regen_delay, c.act.ai.level) = (CHEAP, 99, 2);
        let mut facings = vec![];
        for _ in 0..40 {
            let input = computer_controls(&walk, &mut c, &foe);
            update(&walk, &mut c, &mut foe, input);
            facings.push(c.facing);
        }
        let turns = facings.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(turns <= 2, "{facings:?}");
    }

    #[test]
    fn a_bolt_that_hurts_leaves_blood_to_show() {
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        let fighter = |ct| crate::placement::new_unit(ct, ct).unwrap();
        let mut a = Combatant::from_unit(&fighter(0), 64, 96, 3);
        let b = Combatant::from_unit(&fighter(3), 264, 96, 7);
        launch(&mut a, ShotKind::Bolt);
        a.act.power = 9;
        let mut b = b;
        let life = b.hp;
        for _ in 0..30 {
            fly(&mut a);
            shots_hit(&walk, None, &mut a, &mut b);
        }
        assert!(b.hp < life);
        assert!(a.act.splash.is_some_and(|s| s.extra));
    }

    #[test]
    fn bolt_leaves_on_its_frame_and_damages_on_arrival() {
        let (mut c, mut foe) = duel(300);
        let full = foe.hp;
        fight(&mut c, &mut foe, BOLT, 11);
        assert!(c.act.shot.is_none());
        assert_eq!(c.stamina, 26);
        fight(&mut c, &mut foe, BOLT, 1);
        assert!(c.act.shot.is_some());
        fight(&mut c, &mut foe, Controls::default(), 40);
        assert_eq!(foe.hp, (full - 6 * c.strength).max(0));
        assert!(c.act.shot.is_none());
    }

    #[test]
    fn staff_strike_up_close_spends_the_casts_power() {
        let (mut c, mut foe) = duel(34);
        foe.hp = 100;
        fight(&mut c, &mut foe, BOLT, 40);
        // One hit per cast, not one from the staff and another from the bolt.
        let casts = (30 - c.stamina + 3) / 4;
        assert!(100 - foe.hp <= casts * 6 * c.strength);
        assert!(foe.hp < 100);
    }

    /// BF-34: on a diagonal the freeze goes 32 pixels a frame, with a box of 10.
    #[test]
    fn a_fast_shot_does_not_leap_past_what_is_in_its_way() {
        let walk = open_floor();
        // The same distance off the line, however far along it.
        let met: Vec<bool> = (110..180)
            .map(|along| {
                let (mut c, _) = duel(0);
                (c.x, c.y, c.facing) = (60, 60, 4);
                let mut foe = c.clone();
                (foe.x, foe.y, foe.facing) = (c.x + along + 6, c.y + along - 6, 8);
                launch(&mut c, ShotKind::Freeze);
                for _ in 0..12 {
                    fly(&mut c);
                    shots_hit(&walk, None, &mut c, &mut foe);
                }
                foe.act.stun > 0
            })
            .collect();
        assert!(met.iter().all(|&m| m), "{met:?}");
    }

    #[test]
    fn freeze_stuns_instead_of_damaging() {
        let (mut c, mut foe) = duel(300);
        let full = foe.hp;
        let freeze = Controls { dir: 0, primary: false, secondary: true, third: false, fourth: false };
        fight(&mut c, &mut foe, freeze, 14);
        fight(&mut c, &mut foe, Controls::default(), 20);
        assert_eq!(foe.hp, full);
        assert!(foe.act.stun > 0);
    }

    #[test]
    fn turning_takes_a_frame_before_walking() {
        let (mut c, mut foe) = duel(300);
        let start = (c.x, c.y);
        let south = Controls { dir: 5, ..Controls::default() };
        fight(&mut c, &mut foe, south, 1);
        assert_eq!((c.facing, (c.x, c.y)), (5, start));
        fight(&mut c, &mut foe, south, 4);
        assert!(c.y > start.1);
    }

    #[test]
    fn death_plays_out_before_the_battle_ends() {
        let (c, foe) = duel(300);
        let mut battle = crate::battle::BattleState::new(c, foe);
        battle.c0.hp = 0;
        let walk = open_floor();
        for _ in 0..66 {
            battle.step(&walk, [Some(0), None]);
            assert!(!battle.is_over());
        }
        battle.step(&walk, [Some(0), None]);
        assert!(battle.is_over());
        assert_eq!(battle.c0.act.frame, 62);
    }

    #[test]
    fn staff_strike_cancels_the_victims_cast() {
        let (mut a, _) = duel(0);
        let mut b = a.clone();
        b.x += 34;
        b.facing = 7;
        fight(&mut b, &mut a.clone(), BOLT, 2);
        assert_eq!(b.act.cast, 1);
        a.act.frame = 22;
        a.act.power = 6;
        contact_hit(None, &mut a, &mut b);
        fight(&mut b, &mut a, Controls::default(), 1);
        assert_eq!(b.act.cast, 0);
    }

    #[test]
    fn computer_wizard_lines_up_and_attacks() {
        let (c, foe) = duel(300);
        let mut battle = crate::battle::BattleState::new(c, foe);
        battle.c0.y += 90;
        let walk = open_floor();
        let full = battle.c1.hp;
        for _ in 0..300 {
            let input = computer_controls(&walk, &mut battle.c0, &battle.c1);
            battle.begin_tick(&walk, [None, None]);
            battle.control(&walk, 0, input);
            battle.end_tick(&walk);
        }
        assert!(battle.c1.hp < full || battle.c1.act.stun > 0);
    }

    #[test]
    fn with_the_new_balance_strength_shortens_the_freeze_only_so_far() {
        use crate::battle::BattleState;
        use crate::placement::new_unit;
        use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        for (new_balance, expected) in [(false, 20), (true, 60)] {
            let a = Combatant::from_unit(&new_unit(0, 0).unwrap(), 150, 160, 3);
            let b = Combatant::from_unit(&new_unit(14, 14).unwrap(), 400, 160, 7);
            let mut battle = BattleState::new(a, b).with_new_balance(new_balance);
            battle.c1.strength = 10;
            let longest = (0..60).map(|_| {
                let input = Controls { secondary: true, ..Controls::default() };
                battle.control(&walk, 0, input);
                battle.end_tick(&walk);
                battle.c1.act.stun
            });
            assert_eq!(longest.max().unwrap(), expected - 1);
        }
    }
}
