//! Attacks changed for the sake of trying out balance (the debug fight). Nothing here is used
//! unless a fighter has been given a [`Tune`].

use crate::art::HitArt;
use crate::combat::{ArenaWalkability, Combatant};
use crate::fighter::{contact_hit, Controls};
use crate::wizard;

/// An attack as it is without tuning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    pub name: &'static str,
    /// The first button, the second.
    pub buttons: (bool, bool),
    /// `None` if it is not paid on starting, and so is not tuned here.
    pub cost: Option<u8>,
    pub power: Option<u8>,
    /// Frames from the press to the first effect on a foe at hand. Before this it winds up.
    pub lands: u8,
    /// A blow never stops it anyway.
    pub firm: bool,
    /// Cost and power count for each round it is held, not once on starting.
    pub rounds: bool,
    /// What the game makes of it: [`Spec::unchanged`]. Cost and power above are the handler's.
    house: Tune,
}

/// Changes to one attack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tune {
    pub cost: u8,
    pub power: u8,
    /// How long it takes to land, and to be over after that, in hundredths of the usual.
    pub windup: u16,
    pub recovery: u16,
    /// A blow does not stop it.
    pub firm: bool,
}

impl Spec {
    /// The attack as the game has it: the changes that change nothing.
    pub fn unchanged(&self) -> Tune {
        self.house
    }
}

const fn as_usual(cost: u8, power: u8) -> Tune {
    Tune { cost, power, windup: 100, recovery: 100, firm: false }
}

const FIRST: (bool, bool) = (true, false);
const SECOND: (bool, bool) = (false, true);
const BOTH: (bool, bool) = (true, true);

const fn a(name: &'static str, buttons: (bool, bool), cost: u8, power: u8, lands: u8) -> Spec {
    let house = as_usual(cost, power);
    Spec { name, buttons, cost: Some(cost), power: Some(power), lands, firm: false, rounds: false, house }
}

/// What the new balance settled on beyond costs (DD-7), as tried out in the debug fight: the
/// attack's place, its power where that differs from the handler's, the percentages of its
/// wind-up and recovery, and whether a blow leaves it be.
fn settled(char_type: u16) -> &'static [(usize, Option<u8>, u16, u16, bool)] {
    match char_type {
        // The Illusionist's bolt and teleport.
        1 => &[(0, Some(4), 100, 100, false), (1, None, 75, 75, false)],
        // The Conjurer's greater attack.
        2 => &[(2, Some(7), 100, 100, true)],
        // The Seer's swing.
        7 => &[(0, Some(4), 100, 100, false)],
        // The Templar's swing and Destroy.
        8 => &[(0, None, 50, 100, false), (1, Some(8), 50, 100, true)],
        // The Thief's knife.
        11 => &[(0, None, 50, 100, false)],
        // The Wraith's.
        13 => &[(0, None, 75, 75, false), (1, None, 100, 75, false)],
        _ => &[],
    }
}

/// A character's attacks.
pub fn specs(char_type: u16, new_balance: bool) -> Vec<Spec> {
    let mut specs = handled(char_type, new_balance);
    // Costs are the handlers' own.
    for spec in &mut specs {
        spec.house = as_usual(spec.cost.unwrap_or(0), spec.power.unwrap_or(0));
    }
    let changes = if new_balance { settled(char_type) } else { &[] };
    for &(attack, power, windup, recovery, firm) in changes {
        let house = &mut specs[attack].house;
        *house = Tune { power: power.unwrap_or(house.power), windup, recovery, firm, ..*house };
    }
    specs
}

