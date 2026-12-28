//! The computer's turn on the board (`ai_turn` `0x2768C` and what it calls).
//!
//! [`Computer::play`] returns whenever something has to happen outside it: an action, a trap, a
//! battle. Calling it again goes on from there, until the turn is over.

use std::collections::VecDeque;
use std::iter::once;

use dl_net::protocol::GameAction;
use dl_sim::board::{StrategicBoard, BOARD_CELLS, BOARD_DIM};
use dl_assets::save::SavedGame;
use dl_sim::board_ext::{area_banish_or_kill_petrified, equip_ring, promote_to_templar};
use dl_sim::movement::{
    decode_unit_id, execute_strategic_move, in_playable_bounds, plan_route, position,
    reachable_tiles, terrain_class, walk_cost, MoveOutcome,
};
use dl_sim::orders::OrderQueue;
use dl_sim::placement::{can_place_unit, place_unit};
use dl_sim::specials::{find_all_water_target_tiles, find_land_targets_manhattan, IllusionTracker};
use dl_sim::unit::Unit;

use crate::army_setup::{
    assign_templar_escort_slots, deploy_type_row_tiles, find_nearest_deploy_tile, find_water_deploy_tiles,
    og_rand_range, pick_highest_priority_unit_to_deploy, place_initial_traps, pop_next_unit_to_deploy,
    select_templar_slot, CATALOG_COSTS, RING_COMPAT,
};

type Tile = (i16, i16);

/// What the computer thinks of the characters: five tables that lie end to end in the original
/// (`0x983CB`).
#[rustfmt::skip]
const OPINIONS: [i8; 324] = [
    // How much a character is worth in a fight.
    2, 2, 2, 6, 6, 8, 8, 2, 5, 9, 9, 2, 9, 9, 10, 2,
    // How much it wants one dead.
    90, 80, 100, 63, 62, 65, 8, 100, 75, 57, 57, 70, 60, 55, 58, 68,
    // Which of its own keep away from enemies.
    1, 1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1,
    // How far each looks for them.
    6, 10, 10, 6, 6, 6, 10, 10, 6, 6, 6, 6, 6, 6, 6, 6,
    // The number of waypoints, how many go to each, and what one is worth.
    0, 5, 4, 1,
    // How well each does against each other.
    0, 0, 10, -5, -5, -5, -10, 10, 5, -10, -10, -5, -10, -5, -10, -10,
    0, 0, 10, -10, -10, -10, -10, 0, 0, -10, -10, 0, -10, 0, -10, -10,
    -10, -10, 0, -10, -10, -10, -10, 0, -10, -10, -10, -10, -10, 0, -10, -10,
    10, 10, 10, 0, 0, 0, -5, 10, 5, -5, -5, 10, -10, 0, -10, -10,
    10, 10, 10, 0, 0, 0, -5, 10, 5, -5, -5, 10, -10, 0, -10, -10,
    10, 10, 10, 0, 0, 0, 0, 10, 10, 0, 0, 10, 10, 0, -10, -10,
    10, 10, 10, 10, 10, 10, 0, 10, 10, 10, 10, 10, 5, 0, -10, -10,
    -10, -10, -10, -10, -10, -10, -10, 0, -10, -10, -10, -10, -10, 0, -10, -10,
    -10, 0, 5, -10, -10, -10, -10, 10, 0, -10, -10, 0, -10, 0, -10, -10,
    10, 10, 10, 10, 10, 10, 0, 10, 10, 0, 0, 10, 10, 0, -10, -10,
    10, 10, 10, 10, 10, 10, 0, 10, 10, 0, 0, 10, 10, 0, -10, -10,
    0, 0, 0, -10, -10, -10, -10, 0, -5, -10, -10, 0, -10, 0, -10, -10,
    10, 10, 10, 10, 10, 0, 10, 10, 10, 5, 5, 10, 10, 5, -10, -10,
    10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 0, 10, -10,
    10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
const WAYPOINTS: usize = 5;
const PER_WAYPOINT: u8 = 4;

fn opinion(at: usize) -> i32 {
    OPINIONS[at].into()
}
/// Frozen units and rocks cannot be attacked for now.
fn untouchable(unit: &Unit) -> bool {
    unit.char_type() > 15
}
/// Whether a unit may attack in its next turn: a rock can turn back into a Troll, and a frozen unit
/// thaws in the end.
fn may_strike(unit: &Unit) -> bool {
    unit.frozen_turns() <= 1
}
fn worth(char_type: u8) -> i32 {
    opinion(char_type as usize)
}
fn menace(char_type: u8) -> i32 {
    opinion(16 + char_type as usize)
}
fn keeps_away(char_type: u8) -> bool {
    opinion(32 + char_type as usize) != 0
}
fn sight(char_type: u8) -> i16 {
    opinion(48 + char_type as usize) as i16
}
fn chances(char_type: u8, foe: u8) -> i32 {
    opinion(68 + 16 * char_type as usize + foe as usize)
}

/// Who may be called to a squad, at ease and on the alert (`0x9835C`, first and last column).
const CALLED_UP: [[bool; 2]; 16] = [
    [true, true],
    [true, true],
    [true, true],
    [true, true],
    [true, true],
    [true, true],
    [true, true],
    [true, true],
    [true, false],
    [true, true],
    [true, true],
    [true, true],
    [true, true],
    [true, true],
    [true, true],
    [false, true],
];

/// The way each of the eight directions leads, from 1 (`0x98541`), and what a step costs.
const DIRECTIONS: [(Tile, i32); 9] = [
    ((0, 0), 0),
    ((0, -1), 1),
    ((1, -1), 2),
    ((1, 0), 1),
    ((1, 1), 2),
    ((0, 1), 1),
    ((-1, 1), 2),
    ((-1, 0), 1),
    ((-1, -1), 2),
];

/// The form that beats each character: what a Shape Shifter turns into (`0x25E30`), and what a
/// Conjurer calls (`0x25E6C`), with its price in life (`0x25DCC`).
const FORM_AGAINST: [u8; 15] = [10, 10, 10, 6, 3, 5, 10, 3, 9, 10, 9, 11, 5, 13, 14];
const CONJURE_AGAINST: [u8; 15] = [10, 10, 10, 14, 6, 5, 14, 12, 12, 10, 9, 12, 5, 13, 14];
const CONJURE_PRICE: [u8; 15] = [0, 0, 0, 0, 0, 12, 10, 0, 0, 15, 15, 0, 20, 18, 20];
/// How readily an Illusionist picks each form (`0x25EA8`), and its price (`0x25EE8`).
const ILLUSION_ODDS: [i32; 15] = [50, 20, 40, 20, 20, 0, 30, 30, 20, 30, 30, 30, 40, 30, 40];
const ILLUSION_PRICE: [u8; 15] = [8, 5, 5, 8, 8, 10, 15, 5, 5, 10, 10, 5, 20, 12, 20];

/// Something for the game to carry out before [`Computer::play`] goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deed {
    Action(GameAction),
    /// A unit has stepped on this trap.
    Trap { slot: usize, trap_byte: u8 },
    Battle { attacker: u16, defender: u16, at: Tile },
}

/// A move the computer has made, for showing: the board before it, and the way from the start.
pub struct Walked {
    pub before: StrategicBoard,
    pub slot: usize,
    pub path: Vec<Tile>,
    pub after: StrategicBoard,
}

/// What the computer plays with.
pub struct Table<'a> {
    pub player: usize,
    pub board: &'a mut StrategicBoard,
    pub moves: &'a mut [u8],
    pub orders: &'a OrderQueue,
    pub illusions: &'a IllusionTracker,
    /// Takes down its moves, if somebody is watching.
    pub walks: Option<&'a mut Vec<Walked>>,
}

impl Table<'_> {
    fn unit(&self, slot: usize) -> &Unit {
        &self.board.players[self.player].units[slot]
    }
    fn unit_mut(&mut self, slot: usize) -> &mut Unit {
        &mut self.board.players[self.player].units[slot]
    }
    fn foe(&self, slot: usize) -> &Unit {
        &self.board.players[1 - self.player].units[slot]
    }
    fn alive(&self, slot: usize) -> bool {
        !self.unit(slot).is_empty()
    }
    fn id(&self, slot: usize) -> u16 {
        (self.player * 100 + slot + 1) as u16
    }
    fn holds_orb(&self, slot: usize) -> bool {
        self.board.orb_alive[self.player] == self.id(slot)
    }
    fn has_order(&self, slot: usize) -> bool {
        self.orders.order_type_for_unit(self.id(slot)).is_some()
    }
    fn seen(&self) -> Vec<u8> {
        self.board.compute_visibility_grid(self.player)
    }
    fn reach(&self, slot: usize) -> Vec<Tile> {
        let u = self.unit(slot);
        reachable_tiles(self.board, self.player, u.char_type(), u.x(), u.y(), self.moves[slot])
    }
    fn class(&self, (x, y): Tile) -> u8 {
        terrain_class(self.board.terrain_at(x as usize, y as usize).unwrap_or(0))
    }
    fn free_ground(&self, (x, y): Tile) -> bool {
        self.board.occupancy_at(x as usize, y as usize) == Some(0) && !self.board.object_at(x, y) && !matches!(self.class((x, y)), 3 | 6)
    }
    /// Its enemies on the tiles, with their slots, column by column.
    fn foes_on(&self, xs: impl Iterator<Item = i16>, ys: impl Iterator<Item = i16> + Clone) -> Vec<(Tile, usize)> {
        xs.flat_map(|x| ys.clone().map(move |y| (x, y)))
            .filter(|&(x, y)| x >= 0 && y >= 0)
            .filter_map(|(x, y)| {
                let id = self.board.occupancy_at(x as usize, y as usize)?;
                let (owner, slot) = decode_unit_id(id)?;
                (owner != self.player).then_some(((x, y), slot))
            })
            .collect()
    }
}

