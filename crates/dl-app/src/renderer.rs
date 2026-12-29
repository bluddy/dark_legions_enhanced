//! Strategic-board (`DD-3` high-res) and battle-arena (`320x200`) software renderers.

use crate::battle_camera::{Window, ARENA, VIEW};
use crate::board_fx::{compare_draw_order, draw_layer, BoardDrawObject, BoardDrawQueue};
use crate::board_show::Puppet;
use crate::og_ui::{LockInput, LOCK_SYMBOLS};
use crate::sprites::{DecodedSprite, SpriteAtlas};
use dl_assets::col::Palette;
use crate::board_geometry::Geometry;
use crate::viewport::{Framebuffer, ViewMode};
use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};
use dl_sim::board::{StrategicBoard, BOARD_DIM};
use dl_sim::combat::Combatant;
use dl_sim::movement::{in_playable_bounds, terrain_class};

/// Tile size in pixels for the high-res strategic view.
pub const STRAT_TILE_PX: i32 = 32;

/// Maps OG terrain class (`1,2,3,4,6`) to a readable `0x00RRGGBB` tile color.
fn terrain_color(tile_id: u8, playable: bool) -> u32 {
    if !playable {
        return 0x00181A22;
    }
    match terrain_class(tile_id) {
        1 => 0x004B6B3C, // plains / road
        2 => 0x002E4F28, // forest / rough
        3 => 0x00255288, // water
        4 => 0x006A5E42, // shrine / power node / special
        6 => 0x004E4946, // mountain / rock
        _ => 0x00383838,
    }
}

fn blit_sktile_scaled(
    fb: &mut Framebuffer,
    atlas: &SpriteAtlas,
    tile_id: u8,
    dx: i32,
    dy: i32,
    dimmed: bool,
) -> bool {
    let bank = (tile_id as usize) / 49;
    let Some(gif) = atlas.sktiles.get(bank) else {
        return false;
    };
    let rem = (tile_id as usize) % 49;
    let src_col = rem % 7;
    let src_row = rem / 7;
    let sx0 = src_col * 44;
    let sy0 = src_row * 28;
    let gw = gif.width as usize;
    let gh = gif.height as usize;
    if sx0 + 44 > gw || sy0 + 28 > gh {
        return false;
    }
    for py in 0..STRAT_TILE_PX {
        let ty = dy + py;
        if ty < 0 || ty >= fb.height as i32 {
            continue;
        }
        let sy = sy0 + ((py as usize) * 28) / (STRAT_TILE_PX as usize);
        for px in 0..STRAT_TILE_PX {
            let tx = dx + px;
            if tx < 0 || tx >= fb.width as i32 {
                continue;
            }
            let sx = sx0 + ((px as usize) * 44) / (STRAT_TILE_PX as usize);
            let idx = gif.pixels[sy * gw + sx] as usize;
            let [mut r, mut g, mut b] = gif.palette[idx];
            if dimmed {
                r >>= 1;
                g >>= 1;
                b >>= 1;
            }
            fb.pixels[(ty as usize) * fb.width + (tx as usize)] =
                ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
        }
    }
    true
}

fn render_minimap(
    fb: &mut Framebuffer,
    board: &StrategicBoard,
    atlas: Option<&SpriteAtlas>,
    vis: &[u8],
    cam_x: i32,
    cam_y: i32,
) {
    let bw = board.width as usize;
    let bh = board.height as usize;
    let mw = (bw * 2) as i32;
    let mh = (bh * 2) as i32;
    if (fb.width as i32) < mw + 24 || (fb.height as i32) < mh + 24 {
        return;
    }
    let ox = (fb.width as i32) - mw - 10;
    let oy = (fb.height as i32) - mh - 10;
    fb.fill_rect(ox - 2, oy - 2, mw + 4, mh + 4, 0x0010141E);
    fb.stroke_rect(ox - 2, oy - 2, mw + 4, mh + 4, 0x00FFD700);

    for y in 0..bh {
        for x in 0..bw {
            let tile = board.terrain_at(x, y).unwrap_or(0);
            let playable = in_playable_bounds(board, x as i16, y as i16);
            let explored = (vis[x * BOARD_DIM + y] & 0x01) != 0;
            let mut col = if let Some(a) = atlas {
                let bank = (tile as usize) / 49;
                let rem = (tile as usize) % 49;
                if let Some(gif) = a.sktiles.get(bank) {
                    let sx = (rem % 7) * 44 + 22;
                    let sy = (rem / 7) * 28 + 14;
                    let idx = gif.pixels[sy * (gif.width as usize) + sx] as usize;
                    let [r, g, b] = gif.palette[idx];
                    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
                } else {
                    terrain_color(tile, playable)
                }
            } else {
                terrain_color(tile, playable)
            };
            if !explored {
                col = (col >> 1) & 0x007F7F7F;
            }
            fb.fill_rect(ox + (x as i32) * 2, oy + (y as i32) * 2, 2, 2, col);

            let occ = board.occupancy_at(x, y).unwrap_or(0);
            if occ != 0 && (vis[x * BOARD_DIM + y] & 0x02) != 0 {
                let dot = if occ <= 100 { 0x0055AAFF } else { 0x00FF5555 };
                fb.fill_rect(ox + (x as i32) * 2, oy + (y as i32) * 2, 2, 2, dot);
            }
        }
    }
    let vw = ((fb.width as i32 / STRAT_TILE_PX) * 2).min(mw);
    let vh = ((fb.height as i32 / STRAT_TILE_PX) * 2).min(mh);
    fb.stroke_rect(ox + cam_x * 2, oy + cam_y * 2, vw, vh, 0x00FFFFFF);
}

/// Renders the strategic board into `fb` (`DD-3`: full viewport tile grid + `sktile01..05`, fog, minimap).
pub fn render_strategic_board(
    fb: &mut Framebuffer,
    board: &StrategicBoard,
    atlas: Option<&SpriteAtlas>,
    cam_x: i32,
    cam_y: i32,
    active_player: usize,
    selected_slot: Option<usize>,
    reachable: &[(i16, i16)],
) {
    fb.clear(0x00101218);

    let vis = board.compute_visibility_grid(active_player);
    let cols_visible = (fb.width as i32 / STRAT_TILE_PX) + 2;
    let rows_visible = (fb.height as i32 / STRAT_TILE_PX) + 2;
    let mut visible_units: Vec<(i32, i32, usize, usize, u16)> = Vec::new();

    for dy in 0..rows_visible {
        let ty = cam_y + dy;
        if ty < 0 || ty >= board.height as i32 {
            continue;
        }
        for dx in 0..cols_visible {
            let tx = cam_x + dx;
            if tx < 0 || tx >= board.width as i32 {
                continue;
            }
            let px = dx * STRAT_TILE_PX;
            let py = dy * STRAT_TILE_PX;
            let ux = tx as usize;
            let uy = ty as usize;
            let tile = board.terrain_at(ux, uy).unwrap_or(0);
            let playable = in_playable_bounds(board, tx as i16, ty as i16);
            let vflags = vis[ux * BOARD_DIM + uy];
            let explored = (vflags & 0x01) != 0;

            let drew_sktile = atlas
                .map(|a| blit_sktile_scaled(fb, a, tile, px, py, !explored && playable))
                .unwrap_or(false);
            if !drew_sktile {
                let mut col = terrain_color(tile, playable);
                if !explored && playable {
                    col = (col >> 1) & 0x007F7F7F;
                }
                fb.fill_rect(px, py, STRAT_TILE_PX - 1, STRAT_TILE_PX - 1, col);
            }

            if reachable.contains(&(tx as i16, ty as i16)) {
                fb.stroke_rect(px + 1, py + 1, STRAT_TILE_PX - 3, STRAT_TILE_PX - 3, 0x0066E0FF);
                fb.stroke_rect(px + 2, py + 2, STRAT_TILE_PX - 5, STRAT_TILE_PX - 5, 0x0066E0FF);
            }

            let trap = board.trap_at(ux, uy).unwrap_or(0);
            if trap != 0 && (vflags & 0x04) != 0 {
                fb.fill_rect(px + 12, py + 12, 7, 7, 0x00D4A017);
            }

            let occ = board.occupancy_at(ux, uy).unwrap_or(0);
            if occ != 0 && (vflags & 0x02) != 0 {
                let (owner, slot) = if occ <= 100 {
                    (0usize, (occ - 1) as usize)
                } else {
                    (1usize, (occ - 101) as usize)
                };
                visible_units.push((px, py, owner, slot, occ));
            }
        }
    }

    // Second pass: depth-sorted units (`y` ascending, `board_render_viewport_units_sorted` `0x18E4C`).
    visible_units.sort_by_key(|u| (u.1, u.0));
    for (px, py, owner, slot, occ) in visible_units {
        let body_col = if owner == 0 { 0x003B7DDD } else { 0x00D14444 };
        let sprite_drawn = if let (Some(a), Some(unit)) = (
            atlas,
            board.players.get(owner).and_then(|p| p.units.get(slot)),
        ) {
            if let Some(sp) = a.figure(unit, owner) {
                let ox = px + (STRAT_TILE_PX - sp.width as i32) / 2;
                let oy = py + (STRAT_TILE_PX - sp.height as i32) / 2;
                fb.blit_indexed(ox, oy, sp.width, sp.height, &sp.pixels, &a.palette);
                true
            } else {
                false
            }
        } else {
            false
        };
        if !sprite_drawn {
            fb.fill_rect(px + 5, py + 5, STRAT_TILE_PX - 11, STRAT_TILE_PX - 11, body_col);
        } else {
            fb.fill_rect(px + 6, py + STRAT_TILE_PX - 4, STRAT_TILE_PX - 13, 2, body_col);
        }

        if owner < 2 && board.orb_alive[owner] == occ {
            fb.stroke_rect(px + 4, py + 4, STRAT_TILE_PX - 9, STRAT_TILE_PX - 9, 0x00FFD700);
        }
        if owner == active_player && selected_slot == Some(slot) {
            fb.stroke_rect(px + 2, py + 2, STRAT_TILE_PX - 5, STRAT_TILE_PX - 5, 0x00FFFFFF);
        }
    }

    render_minimap(fb, board, atlas, &vis, cam_x, cam_y);
}

// Exact row Y boundaries measured directly from `game/TILENUM.GIF` (tiles 1..=49):
// r=0: 52..65, r=1: 66..81, r=2: 82..99, r=3: 100..119, r=4: 120..141, r=5: 142..166, r=6: 167..189.
pub const OG_3D_ROW_Y: [i32; 8] = [52, 66, 82, 100, 120, 142, 167, 190];

/// Exact `word_9611C` (49 `screen_x` anchors for `7x7` viewport) from `board_render_viewport_units_sorted` (`0x18E4C`).
#[rustfmt::skip]
pub const OG_UNIT_X: [i32; 49] = [
    67, 97, 129, 160, 191, 223, 253,
    62, 95, 127, 160, 192, 225, 258,
    58, 92, 126, 160, 194, 228, 263,
    53, 88, 124, 160, 196, 232, 267,
    47, 84, 122, 160, 198, 236, 273,
    39, 79, 120, 160, 200, 241, 281,
    32, 75, 118, 160, 202, 245, 288,
];

