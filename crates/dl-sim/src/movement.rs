//! Strategic board movement validation, terrain costs, and reachability BFS.
//!
//! Ported from `DL.EXE`:
//! - `byte_96026` (`0x96026`): 64-entry tile ID -> terrain class lookup
//! - `sub_3D324` (`0x3D324`) & `dword_988B2` (`0x988B2`): per-character terrain movement cost
//! - `sub_33EA4` (`0x33EA4`), `sub_346A0` (`0x346A0`), `sub_33BE4` (`0x33BE4`): ground BFS reachability
//! - `sub_50694` (`0x50694`) & `sub_50DB4` (`0x50DB4`): flying/phasing diamond reachability

use std::collections::HashMap;

use crate::board::{StrategicBoard, BOARD_CELLS, BOARD_DIM, SEES_UNIT, TRUE_SIGHT};

/// Maximum movement points allowed in a single strategic move (`sub_33EA4` caps at `0x0F`).
pub const MAX_STRATEGIC_MOVES: u8 = 15;

/// Impassable terrain cost sentinel from `dword_988B2` (`0x2BF7 = 11255`).
pub const IMPASSABLE_COST: u16 = 0x2BF7;

/// Tile ID -> terrain class table (`byte_96026` at `0x96026`, up to the next variable at `0x9611B`).
#[rustfmt::skip]
pub const TERRAIN_CLASS_TABLE: [u8; 245] = [
    6, 3, 4, 3, 1, 2, 2, 1, 1, 1, 1, 6, 2, 2, 3, 2, 2, 2, 2, 3,
    3, 6, 2, 6, 1, 2, 2, 3, 2, 2, 1, 6, 2, 3, 3, 2, 2, 2, 2, 2,
    2, 3, 2, 1, 1, 1, 1, 1, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
    2, 2, 1, 3, 4, 3, 3, 1, 3, 1, 1, 1, 2, 2, 3, 1, 3, 2, 2, 1,
    2, 1, 1, 1, 3, 3, 1, 1, 2, 2, 1, 3, 1, 3, 1, 2, 2, 1, 3, 1,
    1, 3, 1, 3, 3, 3, 3, 3, 1, 3, 3, 2, 2, 3, 5, 5, 5, 4, 2, 2,
    3, 5, 5, 5, 5, 3, 3, 5, 1, 5, 5, 5, 5, 5, 4, 5, 5, 4, 5, 1,
    3, 5, 5, 3, 5, 1, 1, 4, 1, 4, 3, 3, 4, 4, 4, 4, 4, 1, 3, 4,
    4, 1, 4, 4, 3, 4, 3, 3, 1, 1, 3, 4, 1, 4, 3, 4, 4, 4, 1, 1,
    4, 3, 1, 4, 4, 4, 1, 4, 3, 1, 1, 1, 1, 1, 1, 3, 6, 6, 6, 6,
    6, 6, 6, 6, 1, 2, 2, 6, 1, 6, 6, 1, 6, 6, 6, 1, 6, 6, 6, 6,
    6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 7, 7,
    7, 7, 7, 7, 7,
];

/// Per-character-type (`0..16`) movement cost for terrain classes `3` (water) and `6`
/// (`dword_988B2` at `0x988B2`, three words to a type: 1, class 3, class 6).
///
/// Format: `(cost_for_class_3, cost_for_class_6)`.
pub const CHAR_TERRAIN_COSTS: [(u16, u16); 16] = [
    (0x2BF7, 0x2BF7), // 0
    (0x2BF7, 0x2BF7), // 1
    (0x2BF7, 0x2BF7), // 2
    (0x2BF7, 0x2BF7), // 3
    (0x2BF7, 0x2BF7), // 4
    (1, 1),           // 5
    (0x2BF7, 0x2BF7), // 6
    (1, 1),           // 7
    (0x2BF7, 0x2BF7), // 8
    (1, 1),           // 9
    (1, 1),           // 10
    (0x2BF7, 0x2BF7), // 11
    (0x2BF7, 1),      // 12
    (1, 1),           // 13
    (0x2BF7, 0x2BF7), // 14
    (0x1110, 0x1312), // 15 (non-passable high values)
];

/// Returns the terrain class (`1..=7`) for a raw tile ID (`byte_96026`).
pub fn terrain_class(tile_id: u8) -> u8 {
    TERRAIN_CLASS_TABLE
        .get(tile_id as usize)
        .copied()
        .unwrap_or(6)
}

/// Returns the movement cost for `char_type` entering `tile_id` (`sub_3D324` at `0x3D324`).
pub fn step_cost(char_type: u8, tile_id: u8) -> u16 {
    let class = terrain_class(tile_id);
    let idx = char_type as usize;
    if class == 3 {
        CHAR_TERRAIN_COSTS.get(idx).map(|c| c.0).unwrap_or(IMPASSABLE_COST)
    } else if class == 6 {
        CHAR_TERRAIN_COSTS.get(idx).map(|c| c.1).unwrap_or(IMPASSABLE_COST)
    } else {
        1
    }
}

