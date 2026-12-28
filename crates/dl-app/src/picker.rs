//! The box in which one picks a creature: to call, to pretend, or to become (`0x4AF00`).

use std::time::{Duration, Instant};

use dl_sim::specials::picker_tables_for_char;

use crate::font::draw_og_text;
use crate::keys::Action;
use crate::lore::NAMES;
use crate::shop::{copy, overlay};
use crate::sprites::SpriteAtlas;
use crate::viewport::{Framebuffer, ViewMode};

/// The original draws the growing box as fast as it can. We take two ticks of its timer a picture.
const ZOOM: Duration = Duration::from_millis(20);
const ZOOM_PICTURES: u32 = 10;
/// How long a button stays in after a click. The original waits for the mouse button.
const PRESS: Duration = Duration::from_millis(120);
/// The middle of the screen, which the box grows out of.
const MIDDLE: (i32, i32) = (160, 100);
/// What is not drawn on. No colour is this.
const CLEAR: u32 = u32::MAX;

const BOX_AT: (i32, i32) = (60, 50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerButton {
    Left,
    Right,
    Take,
    Cancel,
}

impl PickerButton {
    pub fn from_key(action: Action) -> Option<Self> {
        Some(match action {
            Action::MenuLeft | Action::MenuUp => Self::Left,
            Action::MenuRight | Action::MenuDown => Self::Right,
            Action::Confirm => Self::Take,
            Action::Back => Self::Cancel,
            _ => return None,
        })
    }
}

/// Which of the four triangles is hit (`0x4A0C0`, table at `0x49D00`).
pub fn button_at(x: i32, y: i32) -> Option<PickerButton> {
    let buttons = [
        (PickerButton::Left, [(156, 54), (155, 86), (127, 85)]),
        (PickerButton::Right, [(159, 54), (190, 86), (160, 85)]),
        (PickerButton::Take, [(95, 117), (123, 145), (68, 146)]),
        (PickerButton::Cancel, [(219, 117), (247, 145), (190, 146)]),
    ];
    let inside = |corners: [(i32, i32); 3]| {
        let sides = [0, 1, 2].map(|i| {
            let ((ax, ay), (bx, by)) = (corners[i], corners[(i + 1) % 3]);
            (bx - ax) * (y - ay) - (by - ay) * (x - ax)
        });
        sides.iter().all(|&s| s >= 0) || sides.iter().all(|&s| s <= 0)
    };
    buttons.into_iter().find(|&(_, corners)| inside(corners)).map(|(button, _)| button)
}

/// What came of the time that went by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Nothing,
    /// It looks different now.
    Changed,
    /// The creature costs more life than the caster can spare. The box stays open.
    TooDear,
    /// The box is gone, with what was taken.
    Closed(Option<Taken>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taken {
    pub who: u8,
    pub cost: u8,
}

#[derive(Debug, Clone)]
pub struct Picker {
    who: usize,
    allowed: &'static [bool; 16],
    costs: &'static [u8; 16],
    life: u8,
    most: u8,
    opened: Instant,
    pressed: Option<(PickerButton, Instant)>,
    closing: Option<(Instant, Option<Taken>)>,
}

impl Picker {
    /// For an Illusionist (1), a Conjurer (2) or a Shape Shifter (15) with that much life, of `most`.
    pub fn open(caster: u8, life: u8, most: u8, now: Instant) -> Option<Self> {
        let (allowed, costs) = picker_tables_for_char(caster)?;
        // A change of form costs nothing, whatever life there is (`0x4FC74`).
        let (life, most) = if caster == 15 { (1, 1) } else { (life, most) };
        let who = allowed.iter().position(|&ok| ok)?;
        Some(Self { who, allowed, costs, life, most, opened: now, pressed: None, closing: None })
    }

    #[cfg(test)]
    pub fn who(&self) -> usize {
        self.who
    }

    #[cfg(test)]
    pub fn skip_opening(&mut self) {
        self.opened -= Duration::from_secs(1);
    }

    fn pictures(since: Instant, now: Instant) -> u32 {
        (now.saturating_duration_since(since).as_millis() / ZOOM.as_millis()).min(ZOOM_PICTURES.into()) as u32
    }

    pub fn press(&mut self, button: PickerButton, now: Instant) {
        // The arrows can be pressed as fast as one likes.
        let busy = matches!(self.pressed, Some((PickerButton::Take | PickerButton::Cancel, _)));
        if busy || self.closing.is_some() || Self::pictures(self.opened, now) < ZOOM_PICTURES {
            return;
        }
        let step = match button {
            PickerButton::Left => 15,
            PickerButton::Right => 1,
            PickerButton::Take | PickerButton::Cancel => 0,
        };
        if step != 0 {
            let next = (1..=16).map(|n| (self.who + n * step) % 16).find(|&i| self.allowed[i]);
            self.who = next.unwrap_or(self.who);
        }
        self.pressed = Some((button, now));
    }

    pub fn tick(&mut self, now: Instant) -> Event {
        if let Some((since, taken)) = self.closing {
            let gone = Self::pictures(since, now) >= ZOOM_PICTURES - 1;
            return if gone { Event::Closed(taken) } else { Event::Changed };
        }
        if let Some((button, _)) = self.pressed.take_if(|(_, since)| now.saturating_duration_since(*since) >= PRESS) {
            let cost = self.costs[self.who];
            match button {
                PickerButton::Left | PickerButton::Right => {}
                PickerButton::Take if self.life <= cost => return Event::TooDear,
                PickerButton::Take => self.closing = Some((now, Some(Taken { who: self.who as u8, cost }))),
                PickerButton::Cancel => self.closing = Some((now, None)),
            }
            return Event::Changed;
        }
        // One picture longer than it grows, so that the whole box is drawn too.
        let growing = now.saturating_duration_since(self.opened) <= ZOOM * (ZOOM_PICTURES + 1);
        if growing { Event::Changed } else { Event::Nothing }
    }

    /// When to `tick` next, if there is something to wait for.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        let moving = self.closing.is_some() || now.saturating_duration_since(self.opened) <= ZOOM * (ZOOM_PICTURES + 1);
        if moving { Some(now + ZOOM) } else { self.pressed.map(|(_, since)| since + PRESS) }
    }

    pub fn draw(&self, fb: &mut Framebuffer, atlas: &SpriteAtlas, now: Instant) {
        // It grows out of the middle, and goes back there (`0x42A74`, `0x42BB4`).
        let percent = match self.closing {
            Some((since, _)) => 90 - 10 * Self::pictures(since, now) as i32,
            None => 10 * Self::pictures(self.opened, now) as i32,
        };
        if percent >= 100 {
            self.draw_box(fb, atlas);
        } else if percent > 0 {
            let mut screen = Framebuffer::new(ViewMode::Battle);
            screen.clear(CLEAR);
            self.draw_box(&mut screen, atlas);
            let left = 100 - percent;
            overlay(fb, &screen, percent, (MIDDLE.0 * left / 100, MIDDLE.1 * left / 100), Some(CLEAR));
        }
    }

    /// The box with a creature's head, and two bars: what it costs, and what life the caster has.
    fn draw_box(&self, fb: &mut Framebuffer, atlas: &SpriteAtlas) {
        let Some(gif) = &atlas.con_spec_gif else { return };
        // One sees the board past the corners.
        copy(fb, gif, [0, 0, 196, 99], BOX_AT, false);
        match atlas.heads.get(self.who) {
            Some(head) => {
                for (i, &index) in head.pixels.iter().enumerate() {
                    let [r, g, b] = gif.palette[index as usize];
                    fb.put_pixel(125 + i % head.width, 97 + i / head.width, u32::from_be_bytes([0, r, g, b]));
                }
            }
            None => draw_og_text(fb, 128, 110, 0, NAMES[self.who]),
        }
        // (`0x4B3FC`)
        let part = |of: u8| 48 * i32::from(of.min(self.most)) / i32::from(self.most.max(1));
        for y in [134, 139] {
            copy(fb, gif, [272, 9, 48, 3], (133, y), true);
        }
        let cost = self.costs[self.who];
        if cost > 0 {
            copy(fb, gif, [272, 0, (part(cost) + 1).min(48), 3], (133, 134), true);
        }
        copy(fb, gif, [272, 4, part(self.life), 3], (133, 139), true);
        if let Some((button, _)) = self.pressed {
            // (`0x4B560`, table at `0x4AE40`)
            let (from, to) = match button {
                PickerButton::Left => ([0, 146, 38, 37], (120, 51)),
                PickerButton::Right => ([38, 146, 38, 37], (158, 51)),
                PickerButton::Take => ([77, 146, 68, 38], (62, 111)),
                PickerButton::Cancel => ([153, 146, 74, 38], (182, 112)),
            };
            copy(fb, gif, from, to, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(ms: u64, from: Instant) -> Instant {
        from + Duration::from_millis(ms)
    }

    #[test]
    fn it_opens_turns_and_closes() {
        let start = Instant::now();
        let mut picker = Picker::open(2, 13, 30, start).unwrap();
        assert_eq!(picker.who, 5);
        picker.press(PickerButton::Right, after(50, start));
        assert_eq!(picker.who, 5, "still growing");
        let now = after(300, start);
        assert_eq!((picker.tick(now), picker.due(now)), (Event::Nothing, None));
        picker.press(PickerButton::Left, now);
        assert_eq!(picker.who, 14, "around the end");
        picker.press(PickerButton::Right, now);
        assert_eq!(picker.due(now), Some(now + PRESS));
        let now = after(PRESS.as_millis() as u64, now);
        assert_eq!(picker.tick(now), Event::Changed);
        // 12 life for a Phantom leaves one; 13 is not enough for 15.
        for _ in 0..2 {
            picker.press(PickerButton::Right, now);
        }
        assert_eq!((picker.who, picker.costs[picker.who]), (9, 15));
        picker.press(PickerButton::Take, now);
        let now = after(200, now);
        assert_eq!(picker.tick(now), Event::TooDear);
        for _ in 0..2 {
            picker.press(PickerButton::Left, now);
        }
        picker.press(PickerButton::Take, now);
        picker.press(PickerButton::Cancel, now);
        let now = after(200, now);
        assert_eq!(picker.tick(now), Event::Changed);
        assert_eq!(picker.tick(after(100, now)), Event::Changed);
        assert_eq!(picker.tick(after(200, now)), Event::Closed(Some(Taken { who: 5, cost: 12 })));
    }

    #[test]
    fn its_pictures() {
        let game_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let atlas = SpriteAtlas::load_from_game_dir(&game_dir).unwrap();
        let start = Instant::now();
        let mut picker = Picker::open(2, 25, 30, start).unwrap();
        let picture = |picker: &Picker, now, name: &str| {
            let mut fb = Framebuffer::new(ViewMode::Battle);
            fb.clear(0x0030_6030);
            picker.draw(&mut fb, &atlas, now);
            if let Ok(to) = std::env::var("SHOW_DIR") {
                let mut out = b"P6 320 200 255\n".to_vec();
                out.extend(fb.pixels.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
                std::fs::write(std::path::Path::new(&to).join(format!("picker-{name}.ppm")), out).unwrap();
            }
            assert!(!fb.pixels.contains(&CLEAR));
            fb.pixels
        };
        let small = picture(&picker, after(100, start), "half");
        let now = after(300, start);
        let whole = picture(&picker, now, "whole");
        assert_ne!(small, whole);
        for button in [PickerButton::Left, PickerButton::Right, PickerButton::Take] {
            picker.press(button, now);
            assert_ne!(picture(&picker, now, &format!("{button:?}")), whole);
        }
    }
}