/// Exact `word_9618C` (14 `screen_y` bottom-center anchors for P0/P1) from `board_render_viewport_units_sorted`
/// (`0x18E4C`), and `word_9617E` for [`SCENERY`].
pub const OG_UNIT_Y: [[i32; 7]; 3] = [
    [65, 80, 97, 116, 137, 161, 188],
    [59, 74, 91, 110, 131, 155, 182],
    [62, 77, 94, 113, 134, 158, 185],
];

/// Trees and rocks, as the owner of something on the board.
pub const SCENERY: usize = 2;

/// Exact `0x97628` (49 `screen_x` anchors) from `board_draw_unit_outline` (`0x32FDC`).
#[rustfmt::skip]
const OG_OUTLN_X: [i32; 49] = [
    69, 99, 130, 162, 193, 224, 252,
    65, 96, 129, 161, 193, 226, 257,
    59, 92, 126, 160, 195, 231, 261,
    55, 89, 125, 161, 197, 235, 269,
    46, 83, 122, 162, 199, 238, 275,
    37, 78, 120, 160, 202, 244, 283,
    34, 76, 117, 160, 203, 247, 288,
];

/// Exact `0x9768A` (7 `screen_y` anchors) from `board_draw_unit_outline` (`0x32FDC`).
const OG_OUTLN_Y: [i32; 7] = [64, 80, 98, 118, 140, 165, 188];

/// Half the width of the ground on each line of the 7x7 view (`0x95D78`).
#[rustfmt::skip]
const OG_HALF_WIDTH: [usize; 143] = [
    105, 106, 106, 106, 107, 107, 107, 108, 108, 108, 109, 109, 109, 110, 110, 110, 111, 111, 111, 112,
    112, 112, 113, 113, 113, 114, 114, 114, 115, 115, 116, 116, 116, 117, 117, 117, 118, 118, 118, 119,
    119, 119, 120, 120, 120, 121, 121, 121, 122, 122, 122, 123, 123, 123, 124, 124, 124, 125, 125, 125,
    126, 126, 126, 127, 127, 128, 128, 128, 129, 129, 129, 130, 130, 130, 131, 131, 131, 132, 132, 132,
    133, 133, 133, 134, 134, 134, 135, 135, 135, 136, 136, 136, 137, 137, 137, 138, 138, 139, 139, 139,
    140, 140, 140, 141, 141, 141, 142, 142, 142, 143, 143, 143, 144, 144, 144, 145, 145, 145, 146, 146,
    146, 147, 147, 147, 148, 148, 148, 149, 149, 150, 150, 150, 151, 151, 151, 152, 152, 152, 153, 153,
    153, 154, 154,
];

/// Where each pixel of the 7x7 view's ground comes from in its row of seven tiles, laid flat: the
/// column of 308 and the line of 28. The original leaves out columns and lines as it goes, from
/// both sides to the middle (`0x34BF8`, `0x351AC`, `0x35250`).
fn og_ground() -> &'static [Option<(u16, u8)>] {
    static GROUND: std::sync::OnceLock<Vec<Option<(u16, u8)>>> = std::sync::OnceLock::new();
    GROUND.get_or_init(|| {
        let mut ground = vec![None; 320 * 200];
        let mut start = 0;
        for (row, height) in [14, 16, 18, 20, 22, 25, 28].into_iter().enumerate() {
            let mut y = OG_3D_ROW_Y[row] as usize;
            let mut left_over = 0;
            let mut widths = OG_HALF_WIDTH[start..].iter();
            for line in 0..28u8 {
                if left_over > 1000 {
                    left_over -= 1000;
                } else if let Some(&half) = widths.next() {
                    let line_at = &mut ground[y * 320..][..320];
                    for (column, x) in kept(half + 3, 157, 155).zip(160 - half..) {
                        line_at[x] = Some((column, line));
                    }
                    for (column, x) in kept(half, 154, 154).zip((0..=half + 159).rev()) {
                        line_at[x] = Some((307 - column, line));
                    }
                    y += 1;
                }
                left_over += 1000 - 1000 * height / 28;
            }
            // A row can come out a line too long. The next one covers it.
            start += height;
        }
        ground
    })
}

/// The columns that are kept, counted from the side, to fit `whole` into `width`.
fn kept(width: usize, whole: usize, count: u16) -> impl Iterator<Item = u16> {
    let step = 1000usize.saturating_sub(1000 * width / whole);
    let mut left_over = 0;
    (0..count).filter(move |&column| {
        if column == 0 {
            return true;
        }
        let keep = left_over <= 1000;
        if !keep {
            left_over -= 1000;
        }
        left_over += step;
        keep
    })
}

/// The colour of the lines of the wide view's grid, as in the original's picture of its own.
const GRID_COLOUR: u32 = 0x005A_4630;

/// The colours of the marks as the screen has them now: some of them are among those that cycle.
fn mark_palette(atlas: &SpriteAtlas) -> Palette {
    crate::pal_cycle::cycled_palette(&atlas.palette, STRAT_PAL_TICK.load(std::sync::atomic::Ordering::Relaxed))
}

/// Marks a tile of the view, with the original's picture where there is one for it.
fn draw_tile_outline(
    fb: &mut Framebuffer,
    atlas: Option<&SpriteAtlas>,
    geo: Geometry,
    column: i32,
    row: i32,
    recolour: (u8, u8),
) -> bool {
    if geo.tiles == 7 {
        return draw_og_tile_outline(fb, atlas, column as usize, row as usize, recolour);
    }
    let Some(a) = atlas else { return false };
    // As the original's pictures, an edge with a fill inside its sides, and only a part given a
    // colour is drawn.
    let colour = |index: u8| {
        let [r, g, b] = mark_palette(a).rgb8[index as usize];
        (index != 0).then_some(u32::from_be_bytes([0, r, g, b]))
    };
    let (fill, edge) = (colour(recolour.0), colour(recolour.1));
    let (top, foot) = (geo.row_top(row) + 1, geo.row_top(row + 1) - 1);
    for y in top..foot {
        let (left, right) = geo.span(y);
        let width = (right - left) / geo.tiles as f32;
        let (from, to) = ((left + column as f32 * width) as i32 + 1, (left + (column + 1) as f32 * width) as i32);
        let mut part = |x: i32, length: i32, colour: Option<u32>| {
            if let Some(colour) = colour {
                fb.fill_rect(x, y, length, 1, colour);
            }
        };
        if y == top || y == foot - 1 {
            part(from, to - from, edge);
        } else {
            part(from, 1, edge);
            part(from + 1, 1, fill);
            part(to - 1, 1, edge);
            part(to - 2, 1, fill);
        }
    }
    true
}

/// Draws the OG perspective tile outline from `OUTLN.DAC`/`OUTLN.DMC` (`board_draw_unit_outline` `0x32FDC`).
fn draw_og_tile_outline(
    fb: &mut Framebuffer,
    atlas: Option<&SpriteAtlas>,
    dx: usize,
    dy: usize,
    recolour: (u8, u8),
) -> bool {
    if dx >= 7 || dy >= 7 {
        return false;
    }
    let idx = dy * 7 + dx;
    let Some(a) = atlas else {
        return false;
    };
    let Some(sp) = a.outln_sprites.get(idx) else {
        return false;
    };
    let dst_x = OG_OUTLN_X[idx] - sp.ox;
    let dst_y = OG_OUTLN_Y[dy] - sp.oy;
    for sy in 0..sp.height {
        let py = dst_y + sy as i32;
        if py < 0 || py >= fb.height as i32 {
            continue;
        }
        for sx in 0..sp.width {
            let pidx = sp.pixels[sy * sp.width + sx];
            if pidx == 0 {
                continue;
            }
            let px = dst_x + sx as i32;
            if px < 0 || px >= fb.width as i32 {
                continue;
            }
            // The sprite is a fill and an edge. Only a part given a colour is drawn (`0x12810`).
            let pidx = match pidx {
                105 => recolour.0,
                8 => recolour.1,
                _ => 0,
            };
            if pidx == 0 {
                continue;
            }
            let rgb = mark_palette(a).rgb8[pidx as usize];
            let col = ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | (rgb[2] as u32);
            fb.pixels[(py as usize) * fb.width + (px as usize)] = col;
        }
    }
    true
}

/// Maps `320x200` OG coordinates to `(dx, dy)` in `0..7` using `TILENUM.GIF` (`board_wait_click_to_tile` `0x33550`)
/// or the `board_3d_render` (`0x34BF8`) trapezoid fallback.
pub fn og_3d_tile_at_with_mask(
    ox: i32,
    oy: i32,
    tilenum: Option<&dl_assets::gif::GifImage>,
) -> Option<(i32, i32)> {
    if let Some(gif) = tilenum {
        let gw = gif.width as usize;
        let gh = gif.height as usize;
        if ox >= 0 && oy >= 0 && (ox as usize) < gw && (oy as usize) < gh {
            let v = gif.pixels[(oy as usize) * gw + (ox as usize)];
            if (1..=49).contains(&v) {
                let idx = (v - 1) as i32;
                return Some((idx % 7, idx / 7));
            }
            return None;
        }
    }
    og_3d_tile_at(ox, oy)
}

/// Maps `320x200` OG coordinates to `(dx, dy)` in `0..7` on the `TILENUM.GIF` trapezoid.
pub fn og_3d_tile_at(ox: i32, oy: i32) -> Option<(i32, i32)> {
    if !(52..190).contains(&oy) {
        return None;
    }
    let dy = (0..7).find(|&r| oy >= OG_3D_ROW_Y[r] && oy < OG_3D_ROW_Y[r + 1])?;
    let t = (oy - 52) as f32 / (190.0 - 52.0);
    let left = 51.0 - t * 42.0;
    let right = 270.0 + t * 42.0;
    let fx = ox as f32;
    if fx < left || fx >= right {
        return None;
    }
    let dx = (((fx - left) / (right - left)) * 7.0).floor() as i32;
    Some((dx.clamp(0, 6), dy as i32))
}

/// Front-to-back pixel-accurate unit sprite picking in the `7x7` OG perspective view.
/// Checks each visible unit's exact `.DMP` sprite rectangle (anchored at `(OG_UNIT_X, OG_UNIT_Y)`
/// minus hotspot `(ox, oy)`), so clicking on a tall unit's torso/head selects *that* unit
/// instead of the ground tile behind it.
pub fn og_3d_pick_unit_tile(
    geo: Geometry,
    ox: i32,
    oy: i32,
    board: &StrategicBoard,
    atlas: Option<&SpriteAtlas>,
    cam_x: i32,
    cam_y: i32,
) -> Option<(i32, i32)> {
    for dy in (0..geo.tiles).rev() {
        for dx in 0..geo.tiles {
            let tx = cam_x + dx;
            let ty = cam_y + dy;
            if tx < 0 || ty < 0 || tx >= board.width as i32 || ty >= board.height as i32 {
                continue;
            }
            let occ = board.occupancy_at(tx as usize, ty as usize).unwrap_or(0);
            if occ == 0 {
                continue;
            }
            let owner = if occ <= 100 { 0usize } else { 1usize };
            let slot = if occ <= 100 { (occ - 1) as usize } else { (occ - 101) as usize };
            let is_rock = board.unit_at(tx as usize, ty as usize).is_some_and(|unit| unit.is_rock());
            let (anchor_x, anchor_y) = geo.anchor(dx, dy, if is_rock { SCENERY } else { owner });
            let hit = if let (Some(a), Some(unit)) = (
                atlas,
                board.players.get(owner).and_then(|p| p.units.get(slot)),
            ) {
                if let Some(s) = a.figure(unit, owner) {
                    let x0 = anchor_x - s.ox;
                    let y0 = anchor_y - s.oy;
                    let lx = ox - x0;
                    let ly = oy - y0;
                    if lx >= 0 && ly >= 0 && (lx as usize) < s.width && (ly as usize) < s.height {
                        s.pixels[(ly as usize) * s.width + (lx as usize)] != 0
                    } else {
                        false
                    }
                } else {
                    ox >= anchor_x - 8 && ox < anchor_x + 8 && oy >= anchor_y - 12 && oy < anchor_y
                }
            } else {
                ox >= anchor_x - 8 && ox < anchor_x + 8 && oy >= anchor_y - 12 && oy < anchor_y
            };
            if hit {
                return Some((tx, ty));
            }
        }
    }
    None
}