fn at(tile: Tile) -> usize {
    tile.0 as usize * BOARD_DIM + tile.1 as usize
}
fn place(unit: &Unit) -> Tile {
    (unit.x(), unit.y())
}
fn distance(a: Tile, b: Tile) -> i32 {
    (a.0 - b.0).abs() as i32 + (a.1 - b.1).abs() as i32
}

/// What a unit is after, kept in its own record (`+0x24`), so that it goes with it into a save.
trait Aim {
    /// 1 and up for an enemy, 400 and up for a waypoint, 0 for nothing.
    fn aim(&self) -> u16;
    fn goal(&self) -> Tile;
    fn set_goal(&mut self, goal: Tile);
    fn set_aim(&mut self, aim: u16, goal: Tile, turns: u8);
    /// Turns until it gives up.
    fn patience(&self) -> u8;
    fn facing(&self) -> u8;
    fn turning(&self) -> i8;
    fn set_facing(&mut self, facing: u8, turning: i8);
}

impl Aim for Unit {
    fn aim(&self) -> u16 {
        u16::from_le_bytes([self.raw[0x24], self.raw[0x25]])
    }
    fn goal(&self) -> Tile {
        (self.raw[0x26].into(), self.raw[0x27].into())
    }
    fn set_goal(&mut self, goal: Tile) {
        (self.raw[0x26], self.raw[0x27]) = (goal.0 as u8, goal.1 as u8);
    }
    fn set_aim(&mut self, aim: u16, goal: Tile, turns: u8) {
        self.raw[0x24..0x26].copy_from_slice(&aim.to_le_bytes());
        self.set_goal(goal);
        self.raw[0x28] = turns;
    }
    fn patience(&self) -> u8 {
        self.raw[0x28]
    }
    fn facing(&self) -> u8 {
        self.raw[0x29]
    }
    fn turning(&self) -> i8 {
        self.raw[0x2A] as i8
    }
    fn set_facing(&mut self, facing: u8, turning: i8) {
        (self.raw[0x29], self.raw[0x2A]) = (facing, turning as u8);
    }
}

fn turned(facing: u8, by: i8) -> u8 {
    match facing as i8 + by {
        ..=0 => 8,
        9.. => 1,
        facing => facing as u8,
    }
}

fn step(from: Tile, facing: u8) -> Tile {
    let (d, _) = DIRECTIONS[facing.min(8) as usize];
    (from.0 + d.0, from.1 + d.1)
}

/// The direction that leads back over `(dx, dy)` (`0x272CC`).
fn direction_back(dx: i16, dy: i16) -> u8 {
    match (dx.signum(), dy.signum()) {
        (0, 1) => 1,
        (-1, 1) => 2,
        (-1, 0) => 3,
        (-1, -1) => 4,
        (1, -1) => 6,
        (1, 0) => 7,
        (1, 1) => 8,
        _ => 5,
    }
}

/// Turns back towards the wall for as long as the way there is open (`0x2718C`).
fn hug_wall(from: Tile, facing: u8, turning: i8, open: impl Fn(Tile) -> bool) -> u8 {
    let mut facing = turned(facing, -turning);
    for _ in 0..8 {
        if !open(step(from, facing)) {
            break;
        }
        facing = turned(facing, -turning);
    }
    facing
}

/// A way for a unit from one tile to another, or next to it, that never leads away from it
/// (`0x26C14`).
fn way(t: &Table, slot: usize, from: Tile, goal: Tile) -> Option<Vec<Tile>> {
    let u = t.unit(slot);
    let seen = t.seen();
    let ahead = ((goal.0 - from.0).signum(), (goal.1 - from.1).signum());
    let within = |v: i16, a: i16, b: i16| (a.min(b)..=a.max(b)).contains(&v);
    // Tile, where from, life left for walking.
    let mut steps: Vec<(Tile, usize, u16)> = vec![(from, 0, distance(from, goal) as u16)];
    let mut next = 0;
    while next < steps.len() {
        let (tile, _, left) = steps[next];
        let open = next == 0 || t.board.occupancy[at(tile)] == 0;
        if open {
            for to in [(tile.0, tile.1 + ahead.1), (tile.0 + ahead.0, tile.1)] {
                if within(to.0, from.0, goal.0) && within(to.1, from.1, goal.1) && !steps.iter().any(|s| s.0 == to) {
                    let cost = walk_cost(t.board, t.player, u.char_type(), to, seen[at(to)]);
                    if let Some(cost) = cost.filter(|&cost| cost <= left) {
                        steps.push((to, next, left - cost));
                    }
                }
            }
            if distance(tile, goal) == 1 {
                let mut end = steps.iter().position(|s| s.0 == goal && s.1 == next).unwrap_or(next);
                let mut way = Vec::new();
                while end != 0 {
                    way.push(steps[end].0);
                    end = steps[end].1;
                }
                way.reverse();
                return Some(way);
            }
        }
        next += 1;
    }
    None
}

/// The parts of a turn, in order.
#[derive(Debug, Clone, Copy)]
enum Part {
    LookAround,
    /// The powers of one kind of character.
    Powers(u8),
    /// Everybody deals with the enemies near it: goes for them, or gets away.
    Skirmish,
    WhoIsFree,
    Thieves,
    Posts,
    /// Everybody goes on to where it was sent.
    Marches,
    /// Squads are sent against the enemies in sight.
    Squads,
    Rest,
}

const TURN: [Part; 19] = [
    Part::LookAround,
    Part::Powers(2),
    Part::Skirmish,
    Part::WhoIsFree,
    Part::Thieves,
    Part::Posts,
    Part::Powers(1),
    Part::Powers(0),
    Part::Powers(6),
    Part::Powers(10),
    Part::Powers(14),
    Part::Marches,
    Part::Squads,
    Part::Powers(0),
    Part::Powers(2),
    Part::Powers(10),
    Part::Powers(14),
    Part::Skirmish,
    Part::Rest,
];

/// A trap that one of its Seers found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KnownTrap {
    at: Tile,
    thief: Option<u16>,
}

/// One computer player.
#[derive(Debug, Clone)]
pub struct Computer {
    /// Who was last seen on each tile (255 nobody, 2 a waypoint), and how much that matters.
    owner: Vec<u8>,
    weight: Vec<i16>,
    /// Which of the six formations its waypoints are in, or 0 before it has picked one.
    formation: u8,
    waypoints: [Tile; WAYPOINTS],
    at_waypoint: [u8; WAYPOINTS],
    /// What the units sent against each enemy are worth.
    sent: [u8; 100],
    traps: Vec<KnownTrap>,
    /// Turns it stays on the alert after it has seen an enemy.
    alert: u8,
    /// Creatures its Conjurers made: (creator, creature).
    conjured: Vec<(u16, u16)>,
    seed: u32,

    // How far it is with its turn.
    part: usize,
    next: usize,
    free: [bool; 100],
    squad: VecDeque<usize>,
    prey: Tile,
    /// A march that something interrupted, and how far from its goal it began.
    marching: Option<(usize, Tile, i32)>,
    /// A Seer that has yet to look for traps where it arrived.
    arrived_seer: Option<usize>,
    /// Whether the last move was an attack.
    attacked: bool,
    /// The place it reckons from when it looks for a way.
    cursor: Tile,
    /// A Wizard and its life before its last spell.
    last_spell: Option<(usize, u8)>,
    summoned: Option<(u16, Tile)>,
}

impl Default for Computer {
    fn default() -> Self {
        Self {
            owner: vec![255; BOARD_CELLS],
            weight: vec![-1; BOARD_CELLS],
            formation: 0,
            waypoints: [(0, 0); WAYPOINTS],
            at_waypoint: [0; WAYPOINTS],
            sent: [0; 100],
            traps: Vec::new(),
            alert: 0,
            conjured: Vec::new(),
            seed: 0x2768C,
            part: 0,
            next: 0,
            free: [true; 100],
            squad: VecDeque::new(),
            prey: (0, 0),
            marching: None,
            arrived_seer: None,
            attacked: false,
            cursor: (0, 0),
            last_spell: None,
            summoned: None,
        }
    }
}

impl Computer {
    /// Stirs a number nobody can foresee into its dice.
    pub fn stir(&mut self, chance: u32) {
        self.seed ^= chance;
    }

