//! OG UI, 2D blitter/dissolve primitives, polygon hit-testing, key config,
//! chat/text input, roster hit-testing, and Silicon Knights / SSI credits (`0x11264`..`0x51A3C`).

use crate::keys::{Action, KeyMap};
use dl_sim::specials::SpecialCheck;
use crate::viewport::Framebuffer;

/// OG `byte_998B7` default keybinding scancodes for Player 1 and Player 2 (`ui_reset_default_keys` `0x4CA88`).
pub const DEFAULT_KEYS_P1: [u8; 10] = [17, 18, 32, 46, 45, 44, 30, 16, 57, 31];
pub const DEFAULT_KEYS_P2: [u8; 10] = [72, 73, 77, 81, 80, 79, 75, 71, 78, 28];

pub const KEY_ENTRY_LABELS: [&str; 10] = [
    "NORTH KEY ",
    "N.EAST KEY",
    "EAST KEY  ",
    "S.EAST KEY",
    "SOUTH KEY ",
    "S.WEST KEY",
    "WEST KEY  ",
    "N.WEST KEY",
    "SPECIAL 1 ",
    "SPECIAL 2 ",
];

/// OG `dword_4A420` 26 spell/toolbar icon `(x, y)` coordinates (`ui_animate_spell_icon` `0x4AC88`).
pub const SPELL_ICON_POSITIONS: [(i32, i32); 26] = [
    (90, 84), (124, 84), (73, 98), (107, 98), (90, 112), (100, 100), (124, 112),
    (197, 84), (231, 84), (214, 98), (248, 98), (197, 112), (231, 112),
    (65, 18), (90, 18), (115, 18), (65, 38), (100, 100), (90, 38), (115, 38),
    (204, 18), (229, 18), (254, 18), (204, 38), (229, 38), (254, 38),
];

/// OG `dword_49D00` 30 UI polygon buttons (`8 x (x, y)`, `-1` sentinel) (`ui_hit_test_polygon_buttons` `0x4A0C0`).
#[rustfmt::skip]
pub const UI_POLYGON_BUTTONS: [[(i32, i32); 8]; 30] = [
    [(156, 54), (155, 86), (127, 85), (-1, -1), (-1, -1), (-1, -1), (-1, -1), (-1, -1)],
    [(159, 54), (190, 86), (160, 85), (-1, -1), (-1, -1), (-1, -1), (-1, -1), (-1, -1)],
    [(95, 117), (123, 145), (68, 146), (-1, -1), (-1, -1), (-1, -1), (-1, -1), (-1, -1)],
    [(219, 117), (247, 145), (190, 146), (-1, -1), (-1, -1), (-1, -1), (-1, -1), (-1, -1)],
    [(86, 73), (94, 74), (99, 79), (98, 85), (93, 90), (86, 89), (80, 85), (81, 79)],
    [(120, 73), (128, 74), (133, 79), (134, 85), (127, 90), (120, 89), (114, 85), (115, 79)],
    [(69, 87), (77, 88), (82, 93), (81, 99), (76, 104), (69, 103), (63, 99), (64, 93)],
    [(103, 87), (111, 88), (116, 93), (115, 99), (110, 104), (103, 103), (97, 99), (98, 93)],
    [(86, 101), (94, 102), (99, 107), (98, 113), (93, 118), (86, 117), (80, 113), (81, 107)],
    [(-1, -1); 8],
    [(120, 101), (128, 102), (133, 107), (134, 113), (127, 118), (120, 117), (114, 113), (115, 107)],
    [(192, 73), (200, 74), (205, 79), (204, 85), (199, 90), (192, 89), (186, 85), (187, 79)],
    [(227, 73), (235, 74), (240, 79), (239, 85), (234, 90), (227, 89), (221, 85), (222, 79)],
    [(210, 87), (218, 88), (223, 93), (222, 99), (217, 104), (210, 103), (204, 99), (205, 93)],
    [(244, 87), (252, 88), (257, 93), (256, 99), (251, 104), (244, 103), (238, 99), (239, 93)],
    [(192, 101), (200, 102), (205, 107), (204, 113), (199, 118), (192, 117), (186, 113), (187, 107)],
    [(227, 101), (235, 102), (240, 107), (239, 113), (234, 118), (227, 117), (221, 113), (222, 107)],
    [(61, 7), (69, 8), (74, 13), (73, 19), (68, 24), (61, 23), (55, 19), (56, 13)],
    [(86, 7), (94, 8), (99, 13), (98, 19), (93, 24), (86, 23), (80, 19), (81, 13)],
    [(111, 7), (119, 8), (124, 13), (123, 19), (118, 24), (111, 23), (105, 19), (106, 13)],
    [(61, 27), (69, 28), (74, 33), (73, 39), (68, 44), (61, 43), (55, 39), (56, 33)],
    [(-1, -1); 8],
    [(86, 27), (94, 28), (99, 33), (98, 39), (93, 44), (86, 43), (80, 39), (81, 33)],
    [(111, 27), (119, 28), (124, 33), (123, 39), (118, 44), (111, 43), (105, 39), (106, 33)],
    [(200, 7), (208, 8), (213, 13), (212, 19), (207, 24), (200, 23), (194, 19), (195, 13)],
    [(224, 7), (232, 8), (237, 13), (236, 19), (231, 24), (224, 23), (218, 19), (219, 13)],
    [(250, 7), (258, 8), (263, 13), (262, 19), (257, 24), (250, 23), (244, 19), (245, 13)],
    [(200, 27), (208, 28), (213, 33), (212, 39), (207, 44), (200, 43), (194, 39), (195, 33)],
    [(224, 27), (232, 28), (237, 33), (236, 39), (231, 44), (224, 43), (218, 39), (219, 33)],
    [(250, 27), (258, 28), (263, 33), (262, 39), (257, 44), (250, 43), (244, 39), (245, 33)],
];

