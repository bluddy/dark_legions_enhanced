//! OG strategic board RLE/raw sprite blitters, isometric painter's-algorithm draw queue,
//! 2D tactical grid/icon rendering, and board spell/FX animations (`0x185C4`..`0x25C98`, `0x34A44`..`0x3B75C`).

use std::cmp::Ordering;

use dl_assets::decompress::expand_data;
use dl_assets::gif::GifImage;
use dl_sim::board::{StrategicBoard, BOARD_DIM};
use dl_sim::movement::remove_unit;
use dl_sim::specials::apply_aoe_nonlethal_radius3;

use crate::og_ui::{blit_rotated_scaled, blit_scaled_clip, IndexedSurface};
use crate::viewport::Framebuffer;

/// Draw object entry (`20` bytes in OG `dword_BF8A0`, `0x19290` / `0x25C98`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardDrawObject {
    pub sprite_id: u16,
    pub screen_x: i16,
    pub screen_y: i16,
    pub kind: u16,
    pub owner: u16,
    pub board_x: i16,
    pub board_y: i16,
    pub is_raw: bool,
}

/// Isometric painter's-algorithm depth comparator (`board_compare_draw_order` `0x18DBC`).
///
/// What stands further down hides what is above it. On one line, trees and rocks are behind the
/// second player's units and those behind the first's, and then a character's number decides.
pub fn compare_draw_order(a: &BoardDrawObject, b: &BoardDrawObject) -> Ordering {
    let key = |o: &BoardDrawObject| (o.screen_y, o.owner == ACTING, std::cmp::Reverse(o.owner), o.kind, o.screen_x);
    key(a).cmp(&key(b))
}

/// The owner of a figure in the middle of doing something, which is over all else on its line.
pub const ACTING: u16 = 3;

/// Which of two on the same line is in front, the higher (`0x97306`). A rock is a Troll's equal.
pub fn draw_layer(char_type: u8) -> u16 {
    if (95..=100).contains(&char_type) { 7 } else { u16::from(char_type) + 1 }
}

/// Isometric depth-sorted draw queue (`board_collect_visible_draw_objects` `0x1D970` / `0x25828`).
#[derive(Debug, Clone, Default)]
pub struct BoardDrawQueue {
    pub objects: Vec<BoardDrawObject>,
}

impl BoardDrawQueue {
    /// Appends draw object if visible in `vis` (`board_add_draw_object` `0x19290` / `board_add_viewport_sprite` `0x25C98`).
    pub fn add_if_visible(&mut self, vis: &[u8], obj: BoardDrawObject, force_active: bool) -> bool {
        let bx = obj.board_x as usize;
        let by = obj.board_y as usize;
        let v = if bx < BOARD_DIM && by < BOARD_DIM {
            vis[bx * BOARD_DIM + by]
        } else {
            0
        };
        if (v & 2) != 0 || force_active {
            self.objects.push(obj);
            true
        } else {
            false
        }
    }

    /// Scans `7x7` viewport around `(cam_x, cam_y)`, collects visible objects, and sorts (`0x1D970` / `0x25828`).
    pub fn collect_and_sort(&mut self, board: &StrategicBoard, vis: &[u8], cam_x: i32, cam_y: i32) {
        self.objects.clear();
        for by in cam_y..(cam_y + 7) {
            for bx in cam_x..(cam_x + 7) {
                if bx < 0 || by < 0 || bx >= BOARD_DIM as i32 || by >= BOARD_DIM as i32 {
                    continue;
                }
                let occ = board.occupancy_at(bx as usize, by as usize).unwrap_or(0);
                if occ == 0 {
                    continue;
                }
                let (owner, ct) = match board.unit_at(bx as usize, by as usize) {
                    Some(u) => (if occ <= 100 { 0u16 } else { 1u16 }, u.char_type() as u16),
                    None => (2u16, 0u16),
                };
                let sx = ((bx - cam_x) * 44) as i16;
                let sy = ((by - cam_y) * 28) as i16;
                self.add_if_visible(
                    vis,
                    BoardDrawObject {
                        sprite_id: ct,
                        screen_x: sx,
                        screen_y: sy,
                        kind: ct,
                        owner,
                        board_x: bx as i16,
                        board_y: by as i16,
                        is_raw: false,
                    },
                    false,
                );
            }
        }
        self.objects.sort_by(compare_draw_order);
    }

    /// Splits sorted objects into back (`<= active_idx`) and front (`> active_idx`) layers
    /// (`board_render_back_draw_objects` `0x1DDC0` / `board_render_front_draw_objects` `0x1DED8`).
    pub fn split_back_front(&self, active_board_x: i16, active_board_y: i16) -> (&[BoardDrawObject], &[BoardDrawObject]) {
        if let Some(idx) = self
            .objects
            .iter()
            .position(|o| o.board_x == active_board_x && o.board_y == active_board_y)
        {
            (&self.objects[..=idx], &self.objects[idx + 1..])
        } else {
            (&self.objects[..], &[])
        }
    }
}