/// The owner of an actor in a show, among those of units.
const PUPPET: u16 = crate::board_fx::ACTING;

/// Draws a picture turned clockwise about its hotspot.
fn draw_turned(fb: &mut Framebuffer, s: &DecodedSprite, x: i32, y: i32, turned: f32, palette: &Palette) {
    if turned == 0.0 {
        return fb.blit_indexed(x - s.ox, y - s.oy, s.width, s.height, &s.pixels, palette);
    }
    let (sin, cos) = turned.sin_cos();
    let reach = (s.width + s.height) as i32;
    let mut pixels = vec![0u8; (2 * reach * 2 * reach) as usize];
    for dy in -reach..reach {
        for dx in -reach..reach {
            let (fx, fy) = (dx as f32, dy as f32);
            let from = ((fx * cos + fy * sin).round() as i32 + s.ox, (fy * cos - fx * sin).round() as i32 + s.oy);
            if (0..s.width as i32).contains(&from.0) && (0..s.height as i32).contains(&from.1) {
                pixels[((dy + reach) * 2 * reach + dx + reach) as usize] =
                    s.pixels[from.1 as usize * s.width + from.0 as usize];
            }
        }
    }
    fb.blit_indexed(x - reach, y - reach, 2 * reach as usize, 2 * reach as usize, &pixels, palette);
}

/// Moves the whole picture, leaving black behind, when the ground shakes (`0x1D718`).
pub fn shake(fb: &mut Framebuffer, dx: i32, dy: i32) {
    let from = fb.pixels.clone();
    for (i, pixel) in fb.pixels.iter_mut().enumerate() {
        let (x, y) = ((i % fb.width) as i32 - dx, (i / fb.width) as i32 - dy);
        let inside = (0..fb.width as i32).contains(&x) && (0..fb.height as i32).contains(&y);
        *pixel = if inside { from[y as usize * fb.width + x as usize] } else { 0 };
    }
}

/// Takes steps off every colour, but no more than a quarter of it (`0x142B8`). The original's colours
/// go to 63, so a step is four of ours.
pub fn dim(fb: &mut Framebuffer, steps: u32) {
    for pixel in &mut fb.pixels {
        *pixel = [16, 8, 0].iter().fold(0, |sum, shift| {
            let colour = *pixel >> shift & 0xFF;
            sum | colour.saturating_sub(4 * steps).max(colour * 3 / 4) << shift
        });
    }
}

/// Puts part of another picture of the same size over this one, `part` of `whole`, dot by dot in
/// the original's order (`0x3EFAC`).
pub fn dissolve(fb: &mut Framebuffer, into: &Framebuffer, part: u32, whole: u32) {
    let mut gone = vec![false; 1 << 16];
    let mut dot = 1usize;
    for _ in 0..(1u32 << 16) * part / whole {
        gone[dot] = true;
        dot = dot >> 1 ^ if dot & 1 == 1 { 0xB400 } else { 0 };
    }
    let width = fb.width;
    for (i, (pixel, new)) in fb.pixels.iter_mut().zip(&into.pixels).enumerate() {
        if gone[(i / width % 200) * 320 + i % width % 320] {
            *pixel = *new;
        }
    }
}

/// Shows the void where the screen has gone up by so many pixels (`0x2447C`).
pub fn render_void(fb: &mut Framebuffer, atlas: &SpriteAtlas, risen: i32, puppets: &[Puppet]) {
    let Some(back) = atlas.voidback_gif.as_ref().filter(|_| risen > 0) else { return };
    // The frame may be of another size than the original's screen.
    let (width, height) = (fb.width, fb.height);
    let risen = risen as usize * height / back.height as usize;
    for y in 0..height {
        for x in 0..width {
            fb.pixels[y * width + x] = if y + risen < height {
                fb.pixels[(y + risen) * width + x]
            } else {
                let from = (y + risen - height).min(height - 1) * back.height as usize / height;
                let across = x * back.width as usize / width;
                let [r, g, b] = back.palette[back.pixels[from * back.width as usize + across] as usize];
                u32::from_be_bytes([0, r, g, b])
            };
        }
    }
    if risen == height {
        // They are placed as on the original's screen.
        let mut layer = Framebuffer::layer();
        for Puppet { sheet, picture, x, y, turned, .. } in puppets {
            if let Some(Some(s)) = sheet.get(*picture) {
                draw_turned(&mut layer, s, *x, *y, *turned, &atlas.palette);
            }
        }
        fb.lay_over(&layer);
    }
}

/// Deterministic palette-cycle frame counter stepped strictly every 125ms in `Event::AboutToWait`.
pub static STRAT_PAL_TICK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Whether lightning lights up the board now.
pub static LIGHTNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Lightning makes the colours 160 to 190 brighter (`0x51450`).
fn light_up(palette: &mut [[u8; 3]; 256]) {
    if LIGHTNING.load(std::sync::atomic::Ordering::Relaxed) {
        for part in palette[160..=190].iter_mut().flatten() {
            *part = part.saturating_add(20);
        }
    }
}

/// OG `320x200` (`board_3d_render` `0x34BF8`) `7x7` perspective `SKTILE` (`44x28`) view with `BoardDrawQueue`.
/// The stone frame, and the sky that shows through its arch.
fn draw_backdrop(
    fb: &mut Framebuffer,
    board: &StrategicBoard,
    atlas: Option<&SpriteAtlas>,
    bg_opt: Option<&dl_assets::gif::GifImage>,
    cam_x: i32,
) {
    if let Some(bg) = bg_opt {
        let gw = bg.width as usize;
        let mut palette = bg.palette;
        light_up(&mut palette);
        let gh = bg.height as usize;
        for y in 0..gh.min(fb.height) {
            for x in 0..gw.min(fb.width) {
                let pidx = bg.pixels[y * gw + x] as usize;
                let [r, g, b] = palette[pidx];
                fb.pixels[y * fb.width + x] =
                    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
            }
        }
    } else {
        fb.clear(0x000B0E14);
    }
    // `ui_draw_hud_scroll_bar @ 0x51338` + `battle_load_sky_gif @ 0x513BC`:
    // blit the 150x45 time-of-day sky strip (`SKY0..3.GIF`) centered at (84, 0), scrolled by `cam_x * 4`.
    if let Some(sky) = atlas.and_then(|a| {
        if a.sky_gifs.is_empty() {
            None
        } else {
            let idx = (board.day_phase() as usize) % a.sky_gifs.len();
            a.sky_gifs.get(idx)
        }
    }) {
        let sw = sky.width as usize;
        let mut palette = sky.palette;
        light_up(&mut palette);
        let sh = sky.height as usize;
        let scroll_x = (cam_x.max(0) as usize * 4) % sw.max(1);
        for sy in 0..45usize.min(sh).min(fb.height) {
            for lx in 0..150usize {
                let dx = 84 + lx;
                if dx >= fb.width {
                    break;
                }
                let sx = (scroll_x + lx) % sw.max(1);
                let pidx = sky.pixels[sy * sw + sx] as usize;
                if pidx == 0 {
                    continue;
                }
                let [r, g, b] = palette[pidx];
                fb.pixels[sy * fb.width + dx] =
                    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
            }
        }
    }
    // The stone arch goes back over the sky, which shows only through its opening (`0x34BF8`).
    if let Some(bg) = atlas.and_then(|a| a.bkgrnd2_gif.as_ref()) {
        let mut palette = bg.palette;
        light_up(&mut palette);
        let gw = bg.width as usize;
        for y in 0..53.min(fb.height).min(bg.height as usize) {
            for x in 0..fb.width.min(gw) {
                let index = bg.pixels[y * gw + x] as usize;
                if index != 0 {
                    let [r, g, b] = palette[index];
                    fb.pixels[y * fb.width + x] = u32::from_be_bytes([0, r, g, b]);
                }
            }
        }
    }
}

/// A Seer's spell over the arena: how dark, from `0` to `255`, and where a pool of light is left,
/// for when both players are looking at one screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blindness {
    pub dark: u8,
    pub light: Option<(i32, i32)>,
}

/// How far the pool of light reaches.
const LIGHT: i32 = 56;

fn darken(fb: &mut Framebuffer, blind: Blindness) {
    let width = fb.width;
    for (i, pixel) in fb.pixels.iter_mut().enumerate() {
        let (x, y) = ((i % width) as i32, (i / width) as i32);
        if blind.light.is_some_and(|(lx, ly)| (x - lx).pow(2) + (y - ly).pow(2) <= LIGHT * LIGHT) {
            continue;
        }
        let left = 255 - u32::from(blind.dark);
        let channel = |shift: u32| ((*pixel >> shift & 0xFF) * left / 255) << shift;
        *pixel = channel(16) | channel(8) | channel(0);
    }
}

/// The ground picture of a trap is this plus its type, which is 16 to 22.
const TRAP_GROUND: u8 = 222;