/// OG `off_51034` 193 Silicon Knights & SSI credit strings (`credits_show` `0x51A3C`).
pub const OG_CREDITS: [&str; 193] = [
    "SILICON KNIGHTS CREDITS", "\n", "\n", "ORIGINAL CONCEPT AND DESIGN", "-IN ALPHABETICAL ORDER-",
    "DENIS DYACK", "RICK GOERTZ", "ANDREW SUMMERFIELD", "\n", "\n", "PROGRAMMING",
    "ANDREW SUMMERFIELD", "RICK GOERTZ", "DENIS DYACK", "\n", "\n", "ART DIRECTOR", "SCOTT COLLIE",
    "\n", "\n", "LEAD CHARACTER DESIGNER", "DARREN CRANFORD", "\n", "\n", "LEAD ANIMATOR",
    "MIKE TWEEDLE", "\n", "\n", "ART & ANIMATION", "-IN ALPHABETICAL ORDER-", "SCOTT COLLIE",
    "DARREN CRANFORD", "SCOTT DERBY", "KEVIN GORDON", "KEN MCCULLOCH", "MIKE TWEEDLE", "\n", "\n",
    "SOUND EFFECTS", "DENIS DYACK", "\n", "\n", "CHARACTER VOICES", "\n", "BERSERKER", "RICK GOERTZ",
    "\n", "CONJURER", "LOUANNE HOEKSTRA", "\n", "DEMON", "DARREN CRANFORD", "\n", "FIRE ELEMENTAL",
    "ANDREW SUMMERFIELD", "\n", "ILLUSIONIST", "TRACY GOERTZ", "\n", "ORC", "WILBUR", "\n",
    "PHANTOM", "KEVIN GORDON", "\n", "SEER", "ROSANNE HOEKSTRA", "\n", "SHAPE SHIFTER",
    "SILICON KNIGHTS WASHROOM", "\n", "TEMPLAR", "SCOTT COLLIE", "\n", "THIEF", "DARREN CRANFORD",
    "\n", "TROLL", "DENIS DYACK", "\n", "VAMPIRE", "DENIS DYACK", "\n", "WATER ELEMENTAL",
    "MIKE TWEEDLE", "\n", "WIZARD", "KEN MCCULLOCH", "\n", "WRAITH", "SCOTT DERBY", "\n", "\n",
    "RULE BOOK AND CARD STORIES", "KEN MCCULLOCH", "\n", "\n", "PLAY TESTING", "DAVE COLLIE",
    "BRIAN KILROY", "JOHN TRAFANANKO", "\n", "\n", "SPECIAL THANKS", "WILLIAM DUNN", "RALPH THOMAS",
    "CARYN MICAL", "LYLE HALL", "JOANNE DYACK", "ROBERT DEPETRIS", "NICK SKREPETOS", "\n", "\n",
    "\n", "\n", "\n", "STRATEGIC SIMULATIONS INC CREDITS", "\n", "\n", "ASSOCIATE PRODUCER",
    "WILLIAM DUNN", "\n", "\n", "RULE BOOK EDITORS", "EILEEN MATSUMI - ANDRE VRIGNAUD", "\n", "\n",
    "PRODUCERS", "NICHOLAS BELIAEFF - DAN CERMAK", "\n", "\n", "TECHNICAL ASSISTANT",
    "LEE CRAWFORD", "\n", "\n", "MODEM CONSULTANT", "DAN HITE", "\n", "\n", "MUSIC PRODUCER",
    "RALPH THOMAS", "\n", "\n", "ASSOCIATE MUSIC PRODUCER", "RON CALONJE", "\n", "\n",
    "TEST DEPARTMENT MANAGER", "GLEN CURETON", "\n", "\n", "LEAD TESTER", "FORREST ELAM", "\n",
    "\n", "TESTERS", "BILL WHITE", "JEFF PENA", "JASON DAWDY", "BEN COOLEY", "CHRIS LANKA",
    "JASON RAY", "JOHN CLOUD", "STEVEN OKANO", "\n", "\n", "COMPATIBILITY TESTING",
    "TOP STAR COMPUTING SERVICES INC", "\n", "\n", "GRAPHIC DESIGN AND DTP",
    "LOUIS SAEKOW DESIGN", "DAVE BOUDREAU AND LEEDARA SEARS", "\n", "\n", "PRINTING",
    "A&A PRINTERS AND LITHOGRAPHERS INC", "\n", "\n", "SOUND DRIVER",
    "HUMAN MACHINE INTERFACES INC", "\n", "\n", "FM TIMBRE LIBRARY", "THE FATMAN", "\n", "\n",
    "SOUND TRACK REALIZATION", "EUGENE KOH", "\n", "\n", "ADDITIONAL SOUND EFFECTS", "COOKSEY",
];

/// 8-bit indexed surface for exact OG pixel blitters (`320x200` / arbitrary stride).
#[derive(Debug, Clone)]
pub struct IndexedSurface {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl IndexedSurface {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width * height],
        }
    }

    /// Reads pixel byte at `(x, y)` (`gfx_get_pixel_buf748` `0x12DB0`).
    pub fn get_pixel(&self, x: usize, y: usize) -> u8 {
        self.pixels.get(y * self.width + x).copied().unwrap_or(0)
    }

    /// Copies a single pixel `(x, y)` from `src` (`gfx_copy_pixel_from_buf7` `0x3F0D4`).
    pub fn copy_pixel_from(&mut self, src: &Self, x: usize, y: usize) {
        if x < self.width && y < self.height && x < src.width && y < src.height {
            self.pixels[y * self.width + x] = src.pixels[y * src.width + x];
        }
    }

    /// LFSR-based (`xor 0xB4`) pixel-by-pixel dissolve from `src` (`gfx_dissolve_blit` `0x3F038`).
    pub fn dissolve_from(&mut self, src: &Self, w: usize, h: usize) {
        let mut t = w;
        let mut bits = 0u32;
        while t > 0 {
            t >>= 1;
            bits += 1;
        }
        let mask = (1usize << bits).saturating_sub(1);
        let mut lfsr = 1u32;
        loop {
            let x = (lfsr as usize) & mask;
            let y = (lfsr as usize) >> bits;
            if y < h && x < w {
                self.copy_pixel_from(src, x, y);
            }
            let lsb = lfsr & 1;
            lfsr >>= 1;
            if lsb != 0 {
                lfsr ^= 0xB400;
            }
            if lfsr == 1 {
                break;
            }
        }
        self.copy_pixel_from(src, 0, 0);
    }
}

/// Transparent (`!= 0`) blit with optional H/V flip (`gfx_blit_flipped_transparent` `0x14570`).
pub fn blit_flipped_transparent(
    src: &IndexedSurface,
    dst: &mut IndexedSurface,
    sx0: usize,
    sy0: usize,
    sx1: usize,
    sy1: usize,
    dx0: usize,
    dy0: usize,
    flip_x: bool,
    flip_y: bool,
) {
    let w = sx1.saturating_sub(sx0) + 1;
    let h = sy1.saturating_sub(sy0) + 1;
    for row in 0..h {
        let sy = if flip_y { sy1 - row } else { sy0 + row };
        let dy = dy0 + row;
        if sy >= src.height || dy >= dst.height {
            continue;
        }
        for col in 0..w {
            let sx = if flip_x { sx1 - col } else { sx0 + col };
            let dx = dx0 + col;
            if sx >= src.width || dx >= dst.width {
                continue;
            }
            let px = src.pixels[sy * src.width + sx];
            if px != 0 {
                dst.pixels[dy * dst.width + dx] = px;
            }
        }
    }
}

