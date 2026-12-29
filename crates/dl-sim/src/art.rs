//! Hits judged by what is drawn (`design_decisions.md`, DD-5): a blow lands where the pixels of
//! the weapon meet those of the victim. The original's boxes are in [`crate::fighter`].
//!
//! Whole numbers only, so that both ends of a network fight agree.

use std::fmt;
use std::path::Path;

use dl_assets::decompress::expand_data;
use dl_assets::frames::FrameTable;
use dl_assets::AssetError;

use crate::berserker::{self, BERSERKER};
use crate::combat::Combatant;
use crate::conjurer::CONJURER;
use crate::demon::DEMON;
use crate::illusionist::ILLUSIONIST;
use crate::fighter::angle;
use crate::fire::FIRE;
use crate::hit_tables::{BODY_BOXES, SPRITE_CENTERS};
use crate::orc::ORC;
use crate::phantom::PHANTOM;
use crate::seer::SEER;
use crate::templar::TEMPLAR;
use crate::thief::THIEF;
use crate::troll::TROLL;
use crate::vampire::VAMPIRE;
use crate::water::WATER;
use crate::wizard::WIZARD;
use crate::wraith::WRAITH;

/// Battle sheet of each character type (`0x97C2E`). Both players' fighters are judged by player
/// 1's, as player 2's are recoloured and differ by a few pixels.
pub const SHEETS: [&str; 15] = [
    "WIZA", "ILLA", "COJA", "ORCA", "BERA", "PHAA", "TROA", "SEEA", "HEAA", "WATA", "FIRA", "THIA",
    "VAMA", "WRAA", "DEMA",
];

/// Pixels that have to meet for a hit, so that a stray spark does not count.
const TOUCH: usize = 4;
/// How far outside its box, on every side, a body still counts.
const MARGIN: i32 = 3;

/// The drawn pixels of one frame, as offsets from the fighter's centre when facing north.
#[derive(PartialEq, Eq)]
struct Shape {
    left: i32,
    top: i32,
    width: i32,
    solid: Vec<bool>,
}

impl Shape {
    fn has(&self, x: i32, y: i32) -> bool {
        let (x, y) = (x - self.left, y - self.top);
        (0..self.width).contains(&x)
            && y >= 0
            && self.solid.get((y * self.width + x) as usize) == Some(&true)
    }

    fn pixels(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.solid.iter().enumerate().filter(|(_, &s)| s).map(|(i, _)| {
            (self.left + i as i32 % self.width, self.top + i as i32 / self.width)
        })
    }
}

/// Every battle frame of every character.
#[derive(PartialEq, Eq)]
pub struct HitArt {
    sheets: Vec<Vec<Shape>>,
}

impl fmt::Debug for HitArt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HitArt")
    }
}

/// Which of a frame's pixels strike, going by where they are from the fighter's own box.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Anything ahead of the body.
    Ahead,
    /// That and what sticks out at the sides.
    Front,
    /// All round.
    Around,
}

/// Whether a blow is coming through on the frame shown, judged by eye from the sheets: from the
/// weapon starting forward until it starts back.
fn live(c: &Combatant) -> Option<Reach> {
    use Reach::{Ahead, Around, Front};
    Some(match (c.char_type, c.act.frame) {
        (WIZARD, 22 | 23 | 39 | 40) | (ILLUSIONIST, 17 | 18) => Front,
        (CONJURER, 20..=24 | 29..=32 | 34..=37 | 39..=42 | 44..=47) => Ahead,
        (ORC, 16..=18 | 24..=26 | 36 | 37) => Front,
        (BERSERKER, 13..=19) if c.act.cast == berserker::SPIN => Around,
        (BERSERKER, 17..=20 | 27..=30 | 37..=39) => Front,
        (PHANTOM, 22..=24 | 27..=31 | 39..=41 | 48..=50 | 53..=56 | 61) => Front,
        (TROLL, 21..=24 | 34..=37 | 46..=48) => Front,
        (SEER, 31..=33 | 41..=43) => Front,
        (TEMPLAR, 23..=26 | 35..=37 | 45..=48) => Front,
        (WATER, 39 | 40) => Ahead,
        (FIRE, 15) => Ahead,
        (FIRE, 34..=38) => Around,
        (THIEF, 24 | 25 | 50..=52) => Ahead,
        (VAMPIRE, 15..=24) => Ahead,
        (WRAITH, 24..=26 | 37..=39 | 48..=50) => Front,
        (DEMON, 24..=28) => Ahead,
        (DEMON, 37..=39 | 48..=50) => Front,
        _ => return None,
    })
}