#[allow(clippy::too_many_arguments)]
pub fn render_strategic_og_7x7(
    fb: &mut Framebuffer,
    board: &StrategicBoard,
    atlas: Option<&SpriteAtlas>,
    cam_x: i32,
    cam_y: i32,
    active_player: usize,
    selected_slot: Option<usize>,
    reachable: &[(i16, i16)],
    show_grid: bool,
    puppets: &[Puppet],
    // The "squares" under one's own units: occupant, fill and edge colour.
    squares: &[(u16, u8, u8)],
    // While armies are placed one knows one's own traps, with nobody there to see them yet.
    own_traps: bool,
) {
    let geo = Geometry::for_frame(fb);
    let n = geo.tiles;
    let bg_opt = backdrop_gif(board, atlas, show_grid);
    // A wider view is the ground and what stands on it alone: [`compose_wide`] puts the frame and
    // the sky round it at the screen's own sharpness.
    if n == 7 {
        draw_backdrop(fb, board, atlas, bg_opt, cam_x);
    } else {
        fb.make_clear();
    }
    let vis = board.compute_visibility_grid(active_player);
    let mut queue = BoardDrawQueue::default();
    let tile_palettes: Vec<_> = atlas
        .map_or(&[][..], |a| &a.sktiles)
        .iter()
        .map(|gif| {
            let mut palette = gif.palette;
            light_up(&mut palette);
            palette
        })
        .collect();

    for dy in 0..n as usize {
        let y0 = geo.row_top(dy as i32);
        let y1 = geo.row_top(dy as i32 + 1);
        let row_h = (y1 - y0).max(1);
        for py in y0..y1 {
            let (left, right) = geo.span(py);
            let (x_left, x_right) = if n == 7 { (0, 320) } else { (left.round() as i32, right.round() as i32) };
            let span = (x_right - x_left).max(1);
            let sy_tile = (((py - y0) * 28) / row_h).clamp(0, 27) as usize;
            for px in x_left..x_right {
                if px < 0 || px >= fb.width as i32 || py < 0 || py >= fb.height as i32 {
                    continue;
                }
                let exact = if n == 7 {
                    let Some((column, line)) = og_ground()[(py * 320 + px) as usize] else { continue };
                    Some((i32::from(column) / 44, usize::from(column) % 44, usize::from(line)))
                } else {
                    None
                };
                let u = (px - x_left) as f32 / span as f32;
                let across = u * n as f32;
                let dx = across.floor().clamp(0.0, (n - 1) as f32) as i32;
                let sx_tile = (((across - dx as f32) * 44.0).floor() as i32).clamp(0, 43) as usize;
                let (dx, sx_tile, sy_tile) = exact.unwrap_or((dx, sx_tile, sy_tile));
                let tx = cam_x + dx;
                let ty = cam_y + dy as i32;
                if tx < 0 || ty < 0 || tx >= board.width as i32 || ty >= board.height as i32 {
                    continue;
                }
                let ux = tx as usize;
                let uy = ty as usize;
                // A trap one knows of is drawn as the ground itself (`0x34BF8`): one's own, or
                // one a Seer has in sight.
                let tile = match board.trap_at(ux, uy).unwrap_or(0) {
                    trap if trap != 0 && (vis[ux * BOARD_DIM + uy] & 4 != 0 || (own_traps && usize::from((trap & 0x20) >> 5) == active_player)) => TRAP_GROUND + (trap & 0x1F),
                    _ => board.terrain_at(ux, uy).unwrap_or(0),
                };
                let playable = in_playable_bounds(board, tx as i16, ty as i16);

                let rgb = if let Some(a) = atlas {
                    let bank = (tile as usize) / 49;
                    let idx_in_bank = (tile as usize) % 49;
                    if let Some(gif) = a.sktiles.get(bank) {
                        let gx = (idx_in_bank % 7) * 44 + sx_tile;
                        let gy = (idx_in_bank / 7) * 28 + sy_tile;
                        let gw = gif.width as usize;
                        if gx < gw && gy < gif.height as usize {
                            let pidx = gif.pixels[gy * gw + gx] as usize;
                            let [r, g, b] = tile_palettes[bank][pidx];
                            ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
                        } else {
                            terrain_color(tile, playable)
                        }
                    } else {
                        terrain_color(tile, playable)
                    }
                } else {
                    terrain_color(tile, playable)
                };
                fb.pixels[(py as usize) * fb.width + (px as usize)] = rgb;
            }
        }

        // The grid-on picture has its lines on a black floor. It goes back over the ground, black
        // left clear (`0x34BF8`).
        if let Some(bg) = bg_opt.filter(|_| show_grid && n == 7) {
            let mut palette = bg.palette;
            light_up(&mut palette);
            for py in y0.max(0)..y1.min(fb.height as i32) {
                for px in 0..fb.width.min(bg.width as usize) {
                    let index = bg.pixels[py as usize * bg.width as usize + px] as usize;
                    if index != 0 {
                        let [r, g, b] = palette[index];
                        fb.pixels[py as usize * fb.width + px] = u32::from_be_bytes([0, r, g, b]);
                    }
                }
            }
        }

        // The original's picture of the lines is for 7x7 tiles. The wide view rules its own.
        if show_grid && n != 7 {
            let (left, right) = geo.span(y0);
            fb.fill_rect(left as i32, y0, (right - left) as i32, 1, GRID_COLOUR);
            for py in y0..y1 {
                let (left, right) = geo.span(py);
                for column in 0..=n {
                    fb.fill_rect((left + column as f32 * (right - left) / n as f32) as i32, py, 1, 1, GRID_COLOUR);
                }
            }
        }

        // Queue units, traps, and reachable highlights for this row.
        let (x_left_mid, x_right_mid) = geo.span((y0 + y1) / 2);
        let cell_w_mid = (x_right_mid - x_left_mid) / n as f32;
        for dx in 0..n {
            let tx = cam_x + dx;
            let ty = cam_y + dy as i32;
            if tx < 0 || ty < 0 || tx >= board.width as i32 || ty >= board.height as i32 {
                continue;
            }
            let ux = tx as usize;
            let uy = ty as usize;
            let cx = (x_left_mid + (dx as f32 + 0.5) * cell_w_mid) as i32;
            // A tile one can go to has its edge marked, and then nothing of its unit's state.
            let aimed = reachable.contains(&(tx as i16, ty as i16));
            if aimed {
                if !draw_tile_outline(fb, atlas, geo, dx, dy as i32, (0, 8)) {
                    fb.stroke_rect(cx - (cell_w_mid as i32) / 2 + 1, y0 + 1, (cell_w_mid as i32) - 2, row_h - 2, 0x00FFFFFF);
                }
            }
            let occ = board.occupancy_at(ux, uy).unwrap_or(0);
            if occ != 0 {
                if let Some(&(_, fill, edge)) = squares.iter().find(|s| !aimed && s.0 == u16::from(occ)) {
                    draw_tile_outline(fb, atlas, geo, dx, dy as i32, (fill, edge));
                }
                let owner = if occ <= 100 { 0usize } else { 1usize };
                // A Troll that is a rock stands where rocks stand (`0x1D970`).
                let is_rock = board.unit_at(ux, uy).is_some_and(|unit| unit.is_rock());
                let (sx, sy) = geo.anchor(dx, dy as i32, if is_rock { SCENERY } else { owner });
                queue.add_if_visible(
                    &vis,
                    BoardDrawObject {
                        sprite_id: occ,
                        screen_x: sx as i16,
                        screen_y: sy as i16,
                        kind: draw_layer(board.unit_at(ux, uy).map_or(0, |unit| unit.char_type())),
                        owner: owner as u16,
                        board_x: tx as i16,
                        board_y: ty as i16,
                        is_raw: false,
                    },
                    owner == active_player,
                );
            }
        }
    }

    // Trees and rocks belong to nobody.
    for &(nx, ny, nct) in &board.neutral_objects {
        let (dx, dy) = (nx as i32 - cam_x, ny as i32 - cam_y);
        if (0..n).contains(&dx) && (0..n).contains(&dy) {
            let (sx, sy) = geo.anchor(dx, dy, SCENERY);
            queue.objects.push(BoardDrawObject {
                sprite_id: nct.into(),
                screen_x: sx as i16,
                screen_y: sy as i16,
                kind: draw_layer(nct),
                owner: SCENERY as u16,
                board_x: nx as i16,
                board_y: ny as i16,
                is_raw: false,
            });
        }
    }

    for (i, puppet) in puppets.iter().enumerate() {
        queue.objects.push(BoardDrawObject {
            sprite_id: i as u16,
            screen_x: puppet.x as i16,
            screen_y: puppet.feet as i16,
            kind: i as u16,
            owner: PUPPET,
            board_x: -1,
            board_y: puppet.row,
            is_raw: false,
        });
    }

    let shadows = SHADOWS.load(std::sync::atomic::Ordering::Relaxed);
    queue.objects.sort_by(compare_draw_order);
    let (active_bx, active_by) = selected_slot
        .and_then(|s| board.players[active_player].units.get(s))
        .map(|u| (u.x(), u.y()))
        .unwrap_or((-1, -1));
    let (back_objs, front_objs) = queue.split_back_front(active_bx, active_by);
    let palette = atlas.map(|a| {
        let tick = STRAT_PAL_TICK.load(std::sync::atomic::Ordering::Relaxed);
        let mut palette = crate::pal_cycle::cycled_palette(&a.palette, tick);
        light_up(&mut palette.rgb8);
        palette
    });
    for obj in back_objs.iter().chain(front_objs) {
        let (Some(a), Some(palette)) = (atlas, &palette) else { break };
        if obj.owner == PUPPET {
            let Puppet { sheet, picture, y, turned, feet, shadow, .. } = &puppets[obj.sprite_id as usize];
            if let Some(Some(s)) = sheet.get(*picture) {
                if shadows {
                    draw_shadow(fb, s, obj.screen_x.into(), *feet, *shadow);
                }
                draw_turned(fb, s, obj.screen_x.into(), *y, *turned, palette);
            }
            continue;
        }
        let owner = obj.owner as usize;
        let unit = (owner != 2).then(|| board.players[owner].units.get((obj.sprite_id as usize - 1) % 100)).flatten();
        let figure = if owner == 2 {
            a.figures.get(obj.sprite_id as usize).and_then(Option::as_ref)
        } else {
            unit.and_then(|unit| a.figure(unit, owner))
        };
        if let Some(s) = figure {
            // A Troll must not give itself away among them.
            let is_rock = unit.map_or(ROCKS.contains(&obj.sprite_id), |unit| unit.is_rock());
            if shadows && !is_rock {
                let shadow = unit.map_or(Shadow::Feet, |unit| Shadow::of_form(unit.form()));
                draw_shadow(fb, s, obj.screen_x.into(), obj.screen_y.into(), shadow);
            }
            fb.blit_indexed(obj.screen_x as i32 - s.ox, obj.screen_y as i32 - s.oy, s.width, s.height, &s.pixels, palette);
        }
    }

    if geo.tiles == 7 {
        draw_frame_border(fb, atlas);
    }
}

/// Whether figures and trees on the board cast a shadow. The original draws none but the rocks',
/// which is part of their pictures.
pub static SHADOWS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The pictures of rocks among those of the board's figures. Their shadows are painted on.
const ROCKS: std::ops::RangeInclusive<u16> = 95..=100;

/// What something on the board casts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shadow {
    /// Nothing: a bolt or a fire, or somebody still in the ground.
    Absent,
    /// As wide as the foot of the picture.
    Feet,
    /// As wide as the whole picture, for those far bigger than what they stand on.
    Broad,
}

impl Shadow {
    /// A character's, by what they are. Demons are massive, and a Wraith hangs over a narrow tail.
    pub fn of_form(form: u8) -> Self {
        match form {
            13 | 14 => Self::Broad,
            _ => Self::Feet,
        }
    }
}

/// Darkens the ground under something whose picture stands with its origin at `(x, y)`. It is flat,
/// as the rocks' own shadows are, as wide as the foot of the picture, and reaches further to the
/// left, the light coming from the upper right.
fn draw_shadow(fb: &mut Framebuffer, s: &DecodedSprite, x: i32, y: i32, shadow: Shadow) {
    let opaque = |row: usize| s.pixels[row * s.width..][..s.width].iter().enumerate().filter(|p| *p.1 != 0).map(|p| p.0);
    let Some(foot) = (0..s.height).rev().find(|&row| opaque(row).next().is_some()) else { return };
    let top = match shadow {
        Shadow::Absent => return,
        Shadow::Feet => foot.saturating_sub(7),
        Shadow::Broad => 0,
    };
    let columns = || (top..=foot).flat_map(opaque);
    let (Some(first), Some(last)) = (columns().min(), columns().max()) else { return };
    let (left, right) = ((x - s.ox + first as i32 - 5) as f32, (x - s.ox + last as i32 + 2) as f32);
    let (middle, half) = ((left + right) / 2.0, ((right - left) / 2.0).max(4.0));
    for (dy, reach) in [(-4, 0.55), (-3, 0.8), (-2, 0.95), (-1, 1.0), (0, 0.95), (1, 0.75)] {
        let row = y + dy;
        if row < 0 || row >= fb.height as i32 {
            continue;
        }
        let across = (middle - half * reach).round() as i32..=(middle + half * reach).round() as i32;
        let width = fb.width as i32;
        for column in across.filter(|c| (0..width).contains(c)) {
            fb.shade(column as usize, row as usize);
        }
    }
}

