//! OG strategic board viewport, multi-turn pathing, promotion/demotion, rings,
//! and board query helpers (`0x14190`..`0x50E2C`).

use std::collections::{HashMap, VecDeque};

use crate::board::{StrategicBoard, BOARD_CELLS, BOARD_DIM};
use crate::movement::{remove_unit, step_cost, terrain_class};
use crate::templates::CHAR_TEMPLATES;
use crate::unit::Unit;

/// Strategic board viewport & UI state (`0x14190`, `0x338DC`..`0x3BED4`, `0x438C0`).
#[derive(Debug, Clone, Default)]
pub struct BoardViewport {
    pub cam_x: i32,
    pub cam_y: i32,
    pub prev_cam_x: i32,
    pub prev_cam_y: i32,
    pub is_2d_mode: bool,
    pub grid_flag: bool,
    pub dirty: bool,
    pub board_w: i32,
    pub board_h: i32,
    /// Tiles along each side of the 3D view: 7 in the original.
    pub span: i32,
    pub origin_2d_x: u8,
    pub origin_2d_y: u8,
    pub place_min_y: u8,
    pub place_max_y: u8,
}

impl BoardViewport {
    pub fn new(board_w: i32, board_h: i32) -> Self {
        let mut vp = Self {
            board_w,
            board_h,
            span: 7,
            ..Self::default()
        };
        vp.calc_bounds_and_2d_origin();
        vp
    }

    /// Sets `dirty` flag (`board_set_dirty_flag` `0x14190`).
    pub fn set_dirty(&mut self, dirty: bool) {
        self.dirty = dirty;
    }

    /// Computes placement bounds & 2D viewport centering (`board_calc_bounds_and_2d_origin` `0x438C0`).
    pub fn calc_bounds_and_2d_origin(&mut self) {
        let h = self.board_h.max(0);
        let w = self.board_w.max(0);
        self.place_min_y = (h >> 2) as u8;
        self.place_max_y = (h - (self.place_min_y as i32 + 1)).max(0) as u8;
        self.origin_2d_x = if w >= 29 { 0 } else { (11 * ((29 - w) >> 1)) as u8 };
        self.origin_2d_y = if h >= 21 { 0 } else { (7 * ((21 - h) >> 1)) as u8 };
    }

    /// Clamps `(cam_x, cam_y)` to `[0..W-29, 0..H-21]` in 2D or `[0..W-7, 0..H-7]` in 3D (`viewport_clamp` `0x338DC`).
    pub fn clamp(&mut self) {
        self.cam_x = self.cam_x.max(0);
        self.cam_y = self.cam_y.max(0);
        if self.is_2d_mode {
            let max_x = (self.board_w - 29).max(0);
            let max_y = (self.board_h - 21).max(0);
            self.cam_x = self.cam_x.min(max_x);
            self.cam_y = self.cam_y.min(max_y);
        } else {
            let max_x = (self.board_w - self.span).max(0);
            let max_y = (self.board_h - self.span).max(0);
            self.cam_x = self.cam_x.min(max_x);
            self.cam_y = self.cam_y.min(max_y);
        }
    }

    /// Scrolls `(cam_x, cam_y)` by `+/-1` when cursor touches `320x200` edges (`viewport_edge_scroll` `0x33AF4`).
    pub fn edge_scroll(&mut self, mouse_x: i32, mouse_y: i32) {
        if self.cam_x == self.prev_cam_x {
            if mouse_x > 318 {
                self.cam_x += 1;
            } else if mouse_x < 1 {
                self.cam_x -= 1;
            }
        }
        if self.cam_y == self.prev_cam_y {
            if mouse_y > 198 {
                self.cam_y += 1;
            } else if mouse_y < 2 {
                self.cam_y -= 1;
            }
        }
    }

    /// Clamps viewport and returns `true` if moved since last sync (`viewport_sync_and_redraw` `0x33B60`).
    pub fn sync_and_redraw(&mut self) -> bool {
        self.clamp();
        let moved = self.cam_x != self.prev_cam_x || self.cam_y != self.prev_cam_y;
        self.prev_cam_x = self.cam_x;
        self.prev_cam_y = self.cam_y;
        moved
    }