/// Copies a rectangle transposed `(row -> col)` between surfaces (`gfx_blit_transposed` `0x14668`).
pub fn blit_transposed(
    src: &IndexedSurface,
    dst: &mut IndexedSurface,
    sx0: usize,
    sy0: usize,
    sx1: usize,
    sy1: usize,
    dx0: usize,
    dy0: usize,
) {
    let w = sx1.saturating_sub(sx0) + 1;
    let h = sy1.saturating_sub(sy0) + 1;
    for row in 0..h {
        for col in 0..w {
            let sx = sx0 + col;
            let sy = sy0 + row;
            let dx = dx0 + row;
            let dy = dy0 + col;
            if sx < src.width && sy < src.height && dx < dst.width && dy < dst.height {
                dst.pixels[dy * dst.width + dx] = src.pixels[sy * src.width + sx];
            }
        }
    }
}

/// Scaled/shifted bitmap blit with 2x flag and `0x69`/`0x08` palette index remap
/// (`gfx_blit_scaled_clip` `0x12810`).
pub fn blit_scaled_clip(
    src: &IndexedSurface,
    dst: &mut IndexedSurface,
    dx0: usize,
    dy0: usize,
    scale_2x: bool,
    remap_69: Option<u8>,
    remap_08: Option<u8>,
) {
    let shift = if scale_2x { 1 } else { 0 };
    for y in 0..(src.height >> shift) {
        for x in 0..(src.width >> shift) {
            let mut px = src.pixels[(y << shift) * src.width + (x << shift)];
            if px == 0x69 {
                if let Some(r) = remap_69 {
                    px = r;
                }
            } else if px == 0x08 {
                if let Some(r) = remap_08 {
                    px = r;
                }
            }
            if dx0 + x < dst.width && dy0 + y < dst.height {
                dst.pixels[(dy0 + y) * dst.width + (dx0 + x)] = px;
            }
        }
    }
}

/// 2D affine rotated/scaled sprite blit around `(cx, cy)` (`gfx_blit_rotated_scaled` `0x11264`).
pub fn blit_rotated_scaled(
    src: &IndexedSurface,
    dst: &mut IndexedSurface,
    cx: i32,
    cy: i32,
    angle_deg: i32,
    scale_2x: bool,
) {
    let rad = ((angle_deg.rem_euclid(360)) as f64).to_radians();
    let (sin_a, cos_a) = (rad.sin(), rad.cos());
    let inv_s = if scale_2x { 2.0 } else { 1.0 };
    let scx = (src.width as f64) * 0.5;
    let scy = (src.height as f64) * 0.5;
    for dy in 0..dst.height {
        for dx in 0..dst.width {
            let rx = (dx as i32 - cx) as f64 * inv_s;
            let ry = (dy as i32 - cy) as f64 * inv_s;
            let sx = (rx * cos_a + ry * sin_a + scx).round() as isize;
            let sy = (-rx * sin_a + ry * cos_a + scy).round() as isize;
            if sx >= 0 && sy >= 0 && (sx as usize) < src.width && (sy as usize) < src.height {
                let px = src.pixels[(sy as usize) * src.width + (sx as usize)];
                if px != 0 {
                    dst.pixels[dy * dst.width + dx] = px;
                }
            }
        }
    }
}

/// Horizontal Bresenham-scaled transition wipe strip (`gfx_blit_2d_strip_left` `0x351AC` / `right` `0x35250`).
pub fn blit_2d_strip(src_row: &[u8], dst_row: &mut [u8], step: usize, max_w: usize, right_side: bool) {
    if step >= max_w || src_row.is_empty() || dst_row.is_empty() {
        return;
    }
    let ratio = 1000 - (1000 * step) / max_w.max(1);
    let mut acc = 0usize;
    let mut si = if right_side { src_row.len() - 1 } else { 0 };
    let mut di = if right_side { dst_row.len() - 1 } else { 0 };
    for _ in 0..max_w {
        dst_row[di] = src_row[si];
        if acc > 1000 {
            acc -= 1000;
            if right_side {
                si = si.saturating_sub(1);
            } else {
                si = (si + 1).min(src_row.len() - 1);
            }
        } else if right_side {
            if di == 0 {
                break;
            }
            di -= 1;
            si = si.saturating_sub(1);
        } else {
            di += 1;
            si = (si + 1).min(src_row.len() - 1);
            if di >= dst_row.len() {
                break;
            }
        }
        acc += ratio;
    }
}

/// Fades a 768-byte VGA palette down to 75% (`* 3 / 4`) by 1 per step (`gfx_fade_palette_to_75pct` `0x142B8`).
pub fn fade_palette_to_75pct_step(pal: &mut [u8], orig_pal: &[u8]) -> bool {
    let mut changed = false;
    for (p, &orig) in pal.iter_mut().zip(orig_pal.iter()) {
        let target = ((3 * orig as u16) >> 2) as u8;
        if *p > target {
            *p -= 1;
            changed = true;
        }
    }
    changed
}

/// Computes `(dx, dy)` screen-shake jitter rect (`gfx_play_screen_shake_or_effect` `0x1CD7C`).
pub fn screen_shake_jitter(jx: i32, jy: i32, flip: bool) -> (i32, i32, i32, i32) {
    if flip {
        (319 - jx, 199 - jy, 0, 0)
    } else {
        (319 - jx, 199 - jy, jx, jy)
    }
}

/// Wait ticks early-abort check (`ui_wait_ticks_or_input` `0x13E00`).
pub fn wait_ticks_aborted(ticks: i32, input_seen: bool) -> bool {
    ticks > 0 && input_seen
}

/// Selects OG unit status badge palette index (`ui_draw_unit_status_badge` `0x1F4D0`).
pub fn unit_status_badge_color(
    status: u8,
    hp: u8,
    max_hp: u8,
    hidden: bool,
    is_orbkeeper: bool,
) -> u8 {
    let pct = if max_hp > 0 { (100 * hp as u16 / max_hp as u16) as u8 } else { 0 };
    if status == 1 {
        75
    } else if status == 2 {
        101
    } else if pct < 20 {
        248
    } else if hidden {
        86
    } else if is_orbkeeper {
        232
    } else {
        0
    }
}

/// Draws 3D viewport frame border chrome (`hud_draw_3d_frame_border` `0x350E8`).
pub fn hud_draw_3d_frame_border(fb: &mut Framebuffer) {
    fb.stroke_rect(0, 0, fb.width.saturating_sub(1) as i32, fb.height.saturating_sub(1) as i32, 0x007A6244);
}