/// RLE-decompresses sprite and blits rotated/scaled (`board_blit_rle_sprite` `0x1E3BC` / `ex` `0x1E44C`).
pub fn blit_rle_sprite(
    compressed: &[u8],
    w: usize,
    h: usize,
    dst: &mut IndexedSurface,
    dx: i32,
    dy: i32,
    angle_deg: i32,
    scale_2x: bool,
) -> bool {
    let Ok(pixels) = expand_data(compressed) else {
        return false;
    };
    if pixels.len() < w * h {
        return false;
    }
    let src = IndexedSurface {
        width: w,
        height: h,
        pixels: pixels[..w * h].to_vec(),
    };
    blit_rotated_scaled(&src, dst, dx, dy, angle_deg, scale_2x);
    true
}

/// Blits uncompressed raw sprite (`board_blit_raw_sprite` `0x1E4E0`).
pub fn blit_raw_sprite(
    pixels: &[u8],
    w: usize,
    h: usize,
    dst: &mut IndexedSurface,
    dx: i32,
    dy: i32,
) {
    if pixels.len() < w * h {
        return;
    }
    let src = IndexedSurface {
        width: w,
        height: h,
        pixels: pixels[..w * h].to_vec(),
    };
    blit_rotated_scaled(&src, dst, dx, dy, 0, false);
}

/// RLE-decompresses sprite into `dst` at `(dx, dy)` (`board_blit_rle_to_buf7` `0x1F110`).
pub fn blit_rle_to_surface(compressed: &[u8], w: usize, h: usize, dst: &mut IndexedSurface, dx: usize, dy: usize) -> bool {
    let Ok(pixels) = expand_data(compressed) else {
        return false;
    };
    if pixels.len() < w * h {
        return false;
    }
    for row in 0..h {
        for col in 0..w {
            if dx + col < dst.width && dy + row < dst.height {
                let px = pixels[row * w + col];
                if px != 0 {
                    dst.pixels[(dy + row) * dst.width + (dx + col)] = px;
                }
            }
        }
    }
    true
}

/// RLE-decompresses outline sprite and blits with color remap (`board_blit_rle_outline` `0x1F438`).
pub fn blit_rle_outline(
    compressed: &[u8],
    w: usize,
    h: usize,
    dst: &mut IndexedSurface,
    dx: usize,
    dy: usize,
    remap_69: Option<u8>,
    remap_08: Option<u8>,
) -> bool {
    let Ok(pixels) = expand_data(compressed) else {
        return false;
    };
    if pixels.len() < w * h {
        return false;
    }
    let src = IndexedSurface {
        width: w,
        height: h,
        pixels: pixels[..w * h].to_vec(),
    };
    blit_scaled_clip(&src, dst, dx, dy, false, remap_69, remap_08);
    true
}

/// Checks `[3..W-3, 3..H-3]` bounds before drawing unit outline (`board_draw_unit_outline_if_in_bounds` `0x34A44`).
pub fn is_outline_in_bounds(cam_x: i32, cam_y: i32, dx: i32, dy: i32, board_w: i32, board_h: i32) -> bool {
    let bx = cam_x + dx;
    let by = cam_y + dy;
    bx > 2 && bx < board_w - 3 && by > 2 && by < board_h - 3
}

/// Draws the dotted box around a marked tile of the map from above (`0x3B1D0`).
fn draw_2d_reach_box(fb: &mut Framebuffer, x: i32, y: i32, rgb: u32) {
    let mut dot = |dx, dy| fb.fill_rect(x + dx, y + dy, 1, 1, rgb);
    for i in (0..11).step_by(2) {
        dot(i, 0);
        dot(i, 6);
    }
    for i in [2, 4] {
        dot(0, i);
        dot(10, i);
    }
}

/// Where the sign of a unit is in `PLACE.GIF` and `OVERTURN.GIF`, and how far down it goes on the
/// tile (`0x3B2E8`).
fn unit_sign(unit: &dl_sim::unit::Unit, owner: usize) -> ([usize; 4], i32) {
    let form = usize::from(unit.char_type());
    if form > 87 {
        return ([if form > 94 { 168 } else { 161 }, 54, 7, 5], 1);
    }
    let row = 53 + 7 * owner;
    if unit.is_frozen() {
        ([175, row, 7, 7], 0)
    } else {
        ([7 * form, row + if unit.is_zombie() { 14 } else { 0 }, 7, 7], 0)
    }
}

