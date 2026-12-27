//! OG AI army purchase & pre-game deployment helpers (`0x2B7DC`..`0x2C528`).
//!
//! Ported byte-for-byte from `DL.EXE` tables:
//! - `byte_9850F` (`[75, 15, 10]`): base category budget percentages (`ai_roll_category_budgets @ 0x2B7DC`)
//! - `byte_9852F` (`16B`): deployment priority order (`ai_pop_next_unit_to_deploy @ 0x2C388`)
//! - `dword_25FFC` (`16` entries): node-guard deploy priority (`ai_pick_highest_priority_unit_to_deploy @ 0x2BCA8`)
//! - `dword_2603C` (`16` entries): Templar-eligible unit mask (`ai_select_templar @ 0x2C000`)
//! - `dword_2607C` (`16` entries): Templar-escort priority (`ai_pick_templar_escort_unit @ 0x2C10C`)
//! - `dword_260BC` (`6 x 16` entries): ring/equipment compatibility matrix (`ai_assign_initial_equipment @ 0x2C3E0`)

use dl_sim::board::{StrategicBoard, BOARD_DIM};
use dl_sim::movement::terrain_class;

/// Base percentages for the 3 AI army budget categories (`byte_9850F`: 75%, 15%, 10%).
pub const CATEGORY_BASE_PCT: [i32; 3] = [75, 15, 10];

/// Remaining-unit deployment priority (`byte_9852F`; lower value deploys earlier).
pub const DEPLOY_ORDER_PRIORITY: [u8; 16] = [8, 2, 2, 9, 9, 9, 6, 10, 5, 7, 7, 10, 9, 7, 8, 6];

/// Node-guard deployment priority (`dword_25FFC`; higher value `10..=1` deploys earlier).
pub const NODE_GUARD_PRIORITY: [u8; 16] = [7, 1, 1, 8, 8, 8, 8, 1, 1, 8, 8, 1, 10, 9, 9, 1];

/// Unit types eligible to be chosen as the AI's Templar (`dword_2603C`).
pub const TEMPLAR_ELIGIBLE: [bool; 16] = [
    true, true, true, true, true, true, true, false, false, true, true, true, false, false, true,
    true,
];

/// Templar escort priority (`dword_2607C`; higher value `10..=1` chosen first, `0` = excluded).
pub const TEMPLAR_ESCORT_PRIORITY: [u8; 16] = [7, 1, 1, 9, 9, 9, 9, 0, 1, 9, 9, 1, 0, 8, 8, 8];

/// Ring/equipment compatibility matrix `RING_COMPAT[ring_idx][char_type]` (`dword_260BC`, `6 x 16`).
#[rustfmt::skip]
pub const RING_COMPAT: [[bool; 16]; 6] = [
    [true, false, false, true, true, true, true, true, false, true, true, true, true, true, true, true],
    [true, false, false, true, true, true, true, false, false, true, true, false, true, true, true, true],
    [true, false, false, true, true, true, true, false, false, true, true, false, true, true, true, true],
    [false, false, false, true, true, true, true, false, false, true, true, false, true, true, true, true],
    [true, true, true, true, true, true, true, true, true, true, true, false, true, true, true, true],
    [true, true, true, true, true, false, true, true, true, true, true, true, true, true, true, true],
];

/// Base AI buy weights for all 29 catalog entries (`byte_98512`, `0..16` units, `16..23` traps, `23..29` rings).
pub const BASE_BUY_WEIGHTS: [u8; 29] = [
    25, 20, 20, 30, 30, 40, 30, 40, 20, 25, 25, 20, 20, 20, 25, 20, 25, 10, 20, 20, 20, 25, 20, 50,
    35, 35, 35, 35, 50,
];

/// Catalog item costs for all 29 entries (`word_98B2A`).
pub const CATALOG_COSTS: [u16; 29] = [
    60, 50, 100, 30, 20, 50, 40, 65, 40, 60, 65, 35, 70, 50, 80, 65, 30, 60, 30, 20, 25, 20, 15,
    30, 20, 20, 20, 25, 30,
];

/// Buy category ranges (`dword_25F28` / `dword_25F38`): units, traps, rings, remainder.
pub const BUY_CATEGORY_RANGES: [(usize, usize); 4] = [(0, 16), (16, 23), (23, 29), (0, 29)];

