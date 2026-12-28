//! The in-game settings page, `OPTIONS.GIF` (`options_page` `0x48C30`, `option_toggle`
//! `0x48E04`). The picture has the buttons; their names and the sliders' knobs are drawn here.

use crate::config::{BoardOptions, BOARD_SPEEDS};
use crate::font;
use crate::viewport::Framebuffer;

/// What can be clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Save,
    Load,
    Keys,
    Calibrate,
    FirstControl,
    SecondControl,
    Animation,
    Grid,
    Squares,
    Alert,
    Music,
    Sound,
    Exit,
}

/// Left, right, top and bottom of each, the edges included.
const AREAS: [(Control, [i32; 4]); 13] = [
    (Control::Save, [28, 127, 28, 43]),
    (Control::Load, [28, 127, 53, 68]),
    (Control::Keys, [28, 127, 78, 93]),
    (Control::Animation, [28, 127, 101, 117]),
    (Control::Grid, [28, 127, 128, 146]),
    (Control::Music, [28, 129, 160, 178]),
    (Control::Calibrate, [195, 294, 28, 43]),
    (Control::FirstControl, [195, 294, 53, 68]),
    (Control::SecondControl, [195, 294, 77, 93]),
    (Control::Squares, [195, 294, 101, 117]),
    (Control::Alert, [195, 294, 128, 146]),
    (Control::Sound, [193, 293, 160, 178]),
    (Control::Exit, [146, 175, 175, 196]),
];

pub fn control_at(x: i32, y: i32) -> Option<Control> {
    AREAS
        .iter()
        .find(|(_, [left, right, top, bottom])| {
            (*left..=*right).contains(&x) && (*top..=*bottom).contains(&y)
        })
        .map(|&(control, _)| control)
}

/// The volume, `0..=100`, that a slider stands for with the pointer at `x` (`0x4974C`).
pub fn volume_at(slider: Control, x: i32) -> u8 {
    let start = if slider == Control::Sound { 193 } else { 28 };
    (x - start).clamp(0, 100) as u8
}

/// Where the animation button goes from here: each of the speeds in turn, then off.
pub fn next_animation(on: bool, speed: u32) -> (bool, u32) {
    let next = BOARD_SPEEDS.iter().copied().find(|&s| s > speed);
    match (on, next) {
        (false, _) => (true, BOARD_SPEEDS[0]),
        (true, Some(next)) => (true, next),
        (true, None) => (false, speed),
    }
}

fn animation_label(on: bool, speed: u32) -> &'static str {
    match (on, speed) {
        (false, _) => "ANIM OFF",
        (true, 150) => "ANIM 1.5X",
        (true, 200) => "ANIM 2X",
        (true, 300) => "ANIM 3X",
        (true, _) => "ANIM ON",
    }
}

/// Writes the names on the buttons, as they stand, and puts the knobs on the sliders
/// (`0x494CC`). There is no joystick support, so the players are on the keyboard. `pressed` is
/// shown going in (`0x49228`, `0x49318`).
pub fn draw(fb: &mut Framebuffer, options: &BoardOptions, speed: u32, pressed: Option<Control>) {
    let either = |on: bool, yes: &'static str, no: &'static str| if on { yes } else { no };
    let labels = [
        (Control::Save, "SAVE", 26, 25),
        (Control::Load, "LOAD", 26, 50),
        (Control::Keys, "KEYS", 26, 75),
        (Control::Calibrate, "CALIBRATE", 192, 25),
        (Control::FirstControl, "KEYBOARD 1", 192, 50),
        (Control::SecondControl, "KEYBOARD 2", 192, 75),
        (Control::Animation, animation_label(options.animation, speed), 26, 100),
        (Control::Music, "MUSIC VOLUME", 26, 146),
        (Control::Sound, "SOUND VOLUME", 192, 146),
        (Control::Grid, either(options.grid, "GRID ON", "GRID OFF"), 26, 125),
        (Control::Squares, either(options.squares, "SQUARES ON", "SQUARES OFF"), 192, 100),
        (Control::Alert, either(options.alert, "ALERT ON", "ALERT OFF"), 192, 125),
    ];
    for (control, text, left, top) in labels {
        if pressed == Some(control) {
            font::blit_sup1(fb, [0, 118, 105, 22], (left, top), false);
        }
        let x = left + (101 - 8 * text.len() as i32) / 2;
        // The big letters have no full stop, so one is made from the foot of a dash.
        font::draw_og_text(fb, x, top + 7, 1, &text.replace('.', " "));
        if let Some(at) = text.find('.') {
            font::blit_sup1(fb, [137, 189, 3, 3], (x + 8 * at as i32 + 2, top + 11), false);
        }
    }
    for (left, volume) in [(25, options.music), (190, options.sound)] {
        font::blit_sup1(fb, [193, 81, 9, 13], (left + i32::from(volume), 163), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_animation_button_goes_through_the_speeds_and_off() {
        let mut at = (true, 100);
        let mut seen = vec![animation_label(at.0, at.1)];
        for _ in 0..5 {
            at = next_animation(at.0, at.1);
            seen.push(animation_label(at.0, at.1));
        }
        assert_eq!(seen, ["ANIM ON", "ANIM 1.5X", "ANIM 2X", "ANIM 3X", "ANIM OFF", "ANIM ON"]);
    }

    #[test]
    fn a_slider_runs_from_nothing_to_full() {
        assert_eq!(control_at(28, 170), Some(Control::Music));
        assert_eq!(control_at(293, 170), Some(Control::Sound));
        assert_eq!(control_at(160, 100), None);
        for (slider, start) in [(Control::Music, 28), (Control::Sound, 193)] {
            assert_eq!([0, start, start + 40, 319].map(|x| volume_at(slider, x)), [0, 0, 40, 100]);
        }
    }
}
