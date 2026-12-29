//! OG `SUP1.GIF` bitmap font (`write_to_screen_0` `0x474A0`) + minimal 5x7 fallback.

use std::path::Path;
use std::sync::OnceLock;

use dl_assets::gif::GifImage;

use crate::viewport::Framebuffer;

static OG_SUP1_FONT: OnceLock<GifImage> = OnceLock::new();

/// Loads `SUP1.GIF` once so `draw_og_text` can render the original Dark Legions fonts (`0`, `1`, `2`).
/// A folder without it leaves the way open for another, chosen later.
pub fn init_og_font(game_dir: &Path) {
    if OG_SUP1_FONT.get().is_some() {
        return;
    }
    if let Some(gif) = std::fs::read(game_dir.join("SUP1.GIF")).ok().and_then(|b| GifImage::parse(&b).ok()) {
        let _ = OG_SUP1_FONT.set(gif);
    }
}

/// Copies a part (left, top, width, height) of `SUP1.GIF`, where buttons and boxes are too.
pub fn blit_sup1(fb: &mut Framebuffer, from: [i32; 4], to: (i32, i32), solid: bool) {
    let Some(gif) = OG_SUP1_FONT.get() else { return };
    let [left, top, width, height] = from;
    for y in 0..height {
        for x in 0..width {
            let index = gif.pixels[(top + y) as usize * gif.width as usize + (left + x) as usize];
            if solid || index != 0 {
                let [r, g, b] = gif.palette[index as usize];
                fb.fill_rect(to.0 + x, to.1 + y, 1, 1, u32::from_be_bytes([0, r, g, b]));
            }
        }
    }
}

/// Writes a text in the smallest font on as many lines as it takes up to `right` (`0x476BC`).
/// Returns how many.
pub fn draw_og_paragraph(fb: &mut Framebuffer, x: i32, y: i32, right: i32, text: &str) -> i32 {
    lay_out(x, right, text, |letter, at, line| blit_sup1(fb, letter, (at, y + 6 * line), false))
}

/// On how many lines a text goes, that wide.
pub fn og_lines(width: i32, text: &str) -> i32 {
    lay_out(0, width, text, |_, _, _| {})
}

/// Gives each letter's part of `SUP1.GIF`, how far right it goes, and on which line.
fn lay_out(x: i32, right: i32, text: &str, mut put: impl FnMut([i32; 4], i32, i32)) -> i32 {
    let (mut at, mut line) = (x, 0);
    for (i, c) in text.bytes().enumerate() {
        let from = match c {
            b'A'..=b'Z' => 4 * i32::from(c - b'A'),
            b'0'..=b'9' => 104 + 4 * i32::from(c - b'0'),
            b'!' => 156,
            b'\'' => 169,
            b'+' => 148,
            b',' => 172,
            b'-' => 144,
            b'.' => 153,
            b':' => 163,
            b'?' => 159,
            _ => -1,
        };
        if from >= 0 {
            let width = if matches!(c, b'A'..=b'Z' | b'0'..=b'9' | b'.' | b':' | b'?') { 4 } else { 3 };
            put([from, 150, width, 5], at, line);
        }
        if c == b'.' {
            at -= 2;
        }
        if c == b' ' {
            let rest = &text[i..];
            let spaces = rest.len() - rest.trim_start_matches(' ').len();
            let word = rest[spaces..].find(' ').unwrap_or(rest.len() - spaces);
            if at > right - 4 || at + 4 * (spaces + word) as i32 - 4 >= right {
                (at, line) = (x, line + 1);
            }
        }
        if c != b' ' || at != x {
            at += 4;
        }
    }
    line + 1
}

/// Hotspots from `byte_98954` in `mouse_set_cursor_shape` (`0x3ED44`).
const OG_CURSOR_HOTSPOTS: [(i32, i32); 8] = [
    (0, 0),
    (5, 4),
    (6, 6),
    (5, 8),
    (7, 7),
    (9, 9),
    (7, 6),
    (4, 2),
];

/// Renders the exact `16x16` OG mouse cursor `cursor_idx` (`0..=7`) from `SUP1.GIF`
/// (`blit_rect(17*idx + 151, 63, 0, 0, 3)` -> inclusive `(17*idx + 136..=151, 48..=63)`,
/// skipping the 1px `pal[103]` red border at `x = 17*idx + 135, y = 47`).
pub fn draw_og_cursor(fb: &mut Framebuffer, cursor_idx: usize, ox: i32, oy: i32) {
    let Some(gif) = OG_SUP1_FONT.get() else {
        return;
    };
    let idx = cursor_idx.min(7);
    let (hx, hy) = OG_CURSOR_HOTSPOTS[idx];
    let sx0 = 17 * idx + 136;
    let sy0 = 48usize;
    let gw = gif.width as usize;
    let gh = gif.height as usize;
    let base_x = ox - hx;
    let base_y = oy - hy;
    for py in 0..16usize {
        let dy = base_y + py as i32;
        if dy < 0 || dy >= fb.height as i32 || sy0 + py >= gh {
            continue;
        }
        for px in 0..16usize {
            let dx = base_x + px as i32;
            if dx < 0 || dx >= fb.width as i32 || sx0 + px >= gw {
                continue;
            }
            let pidx = gif.pixels[(sy0 + py) * gw + (sx0 + px)] as usize;
            if pidx == 0 || pidx == 103 {
                continue;
            }
            let [r, g, b] = gif.palette[pidx];
            fb.pixels[(dy as usize) * fb.width + (dx as usize)] =
                ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
        }
    }
}