/// Returns `true` if `(x, y)` is inside the playable interior of `board`
/// (`3 <= x <= width - 4` and `3 <= y <= height - 4`, per `sub_346A0` & `sub_50694`).
pub fn in_playable_bounds(board: &StrategicBoard, x: i16, y: i16) -> bool {
    let w = board.width as i16;
    let h = board.height as i16;
    x >= 3 && x <= w - 4 && y >= 3 && y <= h - 4
}

/// Returns `true` if `char_type` uses diamond flying/phasing reachability (`sub_50694`).
pub fn uses_flying_reachability(char_type: u8) -> bool {
    matches!(char_type, 5 | 9 | 12 | 13)
}

/// Maps a 1-based global `unit_id` from `board.occupancy` to `(owner_player, slot_idx)`.
pub fn decode_unit_id(unit_id: u16) -> Option<(usize, usize)> {
    if unit_id >= 1 && unit_id <= 100 {
        Some((0, (unit_id - 1) as usize))
    } else if unit_id >= 101 && unit_id <= 200 {
        Some((1, (unit_id - 101) as usize))
    } else {
        None
    }
}

/// Checks whether a flying/phasing unit owned by `player_idx` can attack/enter an occupied tile
/// (`sub_50DB4` at `0x50DB4`).
pub(crate) fn can_flying_enter_occupied(board: &StrategicBoard, unit_id: u16, player_idx: usize) -> bool {
    let Some((owner, slot)) = decode_unit_id(unit_id) else {
        return false;
    };
    if owner == player_idx {
        return false;
    }
    let Some(target) = board.players[owner].units.get(slot) else {
        return false;
    };
    if target.is_frozen() {
        return false;
    }
    !target.is_rock()
}

/// Whether `player`'s units may set foot on a tile with this trap byte. They step on any of the
/// enemy's that they do not know of; the computer remembers some of those (`0x40`).
fn trap_allows(trap: u8, player: usize, seen: bool) -> bool {
    trap == 0 || (usize::from(trap & 0x20 != 0) != player && trap & 0x40 == 0 && !seen)
}

/// Tiles a flyer can land on (`sub_50694`). It does not mind traps it can see.
fn flying_reach(
    board: &StrategicBoard,
    player: usize,
    char_type: u8,
    from: (i16, i16),
    moves: i16,
) -> Vec<(i16, i16)> {
    let mut out = Vec::new();
    for dx in -moves..=moves {
        let rem = moves - dx.abs();
        for dy in -rem..=rem {
            let (x, y) = (from.0 + dx, from.1 + dy);
            if (dx, dy) == (0, 0) || !in_playable_bounds(board, x, y) {
                continue;
            }
            let (ux, uy) = (x as usize, y as usize);
            let class = terrain_class(board.terrain_at(ux, uy).unwrap_or(0));
            if class == 6 || (class == 3 && char_type != 9) {
                continue;
            }
            let occ = board.occupancy_at(ux, uy).unwrap_or(0);
            if board.object_at(x, y) || occ != 0 && !can_flying_enter_occupied(board, occ, player) {
                continue;
            }
            if trap_allows(board.trap_at(ux, uy).unwrap_or(0), player, false) {
                out.push((x, y));
            }
        }
    }
    out
}

/// What a step onto a tile costs a walker, given what its player sees there, or `None` if it may
/// not take it (`0x33BE4`).
pub fn walk_cost(board: &StrategicBoard, player: usize, char_type: u8, at: (i16, i16), seen: u8) -> Option<u16> {
    if !in_playable_bounds(board, at.0, at.1) || board.object_at(at.0, at.1) {
        return None;
    }
    let (x, y) = (at.0 as usize, at.1 as usize);
    let free = unit_allows(board, board.occupancy_at(x, y)?, player, seen)
        && trap_allows(board.trap_at(x, y)?, player, seen & TRUE_SIGHT != 0);
    free.then(|| step_cost(char_type, board.terrain_at(x, y).unwrap_or(0)))
}

