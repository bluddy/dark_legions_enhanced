//! The army as it stands, behind the board's eye button (`VIEWARMY.GIF`, `0x4CD24`): the living
//! by name and life, and the card of the one picked (`0x42354`, `0x42790`).

use std::path::Path;
use std::time::{Duration, Instant};

use dl_assets::gif::GifImage;
use dl_sim::unit::Unit;

use crate::font::{blit_sup1, draw_og_text, draw_og_text_in};
use crate::lore::NAMES;
use crate::shop::{overlay, ZOOM};
use crate::viewport::{Framebuffer, ViewMode};

/// Names on a page.
const PAGE: usize = 20;
/// Between the names a held arrow goes past (`0x4D2AC`).
const REPEAT: Duration = Duration::from_millis(140);
const RINGS: [&str; 6] = [
    "SPEED . . . . . . . . ",
    "STRENGTH  . . . . . . ",
    "STAMINA . . . . . . . ",
    "PROTECTION  . . . . . ",
    "REJUVENATION  . . . . ",
    "LIFE  . . . . . . . . ",
];

/// What a name's colour in the list says of its bearer. Plain names keep the font's own.
fn name_colour(unit: &Unit, holds_orb: bool) -> Option<u32> {
    if holds_orb {
        Some(0x0050_E0E0)
    } else if unit.raw[0x15] == 1 {
        Some(0x00C0_80FF)
    } else if unit.raw[0x15] == 2 {
        Some(0x0060_E060)
    } else {
        unit.rings().iter().any(|&count| count != 0).then_some(0x00F0_F0F0)
    }
}

pub enum Click {
    Leave,
    Stay,
}

pub struct Roster {
    picture: Option<GifImage>,
    /// Whose army.
    pub owner: usize,
    /// The living member at the top of the list, and the one whose card shows.
    top: usize,
    picked: usize,
    /// The arrow held by the mouse, down rather than up, and when it last moved the list.
    held: Option<(bool, Instant)>,
    /// Where the mouse opened it, out of which it grows and into which it goes back.
    from: (i32, i32),
    /// Since when it grows, or goes.
    since: Instant,
    goes: bool,
}

/// The living members of an army, each with its place in it.
fn living(army: &[Unit]) -> Vec<(usize, &Unit)> {
    army.iter().enumerate().filter(|(_, unit)| !unit.is_empty() && unit.hp() > 0).collect()
}

impl Roster {
    pub fn open(game_dir: &Path, owner: usize, from: (i32, i32)) -> Self {
        let picture = std::fs::read(game_dir.join("VIEWARMY.GIF"))
            .ok()
            .and_then(|bytes| GifImage::parse(&bytes).ok());
        Self { picture, owner, top: 0, picked: 0, held: None, from, since: Instant::now(), goes: false }
    }

    /// Sends it back to where it came from (`0x42BB4`).
    pub fn close(&mut self) {
        if !self.goes {
            (self.goes, self.since, self.held) = (true, Instant::now(), None);
        }
    }

    fn zoom_steps(&self, now: Instant) -> i32 {
        (now.saturating_duration_since(self.since).as_millis() / ZOOM.as_millis()).min(10) as i32
    }

    fn zooms(&self, now: Instant) -> bool {
        self.goes || self.zoom_steps(now) < 10
    }

    /// Whether it has gone for good.
    pub fn is_gone(&self, now: Instant) -> bool {
        self.goes && self.zoom_steps(now) >= 9
    }

    pub fn click(&mut self, x: i32, y: i32, army: &[Unit]) -> Click {
        if self.goes {
            return Click::Stay;
        }
        let count = living(army).len();
        if (160..=180).contains(&x) && (178..=196).contains(&y) {
            return Click::Leave;
        }
        if (6..=26).contains(&x) && (83..=96).contains(&y) {
            self.scroll(false, count);
            self.held = Some((false, Instant::now()));
        } else if (6..=26).contains(&x) && (106..=119).contains(&y) {
            self.scroll(true, count);
            self.held = Some((true, Instant::now()));
        } else if (40..=160).contains(&x) && (33..=170).contains(&y) {
            let row = self.top + (y - 33) as usize / 7;
            if row < count {
                self.picked = row;
            }
        }
        Click::Stay
    }

    fn scroll(&mut self, down: bool, count: usize) {
        if !down {
            self.top = self.top.saturating_sub(1);
        } else if self.top + PAGE < count {
            self.top += 1;
        }
    }