/// `board_reload_background_gif @ 0x3BE48`: `BCKGRID2.GIF` (grid on) or `BKGRND2.GIF` (grid off).
fn backdrop_gif<'a>(
    board: &StrategicBoard,
    atlas: Option<&'a SpriteAtlas>,
    show_grid: bool,
) -> Option<&'a dl_assets::gif::GifImage> {
    let mut vp = dl_sim::board_ext::BoardViewport::new(board.width as i32, board.height as i32);
    vp.grid_flag = show_grid;
    let bg_name = vp.background_gif_name();
    atlas.and_then(|a| {
        if bg_name == "BCKGRID2.GIF" {
            a.bckgrid2_gif.as_ref().or(a.bkgrnd2_gif.as_ref())
        } else {
            a.bkgrnd2_gif.as_ref()
        }
    })
}

/// Puts a wide view of the board on the screen: the sky and the stone behind it, and the frame over
/// its edges, each brought from the original's size to the screen's in one step, so that they look
/// the same however much of the board is seen.
pub fn compose_wide(
    screen: &mut Framebuffer,
    ground: &Framebuffer,
    board: &StrategicBoard,
    atlas: Option<&SpriteAtlas>,
    show_grid: bool,
    cam_x: i32,
) {
    let mut behind = Framebuffer::new(ViewMode::Battle);
    draw_backdrop(&mut behind, board, atlas, backdrop_gif(board, atlas, show_grid), cam_x);
    screen.lay_over(&behind);
    screen.lay_over(ground);
    let mut before = Framebuffer::layer();
    draw_frame_border(&mut before, atlas);
    screen.lay_over(&before);
}

/// The frame over the edges of the board.
fn draw_frame_border(fb: &mut Framebuffer, atlas: Option<&SpriteAtlas>) {
    // `hud_draw_3d_frame_border` (`0x350E8`): blit right & flipped-left border chrome from `SUP1.GIF`.
    if let Some(sup1) = atlas.and_then(|a| a.sup1_gif.as_ref()) {
        let gw = sup1.width as usize;
        let gh = sup1.height as usize;
        let blit_chrome = |fb: &mut Framebuffer, sx0: usize, sy0: usize, sx1: usize, sy1: usize, flip_x: bool| {
            for sy in sy0..=sy1.min(gh.saturating_sub(1)) {
                if sy >= fb.height {
                    continue;
                }
                for sx in sx0..=sx1.min(gw.saturating_sub(1)) {
                    let pidx = sup1.pixels[sy * gw + sx] as usize;
                    if pidx == 0 {
                        continue;
                    }
                    let dx = if flip_x { (fb.width - 1).saturating_sub(sx) } else { sx };
                    if dx >= fb.width {
                        continue;
                    }
                    let [r, g, b] = sup1.palette[pidx];
                    fb.pixels[sy * fb.width + dx] =
                        ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                }
            }
        };
        blit_chrome(fb, 273, 0, 319, 106, false);
        blit_chrome(fb, 288, 107, 319, 199, false);
        // The strip under the board: the sheet's (0, 107)..(285, 116) goes to (17, 190).
        for sy in 107..=116usize.min(gh.saturating_sub(1)) {
            let dy = 190 + (sy - 107);
            if dy >= fb.height {
                break;
            }
            for sx in 0..=285usize.min(gw.saturating_sub(1)) {
                let pidx = sup1.pixels[sy * gw + sx] as usize;
                if pidx == 0 || sx + 17 >= fb.width {
                    continue;
                }
                let [r, g, b] = sup1.palette[pidx];
                fb.pixels[dy * fb.width + sx + 17] =
                    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
            }
        }
        blit_chrome(fb, 273, 0, 319, 106, true);
        blit_chrome(fb, 288, 107, 319, 199, true);
    }
}

const CHAR_SHORT_NAMES: [&str; 16] = [
    "WIZARD", "ILLUS", "CONJUR", "ORC", "BERSRK", "PHANTM", "TROLL", "SEER", "TEMPLR", "WAT EL",
    "FIR EL", "THIEF", "VAMPIR", "WRAITH", "DEMON", "SHAPES",
];

/// Renders the live strategic HUD bar (`OVERTURN.GIF` + `OVERS.BDT` portrait at `(160, 28)` + OG font).
#[allow(clippy::too_many_arguments)]
pub fn render_strategic_hud(
    fb: &mut Framebuffer,
    atlas: Option<&SpriteAtlas>,
    board: &StrategicBoard,
    active_player: usize,
    selected_slot: Option<usize>,
    moves_left: u8,
    status_msg: &str,
) {
    let w = fb.width as i32;
    let scale_x = fb.width as f32 / 320.0;
    let bar_h = 52usize.min(fb.height);
    if let Some(gif) = atlas.and_then(|a| a.overturn_gif.as_ref()) {
        let gw = gif.width as usize;
        let gh = gif.height as usize;
        for y in 0..bar_h {
            let sy = y.min(gh.saturating_sub(1));
            for x in 0..fb.width {
                let sx = ((x as f32 / scale_x) as usize).min(gw.saturating_sub(1));
                let idx = gif.pixels[sy * gw + sx] as usize;
                let [r, g, b] = gif.palette[idx];
                fb.pixels[y * fb.width + x] =
                    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
            }
        }
    } else {
        fb.fill_rect(0, 0, w, 52, 0x0010141E);
        fb.stroke_rect(0, 0, w, 52, 0x00FFD700);
    }

    // `ui_draw_unit_portrait_panel` (`0x3D9AC`): draw `OVERS.BDT` portrait/emblem at `(160, 28)`.
    if let Some(a) = atlas {
        let frame_idx = selected_slot
            .and_then(|s| board.players.get(active_player).and_then(|p| p.units.get(s)))
            .map(|u| u.char_type() as usize)
            .unwrap_or(27);
        if let Some((fw, fh, x_off, y_off, px)) = a.overs_frames.get(frame_idx) {
            let dst_x = ((160.0 * scale_x) as i32) + (*x_off as i32);
            let dst_y = 28 + (*y_off as i32);
            fb.blit_indexed(dst_x, dst_y, *fw as usize, *fh as usize, px, &a.palette);
        }
    }

    let tod = match board.day_phase() {
        0 => "DAWN",
        1 => "DAY",
        2 => "DUSK",
        _ => "NIGHT",
    };
    let mut summary = format!("P{} {tod}", active_player + 1);
    if let Some(slot) = selected_slot {
        if let Some(u) = board.players.get(active_player).and_then(|p| p.units.get(slot)) {
            let name = CHAR_SHORT_NAMES
                .get(u.form() as usize)
                .copied()
                .unwrap_or("UNIT");
            let uid = if active_player == 0 {
                (slot + 1) as u16
            } else {
                (slot + 101) as u16
            };
            let orb = if board.orb_alive[active_player] == uid {
                "*"
            } else {
                ""
            };
            summary = format!(
                "P{} {tod} {name}{orb} {}-{} M{moves_left}",
                active_player + 1,
                u.hp(),
                u.max_hp()
            );
        }
    }
    crate::font::draw_og_text(fb, (132.0 * scale_x) as i32, 3, 0, &summary);
    if !status_msg.is_empty() {
        crate::font::draw_og_text(fb, 6, 44, 0, status_msg);
    }
}

/// The screen on which a Thief opens a trap's lock (`0x52720`, `0x52AE8`), with the button that is
/// held down (`0x52A60`, `0x52CCC`).
pub fn render_trap_lock(
    fb: &mut Framebuffer,
    atlas: &SpriteAtlas,
    puzzle: &dl_sim::traps::TrapDecryptPuzzle,
    held: Option<LockInput>,
) {
    let (Some(screen), Some(parts)) = (&atlas.traplock_gif, &atlas.trapsup_gif) else {
        return;
    };
    let mut copy = |gif: &dl_assets::gif::GifImage, from: (usize, usize), size: (usize, usize), to: (usize, usize)| {
        for y in 0..size.1.min(fb.height.saturating_sub(to.1)) {
            for x in 0..size.0.min(fb.width.saturating_sub(to.0)) {
                let [r, g, b] = gif.palette[gif.pixels[(from.1 + y) * gif.width as usize + from.0 + x] as usize];
                fb.pixels[(to.1 + y) * fb.width + to.0 + x] = u32::from_be_bytes([0, r, g, b]);
            }
        }
    };
    copy(screen, (0, 0), (screen.width as usize, screen.height as usize), (0, 0));
    for (i, (&symbol, &shown)) in puzzle.sequence.iter().zip(&puzzle.revealed).enumerate() {
        let picture = if shown { symbol as usize } else { 6 };
        copy(parts, (18 * picture, 0), (18, 13), (71 + 18 * i, 33));
    }
    match held {
        Some(LockInput::Symbol(i)) => {
            let [x, y, ..] = LOCK_SYMBOLS[i as usize];
            copy(parts, (31 * i as usize, 46), (27, 22), (x as usize, y as usize));
        }
        Some(LockInput::Auto) => {
            if let Some(buttons) = &atlas.sup1_gif {
                copy(buttons, (0, 118), (105, 22), (106, 160));
            }
        }
        None => {}
    }
    crate::font::draw_og_text(fb, 95, 7, 2, "DECRYPT TRAP");
    crate::font::draw_og_text(fb, 140, 167, 1, "AUTO");
    let x = if puzzle.attempts_left == 10 { 150 } else { 154 };
    crate::font::draw_og_text(fb, x, 61, 2, &puzzle.attempts_left.to_string());
}

/// Renders the full OG `CHARBORD.GIF` + `STILLxx.GIF`/`STILZxx.GIF` unit stats card (`unit_show_stats` `0x42354`).
#[allow(clippy::too_many_arguments)]
pub fn render_unit_stats_card(fb: &mut Framebuffer, atlas: Option<&SpriteAtlas>, unit: &dl_sim::unit::Unit, holds_orb: bool) {
    let char_type = unit.true_type() as usize;
    let is_zombie = unit.is_zombie();
    if let Some(cb) = atlas.and_then(|a| a.charbord_gif.as_ref()) {
        let gw = cb.width as usize;
        let gh = cb.height as usize;
        for y in 0..gh.min(fb.height) {
            for x in 0..gw.min(fb.width) {
                let pidx = cb.pixels[y * gw + x] as usize;
                let [r, g, b] = cb.palette[pidx];
                fb.pixels[y * fb.width + x] =
                    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
            }
        }
    } else {
        fb.fill_rect(0, 0, fb.width as i32, fb.height as i32, 0x0010141E);
        fb.stroke_rect(8, 8, 304, 184, 0x00FFD700);
    }

    // `ui_load_unit_detail_portrait` (`0x433A8`): blit STILLxx/STILZxx at `(12, 15)..(167, 189)`.
    let portrait = atlas.and_then(|a| {
        if is_zombie {
            a.unit_stilz
                .get(char_type)
                .and_then(|o| o.as_ref())
                .or_else(|| a.unit_stills.get(char_type).and_then(|o| o.as_ref()))
        } else {
            a.unit_stills.get(char_type).and_then(|o| o.as_ref())
        }
    });
    if let Some(gif) = portrait {
        let gw = gif.width as usize;
        let gh = gif.height as usize;
        let cw = 155usize.min(gw);
        let ch = 174usize.min(gh);
        for y in 0..ch {
            let dy = 15 + y;
            if dy >= fb.height {
                break;
            }
            for x in 0..cw {
                let dx = 12 + x;
                if dx >= fb.width {
                    break;
                }
                let pidx = gif.pixels[y * gw + x] as usize;
                let [r, g, b] = gif.palette[pidx];
                fb.pixels[dy * fb.width + dx] =
                    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
            }
        }
    }

    // `unit_show_stats` (`0x42354`): the same writing as the army's roster.
    crate::font::draw_og_text(fb, 108, 2, 2, "STATISTICS");
    crate::roster::write_card(fb, unit, holds_orb);
}