    /// Applies map hotkeys (`arrow pan`, `toggle_2d_3d`, `grid_flag`) (`board_handle_map_hotkeys` `0x362D8`).
    pub fn handle_map_hotkeys(
        &mut self,
        dx: i32,
        dy: i32,
        toggle_2d: bool,
        toggle_grid: bool,
    ) {
        self.cam_x += dx;
        self.cam_y += dy;
        if toggle_2d {
            self.is_2d_mode = !self.is_2d_mode;
        } else if toggle_grid {
            self.grid_flag = !self.grid_flag;
        }
    }

    /// Centers viewport on unit `(ux - 3, uy - 3)` and clamps (`board_center_on_unit_and_render` `0x29D08`).
    pub fn center_on_unit(&mut self, ux: i32, uy: i32) {
        self.cam_x = ux - self.span / 2;
        self.cam_y = uy - self.span / 2;
        self.clamp();
    }

    /// Recenters viewport around midpoint of `(x1, y1)` and `(x2, y2)` if outside `7x7` (`viewport_center_on_pair` `0x38154`).
    pub fn center_on_pair(&mut self, x1: i32, y1: i32, x2: i32, y2: i32) -> bool {
        let mut changed = false;
        let (last, half) = (self.span - 1, self.span / 2);
        if x1 < self.cam_x || x1 > self.cam_x + last || x2 < self.cam_x || x2 > self.cam_x + last {
            self.cam_x = x1.min(x2) + (x1 - x2).abs() / 2 - half;
            changed = true;
        }
        if y1 < self.cam_y || y1 > self.cam_y + last || y2 < self.cam_y || y2 > self.cam_y + last {
            self.cam_y = y1.min(y2) + (y1 - y2).abs() / 2 - half;
            changed = true;
        }
        if changed {
            self.clamp();
        }
        changed
    }

    /// Recenters viewport around bounding box of `path` if outside `7x7` (`viewport_center_on_path` `0x3823C`).
    pub fn center_on_path(&mut self, path: &[(i16, i16)]) -> bool {
        if path.is_empty() {
            return false;
        }
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (101i32, 0i32, 101i32, 0i32);
        for &(px, py) in path {
            min_x = min_x.min(px as i32);
            max_x = max_x.max(px as i32);
            min_y = min_y.min(py as i32);
            max_y = max_y.max(py as i32);
        }
        let mut changed = false;
        if min_x < self.cam_x || max_x >= self.cam_x + self.span {
            self.cam_x = min_x - (self.span - (max_x - min_x)) / 2;
            changed = true;
        }
        if min_y < self.cam_y || max_y >= self.cam_y + self.span {
            self.cam_y = min_y - (self.span - (max_y - min_y)) / 2;
            changed = true;
        }
        if changed {
            self.clamp();
        }
        changed
    }

    /// Generates smooth scroll step coordinates toward `(tx - 3, ty - 3)` (`viewport_smooth_scroll_to` `0x3AED4`).
    pub fn smooth_scroll_steps(&mut self, tx: i32, ty: i32) -> Vec<(i32, i32)> {
        let mut steps = Vec::new();
        let dx = self.cam_x + 3 - tx;
        let dy = self.cam_y + 3 - ty;
        let count = dx.abs().max(dy.abs());
        for _ in 0..count {
            if self.cam_x + 3 != tx {
                self.cam_x -= if dx >= 0 { 1 } else { -1 };
            }
            if self.cam_y + 3 != ty {
                self.cam_y -= if dy >= 0 { 1 } else { -1 };
            }
            steps.push((self.cam_x, self.cam_y));
        }
        steps
    }

    /// Converts 2D/3D screen click to board `(x, y)` (`board_wait_click_to_tile` `0x33550` / `0x337A8`).
    pub fn click_to_tile(&self, click_x: i32, click_y: i32, iso_tile_id: Option<u8>) -> Option<(i16, i16)> {
        let (tx, ty) = if self.is_2d_mode {
            if click_y <= 53 {
                return None;
            }
            let cx = click_x.min(318);
            let x = self.cam_x + (cx - self.origin_2d_x as i32) / 11;
            let y = self.cam_y + (click_y - self.origin_2d_y as i32 - 53) / 7;
            (x, y)
        } else {
            let id = iso_tile_id?;
            if id == 0 || id > 49 {
                return None;
            }
            let v = (id - 1) as i32;
            (self.cam_x + v % 7, self.cam_y + v / 7)
        };
        if tx < 3 || tx > self.board_w - 4 || ty < 3 || ty > self.board_h - 4 {
            None
        } else {
            Some((tx as i16, ty as i16))
        }
    }