/// Frames that are all body, wherever it goes: flames, the wave and the Thief's rolls.
fn all_body(char_type: u16, frame: u8) -> bool {
    matches!(
        (char_type, frame),
        (FIRE, 1..=9 | 20..=33 | 39..=46) | (WATER, 13..=26 | 45) | (THIEF, 31..=74)
    )
}

/// The box round a body facing north, from the centre: left, top, right, bottom.
fn north_box(char_type: u16) -> (i32, i32, i32, i32) {
    let ct = char_type.min(14) as usize;
    let [x, y, w, h] = BODY_BOXES[ct][0];
    let (x, y) = (x - SPRITE_CENTERS[ct], y - SPRITE_CENTERS[ct]);
    (x, y, x + w, y + h)
}

const ONE: i32 = 4096;

/// Sine times [`ONE`]. Bodies only point along multiples of fifteen degrees.
fn sine(degrees: i32) -> i32 {
    const QUARTER: [i32; 7] = [0, 1060, 2048, 2896, 3547, 3956, ONE];
    let i = (degrees.rem_euclid(360) + 7) / 15 % 24;
    match i {
        0..=6 => QUARTER[i as usize],
        7..=12 => QUARTER[12 - i as usize],
        13..=18 => -QUARTER[i as usize - 12],
        _ => -QUARTER[24 - i as usize],
    }
}

/// Turns an offset clockwise.
fn turn((x, y): (i32, i32), degrees: i32) -> (i32, i32) {
    let (sin, cos) = (sine(degrees), sine(degrees + 90));
    let round = |v: i32| (v + ONE / 2).div_euclid(ONE);
    (round(x * cos - y * sin), round(x * sin + y * cos))
}

impl HitArt {
    /// Reads the battle sheets from the game's directory.
    pub fn load(game_dir: &Path) -> Result<Self, AssetError> {
        let read = |name: String| {
            std::fs::read(game_dir.join(&name))
                .map_err(|e| AssetError::InvalidHeader(format!("{name}: {e}")))
        };
        let sheet = |stem: &&str| -> Result<Vec<Shape>, AssetError> {
            let table = FrameTable::parse(&read(format!("{stem}.DMP"))?)?;
            let data = expand_data(&read(format!("{stem}.DAT"))?)?;
            Ok(table
                .records
                .iter()
                .map_while(|record| {
                    let [w, h, _, _, cx, cy] = record.raw_meta[..] else { return None };
                    let start = record.data_offset as usize;
                    let pixels = data.get(start..start + w as usize * h as usize)?;
                    (!pixels.is_empty()).then(|| Shape {
                        left: -i32::from(cx),
                        top: -i32::from(cy),
                        width: i32::from(w),
                        solid: pixels.iter().map(|&p| p != 0).collect(),
                    })
                })
                .collect())
        };
        Ok(Self { sheets: SHEETS.iter().map(sheet).collect::<Result<_, _>>()? })
    }

    fn shape(&self, c: &Combatant) -> Option<&Shape> {
        self.sheets.get(c.char_type as usize)?.get(c.act.frame.max(1) as usize - 1)
    }

    /// Whether enough of these spots on the arena are on `victim`'s body.
    fn meets(&self, victim: &Combatant, spots: impl Iterator<Item = (i32, i32)>) -> bool {
        let Some(shape) = self.shape(victim) else {
            return false;
        };
        let (left, top, right, bottom) = north_box(victim.char_type);
        let whole = all_body(victim.char_type, victim.act.frame);
        let back = -i32::from(angle(victim));
        let (cx, cy) = (victim.center_x(), victim.center_y());
        spots
            .filter(|&(x, y)| {
                let (x, y) = turn((x - cx, y - cy), back);
                let near = (left - MARGIN..right + MARGIN).contains(&x)
                    && (top - MARGIN..bottom + MARGIN).contains(&y);
                (whole || near) && shape.has(x, y)
            })
            .take(TOUCH)
            .count()
            == TOUCH
    }

    /// Whether a blow of `attacker`'s is touching `victim` this frame.
    pub fn strikes(&self, attacker: &Combatant, victim: &Combatant) -> bool {
        let (Some(reach), Some(shape)) = (live(attacker), self.shape(attacker)) else {
            return false;
        };
        let (left, top, right, bottom) = north_box(attacker.char_type);
        let weapon = |&(x, y): &(i32, i32)| match reach {
            Reach::Ahead => y < top,
            Reach::Front => y < bottom && (y < top || x < left || x >= right),
            Reach::Around => y < top || y >= bottom || x < left || x >= right,
        };
        let angle = i32::from(angle(attacker));
        let (cx, cy) = (attacker.center_x(), attacker.center_y());
        self.meets(
            victim,
            shape.pixels().filter(weapon).map(|spot| {
                let (x, y) = turn(spot, angle);
                (cx + x, cy + y)
            }),
        )
    }