/// Which character is drawn over which: the higher number (`0x9B1DD`).
const LAYER: [u8; 15] = [1, 2, 2, 1, 7, 6, 13, 5, 4, 1, 11, 2, 15, 3, 14];

/// Renders the `320x200` battle screen: `window` of the arena, and the bars below it.
/// `hidden` leaves a fighter off the arena.
#[allow(clippy::too_many_arguments)]
pub fn render_battle_arena(
    fb: &mut Framebuffer,
    arena: &ArenaObstacleMap,
    atlas: Option<&SpriteAtlas>,
    barren_num: usize,
    c0: &Combatant,
    c1: &Combatant,
    anim_tick: u32,
    window: Window,
    hidden: [bool; 2],
    stamina_colours: bool,
    blind: Option<Blindness>,
) {
    fb.clear(0x00242A20);

    // `SKY0..3.GIF` backdrop if present
    let barren_idx = barren_num.saturating_sub(1).min(3);
    if let Some(sky) = atlas.and_then(|a| a.sky_gifs.get(barren_idx).or_else(|| a.sky_gifs.first())) {
        let gw = sky.width as usize;
        let gh = sky.height as usize;
        for y in 0..gh.min(fb.height) {
            for x in 0..gw.min(fb.width) {
                let idx = sky.pixels[y * gw + x] as usize;
                let [r, g, b] = sky.palette[idx];
                fb.put_pixel(x, y, ((r as u32) << 16) | ((g as u32) << 8) | (b as u32));
            }
        }
    }

    // The arena is drawn whole at full size, and the window scaled to the view.
    let screen = fb;
    let fb = &mut Framebuffer::new(ViewMode::Strategic {
        width: ARENA.0 as usize,
        height: ARENA.1 as usize,
    });
    let arena_h = ARENA.1;

    // `combat_render_arena_tiles` (`0x22C0C`): 20x12 tiles of 32x32 (`640x368`).
    for row in 0..AMP_ROWS {
        let tile_px = 32;
        let py = (row * 32) as i32;
        for col in 0..AMP_COLS {
            let px = (col * 32) as i32;
            let tile = arena.tile(col, row).unwrap_or(0);
            let drew_og = if let Some(gif) = atlas.and_then(|a| a.barren_tiles.get(barren_idx).or_else(|| a.barren_tiles.first())) {
                let gw = gif.width as usize;
                let gh = gif.height as usize;
                let sx0 = ((tile as usize) % 10) * 32;
                let sy0 = (tile as usize / 10 % 10) * 32;
                if sx0 + 32 <= gw && sy0 + 32 <= gh {
                    for y in 0..tile_px as usize {
                        let dy = py + y as i32;
                        if dy < 0 || dy >= arena_h {
                            continue;
                        }
                        for x in 0..tile_px as usize {
                            let dx = px + x as i32;
                            if dx < 0 || dx >= fb.width as i32 {
                                continue;
                            }
                            let idx = gif.pixels[(sy0 + y) * gw + (sx0 + x)] as usize;
                            let [r, g, b] = gif.palette[idx];
                            fb.put_pixel(
                                dx as usize,
                                dy as usize,
                                ((r as u32) << 16) | ((g as u32) << 8) | (b as u32),
                            );
                        }
                    }
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if !drew_og {
                let color = if tile == 0 { 0x003A4A32 } else { 0x006A5B4B };
                fb.fill_rect(px, py, tile_px - 1, tile_px - 1, color);
            }
        }
    }

    // Inverse-mapped 8-direction rotation (`gfx_blit_rotated_scaled`, `1=N, 2=NE, 3=E, ..., 8=NW`).
    let blit_rotated = |fb: &mut Framebuffer,
                        center_x: i32,
                        center_y: i32,
                        sp: &crate::sprites::DecodedSprite,
                        pal: &dl_assets::col::Palette,
                        degrees: u16| {
        let angle = f32::from(degrees).to_radians();
        let cos_a = angle.cos();
        let sin_a = angle.sin();
        let radius = ((sp.width.max(sp.height) as f32) * 0.8).ceil() as i32 + 2;
        for dy in -radius..=radius {
            let py = center_y + dy;
            if py < 0 || py >= arena_h {
                continue;
            }
            let fdy = dy as f32;
            for dx in -radius..=radius {
                let px = center_x + dx;
                if px < 0 || px >= fb.width as i32 {
                    continue;
                }
                let fdx = dx as f32;
                // Inverse rotation: screen -> sprite local space around hotspot (ox, oy)
                let sx = (sp.ox as f32 + fdx * cos_a + fdy * sin_a).round() as i32;
                let sy = (sp.oy as f32 - fdx * sin_a + fdy * cos_a).round() as i32;
                if sx < 0 || sy < 0 || sx >= sp.width as i32 || sy >= sp.height as i32 {
                    continue;
                }
                let pidx = sp.pixels[(sy as usize) * sp.width + (sx as usize)];
                if pidx == 0 {
                    continue;
                }
                let rgb = pal.rgb8[pidx as usize];
                fb.put_pixel(
                    px as usize,
                    py as usize,
                    ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | (rgb[2] as u32),
                );
            }
        }
    };

    let layer = |c: &Combatant| LAYER[(c.char_type as usize).min(14)];
    // A Thief in the air is above whatever it passes over.
    let layer = |c: &Combatant| if dl_sim::thief::airborne(c) { u8::MAX.into() } else { layer(c) };
    let order = if layer(c0) <= layer(c1) { [0, 1] } else { [1, 0] };
    for idx in order {
        let (c, fallback) = [(c0, 0x003B7DDD), (c1, 0x00D14444)][idx];
        let ct = c.char_type as u8;
        if hidden[idx] {
            continue;
        }
            let sp_opt = atlas.and_then(|a| {
            let frames = if c.zombie {
                a.battle_frames_z.get(&ct).or_else(|| a.battle_frames.get(&ct))
            } else {
                a.battle_frames.get(&ct)
            };
            let sp = if let Some(list) = frames {
                list.get(c.act.frame.max(1) as usize - 1)
            } else if c.zombie {
                a.battle_sprites_z.get(&ct).or_else(|| a.battle_sprites.get(&ct))
            } else {
                a.battle_sprites.get(&ct)
            };
            sp.map(|s| (s, crate::pal_cycle::cycled_palette_for_unit(&a.battle_palette, ct, anim_tick)))
        });
        let (sx, sy) = (c.center_x(), c.center_y());
        if let Some((sp, ref pal)) = sp_opt {
            blit_rotated(fb, sx, sy, sp, pal, dl_sim::fighter::angle(c));
        } else if !atlas.is_some_and(|a| a.battle_frames.contains_key(&ct)) {
            // A stand-in for a sheet that could not be read. A frame past the end of one is
            // blank: the Demon finishes dying there.
            let sz = 24;
            fb.fill_rect(sx - sz / 2, sy - sz / 2, sz, sz, fallback);
        }
    }

    // The blood each has drawn, in the victim's colour.
    let blood = |fb: &mut Framebuffer, extra: bool| for (attacker, victim) in [(c0, c1), (c1, c0)] {
        let Some(splash) = attacker.act.splash else { continue };
        if splash.extra != extra || (extra && !atlas.is_some_and(|a| a.shot_blood)) {
            continue;
        }
        if let Some((a, sp)) = atlas.and_then(|a| {
            let sheet = a.blood.get(crate::sprites::blood_stem(victim.char_type))?;
            Some((a, sheet.get(splash.frame())?))
        }) {
            blit_rotated(fb, splash.x, splash.y, sp, &a.battle_palette, splash.angle);
        }
    };
    blood(fb, false);

    for shot in [c0, c1].into_iter().flat_map(dl_sim::combat::Combatant::shots) {
        let (sx, sy) = (shot.x, shot.y);
        let sheet = atlas.and_then(|a| {
            let stem = match shot.kind {
                dl_sim::wizard::ShotKind::Illusion => "ILLAS",
                dl_sim::wizard::ShotKind::Water => "WATAS",
                dl_sim::wizard::ShotKind::Fire => "FIRAS",
                dl_sim::wizard::ShotKind::Knife => "THIAS",
                dl_sim::wizard::ShotKind::Beam => "VAMAS",
                _ => "ICEAS",
            };
            a.proj_sprites.get(stem).map(|f| (a, f))
        });
        match sheet {
            // The last step of a burst is past the end of the sheet, and shows nothing.
            Some((a, frames)) => if let Some(sp) = frames.get(shot.frame as usize) {
                blit_rotated(fb, sx, sy, sp, &a.battle_palette, (u16::from(shot.facing.max(1)) - 1) * 45)
            }
            None => fb.fill_rect(sx - 3, sy - 3, 7, 7, 0x00AADDFF),
        }
    }

    // Over the burst, which would hide it.
    blood(fb, true);

    // The Seer's spell blanks the whole arena (`0x9A0DF`).
    if [c0, c1].into_iter().any(dl_sim::seer::flashing) {
        const FLASH_COLOR: usize = 46;
        let [r, g, b] = atlas.map_or([255; 3], |a| a.battle_palette.rgb8[FLASH_COLOR]);
        let rgb = u32::from_be_bytes([0, r, g, b]);
        fb.fill_rect(0, 0, ARENA.0, ARENA.1, rgb);
    }

    if let Some(blind) = blind {
        darken(fb, blind);
    }

    // The view is as sharp as the frame it goes into: 320x200, or with twice as many pixels
    // each way, at which the whole arena is seen at its full size.
    let arena = fb;
    let scale = (screen.width as i32 / VIEW.0).max(1);
    let (wide, high) = (VIEW.0 * scale, VIEW.1 * scale);
    for y in 0..high {
        let from_y = (window.y + y * window.h / high).clamp(0, ARENA.1 - 1);
        for x in 0..wide {
            let from_x = (window.x + x * window.w / wide).clamp(0, ARENA.0 - 1);
            let rgb = arena.pixels[from_y as usize * arena.width + from_x as usize];
            screen.put_pixel(x as usize, y as usize, rgb);
        }
    }

    // The panel below is made at its own size and blown up to fit.
    let panel = &mut Framebuffer::new(ViewMode::Battle);
    let fb = &mut *panel;

    // Bottom ACTBOT.GIF HUD bar (`y = 168..200`) if present
    if let Some(actbot) = atlas.and_then(|a| a.actbot.as_ref()) {
        let gw = actbot.width as usize;
        let gh = (actbot.height as usize).min(32);
        let base_y = fb.height.saturating_sub(gh);
        for y in 0..gh {
            for x in 0..gw.min(fb.width) {
                let idx = actbot.pixels[y * gw + x] as usize;
                let [r, g, b] = actbot.palette[idx];
                fb.put_pixel(
                    x,
                    base_y + y,
                    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32),
                );
            }
        }
    }
    draw_battle_portrait(fb, 0, portrait_damage_level(c0.hp, c0.max_hp), atlas, c0.char_type as usize, c0.zombie);
    draw_battle_portrait(fb, 1, portrait_damage_level(c1.hp, c1.max_hp), atlas, c1.char_type as usize, c1.zombie);

    // Exact `combat_draw_hud_bar` (`0x23240`): 73x5 HP/Stamina bars in ACTBOT.GIF at y=174 & y=189.
    // Unfilled right portion (w..73) is cleared to black over the ACTBOT.GIF bar graphic.
    let clear_bar_tail = |fb: &mut Framebuffer, x0: i32, y0: i32, val: i32, max_val: i32| {
        let filled = if max_val > 0 {
            ((val.max(0) * 73) / max_val).clamp(0, 73)
        } else {
            0
        };
        if filled < 73 {
            fb.fill_rect(x0 + filled, y0, 73 - filled, 5, 0x00000000);
        }
    };
    clear_bar_tail(fb, 54, 174, c0.hp, c0.max_hp);
    clear_bar_tail(fb, 54, 189, c0.stamina, c0.max_stamina);
    clear_bar_tail(fb, 192, 174, c1.hp, c1.max_hp);
    clear_bar_tail(fb, 192, 189, c1.stamina, c1.max_stamina);
    if stamina_colours {
        colour_stamina(fb, 54, c0);
        colour_stamina(fb, 192, c1);
    }
    for y in high as usize..screen.height {
        for x in 0..screen.width {
            let scale = scale as usize;
            screen.put_pixel(x, y, panel.pixels[y / scale * panel.width + x / scale]);
        }
    }
}

/// The stamina bar's colours for the first, second and third attack by price (DD-12).
const ATTACK_COLOURS: [u32; 3] = [0x003C_8CFF, 0x00C0_60FF, 0x00F0_F0F0];

/// The colour of each column of a stamina bar this many columns full, `None` to leave the
/// original's. The dearest attack that can be had takes the start of the bar, as far as its
/// price; what is to spare beyond it is left as it was.
fn stamina_columns(c: &Combatant, filled: i32) -> Vec<Option<u32>> {
    let ready = dl_sim::fighter::ready(c);
    let prices = dl_sim::fighter::prices(c.char_type, c.new_balance);
    let best = ready.iter().rposition(|&ready| ready);
    // Wide enough to be seen, however low the price.
    let width = best.map_or(0, |tier| (prices[tier] * 73 / c.max_stamina.max(1) + 1).max(3));
    (0..filled).map(|column| best.filter(|_| column < width).map(|tier| ATTACK_COLOURS[tier])).collect()
}

/// Gives a fighter's stamina bar, at this place in the panel, the colours of what it can do,
/// with the shading it has.
fn colour_stamina(fb: &mut Framebuffer, x0: i32, c: &Combatant) {
    let filled = if c.max_stamina > 0 { (c.stamina.max(0) * 73 / c.max_stamina).clamp(0, 73) } else { 0 };
    for (column, colour) in stamina_columns(c, filled).into_iter().enumerate() {
        let Some(colour) = colour else { continue };
        for y in 189..194 {
            let at = y * fb.width + x0 as usize + column;
            let [_, r, g, b] = fb.pixels[at].to_be_bytes();
            // The bar is brightest in its red.
            let shade = u32::from(r.max(g).max(b));
            let [_, r, g, b] = colour.to_be_bytes().map(|part| (u32::from(part) * shade / 255) as u8);
            fb.pixels[at] = u32::from_be_bytes([0, r, g, b]);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_dying_demon_bursts_and_is_gone() {
        let game_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let atlas = crate::sprites::SpriteAtlas::load_from_game_dir(&game_dir).unwrap();
        let amp = dl_assets::amp::ArenaObstacleMap { tiles: [0; dl_assets::amp::AMP_COLS * dl_assets::amp::AMP_ROWS] };
        let fighter = |ct: u8, x| {
            let unit = dl_sim::placement::new_unit(ct, ct).unwrap();
            dl_sim::combat::Combatant::from_unit(&unit, x, 96, 3)
        };
        // How the arena looks with the Demon on a frame of its sheet.
        let shows = |frame: u8| {
            let mut demon = fighter(14, 64);
            demon.act.frame = frame;
            let mut fb = super::Framebuffer::new(super::ViewMode::Battle);
            super::render_battle_arena(&mut fb, &amp, Some(&atlas), 1, &demon, &fighter(3, 224), 0, super::Window::WHOLE, [false; 2], true, None);
            fb.pixels
        };
        // Its sheet ends at 62, after which it is as if it were not there.
        let gone = shows(81);
        assert!((55..=62).all(|frame| shows(frame) != gone));
        assert!((63..81).all(|frame| shows(frame) == gone));
    }

    use super::*;
    use crate::viewport::{BATTLE_HEIGHT, BATTLE_WIDTH};
    use dl_assets::save::SavedGame;
    use std::path::Path;

    /// The table's lines are all used, and the tiles meet where the original's do.
    #[test]
    fn the_ground_is_laid_out_as_in_the_original() {
        let ground = og_ground();
        let line = |y: usize| -> Vec<(usize, u16)> {
            (0..320).filter_map(|x| ground[y * 320 + x].map(|(column, _)| (x, column))).collect()
        };
        assert_eq!((line(51).len(), line(52).len(), line(187).len(), line(194).len(), line(195).len()), (0, 210, 304, 308, 0));
        assert_eq!((line(52)[0], *line(52).last().unwrap()), ((55, 0), (264, 307)));
        assert_eq!(ground[187 * 320 + 160].unwrap().1, 20);
        for y in 52..195 {
            let line = line(y);
            assert!(line.windows(2).all(|w| w[0].0 + 1 == w[1].0 && w[0].1 < w[1].1), "{y}");
        }
    }

    #[test]
    fn a_picture_dissolves_into_the_next() {
        let (mut fb, mut next) = (Framebuffer::new(ViewMode::Battle), Framebuffer::new(ViewMode::Battle));
        fb.clear(1);
        next.clear(2);
        dissolve(&mut fb, &next, 1, 2);
        let new = fb.pixels.iter().filter(|&&pixel| pixel == 2).count() * 100 / fb.pixels.len();
        assert!((45..55).contains(&new), "{new}");
    }

    #[test]
    fn ones_own_trap_is_drawn_on_the_ground_and_nobody_elses() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let atlas = SpriteAtlas::load_from_game_dir(&root.join("game")).expect("game data");
        let qgm = std::fs::read(root.join("game/SLOT0.QGM")).expect("read SLOT0.QGM");
        let board = StrategicBoard::from_saved_game(&SavedGame::parse(&qgm).unwrap()).unwrap();
        let unit = board.players[0].units.iter().find(|u| u.hp() > 0).expect("a unit");
        let (x, y) = (unit.x() as usize, unit.y() as usize);
        let at = (x + 1) * BOARD_DIM + y;
        let draw = |trap: u8| {
            let mut board = board.clone();
            board.traps.fill(0);
            board.traps[at] = trap;
            let mut fb = Framebuffer::new(ViewMode::Battle);
            let cam = (x as i32 - 2, y as i32 - 3);
            render_strategic_og_7x7(&mut fb, &board, Some(&atlas), cam.0, cam.1, 0, None, &[], false, &[], &[], false);
            fb.pixels
        };
        let bare = draw(0);
        assert_ne!(draw(16), bare, "one's own");
        assert_eq!(draw(32 | 16), bare, "the other side's");
    }

    /// The frame round a wide view is the original's, whatever the view takes in.
    #[test]
    fn the_frame_round_a_wide_view_does_not_change_with_the_zoom() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let atlas = SpriteAtlas::load_from_game_dir(&root.join("game")).expect("game data");
        let qgm = std::fs::read(root.join("game/SLOT0.QGM")).expect("read SLOT0.QGM");
        let board = StrategicBoard::from_saved_game(&SavedGame::parse(&qgm).unwrap()).unwrap();
        // A screen that is not a whole number of the original's.
        let on_screen = |tiles| {
            let (width, height) = Geometry { tiles }.frame();
            let mut ground = Framebuffer::new(ViewMode::Strategic { width, height });
            render_strategic_og_7x7(&mut ground, &board, Some(&atlas), 10, 10, 0, None, &[], false, &[], &[], false);
            let mut screen = Framebuffer::new(ViewMode::Strategic { width: 1100, height: 700 });
            compose_wide(&mut screen, &ground, &board, Some(&atlas), false, 10);
            screen.pixels
        };
        let (some, more) = (on_screen(11), on_screen(14));
        // The sky and the stone above the board, and the gargoyle at its side.
        let same = |x: usize, y: usize| some[y * 1100 + x] == more[y * 1100 + x];
        assert!((0..170).all(|y| (0..1100).all(|x| same(x, y))));
        assert!((0..700).all(|y| (0..40).all(|x| same(x, y))));
    }

    #[test]
    fn the_stamina_bar_says_which_attacks_can_be_had() {
        let unit = dl_sim::placement::new_unit(0, 0).unwrap();
        let mut c = Combatant::from_unit(&unit, 0, 0, 3);
        let [blue, violet, _] = ATTACK_COLOURS;
        let at = |c: &Combatant| stamina_columns(c, c.stamina * 73 / c.max_stamina);
        // A Wizard's bolt takes more than 4 and its freeze more than 15, of 30.
        c.stamina = 4;
        assert!(at(&c).iter().all(Option::is_none));
        c.stamina = 15;
        let bar = at(&c);
        assert_eq!((bar[9], bar[10], bar.len()), (Some(blue), None, 36));
        c.stamina = 30;
        let bar = at(&c);
        assert_eq!((bar[36], bar[37], bar.len()), (Some(violet), None, 73));
        c.act.stun = 1;
        assert!(at(&c).iter().all(Option::is_none));
    }

    #[test]
    fn strategic_and_battle_renderers_produce_non_empty_frames() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let qgm_bytes = std::fs::read(root.join("game/SLOT0.QGM")).expect("read SLOT0.QGM");
        let saved = SavedGame::parse(&qgm_bytes).expect("parse SLOT0.QGM");
        let board = StrategicBoard::from_saved_game(&saved).expect("board");

        let mut strat_fb = Framebuffer::new(ViewMode::Strategic {
            width: 960,
            height: 600,
        });
        let atlas = SpriteAtlas::load_from_game_dir(&root.join("game")).ok();
        render_strategic_board(&mut strat_fb, &board, atlas.as_ref(), 0, 0, 0, Some(0), &[(5, 5)]);
        assert!(strat_fb.pixels.iter().any(|&p| p != 0x00101218));

        let amp_bytes = std::fs::read(root.join("game/BUR00.AMP")).expect("read BUR00.AMP");
        let amp = ArenaObstacleMap::parse(&amp_bytes).expect("parse BUR00.AMP");
        let mk = |ct, x, y| Combatant {
            new_balance: false,
            tune: [None; 3],
            walk_start: None,
            loosed: Default::default(),
            char_type: ct,
            x,
            y,
            center_off_x: 12,
            center_off_y: 12,
            hp: 30,
            max_hp: 30,
            stamina: 20,
            max_stamina: 20,
            stamina_regen_delay: 0,
            strength: 5,
            speed: 4,
            facing: 1,
            is_illusion: false,
            zombie: false,
            act: Default::default(),
        };
        let mut battle_fb = Framebuffer::new(ViewMode::Battle);
        assert_eq!((battle_fb.width, battle_fb.height), (BATTLE_WIDTH, BATTLE_HEIGHT));
        render_battle_arena(&mut battle_fb, &amp, None, 4, &mk(3, 64, 96), &mk(0, 224, 96), 0, Window::WHOLE, [false; 2], true, None);
        assert!(battle_fb.pixels.iter().any(|&p| p == 0x003B7DDD));
        assert!(battle_fb.pixels.iter().any(|&p| p == 0x00D14444));
    }

    #[test]
    fn a_frame_twice_the_size_shows_the_whole_arena_at_full_size() {
        let amp = ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] };
        let unit = dl_sim::placement::new_unit(3, 3).unwrap();
        let fighter = Combatant::from_unit(&unit, 64, 96, 3);
        let draw = |mode| {
            let mut fb = Framebuffer::new(mode);
            render_battle_arena(&mut fb, &amp, None, 1, &fighter, &fighter, 0, Window::WHOLE, [false; 2], true, None);
            fb
        };
        let small = draw(ViewMode::Battle);
        let big = draw(ViewMode::Strategic { width: 640, height: 400 });
        // Every other pixel of the sharp one is what the small one shows.
        for y in 0..200 {
            for x in 0..320 {
                assert_eq!(big.pixels[2 * y * 640 + 2 * x], small.pixels[y * 320 + x], "{x},{y}");
            }
        }
    }

    #[test]
    fn portrait_damage_matches_og() {
        assert_eq!(portrait_damage_level(100, 100), 0);
        assert_eq!(portrait_damage_level(76, 100), 0);
        assert_eq!(portrait_damage_level(75, 100), 1);
        assert_eq!(portrait_damage_level(50, 100), 2);
        assert_eq!(portrait_damage_level(25, 100), 3);
        assert_eq!(portrait_damage_level(0, 0), 3);
    }

    #[test]
    fn slot0_unit_selection_and_reachable_work() {
        let game_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let bytes = std::fs::read(game_dir.join("SLOT0.QGM")).expect("read SLOT0.QGM");
        let sav = dl_assets::save::SavedGame::parse(&bytes).expect("parse SLOT0.QGM");
        let board = StrategicBoard::from_saved_game(&sav).expect("build board");
        let atlas = SpriteAtlas::load_from_game_dir(&game_dir).ok();
        let p0_units: Vec<(usize, u8, i16, i16)> = board.players[0]
            .units
            .iter()
            .enumerate()
            .filter(|(_, u)| u.max_hp() > 0 && u.hp() > 0)
            .map(|(s, u)| (s, u.char_type(), u.x(), u.y()))
            .collect();
        assert!(!p0_units.is_empty(), "P0 must have living units in SLOT0.QGM");

        let mut picked_ok = 0usize;
        let mut reachable_ok = 0usize;
        let mut tile_mismatch = 0usize;
        for &(slot, ct, ux, uy) in &p0_units {
            let occ = board.occupancy_at(ux as usize, uy as usize).unwrap_or(0);
            assert_eq!(occ, (slot + 1) as u16, "occupancy mismatch for slot {slot} at ({ux},{uy})");
            let cam_x = (ux as i32 - 3).max(0);
            let cam_y = (uy as i32 - 3).max(0);
            let dx = (ux as i32 - cam_x) as usize;
            let dy = (uy as i32 - cam_y) as usize;
            let ax = OG_UNIT_X[dy * 7 + dx];
            let ay = OG_UNIT_Y[0][dy];
            // Check picking at the unit anchor minus 6px (center of torso).
            let pick = og_3d_pick_unit_tile(Geometry::ORIGINAL, ax, ay - 6, &board, atlas.as_ref(), cam_x, cam_y);
            if pick == Some((ux as i32, uy as i32)) {
                picked_ok += 1;
            } else {
                // Try scanning around anchor to check if sprite is offset.
                let mut found = false;
                for oy_off in -24..=4 {
                    for ox_off in -12..=12 {
                        if og_3d_pick_unit_tile(Geometry::ORIGINAL, ax + ox_off, ay + oy_off, &board, atlas.as_ref(), cam_x, cam_y)
                            == Some((ux as i32, uy as i32))
                        {
                            found = true;
                            break;
                        }
                    }
                    if found {
                        break;
                    }
                }
                if found {
                    picked_ok += 1;
                } else {
                    eprintln!("MISS pick slot={slot} ct={ct} ({ux},{uy}) ax={ax} ay={ay} got={pick:?}");
                }
            }
            if let Some((tdx, tdy)) = og_3d_tile_at_with_mask(ax, ay, atlas.as_ref().and_then(|a| a.tilenum_gif.as_ref())) {
                if (tdx, tdy) != (dx as i32, dy as i32) {
                    tile_mismatch += 1;
                    eprintln!("TILE MISMATCH slot={slot} ({ux},{uy}) expected=({dx},{dy}) got=({tdx},{tdy}) at ({ax},{ay})");
                }
            }
            let moves = dl_sim::turn::compute_unit_turn_moves(&board.players[0].units[slot]);
            let reach = dl_sim::movement::reachable_tiles(&board, 0, ct, ux, uy, moves);
            if !reach.is_empty() {
                reachable_ok += 1;
            }
        }
        eprintln!(
            "SLOT0 P0 total={} picked_ok={} reachable_ok={} tile_mismatch={} first_unit={:?}",
            p0_units.len(),
            picked_ok,
            reachable_ok,
            tile_mismatch,
            p0_units[0]
        );
        assert!(picked_ok == p0_units.len(), "picked {picked_ok}/{} P0 units", p0_units.len());
        assert!(reachable_ok > 0, "expected at least one P0 unit with reachable tiles");
    }

    #[test]
    fn a_button_of_the_lock_goes_down_where_it_is() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let atlas = SpriteAtlas::load_from_game_dir(&dir).unwrap();
        // Or another test may load it between two pictures.
        crate::font::init_og_font(&dir);
        let puzzle = dl_sim::traps::TrapDecryptPuzzle::new(dl_sim::traps::TrapType::Fire, 5);
        let picture = |held| {
            let mut fb = Framebuffer::new(ViewMode::Battle);
            render_trap_lock(&mut fb, &atlas, &puzzle, held);
            fb.pixels
        };
        let up = picture(None);
        for held in (0..6).map(LockInput::Symbol).chain([LockInput::Auto]) {
            let down = picture(Some(held));
            let changed: Vec<usize> = (0..up.len()).filter(|&i| up[i] != down[i]).collect();
            assert!(changed.len() > 50, "{held:?}");
            for i in changed {
                // Some pictures reach a pixel beyond what can be clicked, as in the original.
                let (x, y) = ((i % 320) as i32, (i / 320) as i32);
                let near = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy)));
                let mut hits = near.map(|(x, y)| crate::og_ui::hit_test_trap_lock(x, y));
                assert!(hits.any(|hit| hit == Some(held)), "{held:?} {x},{y}");
            }
            if let Ok(dir) = std::env::var("SHOW_DIR") {
                let mut out = b"P6 320 200 255\n".to_vec();
                down.iter().for_each(|pixel| out.extend(&pixel.to_be_bytes()[1..]));
                std::fs::write(std::path::Path::new(&dir).join(format!("lock-{held:?}.ppm")), out).unwrap();
            }
        }
    }
}