/// Scans board terrain inside `[3..w-3, 3..h-3]` and computes randomized buy weights
/// adjusted for water/mountain percentages (`ai_calc_unit_buy_weights` at `0x2B4B8`).
pub fn calc_unit_buy_weights(board: &StrategicBoard, rng: &mut u32) -> [u8; 29] {
    let w = board.width as usize;
    let h = board.height as usize;
    let mut class_counts = [0i32; 8];
    let interior = ((w.saturating_sub(6)) * (h.saturating_sub(6))).max(1) as i32;
    if w > 6 && h > 6 {
        for x in 3..(w - 3) {
            for y in 3..(h - 3) {
                let tile = board.terrain.get(x * BOARD_DIM + y).copied().unwrap_or(0);
                let cls = (terrain_class(tile) as usize).min(7);
                class_counts[cls] += 1;
            }
        }
    }
    let water_pct = (class_counts[3] * 100) / interior;
    let mtn_pct = (class_counts[6] * 100) / interior;

    let mut weights = [0i32; 29];
    for (i, w_out) in weights.iter_mut().enumerate() {
        let delta = if i < 16 {
            og_rand_range(rng, -15, 15)
        } else {
            og_rand_range(rng, -8, 8)
        };
        *w_out = (BASE_BUY_WEIGHTS[i] as i32 + delta).max(0);
    }

    if water_pct > 10 {
        if water_pct > 25 {
            for wt in &mut weights[0..16] {
                *wt /= 2;
            }
        }
        weights[9] += weights[9] + water_pct - 10;
    }
    if mtn_pct > 25 {
        for wt in &mut weights[0..16] {
            *wt /= 2;
        }
        weights[5] += weights[5] + mtn_pct - 25;
        weights[9] += weights[9] + mtn_pct - 15;
        weights[10] += weights[10] + mtn_pct - 15;
        weights[12] += weights[12] + mtn_pct - 10;
        weights[13] += weights[13] + mtn_pct - 15;
    }

    let mut out = [0u8; 29];
    for (i, &v) in weights.iter().enumerate() {
        out[i] = v.clamp(0, 255) as u8;
    }
    out
}

/// Runs the OG AI army purchase loop across all 4 categories up to `75` non-special units
/// (`ai_buy_army_units` at `0x2B290`). Returns `(purchased_counts, remaining_gold)`.
pub fn buy_army_units(
    board: &StrategicBoard,
    starting_gold: i32,
    rng: &mut u32,
) -> ([u16; 29], i32) {
    let budgets = roll_category_budgets(rng);
    let weights = calc_unit_buy_weights(board, rng);
    let mut counts = [0u16; 29];
    let mut max_counts = [40i32; 29];
    for m in &mut max_counts[0..16] {
        *m = 10;
    }
    let edge_cap = ((board.width as i32 - 6) / 13 + 2).max(1);
    // Seers and Templars.
    max_counts[7] = edge_cap;
    max_counts[8] = edge_cap;

    let mut gold = starting_gold;
    let mut unit_total = 0usize;

    for (cat_idx, &(start, end)) in BUY_CATEGORY_RANGES.iter().enumerate() {
        let mut cat_budget = if cat_idx == 3 {
            gold
        } else {
            (budgets[cat_idx] as i32 * starting_gold) / 100
        };
        let mut misses = 0usize;
        while cat_budget > 0 && misses < 60 {
            let mut bought_any = false;
            for item in start..end {
                let roll = og_rand_range(rng, 0, 100);
                let cost = CATALOG_COSTS[item] as i32;
                if roll >= weights[item] as i32 || cat_budget <= cost || max_counts[item] <= 0 {
                    continue;
                }
                if item < 16 && unit_total >= 75 {
                    continue;
                }
                counts[item] += 1;
                gold -= cost;
                cat_budget -= cost;
                max_counts[item] -= 1;
                if item < 16 {
                    unit_total += 1;
                }
                misses = 0;
                bought_any = true;
            }
            if !bought_any {
                misses += 1;
            }
        }
    }
    (counts, gold)
}

