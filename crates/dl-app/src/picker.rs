//! The box in which one picks a creature: to call, to pretend, or to become (`0x4AF00`).

use crate::font::draw_og_text;
use crate::keys::Action;
use crate::lore::NAMES;
use crate::shop::copy;
use crate::sprites::SpriteAtlas;
use crate::viewport::Framebuffer;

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

/// Draws the box with a creature's head, and two bars: what it costs, and what the caster has.
pub fn draw(fb: &mut Framebuffer, atlas: &SpriteAtlas, who: usize, cost: i32, has: i32, most: i32) {
    let Some(gif) = &atlas.con_spec_gif else { return };
    // One sees the board past the corners.
    copy(fb, gif, [0, 0, 196, 99], BOX_AT, false);
    match atlas.heads.get(who) {
        Some(head) => {
            for (i, &index) in head.pixels.iter().enumerate() {
                let [r, g, b] = gif.palette[index as usize];
                fb.put_pixel(125 + i % head.width, 97 + i / head.width, u32::from_be_bytes([0, r, g, b]));
            }
        }
        None => draw_og_text(fb, 128, 110, 0, NAMES[who]),
    }
    // (`0x4B3FC`)
    let part = |of: i32| 48 * of.clamp(0, most) / most.max(1);
    for y in [134, 139] {
        copy(fb, gif, [272, 9, 48, 3], (133, y), true);
    }
    if cost > 0 {
        copy(fb, gif, [272, 0, part(cost) + 1, 3], (133, 134), true);
    }
    copy(fb, gif, [272, 4, part(has), 3], (133, 139), true);
}