/// Draws tiny 3px marker on `29x21` grid (`board_draw_tiny_marker` `0x3B674`).
pub fn draw_tiny_marker(fb: &mut Framebuffer, dx: i32, dy: i32, enemy: bool) {
    fb.fill_rect(dx, dy, 3, 3, if enemy { 0x00DD4444 } else { 0x0044DD66 });
}

/// Computes `SKTILE` source rect `(sx, sy, 44, 28)` clipped to `320x200` (`board_draw_clipped_tile_sprite` `0x3B75C`).
pub fn clipped_tile_sprite_rect(frame_id: usize, dx: i32, dy: i32, w: i32, h: i32) -> Option<(usize, usize, i32, i32)> {
    if dx < 0 || dy < 0 || dx + w > 320 || dy + h > 200 {
        return None;
    }
    let sx = 44 * (frame_id % 7);
    let sy = 28 * ((frame_id / 7) % 7);
    Some((sx, sy, 100 * w / 44, 100 * h / 28))
}

/// Draws the board from above, 29 by 21 tiles of it (`0x34A84`, `0x367B8`). `signs` has the letters
/// for units and traps.
pub fn render_2d_map(
    fb: &mut Framebuffer,
    board: &StrategicBoard,
    tiles: &[GifImage],
    signs: Option<&GifImage>,
    vis: &[u8],
    marked: &[u8],
    camera: (i32, i32),
) {
    // A small board is shown in the middle (`0x438C0`).
    let view = dl_sim::board_ext::BoardViewport::new(board.width as i32, board.height as i32);
    let origin = (view.origin_2d_x as i32, 53 + view.origin_2d_y as i32);
    let color = |gif: &GifImage, index: usize| {
        let [r, g, b] = gif.palette[index];
        u32::from_be_bytes([0, r, g, b])
    };
    for (gx, gy) in (0..29).flat_map(|gx| (0..21).map(move |gy| (gx, gy))) {
        let (bx, by) = (camera.0 + gx, camera.1 + gy);
        if bx < 0 || by < 0 || bx >= board.width as i32 || by >= board.height as i32 {
            continue;
        }
        let (ux, uy) = (bx as usize, by as usize);
        let (x, y) = (origin.0 + 11 * gx, origin.1 + 7 * gy);
        let tile = usize::from(board.terrain_at(ux, uy).unwrap_or(0));
        if let Some(gif) = tiles.get(tile / 49) {
            // A quarter of its size.
            let (left, top) = (44 * (tile % 7), 28 * (tile / 7 % 7));
            for (dx, dy) in (0..11).flat_map(|dx| (0..7).map(move |dy| (dx, dy))) {
                let index = gif.pixels[(top + 4 * dy) * gif.width as usize + left + 4 * dx];
                fb.put_pixel(x as usize + dx, y as usize + dy, color(gif, index.into()));
            }
        }
        let cell = ux * BOARD_DIM + uy;
        if marked.get(cell).is_some_and(|&m| m != 0) {
            draw_2d_reach_box(fb, x, y, signs.map_or(0x0044_AAFF, |gif| color(gif, 11)));
        }
        let Some(signs) = signs else { continue };
        // In the colours of the board: those of the picture have a pink edge.
        let mut sign = |[left, top, width, height]: [usize; 4], down: i32| {
            for (dx, dy) in (0..width).flat_map(|dx| (0..height).map(move |dy| (dx, dy))) {
                let index = signs.pixels[(top + dy) * signs.width as usize + left + dx];
                if index != 0 {
                    let rgb = color(tiles.first().unwrap_or(signs), index.into());
                    fb.fill_rect(x + 2 + dx as i32, y + down + dy as i32, 1, 1, rgb);
                }
            }
        };
        let seen = vis.get(cell).copied().unwrap_or(0);
        let id = board.occupancy_at(ux, uy).unwrap_or(0);
        if let Some((owner, slot)) = dl_sim::movement::decode_unit_id(id) {
            if seen & 2 != 0 {
                let (from, down) = unit_sign(&board.players[owner].units[slot], owner);
                sign(from, down);
            }
        } else if let Some(trap) = board.trap_at(ux, uy).filter(|&trap| trap != 0 && seen & 4 != 0) {
            let row = 54 + 7 * usize::from((trap & 0x20) >> 5);
            sign([7 * usize::from(trap & 0x1F), row, 7, 5], 1);
        }
    }
    // The last column stays black.
    fb.fill_rect(319, 53, 1, 147, 0);
}

/// Registers summoned/illusory unit duration & initial moves (`board_register_summoned_unit` `0x1B198`).
pub fn register_summoned_unit(
    caster_power: u8,
    hp: u8,
    max_hp: u8,
    base_moves: u8,
    is_conjured: bool,
) -> (u8, u8) {
    let div = if is_conjured { 10 } else { 5 };
    let duration = caster_power / div;
    let mut moves = base_moves;
    if max_hp > 0 && (100 * hp as u16 / max_hp as u16) < 20 {
        moves >>= 1;
    }
    (duration, moves)
}