    /// Maps screen tile pixel ID `(1..=49)` to visibility byte (`board_is_screen_tile_visible` `0x1CBBC`).
    pub fn is_screen_tile_visible(&self, vis: &[u8], tile_id: u8) -> u8 {
        if tile_id == 0 {
            return 0;
        }
        let v = (tile_id - 1) as i32;
        let bx = self.cam_x + v % 7;
        let by = self.cam_y + v / 7;
        if bx < 0 || by < 0 || bx >= BOARD_DIM as i32 || by >= BOARD_DIM as i32 {
            return 0;
        }
        vis[(bx as usize) * BOARD_DIM + (by as usize)]
    }

    /// Background GIF filename for `grid_flag` (`board_reload_background_gif` `0x3BE48`).
    pub fn background_gif_name(&self) -> &'static str {
        if self.grid_flag { "BCKGRID2.GIF" } else { "BKGRND2.GIF" }
    }

    /// Void transition wipe Y steps (`board_enter_void_transition` `0x2447C` / `exit` `0x24560`).
    pub fn void_transition_steps(entering: bool) -> Vec<i32> {
        if entering {
            (0..200).step_by(16).collect()
        } else {
            let mut v = Vec::new();
            let mut y = 199i32;
            while y >= 0 {
                v.push(y);
                y -= 16;
            }
            v
        }
    }
}

/// 4-way path tree node (`word_DCBF4`, `path_free_tree` `0x34514` / `path_collect_reachable_tiles` `0x345A4`).
#[derive(Debug, Clone, Default)]
pub struct QuadPathNode {
    pub x: i16,
    pub y: i16,
    pub children: [Option<Box<QuadPathNode>>; 4],
}

impl QuadPathNode {
    /// Recursively frees 4-way child links (`path_free_tree` `0x34514`).
    pub fn free_tree(node: &mut Option<Box<Self>>) -> usize {
        let Some(mut n) = node.take() else {
            return 0;
        };
        let mut count = 1;
        for c in &mut n.children {
            count += Self::free_tree(c);
        }
        count
    }

    /// Collects all visited `(x, y)` coordinates (`path_collect_reachable_tiles` `0x345A4`).
    pub fn collect_reachable(&self, out: &mut Vec<(i16, i16)>) {
        out.push((self.x, self.y));
        for c in self.children.iter().flatten() {
            c.collect_reachable(out);
        }
    }
}

/// Shortest-path BFS/A* from `(sx, sy)` to `(tx, ty)` (`path_find_shortest` `0x34178` / `path_find_and_reconstruct` `0x342FC`).
pub fn find_shortest_path(
    board: &StrategicBoard,
    char_type: u8,
    sx: i16,
    sy: i16,
    tx: i16,
    ty: i16,
) -> Option<(Vec<(i16, i16)>, u16)> {
    let mut dist: HashMap<(i16, i16), u16> = HashMap::new();
    let mut parent: HashMap<(i16, i16), (i16, i16)> = HashMap::new();
    let mut q = VecDeque::new();
    dist.insert((sx, sy), 0);
    q.push_back((sx, sy));
    while let Some((x, y)) = q.pop_front() {
        if x == tx && y == ty {
            let mut path = Vec::new();
            let mut cur = (tx, ty);
            while cur != (sx, sy) {
                path.push(cur);
                cur = parent[&cur];
            }
            path.reverse();
            return Some((path, dist[&(tx, ty)]));
        }
        let d = dist[&(x, y)];
        for (dx, dy) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
            let nx = x + dx;
            let ny = y + dy;
            if nx < 3 || ny < 3 || nx >= board.width as i16 - 3 || ny >= board.height as i16 - 3 {
                continue;
            }
            let tid = board.terrain_at(nx as usize, ny as usize).unwrap_or(0);
            let sc = step_cost(char_type, tid);
            if sc >= 1000 {
                continue;
            }
            let nd = d.saturating_add(sc);
            if nd < *dist.get(&(nx, ny)).unwrap_or(&u16::MAX) {
                dist.insert((nx, ny), nd);
                parent.insert((nx, ny), (x, y));
                q.push_back((nx, ny));
            }
        }
    }
    None
}