/// Up, right, down and left, in the order they are tried (`0x346A0`).
const HEADINGS: [(i16, i16); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// A tile a walker can get to.
struct Step {
    at: (i16, i16),
    left: u16,
    /// A unit in the way there, so no way leads on from it.
    barred: bool,
}

/// Every tile a walker can get to, by shortest paths, nearest first (`0x346A0`, `0x33BE4`).
/// The first is where it stands. One that `fights` may head for an enemy; another goes round all
/// but the Phantoms it does not see (`byte_95FE6`).
fn walk_out(
    board: &StrategicBoard,
    player: usize,
    char_type: u8,
    from: (i16, i16),
    moves: u16,
    sight: &[u8],
    fights: bool,
) -> Vec<Step> {
    let mut steps = vec![Step { at: from, left: moves, barred: false }];
    let mut visited = vec![false; BOARD_CELLS];
    let index = |(x, y): (i16, i16)| x as usize * BOARD_DIM + y as usize;
    if !(0..BOARD_DIM as i16).contains(&from.0) || !(0..BOARD_DIM as i16).contains(&from.1) {
        return steps;
    }
    visited[index(from)] = true;
    let mut next = 0;
    while next < steps.len() {
        let Step { at: (x, y), left, .. } = steps[next];
        // The way is only barred by units it can see.
        let barred = next > 0 && sight[index((x, y))] & SEES_UNIT != 0;
        steps[next].barred = barred;
        if left > 0 && !barred {
            for (dx, dy) in HEADINGS {
                let at = (x + dx, y + dy);
                if !in_playable_bounds(board, at.0, at.1) || visited[index(at)] {
                    continue;
                }
                let cost = walk_cost(board, player, char_type, at, sight[index(at)]);
                let Some(cost) = cost.filter(|&cost| cost <= left) else {
                    continue;
                };
                let unit = board.occupancy_at(at.0 as usize, at.1 as usize).unwrap_or(0);
                let ghost = is_phantom(board, unit) && sight[index(at)] & SEES_UNIT == 0;
                if !fights && unit != 0 && !ghost {
                    continue;
                }
                visited[index(at)] = true;
                steps.push(Step { at, left: left - cost, barred: false });
            }
        }
        next += 1;
    }
    steps
}

fn is_phantom(board: &StrategicBoard, unit_id: u16) -> bool {
    decode_unit_id(unit_id)
        .and_then(|(owner, slot)| board.players[owner].units.get(slot))
        .is_some_and(|u| u.char_type() == 5)
}

/// Whether a walker may head for a tile with `unit_id` on it: an enemy to fight, or a Phantom it
/// does not see.
fn unit_allows(board: &StrategicBoard, unit_id: u16, player: usize, seen: u8) -> bool {
    if unit_id == 0 {
        return true;
    }
    let Some((owner, slot)) = decode_unit_id(unit_id) else {
        return false;
    };
    let char_type = board.players[owner].units.get(slot).map_or(0, |u| u.char_type());
    owner != player && char_type < 16 || char_type == 5 && seen & SEES_UNIT == 0
}

/// Whether a move may end on a tile's ground. Some walkers cross water and lava, but none halts
/// there, except a Water Elemental on water (`0x3DB00`).
fn may_halt_on(board: &StrategicBoard, char_type: u8, (x, y): (i16, i16)) -> bool {
    let class = terrain_class(board.terrain_at(x as usize, y as usize).unwrap_or(0));
    class != 6 && (class != 3 || char_type == 9)
}

/// Every tile a walker can get to in the end, its own first: over ground where it can halt, past
/// trees, rocks and the traps it knows of. Units do not count, as they come and go.
pub(crate) fn within_reach(board: &StrategicBoard, player: usize, char_type: u8, from: (i16, i16)) -> Vec<(i16, i16)> {
    let mut tiles = vec![from];
    let mut visited = vec![false; BOARD_CELLS];
    let index = |(x, y): (i16, i16)| x as usize * BOARD_DIM + y as usize;
    visited[index(from)] = true;
    let mut next = 0;
    while let Some(&(x, y)) = tiles.get(next) {
        next += 1;
        for (dx, dy) in HEADINGS {
            let at = (x + dx, y + dy);
            if in_playable_bounds(board, at.0, at.1)
                && !visited[index(at)]
                && !board.object_at(at.0, at.1)
                && may_halt_on(board, char_type, at)
                && trap_allows(board.traps[index(at)], player, false)
            {
                visited[index(at)] = true;
                tiles.push(at);
            }
        }
    }
    tiles
}

/// Computes all reachable `(x, y)` destination coordinates for a unit at `(start_x, start_y)`
/// belonging to `player_idx` with `moves` movement points (`sub_33EA4` at `0x33EA4`).
pub fn reachable_tiles(
    board: &StrategicBoard,
    player_idx: usize,
    char_type: u8,
    start_x: i16,
    start_y: i16,
    moves: u8,
) -> Vec<(i16, i16)> {
    let moves = moves.min(MAX_STRATEGIC_MOVES);
    let from = (start_x, start_y);
    if moves == 0 || player_idx >= 2 {
        Vec::new()
    } else if uses_flying_reachability(char_type) {
        flying_reach(board, player_idx, char_type, from, moves.into())
    } else {
        let sight = board.compute_visibility_grid(player_idx);
        walk_out(board, player_idx, char_type, from, moves.into(), &sight, true)
            .into_iter()
            .skip(1)
            .map(|step| step.at)
            .filter(|&at| may_halt_on(board, char_type, at))
            .collect()
    }
}

/// The way a unit takes, as far as it gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// Tile by tile, without the one it starts on. A flyer goes straight to the last.
    pub tiles: Vec<(i16, i16)>,
    /// Moves it uses up.
    pub cost: u8,
    /// An enemy came into sight at the end.
    pub spotted: bool,
}

impl Route {
    pub fn end(&self) -> (i16, i16) {
        *self.tiles.last().expect("a route has a tile")
    }
}