/// Computes evenly spaced unoccupied non-water/non-mountain tiles along a player's deployment edge
/// (`ai_deploy_type_row` at `0x2C1EC`).
pub fn deploy_type_row_tiles(
    board: &StrategicBoard,
    player: usize,
    start_y: i32,
    available_count: usize,
) -> Vec<(usize, usize)> {
    let w = board.width as i32;
    let h = board.height as i32;
    let usable_w = (w - 6).max(1);
    let slots = usable_w / 13 + 1;
    let step = (usable_w / slots).max(1);
    let limit = slots.min(available_count as i32).max(0) as usize;
    let max_x = w - 4;
    let mut x = step;
    let mut y = start_y;
    let mut out = Vec::with_capacity(limit);

    while out.len() < limit {
        while x < max_x {
            let occ = board.occupancy_at(x as usize, y as usize).unwrap_or(1);
            let tile = board
                .terrain
                .get((x as usize) * BOARD_DIM + (y as usize))
                .copied()
                .unwrap_or(0);
            let cls = terrain_class(tile);
            if occ == 0 && cls != 3 && cls != 6 {
                break;
            }
            x += 1;
        }
        if x < max_x {
            out.push((x as usize, y as usize));
        }
        x += step;
        if x > max_x {
            x = step;
            if player != 0 {
                if y <= 3 {
                    break;
                }
                y -= 1;
            } else {
                if y >= h - 3 {
                    break;
                }
                y += 1;
            }
        }
    }
    out
}

/// Simple deterministic LCG matching OG `rand(min, max)` inclusive.
pub fn og_rand_range(state: &mut u32, min: i32, max: i32) -> i32 {
    if max <= min {
        return min;
    }
    *state = state.wrapping_mul(1103515245).wrapping_add(12345);
    let span = (max - min + 1) as u32;
    min + (((*state >> 16) % span) as i32)
}

/// Rolls 3 category budget percentages summing to `100` around `CATEGORY_BASE_PCT` (`±20%`)
/// (`ai_roll_category_budgets` at `0x2B7DC`).
pub fn roll_category_budgets(rng: &mut u32) -> [u8; 3] {
    let mut done = [false; 3];
    let mut out = [0u8; 3];
    let mut remaining = 100i32;
    let mut assigned = 0usize;
    while remaining > 0 {
        let cat = og_rand_range(rng, 0, 2) as usize;
        if done[cat] {
            continue;
        }
        if assigned >= 2 {
            out[cat] = remaining.clamp(0, 100) as u8;
            break;
        }
        let delta = og_rand_range(rng, -20, 20);
        let pct = (CATEGORY_BASE_PCT[cat] + delta).clamp(0, remaining.min(100));
        out[cat] = pct as u8;
        remaining -= pct;
        done[cat] = true;
        assigned += 1;
    }
    out
}

/// Scans `counts[0..16]` for the unit type with the highest `NODE_GUARD_PRIORITY` (`10..=1`),
/// picking randomly among ties (`ai_pick_highest_priority_unit_to_deploy` at `0x2BCA8`).
pub fn pick_highest_priority_unit_to_deploy(counts: &[u16; 16], rng: &mut u32) -> Option<usize> {
    let mut ties = Vec::new();
    for prio in (1u8..=10).rev() {
        for (ct, &c) in counts.iter().enumerate() {
            if c > 0 && NODE_GUARD_PRIORITY[ct] == prio {
                ties.push(ct);
            }
        }
        if !ties.is_empty() {
            break;
        }
    }
    if ties.is_empty() {
        return None;
    }
    let idx = og_rand_range(rng, 0, (ties.len() - 1) as i32) as usize;
    Some(ties[idx])
}

/// Scans `[-10..+10]` around `(wx, wy)` inside `player`'s deployment half `[y_min..=y_max]`
/// for the closest unoccupied tile to stand on (`ai_find_nearest_deploy_tile` at `0x2BD88`).
pub fn find_nearest_deploy_tile(
    board: &StrategicBoard,
    wx: i32,
    wy: i32,
    y_min: i32,
    y_max: i32,
) -> Option<(usize, usize)> {
    let w = board.width as i32;
    let mut best_dist = 1000i32;
    let mut best: Option<(usize, usize)> = None;
    for x in (wx - 10)..(wx + 10) {
        if x <= 2 || x >= w - 3 {
            continue;
        }
        for y in y_min..=y_max {
            let idx = (x as usize) * BOARD_DIM + (y as usize);
            if board.occupancy_at(x as usize, y as usize).unwrap_or(1) != 0 {
                continue;
            }
            let tile = board.terrain.get(idx).copied().unwrap_or(0);
            // The original takes a mountain too, and then places nobody (BF-14).
            if matches!(terrain_class(tile), 3 | 6) {
                continue;
            }
            let d = (wx - x).abs() + (wy - y).abs();
            if d < best_dist {
                best_dist = d;
                best = Some((x as usize, y as usize));
            }
        }
    }
    best
}

