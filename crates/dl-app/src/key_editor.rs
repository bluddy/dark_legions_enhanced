//! The launcher's screen for changing what keys do.

use crate::font::draw_text;
use crate::keys::{key_name, Action, Group, KeyMap, GROUPS, SLOTS};
use crate::viewport::Framebuffer;
use winit::keyboard::KeyCode;

const LEFT: i32 = 30;
const TABS_Y: i32 = 80;
const TAB_W: i32 = 112;
const TOP: i32 = 134;
const ROW_H: i32 = 28;
const ROWS: usize = 13;
const COLUMN_W: i32 = 456;
const SLOT_X: i32 = 200;
const SLOT_W: i32 = 116;
const SLOT_H: i32 = 24;
const BUTTONS_Y: i32 = 516;
const BUTTON_W: i32 = 210;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyEditor {
    tab: usize,
    /// The action and slot waiting for a key.
    waiting: Option<(Action, usize)>,
}

/// What a click or key press led to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    /// The keys changed and should be saved.
    Changed,
    Leave,
}

fn inside(x: i32, y: i32, left: i32, top: i32, w: i32, h: i32) -> bool {
    (left..left + w).contains(&x) && (top..top + h).contains(&y)
}

/// Top-left of the row an action is on.
fn row(i: usize) -> (i32, i32) {
    (LEFT + COLUMN_W * (i / ROWS) as i32, TOP + ROW_H * (i % ROWS) as i32)
}

fn slot_x(row_x: i32, slot: usize) -> i32 {
    row_x + SLOT_X + (SLOT_W + 6) * slot as i32
}

impl KeyEditor {
    fn group(&self) -> Group {
        GROUPS[self.tab].0
    }

    fn slot_at(&self, x: i32, y: i32) -> Option<(Action, usize)> {
        Action::in_group(self.group()).enumerate().find_map(|(i, action)| {
            let (rx, ry) = row(i);
            (0..SLOTS)
                .find(|&s| inside(x, y, slot_x(rx, s), ry, SLOT_W, SLOT_H))
                .map(|s| (action, s))
        })
    }

    pub fn click(&mut self, x: i32, y: i32, keys: &mut KeyMap) -> Outcome {
        let was_waiting = self.waiting.take();
        if let Some(tab) = (0..GROUPS.len())
            .find(|&t| inside(x, y, LEFT + TAB_W * t as i32, TABS_Y, TAB_W - 4, 30))
        {
            self.tab = tab;
        } else if inside(x, y, LEFT, BUTTONS_Y, BUTTON_W, 34) {
            return Outcome::Leave;
        } else if inside(x, y, LEFT + BUTTON_W + 12, BUTTONS_Y, BUTTON_W, 34) {
            keys.reset(self.group());
            return Outcome::Changed;
        } else {
            // Clicking the waiting slot again gives up on it.
            self.waiting = self.slot_at(x, y).filter(|&s| Some(s) != was_waiting);
        }
        Outcome::Nothing
    }

    /// Takes the key off the slot under the mouse.
    pub fn right_click(&mut self, x: i32, y: i32, keys: &mut KeyMap) -> Outcome {
        self.waiting = None;
        match self.slot_at(x, y) {
            Some((action, slot)) => {
                keys.clear(action, slot);
                Outcome::Changed
            }
            None => Outcome::Nothing,
        }
    }

    pub fn press(&mut self, code: KeyCode, keys: &mut KeyMap) -> Outcome {
        match self.waiting {
            Some((action, slot)) if keys.bind(action, slot, code) => {
                self.waiting = None;
                Outcome::Changed
            }
            Some(_) => Outcome::Nothing,
            None if keys.find(&[Group::Menu], code) == Some(Action::Back) => Outcome::Leave,
            None => Outcome::Nothing,
        }
    }