/// The steps that lead to one of them, in order, without the first of all. Of the shortest ways
/// there it is one with the fewest turns, so that a unit does not go up a stair where two straight
/// runs would do.
fn way_to(steps: &[Step], goal: usize) -> Vec<usize> {
    let place: HashMap<(i16, i16), usize> = steps.iter().enumerate().map(|(i, step)| (step.at, i)).collect();
    // For each step and heading: the turns so far, and the step and heading before.
    let mut best = vec![[(u16::MAX, 0, 0); 4]; goal + 1];
    for i in 1..=goal {
        let Step { at: (x, y), left, .. } = steps[i];
        for (heading, (dx, dy)) in HEADINGS.into_iter().enumerate() {
            let Some(&before) = place.get(&(x - dx, y - dy)) else { continue };
            // Every step costs one, so these are the ways in that are as short as any.
            if before >= i || steps[before].barred || steps[before].left != left + 1 {
                continue;
            }
            best[i][heading] = if before == 0 {
                (0, 0, heading)
            } else {
                (0..4)
                    .filter(|&was| best[before][was].0 != u16::MAX)
                    .map(|was| (best[before][was].0 + u16::from(was != heading), before, was))
                    .min_by_key(|&(turns, ..)| turns)
                    .unwrap_or((u16::MAX, 0, 0))
            };
        }
    }
    let mut way = Vec::new();
    let mut at = goal;
    let mut heading = (0..4).min_by_key(|&heading| best[goal][heading].0).unwrap_or(0);
    while at != 0 {
        way.push(at);
        (_, at, heading) = best[at][heading];
    }
    way.reverse();
    way
}

/// How a unit under orders goes about it.
#[derive(Debug, Clone, Copy)]
pub struct March {
    /// Its way may lead through enemies it does not see. If not, it goes round them, seen or not.
    pub fights: bool,
    /// It stops in front of whoever is in its way. If not, the way goes on, for [`plan_route`] to
    /// find out what happens.
    pub halts: bool,
}

/// How far a unit gets this turn towards a tile any distance away, or towards the unit on it,
/// next to which it stops (`0x33034`). It goes round units and the traps it sees, and stops at
/// the first trap it does not. `None` if there is no way there, or it cannot get any further.
pub fn plan_march(
    board: &StrategicBoard,
    player: usize,
    slot: usize,
    target: (i16, i16),
    moves: u8,
    march: March,
) -> Option<Route> {
    let unit = board.players.get(player)?.units.get(slot)?;
    let (from, char_type) = ((unit.x(), unit.y()), unit.char_type());
    let sight = board.compute_visibility_grid(player);
    let steps = walk_out(board, player, char_type, from, 1000, &sight, march.fights);
    let occupied = |(x, y): (i16, i16)| board.occupancy_at(x as usize, y as usize) != Some(0);
    let next_to = |(x, y): (i16, i16)| (x - target.0).abs() + (y - target.1).abs() == 1;
    let goal = steps
        .iter()
        .position(|step| step.at == target && !occupied(target))
        .or_else(|| steps.iter().position(|step| next_to(step.at) && !occupied(step.at)))?;
    let mut route = Route { tiles: Vec::new(), cost: 0, spotted: false };
    let mut walked = Vec::new();
    for step in way_to(&steps, goal).into_iter().take(moves.into()) {
        let (x, y) = steps[step].at;
        // Somebody it had not seen is in the way.
        if march.halts && occupied((x, y)) {
            break;
        }
        walked.push((x, y));
        if may_halt_on(board, char_type, (x, y)) {
            route.tiles.clone_from(&walked);
            route.cost = walked.len() as u8;
        }
        if board.trap_at(x as usize, y as usize) != Some(0) {
            break;
        }
    }
    (!route.tiles.is_empty()).then_some(route)
}

/// Plans a move to a tile the unit can reach. It stops short at the first trap or unit in its
/// way, which it could not see when it set out, and with `alert` as soon as an enemy comes into
/// sight (`0x38344`). Flyers never stop.
pub fn plan_route(
    board: &StrategicBoard,
    player: usize,
    slot: usize,
    dest: (i16, i16),
    moves: u8,
    alert: bool,
) -> Option<Route> {
    let unit = board.players.get(player)?.units.get(slot)?;
    let (from, char_type) = ((unit.x(), unit.y()), unit.char_type());
    let moves = moves.min(MAX_STRATEGIC_MOVES);
    if moves == 0 {
        return None;
    }
    let sight = board.compute_visibility_grid(player);
    if uses_flying_reachability(char_type) {
        return flying_reach(board, player, char_type, from, moves.into()).contains(&dest).then(|| Route {
            tiles: vec![dest],
            cost: ((dest.0 - from.0).abs() + (dest.1 - from.1).abs()) as u8,
            spotted: alert && reveals_enemy(board, player, dest, &sight),
        });
    }
    if !may_halt_on(board, char_type, dest) {
        return None;
    }
    let steps = walk_out(board, player, char_type, from, moves.into(), &sight, true);
    let at = steps.iter().skip(1).position(|step| step.at == dest)? + 1;
    let mut route = Route { tiles: Vec::new(), cost: 0, spotted: false };
    for step in way_to(&steps, at) {
        let (x, y) = steps[step].at;
        let (ux, uy) = (x as usize, y as usize);
        route.tiles.push((x, y));
        route.cost = (u16::from(moves) - steps[step].left) as u8;
        if board.occupancy_at(ux, uy) != Some(0) || board.trap_at(ux, uy) != Some(0) {
            break;
        }
        // It does not halt over water or lava.
        let class = terrain_class(board.terrain_at(ux, uy).unwrap_or(0));
        if alert && !matches!(class, 3 | 6) && reveals_enemy(board, player, (x, y), &sight) {
            route.spotted = true;
            break;
        }
    }
    Some(route)
}