    /// Writes what it knows into a saved game (`0x4896C`). There is room for one computer.
    pub fn save(&self, saved: &mut SavedGame) {
        let grid = saved.ai_threat_grid.chunks_exact_mut(3);
        for (tile, (&owner, weight)) in grid.zip(self.owner.iter().zip(&self.weight)) {
            tile[0] = owner;
            tile[1..].copy_from_slice(&weight.to_le_bytes());
        }
        saved.d1470_raw.copy_from_slice(&self.sent);
        saved.d1656_raw = self.at_waypoint;
        saved.d98540 = self.alert;
        saved.d15a3_raw.fill(255);
        for (record, trap) in saved.d15a3_raw.chunks_exact_mut(3).zip(&self.traps) {
            let thief = trap.thief.map_or(255, |id| id as u8);
            record.copy_from_slice(&[trap.at.0 as u8, trap.at.1 as u8, thief]);
        }
        saved.unit_info_raw.fill(0);
        for (record, (creator, made)) in saved.unit_info_raw.chunks_exact_mut(5).zip(&self.conjured) {
            record[..2].copy_from_slice(&made.to_le_bytes());
            record[2..4].copy_from_slice(&creator.to_le_bytes());
        }
        saved.num_units_flag = self.conjured.len().min(100) as u8;
        // The original does not save its waypoints, and picks new ones. This is where nobody's
        // moves would go: the formation, and which of the waypoints are still to be taken.
        let left = (0..WAYPOINTS).filter(|&i| self.waypoints[i].0 != 0).fold(0, |bits, i| bits | 8 << i);
        saved.char_moves_left_raw[0] = self.formation | left;
    }

    /// Leaves creatures to a list that has them already.
    pub fn forget_creatures(&mut self, listed: &[(u16, u16)]) {
        self.conjured.retain(|creature| !listed.contains(creature));
    }

    /// Reads what the computer playing for `player` knew (`0x4810C`). `unit_id` finds the player
    /// and the ID of a unit by its number in the file.
    pub fn from_saved_game(
        saved: &SavedGame,
        player: usize,
        unit_id: impl Fn(u16) -> Option<(usize, u16)>,
    ) -> Self {
        let mut computer = Self::default();
        // A scenario in which no computer has played yet.
        if saved.ai_threat_grid.iter().all(|&b| b == 0) {
            return computer;
        }
        for (i, tile) in saved.ai_threat_grid.chunks_exact(3).enumerate() {
            computer.owner[i] = tile[0];
            computer.weight[i] = i16::from_le_bytes([tile[1], tile[2]]);
        }
        computer.sent.copy_from_slice(&saved.d1470_raw);
        computer.at_waypoint = saved.d1656_raw;
        computer.alert = saved.d98540;
        let traps = saved.d15a3_raw.chunks_exact(3).take_while(|r| !matches!(r[0], 0 | 255));
        computer.traps = traps
            .map(|r| KnownTrap {
                at: (r[0].into(), r[1].into()),
                thief: (r[2] != 255).then(|| unit_id(r[2].into())).flatten().map(|(_, id)| id),
            })
            .collect();
        // Illusions are kept elsewhere, and so are the other player's creatures.
        let made = saved.unit_info_raw.chunks_exact(5).take(saved.num_units_flag.into());
        computer.conjured = made
            .filter_map(|r| {
                let (_, made) = unit_id(u16::from_le_bytes([r[0], r[1]]))?;
                let (owner, creator) = unit_id(u16::from_le_bytes([r[2], r[3]]))?;
                (owner == player).then_some((creator, made))
            })
            .collect();
        let formation = saved.char_moves_left_raw[0];
        if let 1..=6 = formation & 7 {
            computer.formation = formation & 7;
            let (width, height) = (saved.map_width as i16, saved.map_height as i16);
            computer.waypoints = waypoints((formation & 7).into(), player, width, height);
            for i in (0..WAYPOINTS).filter(|&i| formation & 8 << i == 0) {
                computer.waypoints[i] = (0, 0);
            }
        }
        computer
    }

    /// The form a Shape Shifter takes to attack a `foe`, if it has the life for it and is not in
    /// it already (`0x2A9F4`).
    pub fn form_against(unit: &Unit, foe: u8) -> Option<u8> {
        let form = *FORM_AGAINST.get(foe as usize)?;
        (unit.true_type() == 15 && unit.hp() > 20 && unit.form() != form).then_some(form)
    }

    fn roll(&mut self, from: i32, to: i32) -> i32 {
        og_rand_range(&mut self.seed, from, to)
    }

    /// Goes on with the turn up to the next deed. `None` when the turn, or the game, is over.
    pub fn play(&mut self, t: &mut Table) -> Option<Deed> {
        if let Some((creator, tile)) = self.summoned.take() {
            let mut made = t.board.occupancy_at(tile.0 as usize, tile.1 as usize).unwrap_or(0);
            if made == 0 {
                // A trap has killed it, or sent it elsewhere.
                let units = t.board.players[t.player].units.iter().enumerate();
                let conjured = units.filter(|(_, u)| !u.is_empty() && u.state_flag_15() == 2).map(|(slot, _)| t.id(slot));
                made = conjured.into_iter().find(|&id| !self.conjured.iter().any(|&(_, known)| known == id)).unwrap_or(0);
            }
            if made != 0 {
                self.conjured.push((creator, made));
            }
        }
        while !t.board.orb_alive.contains(&0) {
            let deed = if let Some((slot, goal, far)) = self.marching.take() {
                self.march_on(t, slot, goal, far)
            } else if let Some(slot) = self.arrived_seer.take() {
                self.look_for_traps(t, slot);
                None
            } else if let Some(slot) = self.squad.pop_front() {
                self.march(t, slot, self.prey)
            } else if let Some(&part) = TURN.get(self.part) {
                self.play_part(t, part)
            } else {
                break;
            };
            if deed.is_some() {
                return deed;
            }
        }
        self.part = 0;
        self.next = 0;
        self.squad.clear();
        self.marching = None;
        None
    }

    fn finish_part(&mut self) {
        self.part += 1;
        self.next = 0;
        self.attacked = false;
    }

    fn play_part(&mut self, t: &mut Table, part: Part) -> Option<Deed> {
        match part {
            Part::LookAround => self.look_around(t),
            Part::WhoIsFree => {
                let column = usize::from(self.alert > 0);
                for slot in 0..100 {
                    let called = CALLED_UP.get(t.unit(slot).char_type() as usize).is_some_and(|c| c[column]);
                    if t.alive(slot) && (!called || t.holds_orb(slot)) {
                        self.free[slot] = false;
                    }
                }
            }
            Part::Posts => self.assign_posts(t),
            Part::Rest => {
                self.seers_look_for_traps(t);
                for (weight, &owner) in self.weight.iter_mut().zip(&self.owner) {
                    *weight = match *weight {
                        w if owner == 2 => w.wrapping_sub(1),
                        w if w > 20 => w - 20,
                        _ => -1,
                    };
                }
            }
            Part::Squads => {
                if self.next == 0 {
                    self.remember_units(t);
                    self.next = 1;
                }
                if self.send_squad(t) {
                    return None;
                }
            }
            _ => {
                let count = if t.board.players[t.player].units.is_empty() { 0 } else { 100 };
                // One that has just attacked goes again.
                if matches!(part, Part::Skirmish) && self.attacked && t.moves[self.next - 1] > 0 {
                    self.next -= 1;
                }
                self.attacked = false;
                if self.next == 0 && matches!(part, Part::Marches) {
                    self.count_sent(t);
                }
                if self.next < count {
                    let slot = self.next;
                    self.next += 1;
                    if !t.alive(slot) {
                        return None;
                    }
                    return match part {
                        Part::Powers(kind) => self.use_power(t, slot, kind),
                        Part::Skirmish => self.skirmish(t, slot),
                        Part::Thieves => self.send_thief(t, slot),
                        _ => self.pursue(t, slot),
                    };
                }
            }
        }
        self.finish_part();
        None
    }

    // Knowledge.

    fn pick_formation(&mut self, board: &StrategicBoard, player: usize) {
        let formation = self.roll(1, 6);
        self.formation = formation as u8;
        self.waypoints = waypoints(formation, player, board.width as i16, board.height as i16);
        for &tile in &self.waypoints {
            (self.owner[at(tile)], self.weight[at(tile)]) = (2, 4);
        }
    }