/// Finds up to `count` unoccupied water tiles (`terrain_class == 3`) along the deployment edge
/// (`ai_deploy_water_units` at `0x2BF0C`).
pub fn find_water_deploy_tiles(
    board: &StrategicBoard,
    player: usize,
    start_y: i32,
    count: usize,
) -> Vec<(usize, usize)> {
    let w = board.width as i32;
    let h = board.height as i32;
    let mut out = Vec::with_capacity(count);
    let mut y = start_y;
    while out.len() < count && y > 2 && y < h - 3 {
        for x in 3..=(w - 3) {
            if out.len() >= count {
                break;
            }
            if board.occupancy_at(x as usize, y as usize).unwrap_or(1) != 0 {
                continue;
            }
            let tile = board.terrain.get((x as usize) * BOARD_DIM + (y as usize)).copied().unwrap_or(0);
            if terrain_class(tile) == 3 {
                out.push((x as usize, y as usize));
            }
        }
        if player == 0 {
            y += 1;
        } else {
            y -= 1;
        }
    }
    out
}

/// Selects a random deployed unit slot eligible under `TEMPLAR_ELIGIBLE` (`ai_select_templar` at `0x2C000`).
pub fn select_templar_slot(units: &[(u16, u8)], rng: &mut u32) -> Option<usize> {
    let eligible: Vec<usize> = units
        .iter()
        .enumerate()
        .filter(|(_, &(unit_id, ct))| unit_id != 0 && (ct as usize) < 16 && TEMPLAR_ELIGIBLE[ct as usize])
        .map(|(i, _)| i)
        .collect();
    if eligible.is_empty() {
        return None;
    }
    let idx = og_rand_range(rng, 0, (eligible.len() - 1) as i32) as usize;
    Some(eligible[idx])
}

/// Picks an idle non-Templar unit slot with the highest `TEMPLAR_ESCORT_PRIORITY` (`10..=1`),
/// breaking ties randomly (`ai_pick_templar_escort_unit` at `0x2C10C`).
pub fn pick_templar_escort_slot(
    units: &[(u16, u8, bool)], // (unit_id, char_type, has_order)
    templar_id: u16,
    rng: &mut u32,
) -> Option<usize> {
    let mut ties = Vec::new();
    for prio in (1u8..=10).rev() {
        for (i, &(uid, ct, has_order)) in units.iter().enumerate() {
            if uid != 0
                && uid != templar_id
                && !has_order
                && (ct as usize) < 16
                && TEMPLAR_ESCORT_PRIORITY[ct as usize] == prio
            {
                ties.push(i);
            }
        }
        if !ties.is_empty() {
            break;
        }
    }
    if ties.is_empty() {
        return None;
    }
    let idx = og_rand_range(rng, 0, (ties.len() - 1) as i32) as usize;
    Some(ties[idx])
}

/// Assigns up to `3` Templar escort slots using `pick_templar_escort_slot`
/// (`ai_assign_templar_escorts` at `0x2C070`).
pub fn assign_templar_escort_slots(
    units: &mut [(u16, u8, bool)],
    templar_id: u16,
    rng: &mut u32,
) -> Vec<usize> {
    let mut assigned = Vec::new();
    for _ in 0..3 {
        let Some(slot) = pick_templar_escort_slot(units, templar_id, rng) else {
            break;
        };
        units[slot].2 = true;
        assigned.push(slot);
    }
    assigned
}

/// Pops the remaining unit type in `counts[0..16]` with the lowest `DEPLOY_ORDER_PRIORITY`
/// (`ai_pop_next_unit_to_deploy` at `0x2C388`).
pub fn pop_next_unit_to_deploy(counts: &mut [u16; 16]) -> Option<usize> {
    let mut best_ct: Option<usize> = None;
    let mut best_prio = 100u8;
    for (ct, &c) in counts.iter().enumerate() {
        if c > 0 && DEPLOY_ORDER_PRIORITY[ct] < best_prio {
            best_prio = DEPLOY_ORDER_PRIORITY[ct];
            best_ct = Some(ct);
        }
    }
    if let Some(ct) = best_ct {
        counts[ct] -= 1;
    }
    best_ct
}