/// Whether a unit that teleports there lets its army see an enemy it does not see yet.
pub fn comes_into_sight(board: &StrategicBoard, player: usize, at: (i16, i16)) -> bool {
    reveals_enemy(board, player, at, &board.compute_visibility_grid(player))
}

/// Whether a unit at `at` would see an enemy nobody in its army sees yet (`0x3C92C`). Phantoms
/// and rocks do not count.
fn reveals_enemy(board: &StrategicBoard, player: usize, at: (i16, i16), sight: &[u8]) -> bool {
    board.players[1 - player].units.iter().any(|u| {
        !u.is_empty()
            && u.char_type() != 5
            && !u.is_rock()
            && (u.x() - at.0).abs() <= 6
            && (u.y() - at.1).abs() <= 6
            && in_playable_bounds(board, u.x(), u.y())
            && sight[u.x() as usize * BOARD_DIM + u.y() as usize] & SEES_UNIT == 0
    })
}

/// Outcome of executing a strategic move onto `(dest_x, dest_y)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveOutcome {
    /// Destination was not reachable or mover was invalid.
    Invalid,
    /// Unit moved to an empty tile.
    Moved,
    /// Unit stepped onto an enemy trap (`trap_byte`).
    TriggeredTrap { trap_byte: u8 },
    /// Unit engaged an enemy unit (`defender_unit_id`).
    EnteredCombat { defender_unit_id: u16 },
}

/// Moves a unit towards `(dest_x, dest_y)` along [`plan_route`]'s way (`0x36F2C`), and takes the way
/// off its moves.
pub fn execute_strategic_move(
    board: &mut StrategicBoard,
    player_idx: usize,
    slot_idx: usize,
    dest_x: i16,
    dest_y: i16,
    moves_left: &mut u8,
) -> MoveOutcome {
    match plan_route(board, player_idx, slot_idx, (dest_x, dest_y), *moves_left, false) {
        Some(route) => {
            *moves_left -= route.cost;
            let (x, y) = route.end();
            enter_tile(board, player_idx, slot_idx, x, y)
        }
        None => MoveOutcome::Invalid,
    }
}

/// Where a unit stands.
pub fn position(board: &StrategicBoard, unit_id: u16) -> Option<(i16, i16)> {
    let (owner, slot) = decode_unit_id(unit_id)?;
    board.players[owner].units.get(slot).map(|u| (u.x(), u.y()))
}

/// Puts a unit on a tile it can reach, or has it attack whoever stands there.
pub fn enter_tile(
    board: &mut StrategicBoard,
    player_idx: usize,
    slot_idx: usize,
    dest_x: i16,
    dest_y: i16,
) -> MoveOutcome {
    let unit = &board.players[player_idx].units[slot_idx];
    let (sx, sy) = (unit.x(), unit.y());
    let (ux, uy) = (dest_x as usize, dest_y as usize);
    let occ = board.occupancy_at(ux, uy).unwrap_or(0);
    if occ != 0 {
        return MoveOutcome::EnteredCombat {
            defender_unit_id: occ,
        };
    }

    let unit_id = if player_idx == 0 {
        (slot_idx + 1) as u16
    } else {
        (slot_idx + 101) as u16
    };

    if sx >= 0 && sy >= 0 {
        let old_idx = (sx as usize) * 100 + (sy as usize);
        if old_idx < board.occupancy.len() {
            board.occupancy[old_idx] = 0;
        }
    }
    let new_idx = ux * 100 + uy;
    if new_idx < board.occupancy.len() {
        board.occupancy[new_idx] = unit_id;
    }

    if let Some(u) = board.players[player_idx].units.get_mut(slot_idx) {
        u.set_x(dest_x);
        u.set_y(dest_y);
    }

    let trap = board.trap_at(ux, uy).unwrap_or(0);
    if trap != 0 {
        MoveOutcome::TriggeredTrap { trap_byte: trap }
    } else {
        MoveOutcome::Moved
    }
}