    /// Places an army it has bought, and gives one unit the Orb (`0x2B8DC`). Returns the units that
    /// are to escort that one.
    pub fn place_army(&mut self, board: &mut StrategicBoard, player: usize, bought: &[u8; 29]) -> Vec<u16> {
        let mut units: [u16; 16] = std::array::from_fn(|i| bought[i].into());
        let (width, height) = (board.width as i32, board.height as i32);
        // Units start in the last quarter of the board, from its front row back.
        let (front, back) = if player == 0 { (height - height / 4, 1) } else { (height / 4 - 1, -1) };
        let rows = if player == 0 { front..=height - 4 } else { 3..=front };
        let place = |computer: &mut Self, board: &mut StrategicBoard, kind: usize, (x, y): (usize, usize)| {
            let slot = place_unit(board, player, kind as u8, kind as u8, x, y)?;
            if kind == 15 {
                // In any form, but with its own figures.
                board.players[player].units[slot].set_char_type(computer.roll(0, 14) as u8);
            }
            Some(slot)
        };

        // Four to go to each waypoint, from as close by as they may start.
        self.pick_formation(board, player);
        let mut wanted = WAYPOINTS as i32 * PER_WAYPOINT as i32;
        let mut misses = 0;
        'guards: while wanted != 0 && misses < 20 {
            misses += 1;
            for i in 0..WAYPOINTS {
                let Some(kind) = pick_highest_priority_unit_to_deploy(&units, &mut self.seed) else {
                    break 'guards;
                };
                let goal = self.waypoints[i];
                let Some(tile) =
                    find_nearest_deploy_tile(board, goal.0.into(), goal.1.into(), *rows.start(), *rows.end())
                else {
                    continue;
                };
                if let Some(slot) = place(self, board, kind, tile) {
                    units[kind] -= 1;
                    board.players[player].units[slot].set_aim(400 + i as u16, goal, 10);
                    self.at_waypoint[i] += 1;
                    wanted -= 1;
                    misses = 0;
                }
            }
        }
        // Seers and Wizards along the front, and Water Elementals in the water.
        for kind in [7, 0] {
            for tile in deploy_type_row_tiles(board, player, front, units[kind].into()) {
                if place(self, board, kind, tile).is_some() {
                    units[kind] -= 1;
                }
            }
        }
        for tile in find_water_deploy_tiles(board, player, front, units[9].into()) {
            if place(self, board, 9, tile).is_some() {
                units[9] -= 1;
            }
        }
        // The rest on every other tile from the front back, then on those in between. The original
        // loses each unit whose tile is taken (BF-14).
        let depth = *rows.end() - *rows.start();
        let tiles = [3, 4].into_iter().flat_map(|first| {
            (0..=depth).flat_map(move |row| (first..=width - 4).step_by(2).map(move |x| (x, front + row * back)))
        });
        for (x, y) in tiles.map(|(x, y)| (x as usize, y as usize)) {
            if can_place_unit(board, 0, 0, x, y) {
                let Some(kind) = pop_next_unit_to_deploy(&mut units) else {
                    break;
                };
                place(self, board, kind, (x, y));
            }
        }

        let id = |slot: usize| (player * 100 + slot + 1) as u16;
        let army = |board: &StrategicBoard| -> Vec<(u16, u8)> {
            let units = board.players[player].units.iter().enumerate();
            units.filter(|(_, u)| !u.is_empty()).map(|(slot, u)| (id(slot), u.char_type())).collect()
        };
        let placed = army(board);
        let Some(holder) = select_templar_slot(&placed, &mut self.seed).map(|i| placed[i].0) else {
            return Vec::new();
        };
        board.orb_alive[player] = holder;
        let own = &mut board.players[player].units;
        let unit = &mut own[(holder as usize - 1) % 100];
        unit.set_aim(0, (0, 0), 0);
        // The original forgets the strength the Orb gives (BF-15).
        promote_to_templar(unit, &mut [0; 6]);
        let mut idle: Vec<(u16, u8, bool)> = own
            .iter()
            .enumerate()
            .filter(|(_, u)| !u.is_empty())
            .map(|(slot, u)| (id(slot), u.true_type(), u.aim() != 0))
            .collect();
        let escorts = assign_templar_escort_slots(&mut idle, holder, &mut self.seed);