/// Computes unit slot X offset in the 8-slot HUD bar (`hud_draw_selected_unit_slot` `0x3A9A8`).
pub fn hud_selected_unit_slot_x(slot_idx: usize, scroll_offset: usize) -> Option<usize> {
    let rel = slot_idx.checked_sub(scroll_offset)?;
    if rel < 8 {
        Some(36 * (rel % 128) + 20)
    } else {
        None
    }
}

/// Draws the frame around what is picked in the bar (`0x3B01C`). Its colours run around it.
pub fn draw_slot_frame(fb: &mut Framebuffer, slot: usize, palette: &dl_assets::col::Palette) {
    let left = 45 * slot + 17;
    let mut dot = |x: usize, y: usize, index: usize| {
        let [r, g, b] = palette.rgb8[index];
        fb.put_pixel(x, y, u32::from_be_bytes([0, r, g, b]));
    };
    for i in 0..37 {
        dot(left + i, 5, 0xFB - i % 12);
    }
    for y in 5..40 {
        dot(left + 1, y, 0xF0 + y % 12);
        dot(left + 37, y, 0xFB - y % 12);
    }
    for i in 0..37 {
        dot(left + i, 39, 0xF0 + i % 12);
    }
}

/// Draws scaled mana and HP bars (`ui_draw_mana_hp_bars` `0x4B3FC`).
pub fn draw_mana_hp_bars(fb: &mut Framebuffer, mana: i32, hp: i32, max_val: i32) {
    let denom = max_val.max(1);
    let mana_w = (48 * mana.clamp(0, denom) / denom).max(0);
    let hp_w = (48 * hp.clamp(0, denom) / denom).max(0);
    fb.fill_rect(133, 134, 48, 4, 0x00181818);
    if mana_w > 0 {
        fb.fill_rect(133, 134, mana_w, 4, 0x003388EE);
    }
    fb.fill_rect(133, 139, 48, 4, 0x00181818);
    if hp_w > 0 {
        fb.fill_rect(133, 139, hp_w, 4, 0x00CC3333);
    }
}

/// What the original says when a character with that much life cannot use its power on the board
/// (`0x35B30`, `0x35D5C` and what it calls). It says nothing about some: a frozen one, or no power.
pub fn special_refusal(check: SpecialCheck, char_type: u8, hp: u8) -> Option<String> {
    let text = match check {
        SpecialCheck::IsZombie => "ZOMBIE CHARACTERS CAN NOT PERFORM SPECIALS.",
        SpecialCheck::IsInsane => "INSANE CHARACTERS CAN NOT PERFORM SPECIALS.",
        SpecialCheck::IsIllusion => "ILLUSIONS CAN NOT PERFORM SPECIALS.",
        SpecialCheck::InsufficientHp { .. } => match char_type {
            0 => "YOUR WIZARD DOES NOT HAVE ENOUGH LIFEFORCE TO CREATE AN ICEBALL!",
            1 => {
                return Some(format!("YOU NEED A MINIMUM OF  6 HP TO CREATE AN ILLUSION. YOU CURRENTLY HAVE {hp}."));
            }
            2 => {
                return Some(format!("YOU NEED A MINIMUM OF 11 HP TO CONJURE A CREATURE. YOU CURRENTLY HAVE {hp}."));
            }
            6 => "YOUR TROLL DOES NOT HAVE ENOUGH LIFEFORCE TO MORPH INTO A ROCK.",
            8 => "YOUR TEMPLAR DOES NOT HAVE ENOUGH LIFEFORCE TO PERFORM A HEALING.",
            10 => "YOUR FIRE ELEMENTAL DOES NOT HAVE ENOUGH LIFEFORCE TO GO NOVA.",
            11 => "YOUR THIEF DOES NOT HAVE ENOUGH LIFEFORCE TO REMOVE A TRAP.",
            14 => "YOU DON'T HAVE ENOUGH LIFEFORCE!",
            _ => "YOU DO NOT HAVE ENOUGH LIFEFORCE TO PERFORM A SPECIAL.",
        },
        SpecialCheck::MaxIllusionsReached => {
            "YOU ARE AT THE MAXIMUM NUMBER OF ILLUSIONS AND CONJURED CREATURES (50)."
        }
        SpecialCheck::ArmyFull => "YOUR ARMY IS AT IT'S MAXIMUM SIZE.",
        SpecialCheck::OrbkeeperForbidden => "YOUR TROLL CAN NOT MORPH INTO A ROCK BECAUSE IT IS THE ORB HOLDER.",
        SpecialCheck::MustBeOnWater => "THE WATER ELEMENTAL MUST BE ON WATER TO USE THE SPECIAL.",
        SpecialCheck::CannotMorphOnWater => "SHAPESHIFTERS CAN NOT CHANGE THEIR FORM OVER WATER!",
        SpecialCheck::AlreadyMoved => "YOU HAVE ALREADY MOVED THIS CHARACTER.",
        SpecialCheck::IsFrozen | SpecialCheck::NoSpecialForType | SpecialCheck::Ready => return None,
    };
    Some(text.to_string())
}

/// What the original says when a creature costs more life than the caster has (`0x4B508`).
pub fn too_dear_message(char_type: u8) -> &'static str {
    match char_type {
        1 => "YOUR ILLUSIONIST DOES NOT HAVE ENOUGH LIFEFORCE TO CREATE THIS ILLUSION.",
        2 => "YOUR CONJURER DOES NOT HAVE ENOUGH LIFEFORCE TO CONJURE THIS CREATURE.",
        _ => "YOUR SHAPE SHIFTER DOES NOT HAVE ENOUGH LIFEFORCE TO TRANSFORM INTO THIS CREATURE.",
    }
}

/// Draws pressed/unpressed action or menu button (`ui_draw_action_button` `0x4B560` / `ui_draw_menu_button` `0x49228`).
pub fn draw_ui_button(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32, pressed: bool) {
    let fill = if pressed { 0x003A2E22 } else { 0x005A4A38 };
    let border = if pressed { 0x00FFD700 } else { 0x00A08A68 };
    fb.fill_rect(x, y, w, h, fill);
    fb.stroke_rect(x, y, w, h, border);
}

/// Maps volume slider X (`min_x..=min_x+100`) to `0..=100` pct & `0..=127` MIDI/SFX level (`ui_drag_volume_slider` `0x4974C`).
pub fn drag_volume_slider_step(mouse_x: i32, is_sfx: bool) -> (u8, u8, bool) {
    let min_x = if is_sfx { 193 } else { 28 };
    let clamped = mouse_x.clamp(min_x, min_x + 100);
    let pct = (clamped - min_x) as u8;
    let level_127 = ((127 * pct as i32) / 100) as u8;
    (pct, level_127, pct > 0)
}