/// Executes board attack spell (`board_cast_attack_spell` `0x1B450`):
/// deducts 10 mana from caster, deals `10 - 10 * magic_res / 10` damage, removes target if HP reaches 0.
pub fn cast_attack_spell(
    board: &mut StrategicBoard,
    caster_player: usize,
    caster_slot: usize,
    target_x: usize,
    target_y: usize,
) -> Option<u8> {
    let caster = board.players.get_mut(caster_player)?.units.get_mut(caster_slot)?;
    if caster.hp() < 10 {
        return None;
    }
    caster.set_hp(caster.hp() - 10);

    let occ = board.occupancy_at(target_x, target_y)?;
    if occ == 0 {
        return None;
    }
    let (target_owner, target_slot) = if occ <= 100 {
        (0usize, (occ - 1) as usize)
    } else {
        (1usize, (occ - 101) as usize)
    };
    let target = board.players.get_mut(target_owner)?.units.get_mut(target_slot)?;
    let res = target.raw[20];
    let dmg = if res != 0 {
        10u8.saturating_sub((10u16 * res as u16 / 10) as u8)
    } else {
        10
    };
    if target.hp() > dmg {
        target.set_hp(target.hp() - dmg);
    } else {
        target.set_hp(0);
        remove_unit(board, occ);
    }
    Some(dmg)
}

/// Executes stone-to-flesh / buff (`board_cast_stone_to_flesh_or_buff` `0x1D598`).
pub fn cast_stone_to_flesh_or_buff(board: &mut StrategicBoard, player: usize, slot: usize) -> bool {
    let Some(u) = board.players.get_mut(player).and_then(|p| p.units.get_mut(slot)) else {
        return false;
    };
    u.raw[12] = u.raw[12].wrapping_add(11);
    true
}

/// Executes Demon meteor/banish AOE (`board_cast_demon_banish_or_meteor` `0x1CC20`).
pub fn cast_demon_meteor(board: &mut StrategicBoard, cx: i16, cy: i16, caster_player: usize) -> usize {
    apply_aoe_nonlethal_radius3(board, cx as i32, cy as i32, caster_player)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::ViewMode;
    use dl_sim::board::BOARD_CELLS;
    use dl_sim::unit::PlayerUnits;

    fn test_board() -> StrategicBoard {
        let empty = [0u8; 4376];
        let p0 = PlayerUnits::from_bytes(&empty).unwrap();
        let p1 = PlayerUnits::from_bytes(&empty).unwrap();
        StrategicBoard {
            width: 30,
            height: 30,
            terrain: vec![4; BOARD_CELLS],
            traps: vec![0; BOARD_CELLS],
            occupancy: vec![0; BOARD_CELLS],
            players: [p0, p1],
            neutral_objects: Vec::new(),
            orb_alive: [1, 101],
            active_player: 0,
            time_of_day: 0,
            computer_level: 2,
        }
    }

    #[test]
    fn draw_queue_2d_map_and_board_spells_match_og() {
        let mut board = test_board();
        board.players[0].units[0].raw[0] = 0;
        board.players[0].units[0].set_hp(30);
        board.players[0].units[0].set_max_hp(30);
        board.players[0].units[0].set_x(5);
        board.players[0].units[0].set_y(5);
        board.occupancy[5 * BOARD_DIM + 5] = 1;

        board.players[1].units[0].raw[0] = 3;
        board.players[1].units[0].set_hp(15);
        board.players[1].units[0].set_max_hp(15);
        board.players[1].units[0].set_x(6);
        board.players[1].units[0].set_y(5);
        board.occupancy[6 * BOARD_DIM + 5] = 101;

        let vis = board.compute_visibility_grid(0);
        let mut q = BoardDrawQueue::default();
        q.collect_and_sort(&board, &vis, 2, 2);
        assert_eq!(q.objects.len(), 2);
        let (back, front) = q.split_back_front(5, 5);
        assert_eq!(back.len() + front.len(), 2);

        let mut fb = Framebuffer::new(ViewMode::Battle);
        let mask = vec![1u8; BOARD_CELLS];
        render_2d_map(&mut fb, &board, &[], None, &vis, &mask, (2, 2));
        assert!(clipped_tile_sprite_rect(8, 0, 0, 44, 28).is_some());

        let (dur, moves) = register_summoned_unit(50, 10, 10, 8, true);
        assert_eq!((dur, moves), (5, 8));

        let dmg = cast_attack_spell(&mut board, 0, 0, 6, 5).unwrap();
        assert_eq!(dmg, 10);
        assert_eq!(board.players[1].units[0].hp(), 5);

        assert!(cast_stone_to_flesh_or_buff(&mut board, 1, 0));
    }
}