/// Removes a unit from the board (`unit_remove_from_board` at `0x3C688`).
///
/// Clears `board.occupancy` at the unit's coordinates, zeroes the 43-byte `Unit` slot,
/// and if `unit_id == board.orb_alive[owner]`, clears `board.orb_alive[owner]` to `0`
/// and returns `Some(1 - owner)` (the winning player index).
pub fn remove_unit(board: &mut StrategicBoard, unit_id: u16) -> Option<usize> {
    let (owner, slot) = decode_unit_id(unit_id)?;
    let (ux, uy) = {
        let u = board.players[owner].units.get(slot)?;
        (u.x(), u.y())
    };
    if ux >= 0 && uy >= 0 {
        let idx = (ux as usize) * 100 + (uy as usize);
        if idx < board.occupancy.len() && board.occupancy[idx] == unit_id {
            board.occupancy[idx] = 0;
        }
    }
    if let Some(u) = board.players[owner].units.get_mut(slot) {
        crate::board_ext::clear_unit_slot(u);
    }
    if board.orb_alive[owner] == unit_id {
        board.orb_alive[owner] = 0;
        Some(1 - owner)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::{PlayerUnits, PLAYER_UNITS_SIZE};
    use dl_assets::save::SavedGame;
    use std::path::Path;

    #[test]
    fn terrain_cost_table_matches_og() {
        // Tile 4 has terrain class 1 -> cost 1 for all
        assert_eq!(step_cost(1, 4), 1);
        // Tile 1 has terrain class 3 -> impassable for Troll (1), passable for Demon (5)
        assert_eq!(step_cost(1, 1), IMPASSABLE_COST);
        assert_eq!(step_cost(5, 1), 1);
        // Tile 0 has terrain class 6 -> impassable for Demon in sub_50694, cost 1 in sub_3D324
        assert_eq!(terrain_class(0), 6);
        // The table goes on past the first 64 tiles.
        assert_eq!([64, 67, 114, 200, 244].map(terrain_class), [4, 1, 5, 6, 7]);
        assert_eq!(step_cost(1, 0), IMPASSABLE_COST);
        assert_eq!(step_cost(5, 0), 1);
    }

    #[test]
    fn ground_bfs_respects_bounds_and_impassable_terrain() {
        let raw = vec![0u8; PLAYER_UNITS_SIZE];
        let p0 = PlayerUnits::from_bytes(&raw).unwrap();
        let p1 = PlayerUnits::from_bytes(&raw).unwrap();
        let mut terrain = vec![4u8; 100 * 100]; // class 1 (passable)
        // Wall of class-6 tiles (tile 0) at x = 6
        for y in 0..20 {
            terrain[6 * 100 + y] = 0;
        }
        let board = StrategicBoard {
            width: 20,
            height: 20,
            occupancy: vec![0u16; 100 * 100],
            terrain,
            traps: vec![0u8; 100 * 100],
            players: [p0, p1],
            neutral_objects: Vec::new(),
            orb_alive: [1, 1],
            active_player: 0,
            time_of_day: 0,
            computer_level: 2,
        };

        let reach = reachable_tiles(&board, 0, 1, 5, 5, 3);
        assert!(reach.contains(&(4, 5)));
        assert!(!reach.contains(&(6, 5)));
        assert!(!reach.contains(&(7, 5)));
        // Border x=2 is out of playable bounds (3..=16)
        assert!(!reach.contains(&(2, 5)));
    }

    #[test]
    fn reachable_tiles_runs_on_real_qgm_save() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../game/SLOT0.QGM");
        let data = std::fs::read(&path).expect("read SLOT0.QGM");
        let saved = SavedGame::parse(&data).expect("parse SLOT0.QGM");
        let board = StrategicBoard::from_saved_game(&saved).expect("board from SLOT0.QGM");

        let u = &board.players[0].units[0];
        let reach = reachable_tiles(
            &board,
            0,
            u.char_type(),
            u.x(),
            u.y(),
            u.move_points(),
        );
        assert!(!reach.is_empty());
    }

    #[test]
    fn execute_move_and_remove_unit_orb_victory() {
        use crate::unit::{Unit, UNIT_SIZE};

        let raw = vec![0u8; PLAYER_UNITS_SIZE];
        let mut p0 = PlayerUnits::from_bytes(&raw).unwrap();
        let mut p1 = PlayerUnits::from_bytes(&raw).unwrap();

        let mut u0_raw = [0u8; UNIT_SIZE];
        u0_raw[0] = 1;
        u0_raw[1] = 1;
        u0_raw[5] = 20;
        u0_raw[6] = 20;
        u0_raw[0x1C..0x1E].copy_from_slice(&5i16.to_le_bytes());
        u0_raw[0x20..0x22].copy_from_slice(&5i16.to_le_bytes());
        p0.units[0] = Unit::from_bytes(&u0_raw).unwrap();

        let mut u1_raw = u0_raw;
        u1_raw[0x1C..0x1E].copy_from_slice(&7i16.to_le_bytes());
        u1_raw[0x20..0x22].copy_from_slice(&5i16.to_le_bytes());
        p1.units[0] = Unit::from_bytes(&u1_raw).unwrap();

        let mut occupancy = vec![0u16; 100 * 100];
        occupancy[5 * 100 + 5] = 1;
        occupancy[7 * 100 + 5] = 101;

        let mut board = StrategicBoard {
            width: 20,
            height: 20,
            occupancy,
            terrain: vec![4u8; 100 * 100],
            traps: vec![0u8; 100 * 100],
            players: [p0, p1],
            neutral_objects: Vec::new(),
            orb_alive: [1, 101],
            active_player: 0,
            time_of_day: 0,
            computer_level: 2,
        };

        assert_eq!(
            execute_strategic_move(&mut board, 0, 0, 6, 5, &mut 3),
            MoveOutcome::Moved
        );
        assert_eq!(board.occupancy_at(5, 5), Some(0));
        assert_eq!(board.occupancy_at(6, 5), Some(1));
        assert_eq!(board.players[0].units[0].x(), 6);

        assert_eq!(
            execute_strategic_move(&mut board, 0, 0, 7, 5, &mut 3),
            MoveOutcome::EnteredCombat {
                defender_unit_id: 101
            }
        );

        // Removing player 1's orbkeeper (101) declares player 0 the winner.
        assert_eq!(remove_unit(&mut board, 101), Some(0));
        assert_eq!(board.orb_alive[1], 0);
        assert_eq!(board.occupancy_at(7, 5), Some(0));
    }

    /// Player 0's Templar at `(5, 5)` on open ground, and one of player 1's units at each place.
    fn field(enemies: &[(u8, i16, i16)]) -> StrategicBoard {
        let empty = || PlayerUnits::from_bytes(&vec![0u8; PLAYER_UNITS_SIZE]).unwrap();
        let mut board = StrategicBoard {
            width: 40,
            height: 40,
            occupancy: vec![0; BOARD_CELLS],
            terrain: vec![4; BOARD_CELLS],
            traps: vec![0; BOARD_CELLS],
            players: [empty(), empty()],
            neutral_objects: Vec::new(),
            orb_alive: [1, 101],
            active_player: 0,
            time_of_day: 0,
            computer_level: 2,
        };
        let mut put = |player: usize, slot: usize, (ct, x, y): (u8, i16, i16)| {
            let mut unit = crate::placement::new_unit(ct, ct).unwrap();
            unit.set_x(x);
            unit.set_y(y);
            board.players[player].units[slot] = unit;
            board.occupancy[x as usize * BOARD_DIM + y as usize] = (player * 100 + slot + 1) as u16;
        };
        put(0, 0, (8, 5, 5));
        for (slot, &enemy) in enemies.iter().enumerate() {
            put(1, slot, enemy);
        }
        board
    }

    fn set_trap(board: &mut StrategicBoard, x: usize, y: usize) {
        board.traps[x * BOARD_DIM + y] = 0x20 | 16;
    }

    #[test]
    fn a_unit_stops_at_the_first_trap_in_its_way() {
        let mut board = field(&[]);
        set_trap(&mut board, 7, 5);
        let route = plan_route(&board, 0, 0, (9, 5), 6, false).unwrap();
        assert_eq!((route.tiles, route.cost), (vec![(6, 5), (7, 5)], 2));
        let outcome = execute_strategic_move(&mut board, 0, 0, 9, 5, &mut 6);
        assert_eq!(outcome, MoveOutcome::TriggeredTrap { trap_byte: 0x30 });
        assert_eq!(position(&board, 1), Some((7, 5)));
    }

    #[test]
    fn it_goes_round_a_trap_it_sees() {
        let mut board = field(&[]);
        set_trap(&mut board, 7, 5);
        let mut seer = crate::placement::new_unit(7, 7).unwrap();
        (seer.set_x(5), seer.set_y(8));
        board.players[0].units[1] = seer;
        board.occupancy[5 * BOARD_DIM + 8] = 2;
        assert!(!reachable_tiles(&board, 0, 8, 5, 5, 6).contains(&(7, 5)));
        let route = plan_route(&board, 0, 0, (9, 5), 6, false).unwrap();
        assert_eq!((route.end(), route.cost), ((9, 5), 6));
    }

    #[test]
    fn it_runs_into_enemies_it_does_not_see() {
        // Out of sight, seven tiles off; the tiles behind it look free.
        let board = field(&[(4, 12, 5)]);
        let mut board2 = board.clone();
        let route = plan_route(&board, 0, 0, (14, 5), 9, false).unwrap();
        assert_eq!((route.end(), route.cost), ((12, 5), 7));
        assert_eq!(
            execute_strategic_move(&mut board2, 0, 0, 14, 5, &mut 9),
            MoveOutcome::EnteredCombat { defender_unit_id: 101 }
        );
        // In sight, it is walked around.
        let board = field(&[(4, 7, 5)]);
        let route = plan_route(&board, 0, 0, (9, 5), 6, false).unwrap();
        assert_eq!((route.end(), route.cost), ((9, 5), 6));
    }

    #[test]
    fn on_alert_it_stops_when_an_enemy_comes_into_sight() {
        let board = field(&[(4, 14, 5)]);
        let route = plan_route(&board, 0, 0, (11, 5), 9, true).unwrap();
        assert_eq!((route.end(), route.cost, route.spotted), ((8, 5), 3, true));
        let route = plan_route(&board, 0, 0, (11, 5), 9, false).unwrap();
        assert_eq!((route.end(), route.spotted), ((11, 5), false));
        // Phantoms go unnoticed, and an enemy in sight is no news.
        let phantom = field(&[(5, 14, 5)]);
        assert!(!plan_route(&phantom, 0, 0, (11, 5), 9, true).unwrap().spotted);
        let near = field(&[(4, 10, 8)]);
        assert!(!plan_route(&near, 0, 0, (8, 5), 9, true).unwrap().spotted);
        assert!(comes_into_sight(&board, 0, (8, 5)) && !comes_into_sight(&board, 0, (7, 5)));
    }

    #[test]
    fn a_march_goes_round_what_it_sees_and_stops_next_to_a_unit() {
        const HALTING: March = March { fights: true, halts: true };
        // Around an enemy in sight, a few tiles a turn.
        let board = field(&[(4, 7, 5)]);
        let route = plan_march(&board, 0, 0, (15, 5), 4, HALTING).unwrap();
        assert_eq!((route.tiles.len(), route.cost), (4, 4));
        assert!(!route.tiles.contains(&(7, 5)));
        // Up to a friend, not onto them, with moves to spare.
        let mut board = field(&[]);
        let mut friend = crate::placement::new_unit(3, 3).unwrap();
        (friend.set_x(9), friend.set_y(5));
        board.players[0].units[1] = friend;
        board.occupancy[9 * BOARD_DIM + 5] = 2;
        let route = plan_march(&board, 0, 0, (9, 5), 6, HALTING).unwrap();
        assert_eq!((route.end(), route.cost), ((8, 5), 3));
        // At the first trap it does not see.
        set_trap(&mut board, 7, 5);
        assert_eq!(plan_march(&board, 0, 0, (9, 5), 6, HALTING).unwrap().end(), (7, 5));
        // A Seer in the army shows it.
        board.players[0].units[1].raw[0] = 7;
        board.players[0].units[1].raw[1] = 7;
        assert!(!plan_march(&board, 0, 0, (9, 5), 6, HALTING).unwrap().tiles.contains(&(7, 5)));
    }

    #[test]
    fn a_march_meets_unseen_enemies_or_goes_round_them() {
        let board = field(&[(4, 12, 5)]);
        let end = |fights, halts| plan_march(&board, 0, 0, (14, 5), 9, March { fights, halts }).unwrap().end();
        assert_eq!((end(true, true), end(true, false)), ((11, 5), (14, 5)));
        let round = plan_march(&board, 0, 0, (14, 5), 15, March { fights: false, halts: true }).unwrap();
        assert_eq!((round.end(), round.cost), ((14, 5), 11));
        // Nobody goes round a Phantom without knowing of it.
        let board = field(&[(5, 8, 5)]);
        let end = |fights| plan_march(&board, 0, 0, (14, 5), 9, March { fights, halts: true }).unwrap().end();
        assert_eq!((end(true), end(false)), ((7, 5), (7, 5)));
    }

    #[test]
    fn a_walker_crosses_water_but_does_not_stop_on_it() {
        let water = (0..=255).find(|&tile| terrain_class(tile) == 3).unwrap();
        let grass = (0..=255).find(|&tile| terrain_class(tile) == 1).unwrap();
        let mut board = field(&[]);
        board.terrain.fill(grass);
        board.terrain[6 * BOARD_DIM + 5] = water;
        // A Seer wades. A Water Elemental may stay.
        let reach = reachable_tiles(&board, 0, 7, 5, 5, 3);
        assert!(reach.contains(&(7, 5)) && !reach.contains(&(6, 5)), "{reach:?}");
        assert!(reachable_tiles(&board, 0, 9, 5, 5, 3).contains(&(6, 5)));
    }

    #[test]
    fn a_way_turns_as_little_as_it_can() {
        let mut board = field(&[]);
        // Water that the way right first would have to go round a tile at a time.
        for (x, y) in [(7, 5), (8, 6), (9, 7)] {
            board.terrain[x * BOARD_DIM + y] = 1;
        }
        let route = plan_route(&board, 0, 0, (9, 9), 15, false).unwrap();
        let turns = route.tiles.windows(3).filter(|w| w[2].0 - w[1].0 != w[1].0 - w[0].0).count();
        assert!(turns <= 1, "{:?}", route.tiles);
    }

    #[test]
    fn trees_stop_walkers_and_nobody_lands_on_them() {
        let mut board = field(&[]);
        board.neutral_objects.push((6, 5, 91));
        for char_type in [3, 12] {
            assert!(!reachable_tiles(&board, 0, char_type, 5, 5, 3).contains(&(6, 5)), "{char_type}");
        }
    }

}