/// Horizontal ray X-intersection with polygon edge (`poly_edge_intersect_x` `0x4A314`).
pub fn poly_edge_intersect_x(x0: i32, y0: i32, x1: i32, y1: i32, px: i32, py: i32) -> Option<(i32, i32)> {
    if x0 == x1 {
        return None;
    }
    let slope = 10000 * (y0 - y1) / (x0 - x1);
    let b = y0 - slope * x0 / 10000;
    let ix = if slope != 0 { 10000 * (py - b) / slope } else { px };
    let iy = b + px * slope / 10000;
    Some((ix, iy))
}

/// Point-in-polygon hit test for OG UI button groups `0 (0..4)`, `1 (4..17)`, `2 (17..30)`
/// (`ui_hit_test_polygon_buttons` `0x4A0C0`).
pub fn hit_test_polygon_buttons(px: i32, py: i32, group: u16) -> Option<usize> {
    let (start, end) = match group {
        0 => (0, 4),
        1 => (4, 17),
        2 => (17, 30),
        _ => return None,
    };
    for idx in start..end {
        let poly = &UI_POLYGON_BUTTONS[idx];
        let verts: Vec<(i32, i32)> = poly.iter().copied().take_while(|&(vx, _)| vx != -1).collect();
        if verts.len() < 3 {
            continue;
        }
        let mut inside = false;
        let mut j = verts.len() - 1;
        for i in 0..verts.len() {
            let (xi, yi) = verts[i];
            let (xj, yj) = verts[j];
            if ((yi > py) != (yj > py))
                && ((px as f64)
                    < ((xj - xi) as f64) * ((py - yi) as f64) / ((yj - yi) as f64) + (xi as f64))
            {
                inside = !inside;
            }
            j = i;
        }
        if inside {
            return Some(idx);
        }
    }
    None
}

/// Measures next word fit for bitmap font wrapping (`ui_word_fits_line` `0x47A5C`).
pub fn word_fits_line(text: &str, cur_x: i32, max_x: i32) -> bool {
    let bytes = text.as_bytes();
    let mut len = 0usize;
    while len < bytes.len() && bytes[len] == b' ' {
        len += 1;
    }
    while len < bytes.len() && bytes[len] != b' ' {
        len += 1;
    }
    cur_x + 4 * (len as i32) - 4 >= max_x
}

/// Filters and applies a single character to OG text/chat input buffers (`ui_text_input_box` `0x47AA4` / `net_chat_input_dialog` `0x46348`).
pub fn apply_text_input_char(buf: &mut String, ch: char, max_len: usize, chat_mode: bool) -> bool {
    if ch == '\r' || ch == '\n' {
        return true;
    }
    if ch == '\x08' {
        buf.pop();
        return false;
    }
    if buf.len() >= max_len {
        return false;
    }
    let up = ch.to_ascii_uppercase();
    let allowed = up.is_ascii_uppercase()
        || up.is_ascii_digit()
        || up == ' '
        || if chat_mode {
            matches!(up, '!' | '+' | '-' | '.' | ':' | '?')
        } else {
            matches!(up, '&' | '-' | '=')
        };
    if allowed {
        buf.push(up);
    }
    false
}

/// Strategic board `SBUTS` toolbar actions (`ui_board_toolbar_loop` `0x4A7DC`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarAction {
    Retire,
    Chat,
    Stats,
    Options,
    ToggleOverheadView,
    OrderCursor(u8),
}

pub fn decode_toolbar_button(btn_id: usize) -> Option<ToolbarAction> {
    match btn_id {
        4 => Some(ToolbarAction::Retire),
        5 => Some(ToolbarAction::Chat),
        6 => Some(ToolbarAction::Stats),
        7 => Some(ToolbarAction::Options),
        // `ui_board_toolbar_loop @ 0x4A7DC` cases 8, 9 set `byte_DCFE1 = 1` (toggle 2D overhead board view).
        8 | 9 => Some(ToolbarAction::ToggleOverheadView),
        10..=16 => Some(ToolbarAction::OrderCursor((btn_id - 9) as u8)),
        _ => None,
    }
}

/// Key configuration state (`ui_key_config_dialog` `0x4C6A8`..`ui_show_player_keybindings` `0x4CB58`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyConfigState {
    pub bindings: [[u8; 10]; 2],
    pub active_player: usize,
}

impl Default for KeyConfigState {
    fn default() -> Self {
        Self {
            bindings: [DEFAULT_KEYS_P1, DEFAULT_KEYS_P2],
            active_player: 0,
        }
    }
}

impl KeyConfigState {
    /// Resets both players' bindings to `DEFAULT_KEYS_P1`/`DEFAULT_KEYS_P2` (`ui_reset_default_keys` `0x4CA88`).
    pub fn reset_defaults(&mut self) {
        self.bindings = [DEFAULT_KEYS_P1, DEFAULT_KEYS_P2];
    }

    /// Rebinds `key_idx` (`0..10`) for `player` (`ui_draw_or_bind_key_entry` `0x4C968`).
    pub fn bind_key(&mut self, player: usize, key_idx: usize, scancode: u8) {
        if player < 2 && key_idx < 10 {
            self.bindings[player][key_idx] = scancode;
        }
    }

    /// The keybinding labels for `player` (`ui_show_player_keybindings` `0x4CB58`) with their
    /// real keys. Blank for the diagonals, which have no key of their own here.
    pub fn format_player_bindings(&self, player: usize, keys: &KeyMap) -> Vec<String> {
        use Action::*;
        let actions = [
            [P1Up, P1Right, P1Down, P1Left, P1Attack1, P1Attack2],
            [P2Up, P2Right, P2Down, P2Left, P2Attack1, P2Attack2],
        ][player.min(1)];
        let mut lines = vec![String::new(); KEY_ENTRY_LABELS.len()];
        for (action, i) in actions.into_iter().zip([0, 2, 4, 6, 8, 9]) {
            lines[i] = format!("{}: {}", KEY_ENTRY_LABELS[i].trim_end(), keys.name(action));
        }
        lines
    }