/// Builds `100x100` reachability mask from tile list (`board_build_reach_mask` `0x34118`).
pub fn build_reach_mask(tiles: &[(i16, i16)]) -> Vec<u8> {
    let mut mask = vec![0u8; BOARD_CELLS];
    for &(x, y) in tiles {
        if x >= 0 && y >= 0 && (x as usize) < BOARD_DIM && (y as usize) < BOARD_DIM {
            mask[(x as usize) * BOARD_DIM + (y as usize)] = 1;
        }
    }
    mask
}

/// Checks if any step along `path` is visible in `vis` (`board_check_path_fog_visibility` `0x3D138`).
pub fn check_path_fog_visibility(vis: &[u8], path: &[(i16, i16)], char_type: u8) -> bool {
    path.iter().any(|&(x, y)| {
        if x < 0 || y < 0 || (x as usize) >= BOARD_DIM || (y as usize) >= BOARD_DIM {
            return false;
        }
        let v = vis[(x as usize) * BOARD_DIM + (y as usize)];
        v != 0 && (char_type != 5 || (v & 0x08) != 0)
    })
}

/// Zeroes unit slot (`units_clear_slot` `0x2C610`).
pub fn clear_unit_slot(unit: &mut Unit) {
    unit.raw.fill(0);
}

/// Promotes unit to Templar/Orbkeeper (`unit_promote_to_templar` `0x36AF8`):
/// restores base stats, refunds its rings to `ring_pool`, then applies the Orb Holder bonus.
pub fn promote_to_templar(unit: &mut Unit, ring_pool: &mut [u16; 6]) {
    // The original takes strength from the current form and the rest from the original type.
    if let (Some(current), Some(shown)) = (
        CHAR_TEMPLATES.get(unit.char_type() as usize),
        CHAR_TEMPLATES.get(unit.true_type() as usize),
    ) {
        unit.raw[0x05] = shown.max_life_force;
        unit.raw[0x06] = shown.max_life_force;
        unit.raw[0x07] = shown.revitalization as u8;
        unit.raw[0x0A] = shown.stamina_regen_delay;
        unit.raw[0x0B] = current.strength;
        unit.raw[0x0C] = 0;
        unit.raw[0x10] = shown.move_points;
    }
    for (r, pooled) in ring_pool.iter_mut().enumerate() {
        *pooled = pooled.saturating_add(unit.raw[RINGS + r] as u16);
        unit.raw[RINGS + r] = 0;
    }
    orb_holder_bonus(unit);
}

/// What holding the Orb adds to a unit's stats.
pub fn orb_holder_bonus(unit: &mut Unit) {
    unit.raw[0x0B] = unit.raw[0x0B].saturating_add(2); // strength
    unit.raw[0x0C] = unit.raw[0x0C].saturating_add(2); // protection
    if unit.raw[0x0A] > 5 {
        unit.raw[0x0A] -= 5; // faster stamina recovery
    }
}

/// Demotes unit from Templar (`unit_demote_from_templar` `0x36C68`).
pub fn demote_from_templar(unit: &mut Unit) {
    if let Some(tmpl) = CHAR_TEMPLATES.get(unit.true_type() as usize) {
        unit.raw[0x07] = tmpl.revitalization as u8;
        unit.raw[0x0A] = tmpl.stamina_regen_delay;
        unit.raw[0x0B] = tmpl.strength;
    }
    unit.raw[0x0C] = 0;
}

/// First of the six per-unit ring counts.
const RINGS: usize = 0x16;