    pub fn render(&self, fb: &mut Framebuffer, keys: &KeyMap) {
        const GOLD: u32 = 0x00FFD700;
        const EDGE: u32 = 0x004B6690;
        const DIM: u32 = 0x007E8FA6;
        fb.clear(0x00141822);
        draw_text(fb, LEFT, 30, 3, GOLD, "KEY BINDINGS");
        for (t, (_, title)) in GROUPS.iter().enumerate() {
            let x = LEFT + TAB_W * t as i32;
            fb.fill_rect(x, TABS_Y, TAB_W - 4, 30, 0x00242C3D);
            fb.stroke_rect(x, TABS_Y, TAB_W - 4, 30, if t == self.tab { GOLD } else { EDGE });
            draw_text(fb, x + 8, TABS_Y + 11, 1, 0x00FFFFFF, title);
        }
        for (i, action) in Action::in_group(self.group()).enumerate() {
            let (x, y) = row(i);
            draw_text(fb, x, y + 5, 2, 0x00D8E2EE, action.label());
            for slot in 0..SLOTS {
                let sx = slot_x(x, slot);
                let waiting = self.waiting == Some((action, slot));
                fb.fill_rect(sx, y, SLOT_W, SLOT_H, 0x00242C3D);
                fb.stroke_rect(sx, y, SLOT_W, SLOT_H, if waiting { GOLD } else { EDGE });
                let name = match keys.key(action, slot) {
                    _ if waiting => "...".to_string(),
                    Some(code) => key_name(code),
                    None => continue,
                };
                let scale = if name.len() <= 9 { 2 } else { 1 };
                let name: String = name.chars().take(18).collect();
                draw_text(fb, sx + 5, y + if scale == 2 { 5 } else { 9 }, scale, 0x00FFFFFF, &name);
            }
        }
        for (i, label) in ["BACK", "RESET THIS PAGE"].into_iter().enumerate() {
            let x = LEFT + (BUTTON_W + 12) * i as i32;
            fb.fill_rect(x, BUTTONS_Y, BUTTON_W, 34, 0x00242C3D);
            fb.stroke_rect(x, BUTTONS_Y, BUTTON_W, 34, EDGE);
            draw_text(fb, x + 12, BUTTONS_Y + 10, 2, 0x00FFFFFF, label);
        }
        let help = match self.waiting {
            Some((action, _)) => format!("PRESS A KEY FOR {}. CLICK IT AGAIN TO STOP.", action.label()),
            None => "CLICK A BOX THEN PRESS A KEY. RIGHT CLICK EMPTIES IT.".to_string(),
        };
        draw_text(fb, LEFT, BUTTONS_Y + 48, 1, if self.waiting.is_some() { GOLD } else { DIM }, &help);
        let clash = "A KEY ALREADY USED ON THE SAME PAGE CHANGES PLACES.";
        draw_text(fb, LEFT, BUTTONS_Y + 62, 1, DIM, clash);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_can_be_clicked_and_bound() {
        let mut keys = KeyMap::default();
        for tab in 0..GROUPS.len() {
            let mut editor = KeyEditor::default();
            editor.click(LEFT + TAB_W * tab as i32 + 5, TABS_Y + 5, &mut keys);
            assert_eq!(editor.tab, tab);
            for (i, action) in Action::in_group(GROUPS[tab].0).enumerate() {
                let (x, y) = row(i);
                assert!(y + SLOT_H < BUTTONS_Y && slot_x(x, 1) + SLOT_W <= 960, "{action:?}");
                for slot in 0..SLOTS {
                    let (cx, cy) = (slot_x(x, slot) + 3, y + 3);
                    editor.click(cx, cy, &mut keys);
                    assert_eq!(editor.press(KeyCode::Escape, &mut keys), Outcome::Changed);
                    assert_eq!(keys.key(action, slot), Some(KeyCode::Escape));
                    assert_eq!(editor.right_click(cx, cy, &mut keys), Outcome::Changed);
                    assert_eq!(keys.key(action, slot), None);
                }
            }
            editor.click(LEFT + BUTTON_W + 20, BUTTONS_Y + 5, &mut keys);
        }
        assert_eq!(keys, KeyMap::default());
        assert_eq!(KeyEditor::default().press(KeyCode::Escape, &mut keys), Outcome::Leave);
    }
}