    /// Returns key-config header text (`ui_draw_key_config_header` `0x4CAC8`).
    pub fn header_text(mode: usize) -> &'static str {
        match mode {
            0 => "KEY CONTROL",
            1 => "PLAYER 1",
            2 => "PLAYER 2",
            _ => "",
        }
    }

    /// Left/right panel rects from `KEYS.GIF` (`ui_blit_gif_left_panel` `0x4C884` / `right` `0x4C8B4`).
    pub fn panel_rects() -> ((i32, i32, i32, i32), (i32, i32, i32, i32)) {
        ((22, 50, 113, 162), (129, 50, 295, 162))
    }

    /// Draws the key config menu box (`ui_draw_key_config_menu` `0x4C7B4`).
    pub fn draw_menu(fb: &mut Framebuffer) {
        draw_ui_button(fb, 22, 50, 91, 112, false);
    }

    /// Handles F1-F5/F10 action in key config dialog (`ui_key_config_dialog` `0x4C6A8` / `ui_edit_player_keys` `0x4C8E8`).
    pub fn handle_fkey(&mut self, fkey_1_to_10: u8) -> bool {
        match fkey_1_to_10 {
            1 => {
                self.active_player = 0;
                true
            }
            2 => {
                self.active_player = 0;
                true
            }
            3 => {
                self.active_player = 1;
                true
            }
            4 => {
                self.active_player = 1;
                true
            }
            5 => {
                self.reset_defaults();
                self.active_player = 0;
                true
            }
            10 => false,
            _ => true,
        }
    }
}

/// Unit roster dialog hit zones (`ui_unit_roster_dialog` `0x4CD24`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RosterClick {
    Exit,
    ScrollUp,
    ScrollDown,
    UnitRowArea,
}

pub fn hit_test_roster_dialog(x: i32, y: i32) -> Option<RosterClick> {
    if (160..=180).contains(&x) && (178..=196).contains(&y) {
        Some(RosterClick::Exit)
    } else if (6..=26).contains(&x) && (83..=96).contains(&y) {
        Some(RosterClick::ScrollUp)
    } else if (6..=26).contains(&x) && (106..=119).contains(&y) {
        Some(RosterClick::ScrollDown)
    } else if (40..=160).contains(&x) && (33..=170).contains(&y) {
        Some(RosterClick::UnitRowArea)
    } else {
        None
    }
}

/// Source/destination blit rect helper for OG button press/release animations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonBlitRect {
    pub src_x: i32,
    pub src_y: i32,
    pub dst_x: i32,
    pub dst_y: i32,
    pub width: i32,
    pub height: i32,
}

/// Main-menu button press/release rect (`draw_frame? @ 0x13584`):
/// `src_x = 0xCF` (pressed) / `0x108` (released), `src_y = idx * 17`, `dst = (132, idx * 20 + 23)`,
/// `width = 0x37` (55), `height = 0x10` (16).
pub fn main_menu_button_rect(btn_idx: i32, pressed: bool) -> ButtonBlitRect {
    ButtonBlitRect {
        src_x: if pressed { 0xCF } else { 0x108 },
        src_y: btn_idx * 17,
        dst_x: 132,
        dst_y: btn_idx * 20 + 23,
        width: 0x37,
        height: 0x10,
    }
}

/// One step (`0..10`) of the 10-step OG iris zoom overlay (`ui_iris_zoom_in_overlay @ 0x42A74`,
/// `ui_iris_zoom_out_overlay @ 0x42BB4`). Returns `(scale_pct, origin_x, origin_y)`.
pub fn iris_zoom_step(step: usize, center_x: i32, center_y: i32, zoom_in: bool) -> (i32, i32, i32) {
    let s = step.min(9) as i32;
    let cx = center_x - (center_x % 10);
    let cy = center_y - (center_y % 10);
    let step_x = cx / 10;
    let step_y = cy / 10;
    if zoom_in {
        (s * 10, cx - step_x * s, cy - step_y * s)
    } else {
        (90 - s * 10, step_x * (s + 1), step_y * (s + 1))
    }
}

/// Scroll-arrow button press/release rect (`ui_animate_scroll_button @ 0x42D08`).
pub fn scroll_button_rect(btn_idx: i32, pressed: bool) -> ButtonBlitRect {
    let base_y = btn_idx * 34;
    ButtonBlitRect {
        src_x: 0,
        src_y: if pressed { base_y + 0x11 } else { base_y },
        dst_x: 0x16,
        dst_y: 0x30,
        width: 0x0F,
        height: 0x10,
    }
}

/// Buy/Sell/Done button press/release rect (`ui_animate_buy_sell_button @ 0x42DA8`).
pub fn buy_sell_button_rect(btn_idx: i32, pressed: bool) -> ButtonBlitRect {
    let base_x = btn_idx * 0x24;
    ButtonBlitRect {
        src_x: base_x,
        src_y: if pressed { 0x14 } else { 0 },
        dst_x: base_x,
        dst_y: 0x96,
        width: 0x24,
        height: 0x14,
    }
}

/// Steps the 4-slot army-purchase carousel offset by `delta` (`ui_scroll_unit_carousel @ 0x42E4C`).
pub fn carousel_scroll_offset(cur_offset: usize, delta: i32, total_items: usize) -> usize {
    let max_off = total_items.saturating_sub(3) as i32;
    (cur_offset as i32 + delta).clamp(0, max_off) as usize
}

/// Copies a `28 x 44` unit sprite from `src` to `dst` at `(dst_x, dst_y)`, horizontally flipped
/// (`ui_blit_unit_sprite_to_slot @ 0x435A0`).
pub fn blit_unit_sprite_flipped_28x44(
    src: &IndexedSurface,
    src_x: usize,
    src_y: usize,
    dst: &mut IndexedSurface,
    dst_x: usize,
    dst_y: usize,
) {
    const W: usize = 28;
    const H: usize = 44;
    for col in 0..W {
        for row in 0..H {
            let sx = src_x + (W - 1 - col);
            let sy = src_y + row;
            let dx = dst_x + col;
            let dy = dst_y + row;
            if sx < src.width && sy < src.height && dx < dst.width && dy < dst.height {
                let px = src.pixels[sy * src.width + sx];
                dst.pixels[dy * dst.width + dx] = px;
            }
        }
    }
}

/// Returns the visible slice (up to 20 alive units) for `VIEWARMY.GIF`
/// (`ui_draw_roster_list @ 0x4D460`).
pub fn view_army_roster_slice<T>(alive_units: &[T], scroll_offset: usize) -> &[T] {
    if scroll_offset >= alive_units.len() {
        return &[];
    }
    let end = (scroll_offset + 20).min(alive_units.len());
    &alive_units[scroll_offset..end]
}

/// Returns the hovered roster row index (`scroll_offset + row`) inside `(40..=160, 33..=170)`
/// (`view_army_hover_update @ 0x4D6F4`).
pub fn view_army_hover_row(x: i32, y: i32, scroll_offset: usize, total_alive: usize) -> Option<usize> {
    if !(40..=160).contains(&x) || !(33..=170).contains(&y) {
        return None;
    }
    let row = ((y - 33) / 7) as usize;
    if row >= 20 {
        return None;
    }
    let idx = scroll_offset + row;
    (idx < total_alive).then_some(idx)
}