/// Selects OG portrait damage frame (`0..=3`) by HP percentage (`>75 / >50 / >25 / <=25`)
/// (`combat_update_portrait_damage` `0x23424`).
pub fn portrait_damage_level(hp: i32, max_hp: i32) -> usize {
    let pct = if max_hp > 0 {
        100 * hp.max(0) / max_hp
    } else {
        0
    };
    if pct > 75 {
        0
    } else if pct > 50 {
        1
    } else if pct > 25 {
        2
    } else {
        3
    }
}

/// Draws fighter portrait (`42x26`) with damage indicator border at `(4, 171)` / `(274, 171)`
/// in the `320x200` `ACTBOT.GIF` HUD (`combat_draw_portrait` `0x234A4`).
pub fn draw_battle_portrait(
    fb: &mut Framebuffer,
    player_idx: usize,
    damage_level: usize,
    atlas: Option<&SpriteAtlas>,
    char_type: usize,
    zombie: bool,
) {
    let x = if player_idx == 0 { 4 } else { 274 };
    let y = 171;
    let pw = 42usize;
    let ph = 26usize;
    // Prefer native 42x26 OG battle portrait frames (`*FCL`/`*FCR`/`*FCZR.DMP`, `combat_draw_portrait` `0x234A4`).
    let drew_native = if let Some(a) = atlas {
        let ct = char_type as u8;
        let (living, dead) = if player_idx == 0 {
            (&a.battle_portraits_left, &a.battle_portraits_left_z)
        } else {
            (&a.battle_portraits_right, &a.battle_portraits_right_z)
        };
        let frames = if zombie { dead.get(&ct).or_else(|| living.get(&ct)) } else { living.get(&ct) };
        if let Some(list) = frames {
            if let Some(sp) = list.get(damage_level.min(list.len().saturating_sub(1))) {
                fb.blit_indexed(x, y, sp.width, sp.height, &sp.pixels, &a.battle_palette);
                true
            } else {
                false
            }
        } else {
            false
        }
    } else {
        false
    };
    if drew_native {
        return;
    }
    let still = atlas.and_then(|a| {
        if zombie {
            a.unit_stilz
                .get(char_type)
                .and_then(|o| o.as_ref())
                .or_else(|| a.unit_stills.get(char_type).and_then(|o| o.as_ref()))
        } else {
            a.unit_stills.get(char_type).and_then(|o| o.as_ref())
        }
    });
    if let Some(gif) = still {
        let gw = gif.width as usize;
        let gh = gif.height as usize;
        // Crop upper portrait area of the full STILLxx.GIF and scale down into 42x26.
        let crop_h = (gh * 65 / 100).max(1);
        for dy in 0..ph {
            let sy = (dy * crop_h) / ph;
            if sy >= gh || (y as usize) + dy >= fb.height {
                continue;
            }
            for dx in 0..pw {
                let sx = (dx * gw) / pw;
                if sx >= gw || (x as usize) + dx >= fb.width {
                    continue;
                }
                let pidx = gif.pixels[sy * gw + sx] as usize;
                let [r, g, b] = gif.palette[pidx];
                // Subtle red tint as damage increases.
                let (rr, gg, bb) = match damage_level {
                    0 => (r, g, b),
                    1 => (r.saturating_add(25), g, b),
                    2 => (r.saturating_add(55), g.saturating_sub(20), b.saturating_sub(20)),
                    _ => (r.saturating_add(90), g.saturating_sub(45), b.saturating_sub(45)),
                };
                fb.pixels[((y as usize) + dy) * fb.width + ((x as usize) + dx)] =
                    ((rr as u32) << 16) | ((gg as u32) << 8) | (bb as u32);
            }
        }
    }
    let color = match damage_level {
        0 => 0x0044CC55,
        1 => 0x00CCBB33,
        2 => 0x00DD7722,
        _ => 0x00CC2222,
    };
    fb.stroke_rect(x, y, pw as i32, ph as i32, color);
}