/// Places purchased traps (`trap_counts[0..7]` for trap types `16..=22`) onto random passable
/// unoccupied tiles in `player`'s half of the board (`ai_place_initial_traps` at `0x2C528`).
pub fn place_initial_traps(
    board: &mut StrategicBoard,
    player: usize,
    trap_counts: &mut [u16; 7],
    rng: &mut u32,
) -> usize {
    let w = board.width as i32;
    let h = board.height as i32;
    if w < 8 || h < 12 {
        return 0;
    }
    let half_h = h / 2;
    let (y_min, y_max) = if player == 0 {
        (half_h + 1, h - 6)
    } else {
        (6, half_h - 1)
    };
    if y_max < y_min {
        return 0;
    }
    let mut placed = 0usize;
    let owner_bits = ((player & 1) as u8) << 5;
    for (ti, count) in trap_counts.iter_mut().enumerate() {
        let trap_byte = owner_bits | (16 + ti as u8);
        let mut tries = 200usize;
        while *count > 0 && tries > 0 {
            let x = og_rand_range(rng, 3, w - 4) as usize;
            let y = og_rand_range(rng, y_min, y_max) as usize;
            let idx = x * BOARD_DIM + y;
            let cls = terrain_class(board.terrain.get(idx).copied().unwrap_or(0));
            if cls != 3 && cls != 6 && board.occupancy_at(x, y).unwrap_or(1) == 0 && board.traps[idx] == 0 {
                board.traps[idx] = trap_byte;
                *count -= 1;
                placed += 1;
                tries = 200;
            } else {
                tries -= 1;
            }
        }
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;
    use dl_sim::unit::{PlayerUnits, PLAYER_UNITS_SIZE};

    #[test]
    fn ai_army_setup_helpers_match_og_tables() {
        let mut rng = 0x1234_5678u32;
        let budgets = roll_category_budgets(&mut rng);
        assert_eq!(budgets.iter().map(|&b| b as u32).sum::<u32>(), 100);

        let mut counts = [0u16; 16];
        counts[0] = 2; // priority 7
        counts[12] = 1; // priority 10
        assert_eq!(pick_highest_priority_unit_to_deploy(&counts, &mut rng), Some(12));

        let mut pop_counts = [0u16; 16];
        pop_counts[3] = 1; // deploy order 9
        pop_counts[1] = 1; // deploy order 2 (earlier)
        assert_eq!(pop_next_unit_to_deploy(&mut pop_counts), Some(1));
        assert_eq!(pop_counts[1], 0);
        assert_eq!(pop_next_unit_to_deploy(&mut pop_counts), Some(3));

        let units = vec![(1, 0), (2, 7), (3, 3)]; // 7 (Seer) not Templar-eligible
        let tslot = select_templar_slot(&units, &mut rng).unwrap();
        assert_ne!(units[tslot].1, 7);

        let mut escort_units = vec![(101, 0, false), (102, 3, false), (103, 7, false), (104, 14, false)];
        let escorts = assign_templar_escort_slots(&mut escort_units, 101, &mut rng);
        assert_eq!(escorts.len(), 2); // 101 is templar, 103 has priority 0

        let raw = vec![0u8; PLAYER_UNITS_SIZE];
        let p0 = PlayerUnits::from_bytes(&raw).unwrap();
        let p1 = PlayerUnits::from_bytes(&raw).unwrap();
        let mut board = StrategicBoard {
            width: 20,
            height: 20,
            occupancy: vec![0u16; 100 * 100],
            terrain: vec![4u8; 100 * 100],
            traps: vec![0u8; 100 * 100],
            players: [p0, p1],
            neutral_objects: Vec::new(),
            orb_alive: [1, 101],
            active_player: 1,
            time_of_day: 0,
            computer_level: 2,
        };
        assert_eq!(find_nearest_deploy_tile(&board, 5, 5, 3, 9), Some((5, 5)));
        let mut traps = [1, 0, 0, 0, 0, 0, 1];
        assert_eq!(place_initial_traps(&mut board, 1, &mut traps, &mut rng), 2);
        assert_eq!(traps, [0; 7]);

        // `calc_unit_buy_weights` (`0x2B4B8`), `buy_army_units` (`0x2B290`), `deploy_type_row_tiles` (`0x2C1EC`):
        let w = calc_unit_buy_weights(&board, &mut rng);
        assert!(w.iter().any(|&v| v > 0));
        let (bought, rem_gold) = buy_army_units(&board, 500, &mut rng);
        assert!(bought.iter().map(|&c| c as usize).sum::<usize>() > 0);
        assert!(rem_gold >= 0 && rem_gold <= 500);
        assert!(!deploy_type_row_tiles(&board, 1, 4, 3).is_empty());
    }
}