/// Returns the selection-box rect for `selected_idx` in `VIEWARMY.GIF` if visible in `[scroll..scroll+20)`
/// (`view_army_draw_selection_box @ 0x4D924`).
pub fn view_army_selection_box_rect(selected_idx: i32, scroll_offset: i32) -> Option<ButtonBlitRect> {
    if selected_idx < scroll_offset || selected_idx > scroll_offset + 19 {
        return None;
    }
    Some(ButtonBlitRect {
        src_x: 0x51,
        src_y: 0xDE,
        dst_x: 0x2A,
        dst_y: (selected_idx - scroll_offset) * 7 + 0x20,
        width: 0x57,
        height: 4,
    })
}

/// Modal popup button actions (`ui_handle_save_load_buttons @ 0x471E4`, `ui_popup_prompt @ 0x47180`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupButton {
    Load,
    Save,
    Cancel,
}

/// Hit-tests the save/load/cancel modal buttons relative to dialog origin `(ox, oy)`
/// (`ui_handle_save_load_buttons @ 0x471E4`).
pub fn hit_test_popup_buttons(
    mx: i32,
    my: i32,
    ox: i32,
    oy: i32,
    is_save_load_mode: bool,
) -> Option<PopupButton> {
    if !(ox + 0x46..=ox + 0x60).contains(&mx) {
        return None;
    }
    if is_save_load_mode {
        if (oy + 0x1F..=oy + 0x3D).contains(&my) {
            Some(PopupButton::Load)
        } else if (oy + 0x48..=oy + 0x66).contains(&my) {
            Some(PopupButton::Save)
        } else {
            None
        }
    } else if (oy + 0x34..=oy + 0x52).contains(&my) {
        Some(PopupButton::Cancel)
    } else {
        None
    }
}

/// `VIEWARMY.GIF` button rects (`view_army_draw_buttons @ 0x4D0B4`): up, down, exit.
pub fn view_army_button_rects() -> [ButtonBlitRect; 3] {
    [
        ButtonBlitRect { src_x: 0x1C, src_y: 0x24, dst_x: 0x03, dst_y: 0x4F, width: 0x22, height: 0x14 },
        ButtonBlitRect { src_x: 0x34, src_y: 0x24, dst_x: 0x03, dst_y: 0x66, width: 0x22, height: 0x14 },
        ButtonBlitRect { src_x: 0x1C, src_y: 0x24, dst_x: 0x24, dst_y: 0x1C, width: 0x22, height: 0x14 },
    ]
}

/// `VIEWARMY.GIF` scroll button pressed/released blit rect (`ui_draw_button_state @ 0x4D3AC`).
pub fn view_army_scroll_button_rect(is_down: bool, pressed: bool) -> ButtonBlitRect {
    if pressed {
        if is_down {
            ButtonBlitRect { src_x: 0x41, src_y: 0xA3, dst_x: 0x03, dst_y: 0x66, width: 0x15, height: 0x1A }
        } else {
            ButtonBlitRect { src_x: 0x41, src_y: 0x87, dst_x: 0x03, dst_y: 0x4F, width: 0x15, height: 0x1A }
        }
    } else if is_down {
        ButtonBlitRect { src_x: 0x66, src_y: 0x03, dst_x: 0x03, dst_y: 0x66, width: 0x15, height: 0x1A }
    } else {
        ButtonBlitRect { src_x: 0x4F, src_y: 0x03, dst_x: 0x03, dst_y: 0x4F, width: 0x15, height: 0x1A }
    }
}

/// Clamped roster scroll-hold step (`ui_roster_scroll_hold @ 0x4D2AC`).
pub fn roster_scroll_step(cur_offset: usize, is_down: bool, total_alive: usize) -> usize {
    let max_off = total_alive.saturating_sub(20);
    if is_down {
        (cur_offset + 1).min(max_off)
    } else {
        cur_offset.saturating_sub(1)
    }
}

/// What a player does on the trap lock's screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockInput {
    Symbol(u8),
    Auto,
}

/// The symbols on the trap lock's screen: left, top, right, bottom.
pub const LOCK_SYMBOLS: [[i32; 4]; 6] = [
    [177, 107, 203, 128],
    [241, 69, 267, 90],
    [53, 144, 79, 164],
    [241, 144, 267, 165],
    [53, 69, 79, 90],
    [117, 107, 142, 128],
];

/// What is under the mouse on the trap lock's screen (`0x52720`).
pub fn hit_test_trap_lock(x: i32, y: i32) -> Option<LockInput> {
    let within = |[x0, y0, x1, y1]: [i32; 4]| (x0..=x1).contains(&x) && (y0..=y1).contains(&y);
    if within([107, 160, 211, 181]) {
        return Some(LockInput::Auto);
    }
    LOCK_SYMBOLS.into_iter().position(within).map(|i| LockInput::Symbol(i as u8))
}

/// Modal state for the `VIEWARMY.GIF` roster & unit info card overlay
/// (`view_army_open @ 0x4D158`, `view_army_run @ 0x4CF38`, `ui_show_unit_info_card @ 0x422A0`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewArmyModalState {
    pub open: bool,
    pub scroll_offset: usize,
    pub selected_idx: Option<usize>,
    pub info_card_open: bool,
    pub iris_step: usize,
}

impl ViewArmyModalState {
    pub fn open_roster(&mut self) {
        self.open = true;
        self.scroll_offset = 0;
        self.selected_idx = Some(0);
        self.info_card_open = false;
        self.iris_step = 0;
    }

    pub fn close_roster(&mut self) {
        self.open = false;
        self.info_card_open = false;
        self.iris_step = 0;
    }

    pub fn open_info_card(&mut self, unit_idx: usize) {
        self.selected_idx = Some(unit_idx);
        self.info_card_open = true;
        self.iris_step = 0;
    }