        let mut tries = 100;
        for ring in 0..6 {
            let mut left = bought[23 + ring];
            while left > 0 && tries > 0 {
                let (id, kind) = placed[self.roll(0, placed.len() as i32 - 1) as usize];
                let unit = &mut own[(id as usize - 1) % 100];
                if RING_COMPAT[ring][kind as usize] && equip_ring(unit, id, holder, ring) {
                    left -= 1;
                    tries = 100;
                } else {
                    tries -= 1;
                }
            }
        }
        let mut traps: [u16; 7] = std::array::from_fn(|i| bought[16 + i].into());
        place_initial_traps(board, player, &mut traps, &mut self.seed);
        escorts.into_iter().map(|i| idle[i].0).collect()
    }

    fn look_around(&mut self, t: &mut Table) {
        if self.waypoints[0].0 == 0 {
            self.pick_formation(t.board, t.player);
        }
        self.free = [true; 100];
        if self.remember_units(t) {
            self.alert = 3;
        }
        self.alert = self.alert.saturating_sub(1);
        self.seers_look_for_traps(t);
    }

    /// Notes who stands where, as far as it sees (`0x2623C`). Returns whether there are enemies.
    fn remember_units(&mut self, t: &Table) -> bool {
        let seen = t.seen();
        let mut enemies = false;
        for x in 0..t.board.width as usize {
            for y in 0..t.board.height as usize {
                let tile = x * BOARD_DIM + y;
                if seen[tile] & 2 == 0 {
                    continue;
                }
                let Some((owner, slot)) = decode_unit_id(t.board.occupancy[tile]) else {
                    continue;
                };
                let kind = t.board.players[owner].units[slot].form() as i16;
                self.owner[tile] = owner as u8;
                self.weight[tile] = kind + if owner != t.player { 100 } else { 0 };
                enemies |= owner != t.player;
            }
        }
        enemies
    }

    fn seers_look_for_traps(&mut self, t: &mut Table) {
        for slot in 0..t.board.players[t.player].units.len() {
            if t.alive(slot) && t.unit(slot).true_type() == 7 {
                self.look_for_traps(t, slot);
            }
        }
    }

    /// Notes the enemy's traps around a unit (`0x29060`).
    fn look_for_traps(&mut self, t: &mut Table, slot: usize) {
        let (cx, cy) = place(t.unit(slot));
        for tile in (cx - 6..cx + 6).flat_map(|x| (cy - 6..cy + 6).map(move |y| (x, y))) {
            if !in_playable_bounds(t.board, tile.0, tile.1) || self.traps.len() == 50 {
                continue;
            }
            let trap = &mut t.board.traps[at(tile)];
            if *trap != 0
                && usize::from(*trap & 0x20 != 0) != t.player
                && !self.traps.iter().any(|known| known.at == tile)
            {
                self.traps.push(KnownTrap { at: tile, thief: None });
                *trap |= 0x40;
            }
        }
    }

    // Walking.

    /// The tile closest to `goal`, if it is no further from it than the cursor (`0x26988`).
    fn closest(&self, t: &Table, tiles: &[Tile], goal: Tile) -> Option<Tile> {
        let mut best = distance(self.cursor, goal);
        let mut found = None;
        for &tile in tiles {
            let d = distance(tile, goal);
            if self.owner[at(tile)] as usize == t.player || d > best {
                continue;
            }
            let aside = tile.0 != goal.0 && tile.1 != goal.1;
            let bend = (self.cursor.0 - tile.0).abs() - (self.cursor.1 - tile.1).abs();
            if d < best || aside && bend.abs() <= 1 {
                best = d;
                found = Some(tile);
            }
        }
        found
    }

    /// How long the way round an obstacle is, turning one way (`0x28710`).
    fn way_round(&self, t: &Table, slot: usize, goal: Tile, turning: i8) -> i32 {
        let (mut cost, mut steps) = (0, 25);
        let (mut here, mut facing) = (place(t.unit(slot)), t.unit(slot).facing());
        for _ in 0..150 {
            if steps == 0 {
                return cost;
            }
            let to = step(here, facing);
            if !t.free_ground(to) {
                facing = turned(facing, turning);
                continue;
            }
            here = to;
            cost += DIRECTIONS[facing.min(8) as usize].1;
            facing = hug_wall(to, facing, turning, |tile| t.free_ground(tile));
            steps -= 1;
            if let Some(way) = way(t, slot, here, goal) {
                return cost + way.len() as i32;
            }
        }
        10_000
    }

    /// Feels its way along a wall from the cursor (`0x26AEC`).
    fn along_wall(&mut self, t: &mut Table, slot: usize, reach: &[Tile]) -> Option<Tile> {
        let mut left = t.moves[slot] as i32;
        let (mut facing, turning) = (t.unit(slot).facing(), t.unit(slot).turning());
        let (mut found, mut tries) = (None, 8);
        while tries > 0 {
            let to = step(self.cursor, facing);
            let cost = DIRECTIONS[facing.min(8) as usize].1;
            if reach.contains(&to) && left >= cost {
                self.cursor = to;
                left -= cost;
                found = Some(to);
                facing = hug_wall(to, facing, turning, |tile| reach.contains(&tile));
                tries = 8;
            } else {
                facing = turned(facing, turning);
            }
            tries -= 1;
        }
        t.unit_mut(slot).raw[0x29] = facing;
        found
    }

    /// Moves a unit to a tile it can reach (`0x2918C`).
    fn go(&mut self, t: &mut Table, slot: usize, to: Tile) -> Option<Deed> {
        if self.cursor.0 >= 0 && self.cursor.1 >= 0 {
            (self.owner[at(self.cursor)], self.weight[at(self.cursor)]) = (255, -1);
        }
        self.attacked = t.board.occupancy[at(to)] != 0;
        let watched = t.walks.is_some().then(|| {
            let route = plan_route(t.board, t.player, slot, to, t.moves[slot], false);
            let path = once(place(t.unit(slot))).chain(route.into_iter().flat_map(|route| route.tiles)).collect();
            (t.board.clone(), path)
        });
        let deed = self.make_move(t, slot, to);
        if let (Some(walks), Some((before, path))) = (&mut t.walks, watched) {
            walks.push(Walked { before, slot, path, after: t.board.clone() });
        }
        deed
    }

    fn make_move(&mut self, t: &mut Table, slot: usize, to: Tile) -> Option<Deed> {
        match execute_strategic_move(t.board, t.player, slot, to.0, to.1, &mut t.moves[slot]) {
            MoveOutcome::EnteredCombat { defender_unit_id } => Some(Deed::Battle {
                attacker: t.id(slot),
                defender: defender_unit_id,
                at: position(t.board, defender_unit_id).unwrap_or(to),
            }),
            MoveOutcome::TriggeredTrap { trap_byte } => Some(Deed::Trap { slot, trap_byte }),
            MoveOutcome::Invalid => {
                t.moves[slot] = 0;
                None
            }
            _ => {
                if t.unit(slot).is_true_seer() {
                    let (x, y) = place(t.unit(slot));
                    area_banish_or_kill_petrified(t.board, x, y, t.player);
                }
                None
            }
        }
    }

    /// Moves a unit towards a place (`0x283C4`).
    fn march(&mut self, t: &mut Table, slot: usize, goal: Tile) -> Option<Deed> {
        if t.moves[slot] == 0 || !t.alive(slot) {
            return None;
        }
        self.cursor = place(t.unit(slot));
        let reach = t.reach(slot);
        let far = !reach.contains(&goal);
        let to = if t.unit(slot).facing() != 0 && far {
            if let Some(way) = way(t, slot, self.cursor, goal) {
                t.unit_mut(slot).set_facing(0, 0);
                let end = way.len().min(t.moves[slot] as usize);
                end.checked_sub(1).map(|i| way[i]).filter(|tile| reach.contains(tile))
            } else {
                self.along_wall(t, slot, &reach)
            }
        } else {
            t.unit_mut(slot).set_facing(0, 0);
            self.closest(t, &reach, goal)
        };
        self.marching = Some((slot, goal, distance(place(t.unit(slot)), goal)));
        to.and_then(|to| self.go(t, slot, to))
    }

    /// The rest of a march: with moves left and no closer, it is stuck, and looks for a way round.
    fn march_on(&mut self, t: &mut Table, slot: usize, goal: Tile, far: i32) -> Option<Deed> {
        if t.moves[slot] == 0 || !t.alive(slot) || t.unit(slot).facing() != 0 {
            return None;
        }
        let here = place(t.unit(slot));
        // One next to somebody it cannot attack yet waits there.
        let waits = distance(here, goal) == 1 && t.board.occupancy[at(goal)] != 0;
        if distance(here, goal) < far || waits {
            return None;
        }
        self.cursor = here;
        let back = direction_back(self.cursor.0 - goal.0, self.cursor.1 - goal.1);
        t.unit_mut(slot).set_facing(back, 0);
        let unreachable = matches!(t.class(goal), 3 | 6);
        let left = unreachable || self.way_round(t, slot, goal, -1) < self.way_round(t, slot, goal, 1);
        t.unit_mut(slot).set_facing(back, if left { -1 } else { 1 });
        let reach = t.reach(slot);
        let to = self.along_wall(t, slot, &reach)?;
        self.go(t, slot, to)
    }

    // Who goes where.

    /// The free unit that can get closest to a place (`0x274B0`).
    fn best_for(&self, t: &Table, goal: Tile) -> Option<usize> {
        let ours = |tile: &Tile| self.owner[at(*tile)] as usize == t.player;
        (0..100)
            .filter(|&slot| self.free[slot] && t.moves[slot] > 0 && t.alive(slot))
            .filter_map(|slot| {
                let reach = t.reach(slot);
                let nearest = reach.iter().filter(|tile| !ours(tile)).map(|&tile| distance(tile, goal)).min()?;
                Some((nearest, slot))
            })
            .min()
            .map(|(_, slot)| slot)
    }

    /// Lets a unit forget what it was after, and with `all` everybody else who was (`0x27E6C`).
    fn forget(&mut self, t: &mut Table, slot: usize, all: bool) {
        let aim = t.unit(slot).aim();
        if all {
            for unit in &mut t.board.players[t.player].units {
                if unit.aim() == aim && !unit.is_empty() {
                    unit.raw[0x24..0x2B].fill(0);
                }
            }
            if (1..400).contains(&aim) {
                self.sent[aim as usize - 1] = 0;
            }
        }
        t.unit_mut(slot).raw[0x24..0x2B].fill(0);
    }

    fn assign_posts(&mut self, t: &mut Table) {
        // With nobody about, Seers go looking for traps at the far end of the board. The original
        // sends the first player's to its own end (`0x27D28`, BF-13).
        let far_end = if t.player == 0 { 10 } else { t.board.height as i16 - 10 };
        if self.alert == 0 {
            for slot in 0..100 {
                let u = t.unit(slot);
                if !u.is_empty() && u.char_type() == 7 && u.aim() == 0 {
                    let goal = (u.x(), far_end);
                    t.unit_mut(slot).set_aim(406, goal, 8);
                    self.free[slot] = false;
                }
            }
        }
        for i in 0..WAYPOINTS {
            if self.at_waypoint[i] >= PER_WAYPOINT || self.waypoints[i].0 == 0 {
                continue;
            }
            while let Some(slot) = self.best_for(t, self.waypoints[i]) {
                self.free[slot] = false;
                if !t.has_order(slot) && t.unit(slot).aim() == 0 {
                    t.unit_mut(slot).set_aim(400 + i as u16, self.waypoints[i], 5);
                    self.at_waypoint[i] += 1;
                    break;
                }
            }
        }
    }

    /// Adds up what is out against each enemy, and calls back those whose enemy is dead (`0x27984`).
    fn count_sent(&mut self, t: &mut Table) {
        self.sent = [0; 100];
        for slot in 0..100 {
            let aim = t.unit(slot).aim();
            if !(1..400).contains(&aim) {
                continue;
            }
            let foe = aim as usize - 1;
            if t.board.players[1 - t.player].units.get(foe).is_some_and(|u| !u.is_empty()) {
                self.sent[foe] = self.sent[foe].wrapping_add(worth(t.unit(slot).form()) as u8);
            } else {
                self.forget(t, slot, false);
            }
        }
    }

    /// One unit's step towards what it is after (`0x280F0`).
    fn pursue(&mut self, t: &mut Table, slot: usize) -> Option<Deed> {
        let aim = t.unit(slot).aim();
        if aim == 0 {
            return None;
        }
        if t.unit(slot).patience() == 0 {
            if let Some(count) = (aim as usize).checked_sub(400).and_then(|i| self.at_waypoint.get_mut(i)) {
                *count = count.saturating_sub(1);
            }
            self.forget(t, slot, aim < 400);
            return None;
        }
        let here = place(t.unit(slot));
        if aim < 400 {
            let foe = place(t.foe(aim as usize - 1));
            if here == foe {
                self.forget(t, slot, true);
                return None;
            }
            if t.seen()[at(foe)] & 2 != 0 {
                t.unit_mut(slot).set_goal(foe);
            }
        } else if here == t.unit(slot).goal() {
            self.forget(t, slot, true);
            // Once the first is taken, it picks a new formation.
            if let Some(i) = self.waypoints.iter().position(|&waypoint| waypoint == here) {
                (self.waypoints[i], self.at_waypoint[i]) = ((0, 0), 0);
            }
            return None;
        }
        t.unit_mut(slot).raw[0x28] -= 1;
        if let Some(to) = self.leap(t, slot) {
            return Some(Deed::Action(GameAction::Teleport { slot: slot as u8, x: to.0 as u8, y: to.1 as u8 }));
        }
        if t.unit(slot).char_type() == 7 {
            self.arrived_seer = Some(slot);
        }
        let goal = t.unit(slot).goal();
        self.march(t, slot, goal)
    }

    /// Where a Water Elemental or a Wraith teleports to on its way (`0x2A7A4`, `0x2A8B0`).
    fn leap(&mut self, t: &Table, slot: usize) -> Option<Tile> {
        let (u, moves) = (t.unit(slot), t.moves[slot]);
        let (here, goal) = (place(u), u.goal());
        // The original also lets a Shape Shifter in one of these forms teleport. Nobody else's can.
        if moves as i32 >= distance(here, goal) || u.char_type() != u.true_type() {
            return None;
        }
        let from = (here.0 as i32, here.1 as i32);
        let tiles = match u.char_type() {
            9 if t.class(here) == 3 && u.hp() > 40 => find_all_water_target_tiles(t.board, t.player, from, true),
            13 if u.move_points() > moves && u.hp() > 54 => {
                find_land_targets_manhattan(t.board, t.player, from, u.hp() as i32 - 40, true)
            }
            _ => return None,
        };
        self.cursor = here;
        self.closest(t, &tiles, goal)
    }

    /// Sends units against the enemy that matters most (`0x27408`, `0x27F44`), if there are not
    /// enough after it yet. A frozen one may have thawed by the time they are there, but a rock can
    /// stay one for good. Returns whether there may be more to do.
    fn send_squad(&mut self, t: &mut Table) -> bool {
        let mut best = (99, (0, 0));
        for x in 3..t.board.width as i16 - 3 {
            for y in 3..t.board.height as i16 - 3 {
                let tile = at((x, y));
                if self.weight[tile] > best.0 && self.owner[tile] as usize != t.player {
                    best = (self.weight[tile], (x, y));
                }
            }
        }
        let (weight, goal) = best;
        if weight < 100 {
            return false;
        }
        self.weight[at(goal)] = 80;
        let Some((owner, foe)) = decode_unit_id(t.board.occupancy[at(goal)]) else {
            return true;
        };
        if owner == t.player || t.foe(foe).is_rock() || self.sent[foe] as i32 >= 2 * worth(t.foe(foe).form()) {
            return true;
        }
        let kind = t.foe(foe).form();
        let mut needed = 2 * worth(kind);
        self.prey = goal;
        while needed > 0 && self.squad.len() < 5 {
            let Some(slot) = self.best_for(t, goal) else {
                break;
            };
            self.free[slot] = false;
            let (own, aim) = (t.unit(slot).form(), t.unit(slot).aim());
            if chances(own, kind) >= 0 && (aim == 0 || aim >= 400) {
                needed -= worth(own);
                self.sent[foe] = self.sent[foe].wrapping_add(worth(own) as u8);
                t.unit_mut(slot).set_aim(foe as u16 + 1, goal, 5);
                self.squad.push_back(slot);
            }
        }
        true
    }

    /// The enemy within six steps it most wants dead (`0x28A74`).
    fn target_near(&self, t: &Table, slot: usize) -> Option<usize> {
        let (u, seen) = (t.unit(slot), t.seen());
        let here = place(u);
        let mut best: Option<(i32, i32, usize)> = None;
        for (tile, foe) in t.foes_on(here.0 - 6..=here.0 + 6, here.1 - 6..=here.1 + 6) {
            let kind = t.foe(foe).form();
            let (want, d) = (menace(kind), distance(here, tile));
            if seen[at(tile)] & 2 != 0
                && !untouchable(t.foe(foe))
                && chances(u.form(), kind) != -10
                && d <= 6
                && best.is_none_or(|(w, near, _)| want > w || want == w && d < near)
            {
                best = Some((want, d, foe));
            }
        }
        best.map(|(.., foe)| foe)
    }

    /// A unit with enemies near it goes for one, or gets away from those it fears (`0x26360`).
    fn skirmish(&mut self, t: &mut Table, slot: usize) -> Option<Deed> {
        if t.moves[slot] == 0 {
            return None;
        }
        let (own, here) = (t.unit(slot).form(), place(t.unit(slot)));
        let (r, seen) = (sight(own), t.seen());
        let foes: Vec<(Tile, usize)> = t
            .foes_on(here.0 - r..=here.0 + r, here.1 - r..=here.1 + r)
            .into_iter()
            .filter(|&(tile, _)| in_playable_bounds(t.board, tile.0, tile.1) && seen[at(tile)] & 2 != 0)
            .collect();
        if foes.is_empty() {
            return None;
        }
        self.cursor = here;
        let reach = t.reach(slot);
        let feared: Vec<Tile> =
            foes.iter().filter(|f| may_strike(t.foe(f.1)) && chances(own, t.foe(f.1).form()) < 0).map(|f| f.0).collect();
        let danger = |tile: &Tile| feared.iter().filter(|&&foe| distance(foe, *tile) < 7).count();
        let least = reach.iter().map(danger).min().unwrap_or(0);
        let safest: Vec<Tile> = reach.iter().copied().filter(|tile| danger(tile) == least).collect();
        let foe = self.target_near(t, slot);
        let dull = foe.is_some_and(|foe| menace(t.foe(foe).form()) < 50);
        if safest.len() < reach.len() && (dull || keeps_away(own) || t.holds_orb(slot)) {
            let pick = self.roll(0, safest.len() as i32 - 1) as usize;
            return self.go(t, slot, safest[pick]);
        }
        let goal = place(t.foe(foe?));
        let aim = t.unit(slot).aim();
        if aim == 0 || aim >= 400 { self.march(t, slot, goal) } else { None }
    }

    /// Thieves go to the traps the Seers found, and work on their locks (`0x28C34`).
    fn send_thief(&mut self, t: &Table, slot: usize) -> Option<Deed> {
        let u = t.unit(slot);
        if self.traps.is_empty() || u.char_type() != 11 || t.holds_orb(slot) || t.has_order(slot) {
            return None;
        }
        let (id, here) = (t.id(slot), place(u));
        if let Some(i) = self.traps.iter().position(|trap| trap.thief == Some(id)) {
            let tile = self.traps[i].at;
            if t.board.traps[at(tile)] == 0 {
                return None;
            }
            let success = self.roll(0, 100) >= 20;
            if success {
                self.traps.remove(i);
            }
            let (x, y) = (tile.0 as u8, tile.1 as u8);
            return Some(Deed::Action(GameAction::DisarmResult { slot: slot as u8, x, y, success }));
        }
        let trap = self.traps.iter_mut().filter(|trap| trap.thief.is_none()).min_by_key(|trap| distance(trap.at, here))?;
        let (x, y) = trap.at;
        let beside = (x - 1..=x + 1)
            .flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y)))
            .filter(|&tile| t.board.occupancy[at(tile)] == 0 && !t.board.object_at(tile.0, tile.1))
            .min_by_key(|&tile| distance(tile, here))?;
        trap.thief = Some(id);
        Some(Deed::Action(GameAction::IssueOrder {
            unit_id: id,
            order_type: 16,
            x: beside.0 as u8,
            y: beside.1 as u8,
            target_unit_id: 0,
        }))
    }

    // Powers.

    /// A free tile next to a unit: the one closest to `towards`, or any (`0x2AE70`). The original
    /// keeps off every trap; ours only off its own and those it knows of (BF-38).
    fn room_beside(&mut self, t: &Table, (cx, cy): Tile, towards: Option<Tile>) -> Option<Tile> {
        let mut found: Option<Tile> = None;
        for tile in (cx - 1..=cx + 1).flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y))) {
            let trap = t.board.traps[at(tile)];
            let avoided = trap != 0 && (usize::from(trap & 0x20 != 0) == t.player || trap & 0x40 != 0);
            if !in_playable_bounds(t.board, tile.0, tile.1) || !t.free_ground(tile) || avoided {
                continue;
            }
            let better = match (found, towards) {
                (None, _) => true,
                (Some(old), Some(goal)) => distance(tile, goal) < distance(old, goal),
                (Some(_), None) => self.roll(1, 100) < 30,
            };
            if better {
                found = Some(tile);
            }
        }
        found
    }

    /// Whether a unit may make another creature: it can have three (`0x2AD74`).
    fn can_make_more(&self, t: &Table, slot: usize) -> bool {
        let id = t.id(slot);
        let lives = |made: u16| {
            decode_unit_id(made).is_some_and(|(p, s)| t.board.players[p].units.get(s).is_some_and(|u| u.state_flag_15() != 0))
        };
        let made = t.illusions.entries.iter().chain(&self.conjured).filter(|e| e.0 == id && lives(e.1)).count();
        made <= 2 && t.board.find_free_unit_slot(t.player).is_some()
    }

    /// Lets one unit use its power, if it is of this kind and sees fit (`0x29D5C`).
    fn use_power(&mut self, t: &mut Table, slot: usize, kind: u8) -> Option<Deed> {
        let u = t.unit(slot);
        let able = !u.is_zombie() && u.state_flag_15() == 0 && !u.is_insane() && !u.is_frozen();
        if u.true_type() != kind || !able {
            return None;
        }
        let (life, here) = (u.hp(), place(u));
        let id = slot as u8;
        let square = |r: i16| (here.0 - r..=here.0 + r, here.1 - r..=here.1 + r);
        let action = match kind {
            0 if life > 10 && self.last_spell != Some((slot, life)) => {
                let (seen, (xs, ys)) = (t.seen(), square(6));
                let mut best: Option<(i32, Tile)> = None;
                for (tile, foe) in t.foes_on(xs, ys) {
                    let foe = t.foe(foe);
                    let want = menace(foe.form()) >> u8::from(foe.is_zombie() || foe.is_frozen());
                    if seen[at(tile)] & 2 != 0 && !foe.is_rock() && best.is_none_or(|(w, _)| want > w) {
                        best = Some((want, tile));
                    }
                }
                let (x, y) = best?.1;
                // It goes on for as long as it has the life.
                self.last_spell = Some((slot, life));
                self.next = slot;
                GameAction::WizardFreeze { slot: id, x: x as u8, y: y as u8 }
            }
            1 if life > 20 && self.can_make_more(t, slot) => {
                let (x, y) = self.room_beside(t, here, None)?;
                let form = loop {
                    let form = self.roll(0, 14) as usize;
                    if self.roll(1, 100) < ILLUSION_ODDS[form] && life > ILLUSION_PRICE[form] {
                        break form;
                    }
                };
                let cost = ILLUSION_PRICE[form];
                GameAction::Summon { slot: id, form: form as u8, x: x as u8, y: y as u8, cost, conjure: false }
            }
            2 if life > 20 && self.can_make_more(t, slot) => {
                let seen = t.seen();
                let (foe, against) = t
                    .foes_on(here.0 - 6..here.0 + 6, here.1 - 6..here.1 + 6)
                    .into_iter()
                    .filter(|&(tile, _)| in_playable_bounds(t.board, tile.0, tile.1) && seen[at(tile)] & 2 != 0)
                    .map(|(tile, foe)| (tile, t.foe(foe).char_type()))
                    .filter(|&(_, kind)| kind < 16)
                    .min_by_key(|&(tile, _)| distance(tile, here))?;
                let form = *CONJURE_AGAINST.get(against as usize)?;
                let (x, y) = self.room_beside(t, here, Some(foe))?;
                self.summoned = Some((t.id(slot), (x, y)));
                let cost = CONJURE_PRICE[form as usize];
                GameAction::Summon { slot: id, form, x: x as u8, y: y as u8, cost, conjure: true }
            }
            6 if life > 20 && u.aim() == 0 => {
                let (rock, reach) = (u.char_type() > 20, u.move_points() as i32 + 1);
                // A Phantom it cannot see does not count (BF-32).
                let seen = t.seen();
                let near = t
                    .foes_on(here.0 - 6..here.0 + 6, here.1 - 6..here.1 + 6)
                    .into_iter()
                    .filter(|&(tile, _)| in_playable_bounds(t.board, tile.0, tile.1) && seen[at(tile)] & 2 != 0)
                    .map(|(tile, _)| distance(tile, here))
                    .min();
                let change = match near {
                    _ if rock => near.is_some_and(|d| reach >= d) || self.roll(1, 100) < 15,
                    None => self.roll(1, 100) < 30,
                    Some(_) => false,
                };
                if !change {
                    return None;
                }
                GameAction::TrollToggle { slot: id }
            }
            10 if !t.holds_orb(slot) => {
                // What it would cost either side, in gold.
                let mut loss = [0, 0];
                loss[t.player] = CATALOG_COSTS[10] as i32;
                let seen = t.seen();
                for (dx, dy) in (-3..=3i16).flat_map(|dx| (dx.abs() - 3..=3 - dx.abs()).map(move |dy| (dx, dy))) {
                    let (x, y) = (here.0 + dx, here.1 + dy);
                    let found = t.board.occupancy_at(x as usize, y as usize).and_then(decode_unit_id);
                    if let Some((owner, slot)) = found.filter(|_| (dx, dy) != (0, 0) && seen[at((x, y))] & 2 != 0) {
                        let kind = t.board.players[owner].units[slot].char_type();
                        if kind < 16 && kind != 10 {
                            loss[owner] += CATALOG_COSTS[kind as usize] as i32;
                        }
                    }
                }
                if 3 * loss[t.player] >= loss[1 - t.player] {
                    return None;
                }
                GameAction::FireNova { slot: id }
            }
            14 if life > 70 => {
                let (seen, (xs, ys)) = (t.seen(), square(3));
                let near = t.foes_on(xs, ys).iter().filter(|f| seen[at(f.0)] & 2 != 0).count() as i32;
                if near == 0 || self.roll(1, 100) >= life as i32 - 50 + 3 * near * near {
                    return None;
                }
                GameAction::DemonScream { slot: id }
            }
            _ => return None,
        };
        Some(Deed::Action(action))
    }
}