/// A character's attacks as the handlers know them.
fn handled(char_type: u16, new_balance: bool) -> Vec<Spec> {
    let firm = |spec: Spec| Spec { firm: true, ..spec };
    match char_type {
        0 => vec![a("BOLT", FIRST, 4, 6, 10), a("FREEZE", SECOND, if new_balance { 13 } else { 15 }, 1, 13)],
        1 => vec![
            a("BOLT", FIRST, 3, 1, 10),
            firm(Spec { cost: None, power: None, ..a("TELEPORT", SECOND, 0, 0, 15) }),
        ],
        2 => vec![a("MIDDLE", FIRST, 8, 3, 11), a("LESSER", SECOND, 2, 2, 11), a("GREATER", BOTH, 16, 5, 11)],
        3 => vec![a("THRUST", FIRST, 1, 1, 9), a("SWING", SECOND, 2, 2, 8), a("CHARGE", BOTH, 8, 6, 7)],
        4 => vec![a("THRUST", FIRST, 3, 3, 7), a("SWING", SECOND, 2, 2, 7), a("SPIN", BOTH, 20, 7, 12)],
        5 => vec![a("FIRST CLAW", FIRST, 1, 1, 8), a("SECOND CLAW", SECOND, 2, 2, 7), a("BOTH CLAWS", BOTH, 3, 3, 9)],
        6 => vec![a("LIGHT", FIRST, 2, 2, 7), a("HEAVY", SECOND, 4, 4, 9), a("OVERHEAD", BOTH, 6, 6, 11)],
        7 => vec![
            a("SWING", FIRST, 1, if new_balance { 2 } else { 1 }, if new_balance { 5 } else { 8 }),
            Spec { power: None, ..a("BLINDING", SECOND, if new_balance { 10 } else { 20 }, 0, 5) },
        ],
        8 => vec![a("SWING", FIRST, 5, 2, 10), a("DESTROY", SECOND, 20, 5, 9)],
        9 => vec![a("BALL", FIRST, 4, 2, 7), a("WAVE", SECOND, 12, 4, 8)],
        10 => vec![a("FIRE BALL", FIRST, 6, 3, 6), firm(a("NOVA", SECOND, 12, 5, 12))],
        11 => vec![
            a("KNIFE", FIRST, 3, 2, 12),
            if new_balance { a("STAB", SECOND, 6, 6, 4) } else { a("SOMERSAULT", SECOND, 6, 10, 20) },
            Spec { power: None, firm: new_balance, ..a("BACK FLIP", BOTH, 5, 0, 3) },
        ],
        12 => vec![
            Spec { power: None, ..a("BEAM", FIRST, if new_balance { 12 } else { 5 }, 0, 1) },
            firm(Spec { rounds: true, ..if new_balance { a("TONGUE", SECOND, 2, 5, 26) } else { a("TONGUE", SECOND, 4, 10, 26) } }),
        ],
        13 => vec![a("ONE HAND", FIRST, 3, 3, 5), a("BOTH HANDS", SECOND, 12, 3, 8)],
        14 => vec![firm(a("SWING", FIRST, 6, 2, 4)), firm(a("BREATH", SECOND, if new_balance { 12 } else { 9 }, 3, 10))],
        _ => Vec::new(),
    }
}

/// Frames a fighter standing still takes to get moving, without tuning.
pub fn usual_walk_start(char_type: u16, new_balance: bool) -> u8 {
    const USUAL: [u8; 15] = [2, 4, 4, 2, 4, 6, 4, 7, 8, 6, 0, 6, 0, 5, 2];
    settled_walk_start(char_type, new_balance)
        .unwrap_or_else(|| USUAL.get(usize::from(char_type)).copied().unwrap_or(0))
}

/// The wind-ups of walking the new balance shortens: the Seer's, the Templar's and the Thief's.
fn settled_walk_start(char_type: u16, new_balance: bool) -> Option<u8> {
    match char_type {
        7 => Some(2),
        8 | 11 => Some(4),
        _ => None,
    }
    .filter(|_| new_balance)
}

/// Runs a walking fighter's handler for one tick. To set off later than usual it stands a while
/// first, and to set off sooner it goes through the start of its walk several frames at once.
fn walk(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &mut Combatant,
    input: Controls,
    handler: Handler,
    wanted: u8,
) -> bool {
    // What the handler itself takes.
    let usual = usual_walk_start(c.char_type, false);
    let before = c.act.walked;
    c.act.walked = before.saturating_add(1);
    if before < wanted.saturating_sub(usual) {
        // It stands as it was, not going on through its idle pictures, which some walks start from.
        let pose = (c.act.step, c.act.frame);
        handler(walk, c, foe, Controls::default());
        (c.act.step, c.act.frame) = pose;
        return false;
    }
    if before == 0 {
        for _ in wanted..usual {
            // Only the animation goes on: no ground, stamina or flight is had from it.
            let kept = (c.x, c.y, c.stamina, c.act.stamina_wait, c.act.shot);
            handler(walk, c, foe, input);
            (c.x, c.y, c.stamina, c.act.stamina_wait, c.act.shot) = kept;
        }
    }
    handler(walk, c, foe, input)
}

