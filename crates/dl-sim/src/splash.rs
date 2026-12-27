//! The blood a blow draws. Only for show, but kept with the fight so that it replays exactly.
//!
//! The original keeps one splash per victim and lets the attacker's handler run it
//! (`0x2C680` and the other handlers that strike). Here it belongs to the attacker.

use crate::combat::Combatant;
use crate::berserker::BERSERKER;
use crate::conjurer::CONJURER;
use crate::demon::DEMON;
use crate::fighter::angle;
use crate::orc::ORC;
use crate::phantom::PHANTOM;
use crate::seer::SEER;
use crate::templar::TEMPLAR;
use crate::troll::TROLL;

/// First picture of each splash on the `BLD*` sheets (`0x99B28`), and how many show (`0x99BA6`).
/// The first picture of every splash on the sheets is never used.
const SPLASHES: [(u8, u8); 9] = [
    (1, 8),
    (10, 12),
    (23, 10),
    (34, 10),
    (45, 9),
    (55, 10),
    (66, 8),
    (75, 12),
    (88, 10),
];

/// A Thief's knife (`0x99BCB`), its stab (`0x99BCA`), an Orc's charge (`0x99BC1`) and a
/// Vampire's drain (`0x320BC`).
pub(crate) const KNIFE: u8 = 3;
pub(crate) const STAB: u8 = 5;
pub(crate) const CHARGE: u8 = 5;
pub(crate) const DRAIN: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Splash {
    kind: u8,
    step: u8,
    /// Not in the original: the blood of a shot, shown only if asked for.
    pub extra: bool,
    /// Degrees clockwise from north.
    pub angle: u16,
    /// Where on the arena.
    pub x: i32,
    pub y: i32,
}

impl Splash {
    /// Picture on the victim's `BLD*` sheet, `0`-based.
    pub fn frame(&self) -> usize {
        (SPLASHES[self.kind as usize].0 + self.step) as usize
    }
}

/// The splash each attack draws (`0x99BAE` onwards), by attack number.
fn of_attack(char_type: u16, attack: u8) -> Option<u8> {
    let kinds: &[u8] = match char_type {
        BERSERKER => &[7, 1, 4, 2],
        PHANTOM => &[7, 1, 4, 6],
        // The last is the unused swing on attack 5, which has none of its own.
        CONJURER => &[7, 1, 4, 0, 7],
        DEMON => &[7, 1],
        ORC => &[6, 0, 4, 5, 5],
        TROLL => &[8, 2, 5],
        SEER => &[6, 0],
        TEMPLAR => &[6, 0, 5],
        _ => &[],
    };
    kinds.get((attack as usize).checked_sub(1)?).copied()
}

pub(crate) fn start(attacker: &mut Combatant, kind: u8, (x, y): (i32, i32)) {
    attacker.act.splash = Some(Splash { kind, step: 0, extra: false, angle: angle(attacker), x, y });
}

/// Blood where a shot lands, for those who ask to see it. The original draws the knife's only, which is too small to see
/// under a burst, so this is the stab's.
pub(crate) fn start_extra(attacker: &mut Combatant, at: (i32, i32)) {
    start(attacker, STAB, at);
    if let Some(splash) = &mut attacker.act.splash {
        splash.extra = true;
    }
}