    /// Whether an area `(x, y, w, h)` of the arena touches `victim`.
    pub fn covers(&self, victim: &Combatant, (x, y, w, h): (i32, i32, i32, i32)) -> bool {
        self.meets(victim, (y..y + h).flat_map(|y| (x..x + w).map(move |x| (x, y))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::BattleState;
    use crate::combat::ArenaWalkability;
    use crate::fighter::Controls;
    use crate::placement::new_unit;
    use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};
    use std::sync::Arc;

    fn art() -> Option<Arc<HitArt>> {
        let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        game.exists().then(|| Arc::new(HitArt::load(&game).unwrap()))
    }

    fn fighter(char_type: u8, x: i32, y: i32, facing: u8) -> Combatant {
        let mut c = Combatant::from_unit(&new_unit(char_type, char_type).unwrap(), x, y, facing);
        c.hp = 250;
        c
    }

    /// The victim's losses when a fighter of type `a` attacks one of type `b` `gap` pixels off in
    /// the direction it faces.
    fn blow(art: &Option<Arc<HitArt>>, a: u8, b: u8, gap: i32, facing: u8, second: bool) -> i32 {
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        let (dx, dy) = crate::battle::dir_delta(facing, gap);
        let mut s = BattleState::new(
            fighter(a, 280, 180, facing),
            fighter(b, 280 + dx, 180 + dy, (facing + 3) % 8 + 1),
        )
        .with_art(art.clone());
        for t in 0..40 {
            s.begin_tick(&walk, [None, None]);
            s.control(&walk, 1, Controls::default());
            let press = Controls { primary: !second, secondary: second, ..Controls::default() };
            s.control(&walk, 0, if t == 0 { press } else { Controls::default() });
            s.end_tick(&walk);
        }
        250 - s.c1.hp
    }

    #[test]
    fn sheets_hold_what_the_handlers_show() {
        let Some(art) = art() else { return };
        let counts: Vec<_> = art.sheets.iter().map(Vec::len).collect();
        assert_eq!(counts, [63, 35, 70, 67, 80, 78, 77, 77, 79, 58, 76, 87, 44, 91, 62]);
    }

    #[test]
    fn turning_goes_round_and_back() {
        assert_eq!(turn((0, -40), 90), (40, 0));
        assert_eq!(turn((0, -40), 180), (0, 40));
        assert_eq!(turn((0, -40), 270), (-40, 0));
        assert_eq!(turn((10, -30), 360), (10, -30));
        for d in (0..360).step_by(15) {
            let (x, y) = turn(turn((13, -37), d), -d);
            assert!((x - 13).abs() <= 1 && (y + 37).abs() <= 1, "{d}: {x},{y}");
        }
    }

    /// Up close every attack lands once, and the same whichever way it points.
    #[test]
    fn attacks_land_once_from_every_side() {
        let art = art();
        if art.is_none() {
            return;
        }
        for (a, second) in [
            (2, false), (2, true), (3, false), (3, true), (4, false), (4, true), (5, false), (5, true),
            (6, false), (6, true), (7, false), (8, false), (8, true), (13, false), (13, true),
            (14, false), (14, true),
        ] {
            let ahead = blow(&art, a, 3, 36, 1, second);
            assert!(ahead > 0, "type {a}, second {second}");
            for facing in 2..=8 {
                let gap = if facing % 2 == 0 { 26 } else { 36 };
                assert_eq!(blow(&art, a, 3, gap, facing, second), ahead, "type {a}, facing {facing}");
            }
        }
    }

    #[test]
    fn nothing_is_hit_beyond_what_is_drawn() {
        let art = art();
        if art.is_none() {
            return;
        }
        // The original's Wraith strikes past its fingertips.
        assert_eq!(blow(&None, 13, 1, 56, 3, false), 15);
        assert_eq!(blow(&art, 13, 1, 56, 3, false), 0);
        // Nothing reaches across the arena.
        for a in [2, 3, 4, 5, 6, 7, 8, 13, 14] {
            assert_eq!(blow(&art, a, 3, 160, 3, true), 0, "type {a}");
        }
    }

    #[test]
    fn empty_corners_of_a_body_are_not_hit() {
        let Some(art) = art() else { return };
        let mut c = fighter(12, 200, 200, 1);
        c.act.frame = 1;
        let (x, y) = (c.center_x(), c.center_y());
        assert!(art.covers(&c, (x - 5, y - 5, 10, 10)));
        // Inside the original's box, below the wing.
        assert!(!art.covers(&c, (x - 55, y + 14, 10, 10)));
        // The box turns with the body, so on a diagonal the wingtips count.
        c.facing = 2;
        assert!(art.covers(&c, (x + 20, y + 16, 14, 14)));
    }
}