/// The attack under way, as far as tuning goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Course {
    /// Which of [`specs`], counted from 1; `0` for none.
    attack: u8,
    /// Frames of its animation gone by, and the part of one still owing.
    elapsed: u16,
    owing: u16,
}

pub(crate) type Handler = fn(&ArenaWalkability, &mut Combatant, &mut Combatant, Controls) -> bool;

fn busy(c: &Combatant) -> bool {
    c.act.cast != 0 || c.act.warp != 0
}

/// Runs a fighter's handler for one tick, which for a tuned walk or attack may be none, one or several
/// frames of its animation.
pub(crate) fn drive(
    walk: &ArenaWalkability,
    art: Option<&HitArt>,
    c: &mut Combatant,
    foe: &mut Combatant,
    input: Controls,
    handler: Handler,
) -> bool {
    let walking = input.dir != 0 && !(input.primary || input.secondary) && !busy(c);
    match c.walk_start.or(settled_walk_start(c.char_type, c.new_balance)) {
        Some(wanted) if walking => return self::walk(walk, c, foe, input, handler, wanted),
        _ => c.act.walked = 0,
    }
    if c.tune == [None; 3] && !(c.new_balance && !settled(c.char_type).is_empty()) {
        return handler(walk, c, foe, input);
    }
    let specs = specs(c.char_type, c.new_balance);
    if c.act.course.attack == 0 {
        let buttons = (input.primary, input.secondary);
        let Some(i) = specs.iter().position(|s| s.buttons == buttons).filter(|_| !busy(c)) else {
            return handler(walk, c, foe, input);
        };
        let spec = specs[i];
        let tune = c.tune[i].unwrap_or_else(|| spec.unchanged());
        // The handler knows only the usual price, so what it sees is shifted by the difference.
        let shift = spec.cost.filter(|_| !spec.rounds).map_or(0, |usual| i32::from(usual) - i32::from(tune.cost));
        c.stamina += shift;
        let started = handler(walk, c, foe, input);
        if !(started || busy(c)) {
            c.stamina = (c.stamina - shift).max(0);
            return false;
        }
        if let Some(usual) = spec.power.filter(|&p| p > 0 && !spec.rounds) {
            c.act.power = (u16::from(c.act.power) * u16::from(tune.power) / u16::from(usual)) as u8;
        }
        c.act.course = Course { attack: i as u8 + 1, elapsed: 1, owing: 0 };
        return started;
    }
    let i = c.act.course.attack as usize - 1;
    let spec = specs[i.min(specs.len() - 1)];
    let tune = c.tune[i].unwrap_or_else(|| spec.unchanged());
    let slowness = match c.act.course.elapsed < u16::from(spec.lands) {
        true => tune.windup,
        // The rounds of a held attack keep their pace (the tongue's draining frames).
        false if spec.rounds && (14..=21).contains(&c.act.frame) => 100,
        false => tune.recovery,
    };
    c.act.course.owing += (10_000 / slowness.max(1)).min(400);
    let mut frames = 0;
    let mut started = false;
    while c.act.course.owing >= 100 && busy(c) {
        c.act.course.owing -= 100;
        c.act.course.elapsed += 1;
        if tune.firm {
            c.act.interrupted = false;
        }
        // A blow on a frame that would be passed over still lands.
        if frames > 0 {
            contact_hit(art, c, foe);
        }
        // A shot in the air flies once a tick, however many frames go by.
        let flown = c.act.shot.filter(|_| frames > 0);
        started |= handler(walk, c, foe, input);
        if flown.is_some() {
            c.act.shot = flown;
        }
        frames += 1;
    }
    if frames == 0 {
        if tune.firm {
            c.act.interrupted = false;
        }
        wizard::fly(c);
    }
    if !busy(c) {
        c.act.course = Course::default();
    }
    started
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::BattleState;
    use crate::placement::new_unit;
    use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};

    fn duel(ct: u8, new_balance: bool) -> (BattleState, ArenaWalkability) {
        // Far enough off for the Orc to charge.
        let a = Combatant::from_unit(&new_unit(ct, ct).unwrap(), 150, 150, 3);
        let b = Combatant::from_unit(&new_unit(3, 3).unwrap(), 400, 150, 7);
        let mut battle = BattleState::new(a, b).with_new_balance(new_balance);
        (battle.c0.stamina, battle.c0.max_stamina) = (100, 100);
        (battle, ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] }))
    }

    fn press(fight: &mut (BattleState, ArenaWalkability), (primary, secondary): (bool, bool)) {
        fight.0.control(&fight.1, 0, Controls { primary, secondary, ..Controls::default() });
    }

    /// Frames until the attack is over, counting the one that starts it.
    fn length(fight: &mut (BattleState, ArenaWalkability), buttons: (bool, bool)) -> usize {
        press(fight, buttons);
        let mut frames = 1;
        while busy(&fight.0.c0) && frames < 200 {
            press(fight, (false, false));
            frames += 1;
        }
        frames
    }

    #[test]
    fn the_table_matches_what_the_handlers_charge() {
        for new_balance in [false, true] {
            for ct in 0..15u8 {
                for spec in specs(ct.into(), new_balance).into_iter().filter(|s| !s.rounds) {
                    let mut fight = duel(ct, new_balance);
                    press(&mut fight, spec.buttons);
                    if let Some(cost) = spec.cost {
                        assert_eq!(100 - fight.0.c0.stamina, i32::from(cost), "{ct} {}", spec.name);
                    }
                    if spec.power.is_some() {
                        let power = spec.unchanged().power;
                        assert_eq!(fight.0.c0.act.power, power, "{ct} {}", spec.name);
                    }
                }
            }
        }
    }

    #[test]
    fn a_tuned_attack_costs_hits_and_lasts_as_told() {
        let mut fight = duel(3, false);
        let usual = length(&mut fight, SECOND);
        for (percent, expected) in [(200, 2 * usual - 1), (50, usual / 2 + 1)] {
            let mut fight = duel(3, false);
            fight.0.c0.tune[1] = Some(Tune { cost: 9, power: 7, windup: percent, recovery: percent, firm: false });
            press(&mut fight, SECOND);
            assert_eq!((fight.0.c0.stamina, fight.0.c0.act.power), (91, 7));
            let mut fight = duel(3, false);
            fight.0.c0.tune[1] = Some(Tune { cost: 9, power: 7, windup: percent, recovery: percent, firm: false });
            let took = length(&mut fight, SECOND);
            assert!(took.abs_diff(expected) <= 1, "{percent}: {took} for {usual}");
        }
    }

    /// Frames before it first moves and keeps moving.
    fn set_off(ct: u8, walk_start: Option<u8>) -> usize {
        let (mut battle, walk) = duel(ct, false);
        battle.c0.walk_start = walk_start;
        let moved: Vec<bool> = (0..40)
            .map(|_| {
                let x = battle.c0.x;
                battle.control(&walk, 0, Controls { dir: 3, ..Controls::default() });
                battle.c0.x != x
            })
            .collect();
        moved.windows(3).position(|w| w == [true; 3]).unwrap()
    }

    #[test]
    fn a_tuned_walk_sets_off_when_told() {
        for ct in 0..15u8 {
            let usual = usual_walk_start(ct.into(), false);
            assert_eq!(set_off(ct, None), usize::from(usual), "{ct}");
            for wanted in [0, usual / 2, usual, usual + 5] {
                assert_eq!(set_off(ct, Some(wanted)), usize::from(wanted), "{ct} {wanted}");
            }
        }
    }

    #[test]
    fn what_the_new_balance_settled_on_is_played_without_tuning() {
        // The Templar's swing winds up in half the time, and the Seer sets off in 2 frames.
        let [usual, new] = [false, true].map(|on| length(&mut duel(8, on), FIRST));
        assert!(new < usual, "{new} {usual}");
        let (mut battle, walk) = duel(7, true);
        let x = battle.c0.x;
        let still = (0..20).take_while(|_| {
            battle.control(&walk, 0, Controls { dir: 3, ..Controls::default() });
            battle.c0.x == x
        });
        assert_eq!(still.count(), 2);
    }

    #[test]
    fn a_firm_attack_is_not_stopped() {
        for firm in [false, true] {
            let mut fight = duel(3, false);
            fight.0.c0.tune[1] = Some(Tune { firm, ..specs(3, false)[1].unchanged() });
            press(&mut fight, SECOND);
            fight.0.c0.act.interrupted = true;
            press(&mut fight, (false, false));
            assert_eq!(busy(&fight.0.c0), firm);
        }
    }
}