    /// The mouse wheel, three names to a notch.
    pub fn wheel(&mut self, down: bool, army: &[Unit]) {
        (0..3).for_each(|_| self.scroll(down, living(army).len()));
    }

    pub fn release(&mut self) -> bool {
        self.held.take().is_some()
    }

    /// When a held arrow next moves the list, or there is a next picture of its growing.
    pub fn due(&self) -> Option<Instant> {
        let now = Instant::now();
        if self.zooms(now) {
            return Some(now + ZOOM);
        }
        self.held.map(|(_, at)| at + REPEAT)
    }

    /// Runs a held arrow. Says whether the screen changed.
    pub fn repeat(&mut self, now: Instant, army: &[Unit]) -> bool {
        // One more picture after the last step shows it whole.
        if self.goes || now.saturating_duration_since(self.since) < ZOOM * 12 {
            return true;
        }
        let Some((down, at)) = self.held.filter(|&(_, at)| now >= at + REPEAT) else {
            return false;
        };
        self.held = Some((down, at.max(now - REPEAT) + REPEAT));
        self.scroll(down, living(army).len());
        true
    }

    /// Copies a part (left, top, width, height) of the screen's picture.
    fn copy(&self, fb: &mut Framebuffer, from: [usize; 4], to: (usize, usize)) {
        self.paste(fb, from, to, true);
    }

    /// As `copy`, but unless `solid` colour 0 is left clear.
    fn paste(&self, fb: &mut Framebuffer, from: [usize; 4], to: (usize, usize), solid: bool) {
        let Some(gif) = &self.picture else { return };
        let [left, top, width, height] = from;
        for y in 0..height {
            for x in 0..width {
                let index = gif.pixels[(top + y) * gif.width as usize + left + x];
                if !solid && index == 0 {
                    continue;
                }
                let [r, g, b] = gif.palette[index as usize];
                fb.fill_rect((to.0 + x) as i32, (to.1 + y) as i32, 1, 1, u32::from_be_bytes([0, r, g, b]));
            }
        }
    }

    /// `holder` is the place of the Orb Holder in the army.
    pub fn draw(&self, fb: &mut Framebuffer, army: &[Unit], holder: Option<usize>, now: Instant) {
        if !self.zooms(now) {
            return self.draw_whole(fb, army, holder);
        }
        let step = self.zoom_steps(now);
        let (size, part) = if self.goes { (90 - 10 * step, step + 1) } else { (10 * step, 10 - step) };
        if size > 0 {
            let mut screen = Framebuffer::new(ViewMode::Battle);
            self.draw_whole(&mut screen, army, holder);
            overlay(fb, &screen, size, (self.from.0 / 10 * part, self.from.1 / 10 * part), None);
        }
    }

    fn draw_whole(&self, fb: &mut Framebuffer, army: &[Unit], holder: Option<usize>) {
        fb.clear(0);
        self.copy(fb, [0, 0, 320, 200], (0, 0));
        // The arrows are drawn apart in the picture, and go to the left edge (`0x4D0B4`).
        fb.fill_rect(36, 28, 27, 46, 0);
        self.paste(fb, [36, 28, 27, 22], (3, 79), false);
        self.paste(fb, [36, 52, 27, 22], (3, 102), false);
        if let Some((down, _)) = self.held {
            let (from, top) = if down { (163, 102) } else { (135, 79) };
            blit_sup1(fb, [from, 65, 27, 22], (3, top), false);
        }
        draw_og_text(fb, 119, 2, 2, "VIEW ARMY");
        let living = living(army);
        for (row, &(place, unit)) in living.iter().skip(self.top).take(PAGE).enumerate() {
            let y = 33 + 7 * row as i32;
            let name = NAMES[unit.true_type() as usize];
            match name_colour(unit, holder == Some(place)) {
                Some(colour) => draw_og_text_in(fb, 50, y, 0, name, colour),
                None => draw_og_text(fb, 50, y, 0, name),
            }
            draw_og_text(fb, 120, y, 0, &format!("{} - {}", unit.hp(), unit.max_hp()));
        }
        if let Some(row) = self.picked.checked_sub(self.top).filter(|&row| row < PAGE) {
            blit_sup1(fb, [222, 81, 5, 7], (42, 32 + 7 * row as i32), false);
        }
        if let Some(&(place, unit)) = living.get(self.picked) {
            write_card(fb, unit, holder == Some(place));
        }
    }
}