/// Renders `text` using the exact `SUP1.GIF` OG bitmap font (`write_to_screen_0` `0x474A0`):
/// - `font_id == 0`: `3x4` (`y = 150..=154`, advance `4`)
/// - `font_id == 1`: `8x7` (`y = 156..=172`, advance `8`)
/// - `font_id == 2`: `10x11` (`y = 174..=197`, advance `10`)
pub fn draw_og_text(fb: &mut Framebuffer, x: i32, y: i32, font_id: usize, text: &str) {
    write(fb, x, y, font_id, text, None);
}

/// The same in another colour, with the shading of the font's own.
pub fn draw_og_text_in(fb: &mut Framebuffer, x: i32, y: i32, font_id: usize, text: &str, colour: u32) {
    write(fb, x, y, font_id, text, Some(colour));
}

/// The strongest part of the fonts' own colour at its brightest.
const BRIGHTEST: u32 = 200;

fn write(fb: &mut Framebuffer, x: i32, y: i32, font_id: usize, text: &str, colour: Option<u32>) {
    let Some(gif) = OG_SUP1_FONT.get() else {
        let (scale, color) = match font_id {
            2 => (1, 0x00FFD700),
            1 => (1, 0x00FFFFFF),
            _ => (1, 0x00CCCCCC),
        };
        draw_text(fb, x, y, scale, colour.unwrap_or(color), text);
        return;
    };

    const Y_OFF: [i32; 3] = [150, 156, 174];
    const W: [i32; 3] = [3, 8, 10];
    const H: [i32; 3] = [4, 7, 11];
    let fid = font_id.min(2);
    let base_y = Y_OFF[fid];
    let cw = W[fid];
    let ch = H[fid];
    let gw = gif.width as usize;
    let gh = gif.height as usize;

    let mut dx = x;
    for raw_ch in text.chars() {
        let c = raw_ch.to_ascii_uppercase();
        let mut sy = base_y;
        let sx_right = if ('A'..='Z').contains(&c) {
            Some((cw + 1) * ((c as i32) - ('A' as i32)) + cw)
        } else if ('0'..='9').contains(&c) {
            let mut off = ((c as i32) - ('0' as i32)) * (cw + 1);
            if fid != 0 {
                sy += ch + 2;
            } else {
                off += 0x68;
            }
            Some(off + cw)
        } else {
            match c {
                '-' => {
                    if fid == 1 {
                        sy = 187;
                        Some(142)
                    } else {
                        Some(cw + 144)
                    }
                }
                '.' => Some(cw + 153),
                '&' => {
                    let base = if fid != 0 {
                        sy += ch + 2;
                        108
                    } else {
                        180
                    };
                    Some(base + cw)
                }
                '=' => {
                    let base = if fid != 0 {
                        sy += ch + 2;
                        207
                    } else {
                        175
                    };
                    Some(base + cw)
                }
                _ => None,
            }
        };

        if let Some(rx) = sx_right {
            let sx0 = rx - cw;
            for py in 0..=ch {
                let src_y = sy + py;
                let dst_y = y + py;
                if src_y < 0 || src_y >= gh as i32 || dst_y < 0 || dst_y >= fb.height as i32 {
                    continue;
                }
                for px in 0..=cw {
                    let src_x = sx0 + px;
                    let dst_x = dx + px;
                    if src_x < 0 || src_x >= gw as i32 || dst_x < 0 || dst_x >= fb.width as i32 {
                        continue;
                    }
                    let pidx = gif.pixels[(src_y as usize) * gw + (src_x as usize)] as usize;
                    if pidx == 0 {
                        continue;
                    }
                    let [r, g, b] = gif.palette[pidx];
                    let shade = u32::from(r.max(g).max(b)).min(BRIGHTEST);
                    fb.pixels[(dst_y as usize) * fb.width + (dst_x as usize)] = match colour {
                        None => u32::from_be_bytes([0, r, g, b]),
                        Some(colour) => {
                            let [_, r, g, b] = colour.to_be_bytes().map(|part| (u32::from(part) * shade / BRIGHTEST) as u8);
                            u32::from_be_bytes([0, r, g, b])
                        }
                    };
                }
            }
        }

        dx += cw;
        if fid == 0 {
            dx += 1;
        }
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x06],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x06, 0x02, 0x04],
        ':' => [0x00, 0x06, 0x06, 0x00, 0x06, 0x06, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '\\' => [0x10, 0x08, 0x08, 0x04, 0x02, 0x02, 0x01],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        '[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        ']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        ' ' => [0x00; 7],
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F],
    }
}

pub fn draw_text(fb: &mut Framebuffer, x: i32, y: i32, scale: i32, rgb: u32, text: &str) {
    let mut cx = x;
    for ch in text.chars() {
        let rows = glyph_5x7(ch);
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits & (1 << (4 - rx))) != 0 {
                    fb.fill_rect(
                        cx + rx * scale,
                        y + (ry as i32) * scale,
                        scale,
                        scale,
                        rgb,
                    );
                }
            }
        }
        cx += 6 * scale;
    }
}