    pub fn step_info_card_iris(&mut self, zoom_in: bool) -> (i32, i32, i32) {
        let res = iris_zoom_step(self.iris_step, 160, 100, zoom_in);
        if self.iris_step < 9 {
            self.iris_step += 1;
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::ViewMode;

    #[test]
    fn polygon_buttons_credits_keys_and_surfaces_match_og() {
        assert_eq!(OG_CREDITS.len(), 193);
        assert_eq!(OG_CREDITS[0], "SILICON KNIGHTS CREDITS");

        // Group 0 triangle hit test
        assert_eq!(hit_test_polygon_buttons(150, 80, 0), Some(0));
        // Group 1 octagon hit test (index 4 centered near (90, 82))
        assert_eq!(hit_test_polygon_buttons(90, 82, 1), Some(4));

        let mut kc = KeyConfigState::default();
        kc.bind_key(0, 0, 99);
        assert_eq!(kc.bindings[0][0], 99);
        assert!(!kc.handle_fkey(10));
        kc.handle_fkey(5);
        assert_eq!(kc.bindings[0][0], DEFAULT_KEYS_P1[0]);
        assert_eq!(kc.format_player_bindings(0, &KeyMap::default())[8], "SPECIAL 1: Z");

        let mut src = IndexedSurface::new(32, 32);
        src.pixels[0] = 0x69;
        src.pixels[1] = 7;
        let mut dst = IndexedSurface::new(32, 32);
        dst.dissolve_from(&src, 32, 32);
        assert_eq!(dst.get_pixel(0, 0), 0x69);
        assert_eq!(dst.get_pixel(1, 0), 7);

        let mut scaled = IndexedSurface::new(32, 32);
        blit_scaled_clip(&src, &mut scaled, 0, 0, false, Some(12), None);
        assert_eq!(scaled.get_pixel(0, 0), 12);

        let mut rot = IndexedSurface::new(32, 32);
        blit_rotated_scaled(&src, &mut rot, 16, 16, 90, false);

        assert_eq!(unit_status_badge_color(1, 10, 10, false, false), 75);
        assert_eq!(unit_status_badge_color(0, 1, 10, false, false), 248);
        assert_eq!(drag_volume_slider_step(78, false), (50, 63, true));
        assert_eq!(hit_test_roster_dialog(170, 185), Some(RosterClick::Exit));

        let mut buf = String::new();
        assert!(!apply_text_input_char(&mut buf, 'a', 200, true));
        assert_eq!(buf, "A");
        assert!(apply_text_input_char(&mut buf, '\r', 200, true));

        let mut fb = Framebuffer::new(ViewMode::Battle);
        hud_draw_3d_frame_border(&mut fb);
        draw_mana_hp_bars(&mut fb, 10, 20, 20);

        // UI animation/blit helpers (`0x13584`, `0x42A74`, `0x42BB4`, `0x42D08`, `0x42DA8`, `0x42E4C`, `0x435A0`, `0x4D460`, `0x4D6F4`, `0x4D924`, `0x52CCC`):
        assert_eq!(main_menu_button_rect(1, true).src_x, 0xCF);
        assert_eq!(main_menu_button_rect(1, false).src_x, 0x108);
        assert_eq!(main_menu_button_rect(2, false).dst_y, 63);
        assert_eq!(iris_zoom_step(0, 160, 100, true), (0, 160, 100));
        assert_eq!(iris_zoom_step(9, 160, 100, true), (90, 16, 10));
        assert_eq!(iris_zoom_step(0, 160, 100, false), (90, 16, 10));
        assert_eq!(scroll_button_rect(0, true).src_y, 0x11);
        assert_eq!(buy_sell_button_rect(1, true).dst_x, 0x24);
        assert_eq!(carousel_scroll_offset(0, -1, 16), 0);
        assert_eq!(carousel_scroll_offset(12, 5, 16), 13);

        let mut sp = IndexedSurface::new(28, 44);
        sp.pixels[0] = 42;
        let mut dp = IndexedSurface::new(28, 44);
        blit_unit_sprite_flipped_28x44(&sp, 0, 0, &mut dp, 0, 0);
        assert_eq!(dp.get_pixel(27, 0), 42);

        let alive: Vec<u8> = (0..25).collect();
        assert_eq!(view_army_roster_slice(&alive, 10).len(), 15);
        assert_eq!(view_army_hover_row(50, 40, 2, 25), Some(3));
        assert_eq!(view_army_selection_box_rect(5, 2).unwrap().dst_y, 53);
        assert!(view_army_selection_box_rect(25, 2).is_none());

        // Final 10 UI modal/button helpers (`0x422A0`, `0x47180`, `0x471E4`, `0x4CF38`–`0x4D3AC`, `0x52A60`):
        assert_eq!(hit_test_popup_buttons(0x50, 0x25, 0, 0, true), Some(PopupButton::Load));
        assert_eq!(hit_test_popup_buttons(0x50, 0x50, 0, 0, true), Some(PopupButton::Save));
        assert_eq!(hit_test_popup_buttons(0x50, 0x40, 0, 0, false), Some(PopupButton::Cancel));
        assert_eq!(view_army_button_rects().len(), 3);
        assert_eq!(view_army_scroll_button_rect(true, true).src_y, 0xA3);
        assert_eq!(view_army_scroll_button_rect(false, false).src_x, 0x4F);
        assert_eq!(roster_scroll_step(0, true, 25), 1);
        assert_eq!(roster_scroll_step(5, true, 25), 5);
        assert_eq!(roster_scroll_step(0, false, 25), 0);
        assert_eq!(hit_test_trap_lock(60, 150), Some(LockInput::Symbol(2)));
        assert_eq!(hit_test_trap_lock(150, 170), Some(LockInput::Auto));
        assert_eq!(hit_test_trap_lock(5, 5), None);

        let mut vm = ViewArmyModalState::default();
        vm.open_roster();
        assert!(vm.open);
        vm.open_info_card(3);
        assert_eq!(vm.step_info_card_iris(true), (0, 160, 100));
        assert_eq!(vm.iris_step, 1);
        vm.close_roster();
        assert!(!vm.open);
    }

    #[test]
    fn toolbar_switch_table_matches_og() {
        // `ui_board_toolbar_loop @ 0x4A7DC` exact case mapping:
        assert_eq!(decode_toolbar_button(4), Some(ToolbarAction::Retire));
        assert_eq!(decode_toolbar_button(5), Some(ToolbarAction::Chat));
        assert_eq!(decode_toolbar_button(6), Some(ToolbarAction::Stats));
        assert_eq!(decode_toolbar_button(7), Some(ToolbarAction::Options));
        assert_eq!(decode_toolbar_button(8), Some(ToolbarAction::ToggleOverheadView));
        assert_eq!(decode_toolbar_button(9), Some(ToolbarAction::ToggleOverheadView));
        for btn in 10..=16 {
            assert_eq!(decode_toolbar_button(btn), Some(ToolbarAction::OrderCursor((btn - 9) as u8)));
        }
        assert_eq!(decode_toolbar_button(0), None);
        assert_eq!(decode_toolbar_button(3), None);
        assert_eq!(decode_toolbar_button(17), None);
    }
}