/// Runs the splash on, and starts one for a blow that has landed. An attack that outlasts its
/// splash draws another.
pub(crate) fn update(c: &mut Combatant) {
    if let Some(splash) = &mut c.act.splash {
        splash.step += 1;
        if splash.step >= SPLASHES[splash.kind as usize].1 {
            c.act.splash = None;
        }
    }
    if let (Some(at), None, true) = (c.act.landed, c.act.splash, c.hp > 0) {
        if let Some(kind) = of_attack(c.char_type, c.act.cast) {
            start(c, kind, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_splash_stays_on_its_sheet() {
        for (i, (first, shown)) in SPLASHES.into_iter().enumerate() {
            let next = SPLASHES.get(i + 1).map_or(99, |s| s.0);
            assert!(first + shown <= next, "splash {i} runs into the next");
        }
    }

    use crate::battle::{BattleState, BATTLE_START};
    use crate::combat::ArenaWalkability;
    use crate::fighter::Controls;
    use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};

    /// An Orc swings once at another, who does as told; the blood it drew, frame by frame.
    fn swing(illusion: bool, parry: bool) -> Vec<Option<Splash>> {
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        let unit = crate::placement::new_unit(3, 3).unwrap();
        let a = Combatant::from_unit(&unit, BATTLE_START[0].0, BATTLE_START[0].1, 3);
        let mut b = Combatant::from_unit(&unit, a.x + 40, a.y, 7);
        (b.hp, b.is_illusion) = (200, illusion);
        let mut battle = BattleState::new(a, b);
        (0..60)
            .map(|frame| {
                battle.begin_tick(&walk, [None, None]);
                let guard = Controls { third: parry && frame >= 6, ..Controls::default() };
                battle.control(&walk, 1, guard);
                let blow = Controls { secondary: frame == 4, ..Controls::default() };
                battle.control(&walk, 0, blow);
                battle.end_tick(&walk);
                battle.c0.act.splash
            })
            .collect()
    }

    #[test]
    fn a_blow_draws_blood_where_it_lands() {
        let drawn = swing(false, false);
        let first = drawn.iter().flatten().next().expect("no blood");
        let kind = SPLASHES[first.kind as usize];
        assert!([0, 6].contains(&first.kind), "an Orc's swing drew {}", first.kind);
        assert_eq!((first.frame(), first.angle), (kind.0 as usize, 90));
        let shown = drawn.iter().flatten().take_while(|s| s.kind == first.kind);
        assert!(shown.count() >= kind.1 as usize);
        assert!(drawn.last().unwrap().is_none(), "it never dries");
    }

    #[test]
    fn a_parried_blow_draws_none() {
        assert!(swing(false, true).iter().all(Option::is_none));
    }

    #[test]
    fn an_illusion_bleeds_too() {
        assert!(swing(true, false).iter().any(Option::is_some));
    }

    /// The kinds of the original's blood drawn in 60 frames with the buttons held, `gap` pixels
    /// apart.
    fn kinds(attacker: u8, gap: i32, held: Controls) -> Vec<u8> {
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        let fighter = |ct| crate::placement::new_unit(ct, ct).unwrap();
        let mut a = Combatant::from_unit(&fighter(attacker), BATTLE_START[0].0, BATTLE_START[0].1, 3);
        let mut b = Combatant::from_unit(&fighter(8), 0, a.y, 7);
        a.stamina = 60;
        b.hp = 200;
        b.x = a.center_x() + gap - b.center_off_x;
        b.y = a.center_y() - b.center_off_y;
        let mut battle = BattleState::new(a, b);
        let mut kinds: Vec<u8> = (0..60)
            .filter_map(|_| {
                battle.begin_tick(&walk, [None, None]);
                battle.control(&walk, 1, Controls::default());
                battle.control(&walk, 0, held);
                battle.end_tick(&walk);
                battle.c0.act.splash.filter(|s| !s.extra).map(|s| s.kind)
            })
            .collect();
        kinds.dedup();
        kinds
    }

    #[test]
    fn special_blows_draw_their_own() {
        let first = Controls { primary: true, ..Controls::default() };
        let second = Controls { secondary: true, ..Controls::default() };
        let both = Controls { primary: true, secondary: true, ..Controls::default() };
        assert_eq!(kinds(3, 120, both).first(), Some(&CHARGE));
        let vampire = [kinds(12, 40, first), kinds(12, 40, second)].concat();
        assert!(vampire.contains(&DRAIN), "{vampire:?}");
        let thief = [kinds(11, 100, first), kinds(11, 100, second)].concat();
        assert!(thief.contains(&KNIFE) && thief.contains(&STAB), "{thief:?}");
        // An elemental's shots draw none.
        assert!([kinds(9, 100, first), kinds(10, 100, second)].concat().is_empty());
    }
}