/// Equips ring `0..=5` onto unit (`unit_equip_ring` `0x3A358`), rejecting Orbkeeper and >5 rings total.
pub fn equip_ring(unit: &mut Unit, unit_id: u16, orb_id: u16, ring_type: usize) -> bool {
    if unit_id == orb_id || ring_type >= 6 {
        return false;
    }
    let total_rings: u16 = unit.rings().iter().map(|&r| r as u16).sum();
    if total_rings >= 5 {
        return false;
    }
    match ring_type {
        // Movement
        0 => {
            if unit.raw[0x10] >= 6 {
                return false;
            }
            unit.raw[0x10] += 1;
            unit.raw[RINGS] += 1;
            true
        }
        // Strength
        1 => {
            if unit.raw[0x0B] >= 10 {
                return false;
            }
            unit.raw[0x0B] += 1;
            unit.raw[RINGS + 1] += 1;
            true
        }
        // Stamina recovery (a shorter delay)
        2 => {
            if unit.raw[0x0A] <= 5 {
                return false;
            }
            unit.raw[0x0A] -= 5;
            unit.raw[RINGS + 2] += 1;
            true
        }
        // Protection
        3 => {
            if unit.raw[0x0C] >= 10 {
                return false;
            }
            unit.raw[0x0C] += 1;
            unit.raw[RINGS + 3] += 1;
            true
        }
        // Revitalization (signed: the Vampire's is negative)
        4 => {
            if unit.revitalization() >= 10 {
                return false;
            }
            unit.set_revitalization(unit.revitalization() + 1);
            unit.raw[RINGS + 4] += 1;
            true
        }
        5 => {
            if unit.raw[RINGS + 5] != 0 {
                return false;
            }
            unit.raw[RINGS + 5] = 1;
            let cur_max = unit.max_hp();
            let new_max = if cur_max >= 171 { 255 } else { cur_max + cur_max / 2 };
            unit.set_max_hp(new_max);
            let ct = unit.char_type();
            if ct == 12 {
                unit.set_hp(new_max / 2);
            } else if ct == 13 {
                unit.set_hp(37);
            } else {
                unit.set_hp(new_max);
            }
            true
        }
        _ => false,
    }
}

/// Checks other alive unimpaired units; sets solo bonus `-5` if alone (`unit_check_invisibility_or_solo` `0x3BDB4`).
pub fn check_invisibility_or_solo(board: &mut StrategicBoard, player: usize, slot: usize) {
    let others = board.players[player]
        .units
        .iter()
        .enumerate()
        .filter(|&(i, u)| i != slot && u.hp() > 0 && !u.is_frozen() && !u.is_insane())
        .count();
    if let Some(u) = board.players[player].units.get_mut(slot) {
        if others == 0 {
            u.raw[7] = (-5i8) as u8;
        } else if let Some(tmpl) = CHAR_TEMPLATES.get(u.char_type() as usize) {
            u.raw[7] = tmpl.revitalization as u8;
        }
    }
}

/// Which of the six kinds of arena a fight on `(x, y)` is in (`board_check_aura_or_terrain`
/// `0x38DFC`): the forest if a tree or a rock stands next to the square or on it, else by the ground.
/// Burnt stumps, numbered from 101, do not count.
pub fn check_aura_or_terrain(board: &StrategicBoard, x: i16, y: i16) -> u8 {
    let beside = |&(ox, oy, kind): &(u16, u16, u8)| (ox as i16 - x).abs() <= 1 && (oy as i16 - y).abs() <= 1 && kind < 101;
    if board.neutral_objects.iter().any(beside) {
        return 5;
    }
    terrain_class(board.terrain_at(x as usize, y as usize).unwrap_or(0)).saturating_sub(1)
}

/// Returns unit ID at `(x, y)` (`board_get_unit_id_at` `0x3C240`).
pub fn get_unit_id_at(board: &StrategicBoard, x: usize, y: usize) -> Option<u16> {
    let occ = board.occupancy_at(x, y)?;
    if occ == 0 { None } else { Some(occ) }
}

/// Returns `true` if unit at `(x, y)` is flying/phasing type `5, 9, 10, 12, 13` (`board_is_flying_or_mobile_unit_at` `0x3C3D8`).
pub fn is_flying_or_mobile_unit_at(board: &StrategicBoard, x: usize, y: usize) -> bool {
    board
        .unit_at(x, y)
        .map(|u| matches!(u.char_type(), 5 | 9 | 10 | 12 | 13))
        .unwrap_or(false)
}

/// Scans `[-6..=6, -6..=6]` for petrified enemy units (`raw[21] == 1`) and removes them (`board_area_banish_or_kill_petrified` `0x50E2C`).
pub fn area_banish_or_kill_petrified(board: &mut StrategicBoard, cx: i16, cy: i16, caster_player: usize) -> usize {
    let enemy = 1 - caster_player.min(1);
    let mut killed = Vec::new();
    for x in (cx - 6).max(3)..=(cx + 6).min(board.width as i16 - 4) {
        for y in (cy - 6).max(3)..=(cy + 6).min(board.height as i16 - 4) {
            let occ = board.occupancy_at(x as usize, y as usize).unwrap_or(0);
            let is_enemy = if enemy == 0 { (1..=100).contains(&occ) } else { (101..=200).contains(&occ) };
            if is_enemy {
                if let Some(u) = board.unit_at(x as usize, y as usize) {
                    if u.raw[21] == 1 {
                        killed.push(occ);
                    }
                }
            }
        }
    }
    let count = killed.len();
    for uid in killed {
        remove_unit(board, uid);
    }
    count
}