/// Five places to advance to on the enemy's side of the board, in one of six formations
/// (`0x27A3C`). The deepest lie at the enemy's end.
pub fn waypoints(formation: i32, player: usize, width: i16, height: i16) -> [Tile; WAYPOINTS] {
    let across = (width - 6) / 5;
    let step = (height - 7 - height / 3) / 5;
    let (end, back) = if player == 0 { (7, step) } else { (height - 7, -step) };
    let depth: [i16; WAYPOINTS] = match formation {
        1 => [0, 1, 2, 3, 4],
        2 => [4, 3, 2, 1, 0],
        3 => [0, 2, 4, 2, 0],
        4 => [4, 2, 0, 2, 4],
        5 => [0; 5],
        _ => [0, 3, 0, 3, 0],
    };
    std::array::from_fn(|i| (width / 2 + (i as i16 - 2) * across, end + depth[i] * back))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dl_sim::placement::is_in_placement_zone;
    use dl_sim::unit::{PlayerUnits, PLAYER_UNITS_SIZE};

    struct Field {
        board: StrategicBoard,
        moves: Vec<u8>,
        orders: OrderQueue,
        illusions: IllusionTracker,
        computer: Computer,
    }

    /// Open ground, with the computer as the second player. Both Orb Holders stand far off.
    fn field(ours: &[(u8, i16, i16)], theirs: &[(u8, i16, i16)]) -> Field {
        let empty = PlayerUnits::from_bytes(&vec![0u8; PLAYER_UNITS_SIZE]).unwrap();
        let mut board = StrategicBoard {
            width: 40,
            height: 40,
            occupancy: vec![0; BOARD_CELLS],
            terrain: vec![4; BOARD_CELLS],
            traps: vec![0; BOARD_CELLS],
            players: [empty.clone(), empty],
            neutral_objects: Vec::new(),
            orb_alive: [100, 200],
            active_player: 1,
            time_of_day: 0,
            computer_level: 2,
        };
        for (player, units) in [(1, ours), (0, theirs)] {
            for &(kind, x, y) in units {
                place_unit(&mut board, player, kind, kind, x as usize, y as usize).unwrap();
            }
        }
        let moves = board.players[1].units.iter().map(dl_sim::turn::compute_unit_turn_moves).collect();
        Field { board, moves, orders: OrderQueue::default(), illusions: IllusionTracker::default(), computer: Computer::default() }
    }

    impl Field {
        fn with<R>(&mut self, f: impl FnOnce(&mut Computer, &mut Table) -> R) -> R {
            let Field { board, moves, orders, illusions, computer } = self;
            f(computer, &mut Table { player: 1, board, moves, orders, illusions, walks: None })
        }
        fn unit(&mut self, slot: usize) -> &mut Unit {
            &mut self.board.players[1].units[slot]
        }
    }

    #[test]
    fn waypoints_lie_across_the_board() {
        assert_eq!(waypoints(1, 0, 36, 36), [(6, 7), (12, 10), (18, 13), (24, 16), (30, 19)]);
        assert_eq!(waypoints(2, 1, 36, 36)[0], (6, 17));
        assert_eq!(waypoints(2, 1, 36, 36)[4], (30, 29));
    }

    #[test]
    fn directions_lead_where_the_unit_wants_to_go() {
        for goal in [(5, 9), (9, 9), (9, 5), (9, 1), (5, 1), (1, 1), (1, 5), (1, 9)] {
            let to = step((5, 5), direction_back(5 - goal.0, 5 - goal.1));
            assert_eq!(((to.0 - 5).signum(), (to.1 - 5).signum()), ((goal.0 - 5i16).signum(), (goal.1 - 5i16).signum()));
        }
    }

    #[test]
    fn a_squad_goes_for_the_enemy_in_sight() {
        // An Orc is worth 6, so that two more are sent against it, but no Wizard, whom it beats.
        let mut f = field(&[(3, 10, 14), (3, 11, 14), (3, 12, 14), (0, 9, 14)], &[(3, 10, 9)]);
        f.with(|c, t| {
            c.look_around(t);
            assert_eq!(c.alert, 2);
            assert!(c.send_squad(t));
            assert_eq!(c.squad.len(), 2);
            assert!(!c.send_squad(t));
            // Nor against a rock, but a frozen one will thaw.
            t.board.players[0].units[0].raw[0] = 95;
            c.remember_units(t);
            c.sent = [0; 100];
            assert!(c.send_squad(t) && c.squad.len() == 2 && !c.send_squad(t));
            t.board.players[0].units[0].raw[0] = 3;
            c.sent[0] = 12;
            // With enough after that one, it turns to the next.
            c.squad.clear();
            place_unit(t.board, 0, 1, 1, 12, 9).unwrap();
            c.remember_units(t);
            assert!(c.send_squad(t));
            assert!(c.squad.is_empty());
            assert!(c.send_squad(t));
            assert_eq!(c.squad.len(), 1);
        });
        assert_eq!((0..4).map(|slot| f.unit(slot).aim()).filter(|&aim| aim == 1).count(), 2);
        assert_eq!(f.unit(3).aim(), 0);
    }

    #[test]
    fn a_wraith_teleports_towards_its_prey() {
        let mut f = field(&[(13, 5, 5)], &[(3, 20, 5)]);
        f.unit(0).set_hp(70);
        f.unit(0).set_aim(1, (20, 5), 3);
        f.moves[0] = 2;
        let deed = f.with(|c, t| c.pursue(t, 0));
        assert_eq!(deed, Some(Deed::Action(GameAction::Teleport { slot: 0, x: 20, y: 5 })));
        assert_eq!(f.unit(0).patience(), 2);
    }

    #[test]
    fn the_weak_get_away_and_the_strong_attack() {
        let mut f = field(&[(7, 10, 10), (14, 30, 10)], &[(3, 10, 13), (3, 30, 12)]);
        let deed = f.with(|c, t| c.skirmish(t, 0));
        assert_eq!(deed, None);
        assert!(distance(place(f.unit(0)), (10, 13)) > 3);
        let deed = f.with(|c, t| c.skirmish(t, 1));
        // It has no goal of its own; the Orc is within reach, so it attacks all the same.
        assert_eq!(deed, Some(Deed::Battle { attacker: 102, defender: 2, at: (30, 12) }));
    }

    #[test]
    fn a_unit_finds_its_way_round_a_wall() {
        let mut f = field(&[(3, 10, 10)], &[]);
        for x in 6..15 {
            f.board.terrain[at((x, 13))] = (0..=255).find(|&tile| terrain_class(tile) == 6).unwrap();
        }
        f.unit(0).set_aim(400, (10, 16), 200);
        for turn in 0..40 {
            f.moves[0] = f.unit(0).move_points();
            f.with(|c, t| {
                assert_eq!(c.pursue(t, 0), None);
                while let Some((slot, goal, far)) = c.marching.take() {
                    c.march_on(t, slot, goal, far);
                }
            });
            if place(f.unit(0)) == (10, 16) {
                return;
            }
            assert!(turn < 39, "stuck at {:?}", place(f.unit(0)));
        }
    }

    #[test]
    fn a_thief_goes_to_a_trap_and_works_on_it() {
        let mut f = field(&[(7, 10, 10), (11, 12, 10)], &[]);
        f.board.traps[at((11, 13))] = 16;
        let deed = f.with(|c, t| {
            c.look_around(t);
            c.send_thief(t, 1)
        });
        let Some(Deed::Action(GameAction::IssueOrder { unit_id: 102, order_type: 16, x: 12, y: 12, .. })) = deed else {
            panic!("{deed:?}");
        };
        assert_eq!(f.board.traps[at((11, 13))], 16 | 0x40);
        let deed = f.with(|c, t| c.send_thief(t, 1));
        assert!(matches!(deed, Some(Deed::Action(GameAction::DisarmResult { slot: 1, x: 11, y: 13, .. }))));
    }

    #[test]
    fn powers_are_used_when_they_pay() {
        // A Conjurer calls what beats an Orc: a Demon would cost 20, and leave it with 10.
        let mut f = field(&[(2, 10, 10), (0, 20, 10), (10, 30, 10)], &[(3, 10, 14), (4, 20, 15), (1, 30, 12), (14, 31, 11), (12, 29, 11)]);
        let conjure = f.with(|c, t| c.use_power(t, 0, 2));
        assert_eq!(conjure, Some(Deed::Action(GameAction::Summon { slot: 0, form: 14, x: 10, y: 11, cost: 20, conjure: true })));
        let freeze = f.with(|c, t| c.use_power(t, 1, 0));
        assert_eq!(freeze, Some(Deed::Action(GameAction::WizardFreeze { slot: 1, x: 20, y: 15 })));
        let nova = f.with(|c, t| c.use_power(t, 2, 10));
        assert_eq!(nova, Some(Deed::Action(GameAction::FireNova { slot: 2 })));
        // A Phantom it cannot see is not worth burning for.
        let mut unseen = field(&[(10, 30, 10)], &[(5, 30, 12), (14, 31, 11), (12, 29, 11)]);
        assert_eq!(unseen.with(|c, t| c.use_power(t, 0, 10)), None);
        // Not one's Orb Holder.
        f.board.orb_alive[1] = 103;
        assert_eq!(f.with(|c, t| c.use_power(t, 2, 10)), None);
    }

    #[test]
    fn creatures_are_called_onto_traps_it_does_not_know_of() {
        let mut f = field(&[(2, 10, 10)], &[(3, 10, 14)]);
        let mut called_to = |trap: u8| {
            f.board.traps[at((10, 11))] = trap;
            match f.with(|c, t| c.use_power(t, 0, 2)) {
                Some(Deed::Action(GameAction::Summon { x, y, .. })) => (x, y),
                deed => panic!("{deed:?}"),
            }
        };
        // The computer is the second player, whose traps have this bit.
        let (hidden, own) = (17, 17 | 0x20);
        assert_eq!(called_to(hidden), (10, 11));
        assert_ne!(called_to(hidden | 0x40), (10, 11));
        assert_ne!(called_to(own), (10, 11));
    }

    #[test]
    fn a_shape_shifter_takes_the_form_that_wins() {
        let shifter = dl_sim::placement::new_unit(15, 5).unwrap();
        assert_eq!(Computer::form_against(&shifter, 3), Some(6));
        assert_eq!(Computer::form_against(&shifter, 5), None);
    }

    #[test]
    fn a_unit_without_a_goal_goes_for_the_enemy_it_sees() {
        let mut f = field(&[(3, 20, 20)], &[(1, 23, 23)]);
        f.moves[0] = 2;
        f.with(|c, t| c.skirmish(t, 0));
        assert_eq!(distance(place(f.unit(0)), (23, 23)), 4);
        // Nobody can attack a frozen one, so it stays.
        f.board.players[0].units[0].raw[0] = 31;
        f.board.players[0].units[0].set_frozen_turns(2);
        f.moves[0] = 2;
        f.with(|c, t| c.skirmish(t, 0));
        assert_eq!(distance(place(f.unit(0)), (23, 23)), 4);
    }

    #[test]
    fn it_places_the_army_it_bought() {
        for player in 0..2 {
            let mut f = field(&[], &[]);
            let mut bought = [0; 29];
            (bought[3], bought[4], bought[7], bought[15], bought[16], bought[24]) = (8, 8, 1, 2, 5, 3);
            let mut computer = Computer::default();
            let escorts = computer.place_army(&mut f.board, player, &bought);
            let (height, holder) = (f.board.height as usize, f.board.orb_alive[player]);
            let own = &f.board.players[player].units;
            let army: Vec<&Unit> = own.iter().filter(|u| !u.is_empty()).collect();
            assert_eq!(army.len(), 19);
            let keeper = &own[(holder as usize - 1) % 100];
            assert_eq!(keeper.raw[0x0C], 2, "the Orb protects");
            for u in &army {
                assert!(is_in_placement_zone(player, u.y() as usize, height, false), "{player} {}", u.y());
                assert!((400..405).contains(&u.aim()) || u.aim() == 0);
            }
            let guards = army.iter().filter(|u| u.aim() != 0).count();
            assert!((15..=20).contains(&guards), "{guards}");
            assert!(holder != 0 && !escorts.contains(&holder) && escorts.len() <= 3);
            assert_eq!(own[(holder as usize - 1) % 100].rings(), [0; 6]);
            assert_eq!(army.iter().map(|u| u.rings()[1]).sum::<u8>(), 3);
            let traps: Vec<usize> = (0..10_000).filter(|&i| f.board.traps[i] != 0).collect();
            assert!(traps.len() == 5 && traps.iter().all(|i| is_in_placement_zone(player, i % 100, height, true)));
        }
    }

    #[test]
    fn it_loses_nobody_to_bad_ground() {
        for player in 0..2 {
            let mut f = field(&[], &[]);
            // Mountains, but for one column in four.
            let mountain = (0..=255).find(|&tile| terrain_class(tile) == 6).unwrap();
            for x in (0..40).filter(|x| x % 4 != 0) {
                f.board.terrain[x * 100..][..40].fill(mountain);
            }
            let mut bought = [0; 29];
            (bought[3], bought[4], bought[6]) = (10, 10, 10);
            Computer::default().place_army(&mut f.board, player, &bought);
            assert_eq!(f.board.players[player].units.iter().filter(|u| !u.is_empty()).count(), 30);
        }
    }

    #[test]
    fn seers_look_for_traps_at_the_far_end() {
        for (player, goal) in [(0, (10, 10)), (1, (10, 30))] {
            let mut f = field(&[], &[]);
            place_unit(&mut f.board, player, 7, 7, 10, 20).unwrap();
            let mut table = Table {
                player,
                board: &mut f.board,
                moves: &mut f.moves,
                orders: &mut f.orders,
                illusions: &mut f.illusions,
                walks: None,
            };
            f.computer.assign_posts(&mut table);
            assert_eq!((f.board.players[player].units[0].aim(), f.board.players[player].units[0].goal()), (406, goal));
        }
    }

    #[test]
    fn it_keeps_away_from_what_may_strike_next_turn() {
        // The kind, the turns it stays frozen, and whether a Seer stays put.
        for (kind, frozen, stays) in [(6, 0, false), (95, 0, false), (36, 1, false), (36, 2, true)] {
            let mut f = field(&[(7, 10, 10)], &[(6, 10, 13)]);
            let troll = &mut f.board.players[0].units[0];
            troll.raw[0] = kind;
            troll.set_frozen_turns(frozen);
            f.with(|c, t| c.skirmish(t, 0));
            assert_eq!(place(f.unit(0)) == (10, 10), stays, "{kind} {frozen}");
        }
    }

    #[test]
    fn a_waypoint_that_is_taken_is_struck_off() {
        let mut f = field(&[(3, 10, 10), (3, 11, 10)], &[]);
        f.computer.waypoints = [(10, 10), (30, 10), (31, 10), (32, 10), (33, 10)];
        f.computer.at_waypoint = [2, 0, 0, 0, 0];
        f.unit(0).set_aim(400, (10, 10), 3);
        f.unit(1).set_aim(400, (10, 10), 3);
        f.with(|c, t| assert_eq!(c.pursue(t, 0), None));
        assert_eq!((f.unit(0).aim(), f.unit(1).aim()), (0, 0));
        assert_eq!((f.computer.waypoints[0], f.computer.at_waypoint[0]), ((0, 0), 0));
        f.with(|c, t| c.look_around(t));
        assert_ne!(f.computer.waypoints[0], (0, 0));
    }
}