pub(crate) fn write_card(fb: &mut Framebuffer, unit: &Unit, holds_orb: bool) {
    let kind = unit.true_type() as usize;
    let name = NAMES[kind];
    draw_og_text(fb, 180 + (120 - 8 * name.len() as i32) / 2, 30, 1, name);
    let lines = [
        format!("LIFE FORCE  . . . . . . {}-{}", unit.hp(), unit.max_hp()),
        format!("LIFE REGENERATION . . . {}", unit.revitalization()),
        format!("STRENGTH  . . . . . . . {}", unit.strength()),
        format!("STAMINA . . . . . . . . {}", unit.stamina()),
        format!("STAMINA REGENERATION  . {}", 100 - i32::from(unit.stamina_regen_delay())),
        format!("MOVEMENT POINTS . . . . {}", unit.move_points()),
    ];
    for (i, line) in lines.iter().enumerate() {
        draw_og_text(fb, 180, 45 + 8 * i as i32, 0, line);
    }

    let mut y = 100;
    let mut line = |x: i32, step: i32, text: &str| {
        y += step;
        draw_og_text(fb, x, y, 0, text);
    };
    line(180, 0, "RINGS");
    let mut any = false;
    for (ring, &count) in RINGS.iter().zip(unit.rings()) {
        if count != 0 {
            line(186, 7, &format!("{ring} {count}"));
            any = true;
        }
    }
    if !any {
        line(186, 7, "NO RINGS");
    }
    let what = if holds_orb {
        "ORB KEEPER"
    } else if unit.is_zombie() {
        "ZOMBIE"
    } else {
        ["NORMAL", "ILLUSION", "CONJURED"][usize::from(unit.raw[0x15]).min(2)]
    };
    line(180, 10, &format!("CHARACTER TYPE . . {what}"));
    line(180, 10, "CHARACTER STATUS");
    let (poisoned, frozen, insane) = (unit.raw[0x0D] != 0, unit.frozen_turns(), unit.is_insane());
    if poisoned {
        line(186, 7, "POISONED");
    }
    if frozen != 0 {
        let turns = if frozen == 1 { "TURN" } else { "TURNS" };
        line(186, 7, &format!("FROZEN FOR {frozen} {turns}"));
    }
    if insane {
        line(186, 7, "INSANE");
    }
    if !poisoned && frozen == 0 && !insane {
        line(186, 7, "NORMAL");
    }
    if kind == 15 {
        line(180, 7, &format!("CURRENT FORM . . {}", NAMES[unit.form() as usize]));
    } else if kind == 6 && unit.is_rock() {
        line(180, 7, "CURRENT FORM . . ROCK");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_scrolls_only_as_far_as_the_army_goes() {
        let army: Vec<Unit> = (0..22).map(|_| dl_sim::placement::new_unit(3, 3).unwrap()).collect();
        let mut roster = Roster::open(Path::new("nowhere"), 0, (200, 100));
        for _ in 0..5 {
            roster.click(10, 110, &army);
        }
        assert_eq!(roster.top, 2);
        roster.click(50, 33 + 7 * 19, &army);
        assert_eq!(roster.picked, 21);
        for _ in 0..5 {
            roster.click(10, 90, &army);
        }
        assert_eq!(roster.top, 0);
        assert!(matches!(roster.click(170, 185, &army), Click::Leave));
    }

    #[test]
    fn it_grows_out_of_the_mouse_and_goes_back() {
        let army: Vec<Unit> = (0..3).map(|_| dl_sim::placement::new_unit(3, 3).unwrap()).collect();
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        crate::font::init_og_font(&game_dir);
        let mut roster = Roster::open(&game_dir, 0, (200, 100));
        // How much of the board it hides.
        let hidden = |roster: &Roster, steps: u32| {
            let mut fb = Framebuffer::new(ViewMode::Battle);
            fb.clear(0x0012_3456);
            roster.draw(&mut fb, &army, None, roster.since + ZOOM * steps);
            fb.pixels.iter().filter(|&&p| p != 0x0012_3456).count()
        };
        assert_eq!([0, 5, 10].map(|steps| hidden(&roster, steps)), [0, 160 * 100, 64_000]);
        assert!(!roster.is_gone(roster.since + ZOOM * 20));
        roster.close();
        assert_eq!([0, 4].map(|steps| hidden(&roster, steps)), [288 * 180, 160 * 100]);
        assert!(!roster.is_gone(roster.since + ZOOM * 8) && roster.is_gone(roster.since + ZOOM * 9));
    }
}