/// Sets visibility bit `0x02` on both players' fog grids for special tiles with `0 < occ < 200`
/// (`board_reveal_special_tiles_for_both_players` `0x3C8B0`).
pub fn reveal_special_tiles_for_both_players(
    board: &StrategicBoard,
    vis_p0: &mut [u8],
    vis_p1: &mut [u8],
    coords: &[(u8, u8)],
) {
    for &(y, x) in coords {
        let occ = board.occupancy_at(x as usize, y as usize).unwrap_or(0);
        if occ > 0 && occ < 200 {
            let idx = (x as usize) * BOARD_DIM + (y as usize);
            if idx < vis_p0.len() {
                vis_p0[idx] |= 0x02;
            }
            if idx < vis_p1.len() {
                vis_p1[idx] |= 0x02;
            }
        }
    }
}

/// Returns `true` if any unit within `[-6..=+6]` of `(y, x)` lacks bit `0x02` and is not a Phantom/wall
/// (`board_has_non_wall_unit_in_radius6` `0x3C92C`).
pub fn has_non_wall_unit_in_radius6(
    board: &StrategicBoard,
    vis: &[u8],
    y: i16,
    x: i16,
) -> bool {
    let x0 = (x - 6).max(3);
    let y0 = (y - 6).max(3);
    let x1 = (x + 6).min(board.width as i16 - 4);
    let y1 = (y + 6).min(board.height as i16 - 4);
    for cy in y0..=y1 {
        for cx in x0..=x1 {
            let occ = board.occupancy_at(cx as usize, cy as usize).unwrap_or(0);
            if occ == 0 {
                continue;
            }
            let idx = (cx as usize) * BOARD_DIM + (cy as usize);
            if vis.get(idx).copied().unwrap_or(0) & 0x02 != 0 {
                continue;
            }
            let (owner, slot) = if occ <= 100 {
                (0usize, (occ - 1) as usize)
            } else {
                (1usize, (occ - 101) as usize)
            };
            if let Some(u) = board.players.get(owner).and_then(|p| p.units.get(slot)) {
                let ct = u.char_type();
                if ct != 5 && !(95..=106).contains(&ct) {
                    return true;
                }
            }
        }
    }
    false
}

/// Wraps the 4-bit board animation frame counter (`board_advance_anim_frame_counter` `0x513A8`).
pub fn advance_anim_frame_counter(counter: &mut u8) {
    *counter = counter.wrapping_add(1) & 0x0F;
}

/// Counts living active units owned by `player` (`count_illusionists @ 0x50FE0`).
pub fn count_active_units_for_player(board: &StrategicBoard, player: usize) -> usize {
    board
        .players
        .get(player)
        .map(|p| {
            p.units
                .iter()
                .take(100)
                .filter(|u| u.max_hp() > 0 && u.hp() > 0)
                .count()
        })
        .unwrap_or(0)
}

/// Checks distance from enemies to either player's Orb Keeper
/// (`board_check_orb_keepers_near_enemy @ 0x51B60`):
/// - `0` if any enemy is within `6` tiles (Chebyshev) of either Orb Keeper
/// - `1` if within `13` tiles
/// - `2` otherwise
pub fn orb_keepers_enemy_proximity(board: &StrategicBoard) -> u8 {
    let mut min_dist = i32::MAX;
    for owner in 0..2usize {
        let orb_id = board.orb_alive[owner];
        if orb_id == 0 {
            continue;
        }
        let base = if owner == 0 { 1u16 } else { 101u16 };
        let Some(orb_slot) = orb_id.checked_sub(base).map(|s| s as usize) else {
            continue;
        };
        let Some(orb) = board.players[owner].units.get(orb_slot) else {
            continue;
        };
        if orb.max_hp() == 0 || orb.hp() == 0 {
            continue;
        }
        let (ox, oy) = (orb.x() as i32, orb.y() as i32);
        for eu in board.players[1 - owner].units.iter().take(100) {
            if eu.max_hp() == 0 || eu.hp() == 0 {
                continue;
            }
            let d = (eu.x() as i32 - ox).abs().max((eu.y() as i32 - oy).abs());
            if d < min_dist {
                min_dist = d;
            }
        }
    }
    if min_dist <= 6 {
        0
    } else if min_dist <= 13 {
        1
    } else {
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::PlayerUnits;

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
    fn a_tree_beside_the_square_makes_a_forest_of_it_and_an_army_does_not() {
        let map = dl_assets::map::StrategicMap { width: 20, height: 20, terrain: vec![4; 10_000], objects: vec![dl_assets::map::MapObject { obj_type: 1, x: 5, y: 5 }] };
        let mut board = StrategicBoard::from_map(&map).unwrap();
        assert_eq!(board.neutral_objects, [(5, 5, 90)]);
        let ground = terrain_class(4) - 1;
        assert_eq!([check_aura_or_terrain(&board, 6, 6), check_aura_or_terrain(&board, 7, 5)], [5, ground]);
        board.occupancy[10 * 100 + 10] = 101;
        assert_eq!(check_aura_or_terrain(&board, 10, 10), ground, "a unit of the second player");
        board.neutral_objects[0].2 = 101;
        assert_eq!(check_aura_or_terrain(&board, 5, 5), ground, "a stump");
    }

    #[test]
    fn viewport_pathing_rings_and_queries_match_og() {
        let mut vp = BoardViewport::new(30, 30);
        assert_eq!(vp.place_min_y, 7);
        assert_eq!(vp.place_max_y, 22);
        vp.center_on_unit(10, 10);
        assert_eq!((vp.cam_x, vp.cam_y), (7, 7));
        assert!(vp.center_on_pair(2, 2, 20, 20));
        assert!(!vp.smooth_scroll_steps(15, 15).is_empty());
        assert_eq!(vp.click_to_tile(10, 10, Some(1)), Some((vp.cam_x as i16, vp.cam_y as i16)));

        let mut board = test_board();
        let (path, cost) = find_shortest_path(&board, 3, 5, 5, 8, 5).expect("path found");
        assert_eq!(path.len(), 3);
        assert!(cost >= 3);

        board.players[0].units[1].raw[0] = 5;
        board.players[0].units[1].set_hp(20);
        board.players[0].units[1].set_max_hp(20);
        board.players[0].units[1].set_x(5);
        board.players[0].units[1].set_y(5);
        board.occupancy[5 * BOARD_DIM + 5] = 2;
        assert!(is_flying_or_mobile_unit_at(&board, 5, 5));

        let mut u = board.players[0].units[1].clone();
        assert!(equip_ring(&mut u, 2, 1, 5));
        assert_eq!(u.max_hp(), 30);
        assert!(!equip_ring(&mut u, 1, 1, 0));

        // A protection ring must not make the unit a zombie.
        let mut p = Unit { raw: [0; crate::unit::UNIT_SIZE] };
        assert!(equip_ring(&mut p, 2, 1, 3));
        assert_eq!((p.raw[0x0C], p.raw[0x19], p.is_zombie()), (1, 1, false));

        let mut pool = [0u16; 6];
        promote_to_templar(&mut u, &mut pool);
        assert_eq!(pool[5], 1);
        demote_from_templar(&mut u);

        board.players[1].units[0].raw[21] = 1;
        board.players[1].units[0].set_hp(10);
        board.players[1].units[0].set_max_hp(10);
        board.players[1].units[0].set_x(7);
        board.players[1].units[0].set_y(7);
        board.occupancy[7 * BOARD_DIM + 7] = 101;
        assert_eq!(area_banish_or_kill_petrified(&mut board, 5, 5, 0), 1);

        let mut vis0 = vec![0u8; BOARD_CELLS];
        let mut vis1 = vec![0u8; BOARD_CELLS];
        reveal_special_tiles_for_both_players(&board, &mut vis0, &mut vis1, &[(5, 5)]);
        assert_eq!(vis0[5 * BOARD_DIM + 5] & 0x02, 0x02);
        assert_eq!(vis1[5 * BOARD_DIM + 5] & 0x02, 0x02);
        assert!(!has_non_wall_unit_in_radius6(&board, &vis0, 5, 5));
        let mut fc = 15u8;
        advance_anim_frame_counter(&mut fc);
        assert_eq!(fc, 0);

        assert_eq!(count_active_units_for_player(&board, 0), 1);
        assert_eq!(orb_keepers_enemy_proximity(&board), 2);
    }
}
