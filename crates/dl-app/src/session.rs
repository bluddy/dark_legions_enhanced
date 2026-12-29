//! End-to-end game session orchestrating `dl-assets`, `dl-sim`, `dl-ai`, and `dl-net`.

use dl_assets::save::SavedGame;
use dl_assets::AssetError;
use dl_ai::turn::{Computer, Deed, Table, Walked};
use dl_sim::unit::{Unit, PLAYER_UNITS_SIZE, UNIT_SIZE};
use dl_net::protocol::{GameAction, NetMessage, OgMovePacket, OPCODE_MOVE};
use dl_net::transport::NetTransport;
use dl_sim::board::{StrategicBoard, BOARD_DIM};
use dl_sim::board_ext::{area_banish_or_kill_petrified, find_shortest_path};
use dl_sim::movement::{decode_unit_id, enter_tile, plan_route, remove_unit, MoveOutcome, Route};
use dl_sim::orders::{OrderQueue, OrderType, StandingOrder};
use dl_sim::specials::{
    execute_teleport,
    take_form,
    execute_demon_scream, execute_fire_elemental_nova, execute_illusion_or_conjure,
    execute_troll_rock_toggle, execute_wizard_freeze_spell, heal_unit_at_xy,
};
use dl_sim::traps::{resolve_trap_on_unit, teleport_destination, TrapType};
use dl_sim::turn::{
    apply_templar_aura, compute_unit_turn_moves, pay_for_creatures, recover_units,
};

/// Something that happened on the board, for showing to whoever could see it.
pub struct Event {
    pub player: usize,
    pub what: Happening,
    pub before: StrategicBoard,
    pub after: StrategicBoard,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Happening {
    /// A unit goes along these tiles, the first being where it stood.
    Walk { slot: usize, path: Vec<(i16, i16)> },
    Action(GameAction),
    Trap { slot: usize, trap_byte: u8 },
    /// Creatures made by magic are paid for, or vanish.
    Payment,
    /// Units recover, thaw or die, and Seers see through illusions.
    Recovery,
}

/// Effect of a [`GameAction`], for the acting side's status line and sounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionOutcome {
    /// Nothing changed; such actions are not sent to the peer.
    Rejected(&'static str),
    Done,
    WizardHit { killed: bool },
    /// `trap`: the enemy's trap it appeared on, which has gone off.
    Summoned { slot: usize, trap: Option<u8> },
    Scream { hits: usize },
    TrollToggled { to_rock: bool },
    DisarmFailed { thief_died: bool },
    OrderCancelled(Option<OrderType>),
    /// Under orders now, and perhaps on its way (`Invalid` if not). `spotted`: it stopped because
    /// an enemy came into sight.
    Ordered { outcome: MoveOutcome, spotted: bool },
    /// Landed, perhaps on a trap or on an enemy to fight.
    Teleported(MoveOutcome),
}

fn unit_id(player: usize, slot: usize) -> u16 {
    (player * 100 + slot + 1) as u16
}

/// Live strategic game session.
pub struct GameSession {
    pub board: StrategicBoard,
    pub turn_moves: [Vec<u8>; 2],
    pub orders: OrderQueue,
    pub winner: Option<usize>,
    pub moves_per_turn_limit: i32,
    pub moves_remaining: i32,
    /// Whether a unit just given an order stops when an enemy comes into sight.
    pub alert: bool,
    /// What became of the player's orders at the start of the turn.
    pub notices: Vec<&'static str>,
    pub illusions: dl_sim::specials::IllusionTracker,
    /// What each player plans and knows, if it is a computer.
    pub computers: [Computer; 2],
    /// What has happened and is still to be shown, if somebody is watching.
    pub events: Option<Vec<Event>>,
}

impl GameSession {
    pub fn from_saved_game(saved: &SavedGame) -> Result<Self, AssetError> {
        let board = StrategicBoard::from_saved_game(saved)?;
        let mut s = Self::from_board(board);
        s.moves_per_turn_limit = saved.moves_per_turn_limit;
        s.moves_remaining = if saved.moves_per_turn_limit > 0 {
            saved.moves_remaining
        } else {
            0
        };
        s.orders.orders = saved_orders(saved);
        s.illusions.entries = saved_creators(saved);
        s.turn_moves = saved_moves(saved);
        for player in (0..2).filter(|&p| saved.player_is_human[p] == 0) {
            s.computers[player] = Computer::from_saved_game(saved, player, |handle| saved_unit(saved, handle));
        }
        // Those that illusions and zombies are listed among already count there.
        for computer in &mut s.computers {
            computer.forget_creatures(&s.illusions.entries);
        }
        Ok(s)
    }

    pub fn from_board(board: StrategicBoard) -> Self {
        let m0 = board.players[0]
            .units
            .iter()
            .map(compute_unit_turn_moves)
            .collect();
        let m1 = board.players[1]
            .units
            .iter()
            .map(compute_unit_turn_moves)
            .collect();
        Self {
            board,
            turn_moves: [m0, m1],
            orders: OrderQueue::default(),
            winner: None,
            moves_per_turn_limit: 0,
            moves_remaining: 0,
            alert: false,
            notices: Vec::new(),
            illusions: dl_sim::specials::IllusionTracker::default(),
            computers: Default::default(),
            events: None,
        }
    }

    /// Advances upkeep, Templar aura, movement reset, and standing orders for `player_idx`.
    pub fn begin_player_turn(&mut self, player_idx: usize) -> Vec<usize> {
        if player_idx >= 2 {
            return Vec::new();
        }
        self.moves_remaining = self.moves_per_turn_limit;
        self.watched(player_idx, Happening::Payment, |s| {
            pay_for_creatures(&mut s.board, &s.illusions, player_idx);
            s.bury_dead();
        });
        let dead = self.watched(player_idx, Happening::Recovery, |s| {
            let dead = recover_units(&mut s.board, &mut s.illusions, player_idx);
            s.bury_dead();
            dead
        });
        for unit in &mut self.board.players[player_idx].units {
            unit.set_moved(false);
        }
        self.turn_moves[player_idx] = self.board.players[player_idx]
            .units
            .iter()
            .map(compute_unit_turn_moves)
            .collect();
        // Too late to help the badly wounded walk (`0x3B8AC`).
        apply_templar_aura(&mut self.board, player_idx);
        let before = self.board.clone();
        self.notices = self.orders.step_orders_for_player(
            &mut self.board,
            player_idx,
            &mut self.turn_moves[player_idx],
        );
        self.spring_traps_under_movers(player_idx, before);
        dead
    }

    /// Whoever has died takes along what it made and the order it had (`0x3C688`). Run after
    /// anything that can kill, before somebody new gets the same slot.
    pub fn bury_dead(&mut self) {
        self.illusions.prune(&mut self.board);
        let lives = |id: u16| {
            decode_unit_id(id).is_some_and(|(player, slot)| {
                self.board.players[player].units.get(slot).is_some_and(|unit| !unit.is_empty() && unit.hp() > 0)
            })
        };
        self.orders.orders.retain(|order| lives(order.unit_id));
        for order in &mut self.orders.orders {
            if !lives(order.target_unit_id) {
                order.target_unit_id = 0;
            }
        }
    }

    /// Captures a turn snapshot of `terrain`, `occupancy`, and `players[player_idx]`
    /// (`board_replay_or_restore_turn` `0x3BEA0`).
    /// Serializes the live `StrategicBoard` into an OG 89,179-byte `SavedGame` (`save_game_slot` `0x4896C`).
    pub fn to_saved_game(&self, active_player: usize, player_human: [bool; 2]) -> SavedGame {
        let mut trap_grid = self.board.traps.clone();
        trap_grid.resize(0x2710, 0);

        let mut terrain_grid = self.board.terrain.clone();
        terrain_grid.resize(0x2710, 0);

        let mut units_raw = Vec::with_capacity(0x3348);
        units_raw.extend_from_slice(&self.board.players[0].to_bytes());
        units_raw.extend_from_slice(&self.board.players[1].to_bytes());
        units_raw.resize(0x3348, 0);

        // Occupancy cells hold handles into `unit_idxs`, a table of (owner, slot) pairs. Unit
        // IDs serve as their own handles; scenery (owner 2) takes the handles after them.
        let mut unit_idxs_raw = vec![0u8; 0x0644];
        let mut set_handle = |handle: usize, owner: u16, slot: u16| {
            unit_idxs_raw[handle * 4..handle * 4 + 2].copy_from_slice(&owner.to_le_bytes());
            unit_idxs_raw[handle * 4 + 2..handle * 4 + 4].copy_from_slice(&slot.to_le_bytes());
        };
        for slot in 0..100u16 {
            set_handle(slot as usize + 1, 0, slot);
            set_handle(slot as usize + 101, 1, slot);
        }
        let mut occupancy = self.board.occupancy.clone();
        occupancy.resize(10_000, 0);
        for (slot, &(x, y, char_type)) in self.board.neutral_objects.iter().enumerate().take(101) {
            set_handle(slot + 201, 2, slot as u16);
            occupancy[x as usize * BOARD_DIM + y as usize] = slot as u16 + 201;
            units_raw[2 * PLAYER_UNITS_SIZE + 8 + slot * UNIT_SIZE] = char_type;
        }
        let occupancy_grid = occupancy.iter().flat_map(|v| v.to_le_bytes()).collect();

        // Standing orders: 12-byte records of (unit, order, x, y, target unit, insanity).
        let mut some_struct_arr = vec![0u8; 0x0960];
        for (record, o) in some_struct_arr.chunks_exact_mut(12).zip(&self.orders.orders) {
            let fields = [
                o.unit_id,
                o.order_type as u16,
                o.target_x as u16,
                o.target_y as u16,
                o.target_unit_id,
                u16::from(o.is_insanity),
            ];
            for (bytes, v) in record.chunks_exact_mut(2).zip(fields) {
                bytes.copy_from_slice(&v.to_le_bytes());
            }
        }

        let mut char_moves_left_raw = vec![0u8; 0x0190];
        for (player, moves) in self.turn_moves.iter().enumerate() {
            for (slot, &left) in moves.iter().enumerate().take(100) {
                char_moves_left_raw[unit_id(player, slot) as usize] = left;
            }
        }

        // Who made each illusion and zombie: (creator, creature) pairs.
        let mut b8afe_raw = vec![0u8; 0x00C8];
        for (record, &(parent, child)) in b8afe_raw.chunks_exact_mut(4).zip(&self.illusions.entries) {
            record[..2].copy_from_slice(&parent.to_le_bytes());
            record[2..].copy_from_slice(&child.to_le_bytes());
        }

        let mut saved = SavedGame {
            occupancy_grid,
            trap_grid,
            orb_alive: self.board.orb_alive,
            units_raw,
            unit_idxs_raw,
            char_moves_left_raw,
            active_player: active_player as u16,
            player_is_human: [u8::from(player_human[0]), u8::from(player_human[1])],
            some_struct_arr,
            some_val_0: self.orders.orders.len().min(200) as u16,
            terrain_grid,
            arena_amp: [0; 240],
            viewport_x: 0,
            viewport_y: 0,
            small_arr: [0; 8],
            unit_info_raw: vec![0; 0x01F4],
            num_units_flag: 0,
            d18f8_raw: vec![0; 0x00C8],
            d988ac: 0,
            ai_threat_grid: vec![0; 0x7530],
            map_width: self.board.width,
            map_height: self.board.height,
            b8afe_raw,
            d96022: self.illusions.entries.len().min(50) as u16,
            d98b28: self.board.computer_level,
            time_of_day: self.board.time_of_day,
            board3_raw: vec![0; 0x00C8],
            d1470_raw: vec![0; 0x0064],
            d1656_raw: [0; 5],
            d98540: 0,
            moves_remaining: self.moves_remaining,
            moves_per_turn_limit: self.moves_per_turn_limit,
            d15a3_raw: vec![0; 0x0096],
        };
        if let Some(player) = player_human.iter().position(|human| !human) {
            self.computers[player].save(&mut saved);
        }
        saved
    }

    /// A number that nobody can foresee, but both sides of a network game agree on.
    fn chance(&self) -> u32 {
        let units = self.board.players.iter().flat_map(|p| &p.units);
        let seen = units.flat_map(|u| [u.x() as u32, u.y() as u32, u.hp() as u32]);
        let hash = seen.fold(0x811C_9DC5 ^ self.board.time_of_day as u32, |hash, n| {
            (hash ^ n).wrapping_mul(0x0100_0193)
        });
        hash ^ (hash >> 15)
    }

    /// Does something, and takes it down if somebody is watching. What it sets off in turn is an
    /// event of its own, and comes after it.
    fn watched<R>(&mut self, player: usize, what: Happening, deed: impl FnOnce(&mut Self) -> R) -> R {
        let place = self.events.as_ref().map(Vec::len);
        if let Some(events) = &mut self.events {
            events.push(Event { player, what, before: self.board.clone(), after: self.board.clone() });
        }
        let result = deed(self);
        if let (Some(place), Some(events)) = (place, &mut self.events) {
            events[place].after = match events.get(place + 1) {
                Some(next) => next.before.clone(),
                None => self.board.clone(),
            };
        }
        result
    }

    /// A Seer that has got somewhere, by a fight too, sees through the illusions around it, and
    /// they are gone (the end of `0x36F2C` and `0x2918C`).
    pub fn see_through(&mut self, player: usize, slot: usize) {
        let unit = &self.board.players[player].units[slot];
        if unit.hp() == 0 || !unit.is_true_seer() {
            return;
        }
        let (x, y) = (unit.x(), unit.y());
        let place = self.events.as_ref().map(Vec::len);
        let gone = self.watched(player, Happening::Recovery, |s| {
            let gone = area_banish_or_kill_petrified(&mut s.board, x, y, player);
            s.bury_dead();
            gone
        });
        if let (0, Some(place), Some(events)) = (gone, place, &mut self.events) {
            events.truncate(place);
        }
    }

    /// Lets a trap work on a unit (`0x3AA84`). The trap stays where it is. Returns whether the unit died.
    fn spring_trap(&mut self, player: usize, slot: usize, trap_byte: u8) -> bool {
        self.watched(player, Happening::Trap { slot, trap_byte }, |s| s.work_trap(player, slot, trap_byte))
    }

    fn work_trap(&mut self, player: usize, slot: usize, trap_byte: u8) -> bool {
        let chance = self.chance();
        let id = unit_id(player, slot);
        let trap = TrapType::from_trap_byte(trap_byte);
        let unit = &mut self.board.players[player].units[slot];
        let was_insane = unit.is_insane();
        if resolve_trap_on_unit(unit, trap_byte) {
            if let Some(w) = remove_unit(&mut self.board, id) {
                self.winner = Some(w);
            }
            return true;
        }
        let (from, char_type, insane) = ((unit.x(), unit.y()), unit.char_type(), unit.is_insane());
        if trap == Some(TrapType::Teleport) {
            if let Some((x, y)) = teleport_destination(&self.board, from, char_type, chance) {
                self.board.occupancy[from.0 as usize * BOARD_DIM + from.1 as usize] = 0;
                self.board.occupancy[x as usize * BOARD_DIM + y as usize] = id;
                let unit = &mut self.board.players[player].units[slot];
                unit.set_x(x);
                unit.set_y(y);
            }
        } else if trap == Some(TrapType::Insanity) && insane && !was_insane {
            let _ = self.orders.issue_insanity_wander(&self.board, player, id, chance);
        }
        false
    }

    /// Plays the computer's turn (`ai_turn` `0x2768C`), up to the next battle. Returns its
    /// `(attacker, defender, x, y)`; call again after it to let the turn go on.
    pub fn run_computer_moves(&mut self, player_idx: usize) -> Option<(u16, u16, i16, i16)> {
        let chance = self.chance();
        self.computers[player_idx].stir(chance);
        loop {
            let mut walks: Option<Vec<Walked>> = self.events.is_some().then(Vec::new);
            let deed = self.computers[player_idx].play(&mut Table {
                player: player_idx,
                board: &mut self.board,
                moves: &mut self.turn_moves[player_idx],
                orders: &self.orders,
                illusions: &self.illusions,
                walks: walks.as_mut(),
            });
            if let (Some(events), Some(walks)) = (&mut self.events, walks) {
                events.extend(walks.into_iter().map(|Walked { before, slot, path, after }| Event {
                    player: player_idx,
                    what: Happening::Walk { slot, path },
                    before,
                    after,
                }));
            }
            self.bury_dead();
            let battle = match deed? {
                Deed::Battle { attacker, defender, at } => Some((attacker, defender, at)),
                Deed::Trap { slot, trap_byte } => {
                    let unit = &self.board.players[player_idx].units[slot];
                    let tile = unit.x() as usize * BOARD_DIM + unit.y() as usize;
                    // It will go round this one from now on (`0x38734`).
                    self.board.traps[tile] |= 0x40;
                    self.spring_trap(player_idx, slot, trap_byte);
                    self.bury_dead();
                    self.see_through(player_idx, slot);
                    None
                }
                Deed::Action(action) => match (self.apply_action(player_idx, action), action) {
                    (
                        ActionOutcome::Teleported(MoveOutcome::EnteredCombat { defender_unit_id }),
                        GameAction::Teleport { slot, x, y },
                    ) => Some((unit_id(player_idx, slot as usize), defender_unit_id, (x as i16, y as i16))),
                    (
                        ActionOutcome::Ordered { outcome: MoveOutcome::EnteredCombat { defender_unit_id }, .. },
                        GameAction::IssueOrder { unit_id, .. },
                    ) => dl_sim::movement::position(&self.board, defender_unit_id)
                        .map(|at| (unit_id, defender_unit_id, at)),
                    (ActionOutcome::Summoned { trap: Some(_), .. }, GameAction::Summon { x, y, .. }) => {
                        // It knows of this one now, as of one stepped on.
                        self.board.traps[usize::from(x) * BOARD_DIM + usize::from(y)] |= 0x40;
                        None
                    }
                    _ => None,
                },
            };
            if let Some((attacker, defender, (x, y))) = battle {
                self.take_form_against(attacker, defender);
                return Some((attacker, defender, x, y));
            }
        }
    }

    /// Lets a Vampire that won raise its victim, who cannot move until the next turn.
    pub fn raise_zombie(&mut self, winner: u16, victim: &dl_sim::unit::Unit, tile: (i16, i16)) -> bool {
        let raised = self.illusions.raise_zombie(&mut self.board, winner, victim, tile);
        if let Some(slot) = raised {
            self.turn_moves[usize::from(winner > 100)][slot] = 0;
        }
        raised.is_some()
    }

    /// A computer's Shape Shifter attacks in the form that suits its victim (`0x2A9F4`).
    fn take_form_against(&mut self, attacker: u16, defender: u16) {
        let (Some((p, slot)), Some((q, foe))) = (decode_unit_id(attacker), decode_unit_id(defender)) else {
            return;
        };
        let foe = self.board.players[q].units[foe].form();
        let holds_orb = self.board.orb_alive[p] == attacker;
        let u = &mut self.board.players[p].units[slot];
        if let Some(form) = Computer::form_against(u, foe) {
            take_form(u, form, holds_orb);
        }
    }

    /// A unit that has been given an order, and can still move, sets off at once (`0x14E1C`). It
    /// goes like any other (`0x36F2C`), so it fights an enemy it runs into.
    fn set_off(&mut self, player: usize, unit_id: u16) -> ActionOutcome {
        let stays = ActionOutcome::Ordered { outcome: MoveOutcome::Invalid, spotted: false };
        let slot = (unit_id as usize - 1) % 100;
        let moves = self.moves_left(player, slot);
        let Some(dest) = self.orders.first_step(&self.board, unit_id, moves) else {
            return stays;
        };
        let Some(route) = self.plan_move(player, slot, dest, self.alert) else {
            return stays;
        };
        let (x, y) = route.end();
        let outcome = self.move_unit_and_sync(player, slot, x, y, None);
        let arrived = self.orders.find_by_unit(unit_id).is_some_and(|order| {
            order.order_type == OrderType::MoveToTile
                && dl_sim::movement::position(&self.board, unit_id) == Some((order.target_x, order.target_y))
        });
        if arrived {
            let _ = self.orders.cancel_order(unit_id, true);
        }
        ActionOutcome::Ordered { outcome, spotted: route.spotted }
    }

    /// Springs traps under units that have moved since `before`.
    fn spring_traps_under_movers(&mut self, player_idx: usize, before: StrategicBoard) {
        let place = |unit: &Unit| (unit.x(), unit.y());
        let mut scene = before;
        let moved: Vec<usize> = scene.players[player_idx]
            .units
            .iter()
            .zip(&self.board.players[player_idx].units)
            .enumerate()
            .filter(|(_, (old, new))| new.hp() != 0 && place(old) != place(new))
            .map(|(slot, _)| slot)
            .collect();
        if let Some(events) = &mut self.events {
            for &slot in &moved {
                let unit = &scene.players[player_idx].units[slot];
                let (from, to) = (place(unit), place(&self.board.players[player_idx].units[slot]));
                let way = find_shortest_path(&scene, unit.char_type(), from.0, from.1, to.0, to.1);
                let way = way.map_or(vec![to], |(way, _)| way);
                let path = std::iter::once(from).chain(way).collect();
                let before = scene.clone();
                enter_tile(&mut scene, player_idx, slot, to.0, to.1);
                let what = Happening::Walk { slot, path };
                events.push(Event { player: player_idx, what, before, after: scene.clone() });
            }
        }
        for slot in moved {
            let (x, y) = place(&self.board.players[player_idx].units[slot]);
            let trap_byte = self.board.trap_at(x as usize, y as usize).unwrap_or(0);
            if trap_byte != 0 {
                self.spring_trap(player_idx, slot, trap_byte);
            }
        }
        self.bury_dead();
    }

    fn moves_left(&self, player: usize, slot: usize) -> u8 {
        self.turn_moves.get(player).and_then(|v| v.get(slot)).copied().unwrap_or(0)
    }

    /// Whether the player has made all the moves a turn may have.
    pub fn out_of_moves(&self) -> bool {
        self.moves_per_turn_limit > 0 && self.moves_remaining <= 0
    }

    /// The way a unit would take to a tile, as far as it would get.
    pub fn plan_move(&self, player: usize, slot: usize, dest: (i16, i16), alert: bool) -> Option<Route> {
        if self.out_of_moves() {
            return None;
        }
        plan_route(&self.board, player, slot, dest, self.moves_left(player, slot), alert)
    }

    /// Executes a local move and optionally broadcasts it over `NetTransport`. The unit may stop
    /// short of its destination, and keeps the moves it has not used.
    pub fn move_unit_and_sync(
        &mut self,
        player_idx: usize,
        slot_idx: usize,
        dest_x: i16,
        dest_y: i16,
        net: Option<&mut dyn NetTransport>,
    ) -> MoveOutcome {
        let Some(route) = self.plan_move(player_idx, slot_idx, (dest_x, dest_y), false) else {
            return MoveOutcome::Invalid;
        };
        let (dest_x, dest_y) = route.end();
        let unit = &mut self.board.players[player_idx].units[slot_idx];
        let (from_x, from_y) = (unit.x(), unit.y());
        unit.set_moved(true);
        let path = std::iter::once((from_x, from_y)).chain(route.tiles).collect();
        let outcome = self.watched(player_idx, Happening::Walk { slot: slot_idx, path }, |s| {
            enter_tile(&mut s.board, player_idx, slot_idx, dest_x, dest_y)
        });

        if outcome != MoveOutcome::Invalid {
            if self.moves_per_turn_limit > 0 {
                self.moves_remaining = (self.moves_remaining - 1).max(0);
            }
            self.turn_moves[player_idx][slot_idx] -= route.cost;
            if let MoveOutcome::TriggeredTrap { trap_byte } = outcome {
                self.spring_trap(player_idx, slot_idx, trap_byte);
            }
            self.bury_dead();
            if !matches!(outcome, MoveOutcome::EnteredCombat { .. }) {
                self.see_through(player_idx, slot_idx);
            }
            if let Some(transport) = net {
                let pkt = OgMovePacket {
                    opcode: OPCODE_MOVE,
                    from_x: from_x.clamp(0, 255) as u8,
                    from_y: from_y.clamp(0, 255) as u8,
                    to_x: dest_x.clamp(0, 255) as u8,
                    to_y: dest_y.clamp(0, 255) as u8,
                };
                let _ = transport.send(&NetMessage::StrategicMove(pkt));
            }
        }

        outcome
    }

    /// Advances the 16-step clock; every turn end does this (`0x513A8`).
    pub fn tick_clock(&mut self) {
        self.board.time_of_day = (self.board.time_of_day + 1) & 0xF;
    }

    /// Applies a local action and, if it did anything, sends it to the peer.
    pub fn perform(
        &mut self,
        player: usize,
        action: GameAction,
        net: Option<&mut dyn NetTransport>,
    ) -> ActionOutcome {
        let outcome = self.apply_action(player, action);
        if !matches!(outcome, ActionOutcome::Rejected(_)) {
            if let Some(transport) = net {
                let _ = transport.send(&NetMessage::Action(action));
            }
        }
        outcome
    }

    /// The one implementation of each action, shared by the acting and receiving sides.
    fn apply_action(&mut self, player: usize, action: GameAction) -> ActionOutcome {
        if player >= 2 {
            return ActionOutcome::Rejected("NO SUCH PLAYER");
        }
        let place = self.events.as_ref().map(Vec::len);
        let outcome = self.watched(player, Happening::Action(action), |s| {
            let outcome = s.resolve_action(player, action);
            s.bury_dead();
            outcome
        });
        if let (Some(place), Some(events), ActionOutcome::Rejected(_)) = (place, &mut self.events, outcome) {
            events.truncate(place);
        }
        outcome
    }

    fn resolve_action(&mut self, player: usize, action: GameAction) -> ActionOutcome {
        use ActionOutcome::{Done, Rejected};
        match action {
            GameAction::WizardFreeze { slot, x, y } => {
                match execute_wizard_freeze_spell(
                    &mut self.board,
                    player,
                    slot as usize,
                    x as usize,
                    y as usize,
                ) {
                    Some(killed) => ActionOutcome::WizardHit { killed },
                    None => Rejected("SPELL FAILED"),
                }
            }
            GameAction::TemplarHeal { slot, x, y } => {
                // (`0x3CC9C`)
                let hurt = self.board.occupancy_at(x.into(), y.into()).and_then(decode_unit_id);
                let regains = hurt.is_some_and(|(owner, i)| self.board.players[owner].units[i].revitalization() > 0);
                if !heal_unit_at_xy(&mut self.board, x as usize, y as usize) {
                    return Rejected(if regains {
                        "THIS CHARACTER IS ALREADY FULLY HEALED."
                    } else {
                        "YOU CAN NOT HEAL CHARACTERS THAT DO NOT HAVE A POSITIVE LIFEFORCE REGENERATION RATE!"
                    });
                }
                if let Some(u) = self.board.players[player].units.get_mut(slot as usize) {
                    u.set_hp(u.hp().saturating_sub(10));
                }
                Done
            }
            GameAction::Summon { slot, form, x, y, cost, conjure } => {
                let slot = slot as usize;
                let Some(new_slot) = execute_illusion_or_conjure(
                    &mut self.board,
                    player,
                    slot,
                    form,
                    x as usize,
                    y as usize,
                    cost,
                    conjure,
                ) else {
                    return Rejected("CANNOT SPAWN THERE");
                };
                let caster_hp = self.board.players[player].units.get(slot).map_or(0, |u| u.hp());
                if let Some(u) = self.board.players[player].units.get(new_slot) {
                    let (_, moves) = crate::board_fx::register_summoned_unit(
                        caster_hp,
                        u.hp(),
                        u.max_hp(),
                        u.move_points(),
                        conjure,
                    );
                    if let Some(m) = self.turn_moves[player].get_mut(new_slot) {
                        *m = moves;
                    }
                }
                // Illusions vanish with their Illusionist; conjured creatures stay.
                if !conjure {
                    self.illusions.append(unit_id(player, slot), unit_id(player, new_slot));
                }
                let trap = self.board.trap_at(x as usize, y as usize).filter(|&trap| trap != 0);
                if let Some(trap_byte) = trap {
                    self.spring_trap(player, new_slot, trap_byte);
                }
                ActionOutcome::Summoned { slot: new_slot, trap }
            }
            // The original does not ask, and then has no limit for the rest of the turn (BF-50).
            GameAction::Teleport { .. } if self.out_of_moves() => {
                Rejected("YOU HAVE EXHAUSTED ALL YOUR MOVES FOR THIS TURN.")
            }
            GameAction::Teleport { slot, x, y } => {
                let (slot, x, y) = (slot as usize, x as i16, y as i16);
                let outcome = execute_teleport(&mut self.board, player, slot, x, y);
                if outcome == MoveOutcome::Invalid {
                    return Rejected("CANNOT LAND THERE");
                }
                if let Some(m) = self.turn_moves[player].get_mut(slot) {
                    *m = 0;
                }
                // It is one of the turn's moves (`0x36F2C`).
                self.moves_remaining = (self.moves_remaining - 1).max(0);
                if let MoveOutcome::TriggeredTrap { trap_byte } = outcome {
                    self.spring_trap(player, slot, trap_byte);
                }
                ActionOutcome::Teleported(outcome)
            }
            GameAction::FireNova { slot } => {
                let _ = execute_fire_elemental_nova(&mut self.board, player, slot as usize);
                Done
            }
            GameAction::DemonScream { slot } => {
                let slot = slot as usize;
                let Some(hits) = execute_demon_scream(&mut self.board, player, slot) else {
                    return Rejected("NEED >20 HP");
                };
                ActionOutcome::Scream { hits }
            }
            GameAction::TrollToggle { slot } => {
                match execute_troll_rock_toggle(&mut self.board, player, slot as usize) {
                    Some(to_rock) => {
                        // One that has not moved yet may still do so once it is a Troll again.
                        let unit = &self.board.players[player].units[slot as usize];
                        if to_rock {
                            self.turn_moves[player][slot as usize] = 0;
                        } else if !unit.has_moved() {
                            self.turn_moves[player][slot as usize] = compute_unit_turn_moves(unit);
                        }
                        ActionOutcome::TrollToggled { to_rock }
                    }
                    None => Rejected("CANNOT TRANSFORM"),
                }
            }
            GameAction::Morph { slot, form } => {
                let Some(u) = self.board.players[player].units.get_mut(slot as usize) else {
                    return Rejected("NO SUCH UNIT");
                };
                let holds_orb = self.board.orb_alive[player] == [1, 101][player] + slot as u16;
                if take_form(u, form, holds_orb) {
                    Done
                } else {
                    Rejected("NOT A SHAPE SHIFTER")
                }
            }
            GameAction::DisarmAttempt { slot } => {
                let Some(u) = self.board.players[player].units.get_mut(slot as usize) else {
                    return Rejected("NO SUCH UNIT");
                };
                u.set_hp(u.hp().saturating_sub(10));
                Done
            }
            GameAction::DisarmResult { slot, x, y, success } => {
                let slot = slot as usize;
                let idx = x as usize * BOARD_DIM + y as usize;
                let Some(trap) = self.board.traps.get_mut(idx) else {
                    return Rejected("NO SUCH TILE");
                };
                if success {
                    *trap = 0;
                    return Done;
                }
                let trap = *trap;
                if slot >= self.board.players[player].units.len() {
                    return Rejected("NO SUCH UNIT");
                }
                let thief_died = self.spring_trap(player, slot, trap);
                ActionOutcome::DisarmFailed { thief_died }
            }
            GameAction::IssueOrder { unit_id, order_type, x, y, target_unit_id } => {
                let order_type = match order_type {
                    13 => OrderType::FollowLord,
                    14 => OrderType::ChaseTemplar,
                    15 => OrderType::EscortUnit,
                    16 => OrderType::MoveToTile,
                    _ => return Rejected("UNKNOWN ORDER"),
                };
                let order = StandingOrder {
                    player,
                    unit_id,
                    order_type,
                    target_x: x as i16,
                    target_y: y as i16,
                    target_unit_id,
                    is_insanity: false,
                };
                let there = self.board.occupancy_at(x.into(), y.into()).and_then(decode_unit_id);
                if order_type == OrderType::MoveToTile && there.is_some_and(|(owner, _)| owner == player) {
                    return Rejected("MUST GO TO AN UNOCCUPIED AREA!");
                }
                match self.orders.issue_order(&self.board, order) {
                    Ok(()) => self.set_off(player, unit_id),
                    Err(e) => Rejected(e),
                }
            }
            GameAction::CancelOrder { unit_id } => {
                let previous = self.orders.order_type_for_unit(unit_id);
                match self.orders.cancel_order(unit_id, false) {
                    Ok(_) => ActionOutcome::OrderCancelled(previous),
                    Err(e) => Rejected(e),
                }
            }
            GameAction::Retire => {
                self.winner = Some(1 - player);
                Done
            }
        }
    }

    /// Applies a received `NetMessage` from `remote_player` (`other_player_turn` at `0x361A4`).
    pub fn apply_remote_message(
        &mut self,
        remote_player: usize,
        msg: NetMessage,
    ) -> Option<MoveOutcome> {
        match msg {
            NetMessage::StrategicMove(pkt) => {
                let slot = self
                    .board
                    .players
                    .get(remote_player)?
                    .units
                    .iter()
                    .position(|u| {
                        u.max_hp() > 0
                            && u.x() == pkt.from_x as i16
                            && u.y() == pkt.from_y as i16
                    })?;
                let outcome = self.move_unit_and_sync(
                    remote_player,
                    slot,
                    pkt.to_x as i16,
                    pkt.to_y as i16,
                    None,
                );
                Some(outcome)
            }
            NetMessage::EndTurn => {
                let next = 1 - remote_player;
                self.tick_clock();
                self.begin_player_turn(next);
                None
            }
            NetMessage::Action(action) => {
                match self.apply_action(remote_player, action) {
                    ActionOutcome::Teleported(outcome) | ActionOutcome::Ordered { outcome, .. } => Some(outcome),
                    _ => None,
                }
            }
            NetMessage::StateSnapshot(bytes) => {
                if let Ok(saved) = SavedGame::parse(&bytes) {
                    if let Ok(restored) = GameSession::from_saved_game(&saved) {
                        *self = restored;
                    }
                }
                None
            }
            _ => None,
        }
    }
}

/// Puts on `board` the army that `player` placed on their own copy of it: their units, their
/// traps and their Orb. `theirs` is that copy, as a saved game.
pub fn take_army(board: &mut StrategicBoard, player: usize, theirs: &[u8]) -> Result<(), String> {
    let theirs = SavedGame::parse(theirs)
        .and_then(|saved| StrategicBoard::from_saved_game(&saved))
        .map_err(|e| format!("THEIR ARMY: {e}"))?;
    board.players[player] = theirs.players[player].clone();
    board.orb_alive[player] = theirs.orb_alive[player];
    for (mine, &trap) in board.traps.iter_mut().zip(&theirs.traps) {
        if trap != 0 && usize::from((trap & 0x20) >> 5) == player {
            *mine = trap;
        }
    }
    for (mine, &id) in board.occupancy.iter_mut().zip(&theirs.occupancy) {
        if id != 0 && usize::from(id > 100) == player && id <= 200 {
            *mine = id;
        }
    }
    Ok(())
}

fn word(bytes: &[u8], at: usize) -> u16 {
    bytes.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

/// The player and unit ID behind one of a saved game's unit handles.
fn saved_unit(saved: &SavedGame, handle: u16) -> Option<(usize, u16)> {
    let at = handle as usize * 4;
    let (owner, slot) = (word(&saved.unit_idxs_raw, at), word(&saved.unit_idxs_raw, at + 2));
    (handle != 0 && owner < 2 && slot < 100).then(|| (owner as usize, owner * 100 + slot + 1))
}

/// The moves each unit has left, filed by its number in the saved table of units.
fn saved_moves(saved: &SavedGame) -> [Vec<u8>; 2] {
    let mut moves = [vec![0; 100], vec![0; 100]];
    for (handle, &left) in saved.char_moves_left_raw.iter().enumerate().skip(1) {
        let Some(&[owner, _, slot, _]) = saved.unit_idxs_raw.get(handle * 4..handle * 4 + 4) else {
            break;
        };
        if left > 0 && owner < 2 && slot < 100 {
            moves[owner as usize][slot as usize] = left;
        }
    }
    moves
}

/// Reads who made each illusion and zombie of a saved game.
fn saved_creators(saved: &SavedGame) -> Vec<(u16, u16)> {
    let id = |handle| saved_unit(saved, handle).map(|(_, id)| id);
    let listed = saved.b8afe_raw.chunks_exact(4).take(saved.d96022 as usize);
    let mut creators: Vec<_> = listed.filter_map(|r| Some((id(word(r, 0))?, id(word(r, 2))?))).collect();
    // The original has its illusions in another list, along with conjured creatures.
    let is_illusion = |id: u16| {
        let at = usize::from(id > 100) * PLAYER_UNITS_SIZE + 8 + usize::from(id - 1) % 100 * UNIT_SIZE;
        saved.units_raw.get(at + 0x15) == Some(&1)
    };
    let others = saved.unit_info_raw.chunks_exact(5).take(saved.num_units_flag.into());
    for (creator, made) in others.filter_map(|r| Some((id(word(r, 2))?, id(word(r, 0))?))) {
        if is_illusion(made) && !creators.contains(&(creator, made)) {
            creators.push((creator, made));
        }
    }
    creators
}

/// Reads the standing orders of a saved game, translating unit handles to unit IDs.
fn saved_orders(saved: &SavedGame) -> Vec<StandingOrder> {
    let unit_of = |handle| saved_unit(saved, handle);
    saved
        .some_struct_arr
        .chunks_exact(12)
        .take(saved.some_val_0 as usize)
        .filter_map(|r| {
            let (player, unit_id) = unit_of(word(r, 0))?;
            let order_type = match word(r, 2) {
                13 => OrderType::FollowLord,
                14 => OrderType::ChaseTemplar,
                15 => OrderType::EscortUnit,
                16 => OrderType::MoveToTile,
                _ => return None,
            };
            Some(StandingOrder {
                player,
                unit_id,
                order_type,
                target_x: word(r, 4) as i16,
                target_y: word(r, 6) as i16,
                target_unit_id: unit_of(word(r, 8)).map_or(0, |(_, id)| id),
                is_insanity: word(r, 10) != 0,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{Framebuffer, ViewMode, BATTLE_HEIGHT, BATTLE_WIDTH, DEFAULT_STRATEGIC_HEIGHT, DEFAULT_STRATEGIC_WIDTH};
    use dl_assets::col::Palette;
    use dl_net::transport::MemoryTransport;
    use dl_sim::movement::reachable_tiles;
    use std::path::Path;

    #[test]
    fn end_to_end_session_loads_real_save_renders_and_syncs_move() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let qgm_bytes = std::fs::read(root.join("game/SLOT0.QGM")).expect("read SLOT0.QGM");
        let saved = SavedGame::parse(&qgm_bytes).expect("parse SLOT0.QGM");
        let mut session = GameSession::from_saved_game(&saved).expect("build session");

        session.begin_player_turn(0);
        let u = &session.board.players[0].units[0];
        let moves = session.turn_moves[0][0];
        let reach = reachable_tiles(&session.board, 0, u.char_type(), u.x(), u.y(), moves);
        let &(tx, ty) = reach.first().expect("unit 0 has at least one reachable tile");

        let (mut net_a, mut net_b) = MemoryTransport::pair();
        let outcome = session.move_unit_and_sync(0, 0, tx, ty, Some(&mut net_a));
        assert_ne!(outcome, MoveOutcome::Invalid);

        match net_b.recv().expect("peer receives move") {
            NetMessage::StrategicMove(pkt) => {
                assert_eq!(pkt.to_x, tx as u8);
                assert_eq!(pkt.to_y, ty as u8);
            }
            other => panic!("unexpected message: {other:?}"),
        }

        // Verify DD-3 viewports: high-res strategic vs 320x200 battle
        let strat_fb = Framebuffer::new(ViewMode::Strategic {
            width: DEFAULT_STRATEGIC_WIDTH,
            height: DEFAULT_STRATEGIC_HEIGHT,
        });
        assert_eq!((strat_fb.width, strat_fb.height), (960, 600));

        let mut battle_fb = Framebuffer::new(ViewMode::Battle);
        assert_eq!((battle_fb.width, battle_fb.height), (BATTLE_WIDTH, BATTLE_HEIGHT));

        let pal_bytes = std::fs::read(root.join("game/DL.COL")).unwrap_or_else(|_| vec![0u8; dl_assets::col::COL_FILE_SIZE]);
        let pal = Palette::parse(&pal_bytes).unwrap();
        let sprite = [1u8; 4];
        battle_fb.blit_indexed(10, 10, 2, 2, &sprite, &pal);
    }

    #[test]
    fn saved_game_round_trip_keeps_the_board() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let bytes = std::fs::read(root.join("game/SLOT0.QGM")).expect("read SLOT0.QGM");
        let session = GameSession::from_saved_game(&SavedGame::parse(&bytes).unwrap()).unwrap();
        let mut session = session;
        session.orders.orders.push(StandingOrder {
            player: 0,
            unit_id: 2,
            order_type: OrderType::MoveToTile,
            target_x: 10,
            target_y: 11,
            target_unit_id: 0,
            is_insanity: true,
        });
        session.illusions.append(1, 2);
        session.illusions.append(102, 103);
        let written = session.to_saved_game(1, [true, true]).to_bytes();
        let loaded = GameSession::from_saved_game(&SavedGame::parse(&written).unwrap()).unwrap();
        assert!(session.board.occupancy.iter().any(|&id| id > 1));
        assert_eq!(loaded.board.occupancy, session.board.occupancy);
        assert_eq!(loaded.board.neutral_objects, session.board.neutral_objects);
        assert_eq!(loaded.board.orb_alive, session.board.orb_alive);
        assert_eq!(loaded.board.players, session.board.players);
        assert_eq!(loaded.board.terrain, session.board.terrain);
        assert_eq!(loaded.board.active_player, 1);
        assert_eq!(loaded.orders.orders, session.orders.orders);
        assert_eq!(loaded.illusions, session.illusions);

        // The same bytes are what the host sends a joining peer.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut join = dl_net::transport::TcpTransport::connect(listener.local_addr().unwrap()).unwrap();
        let mut host =
            dl_net::transport::TcpTransport::from_stream(listener.accept().unwrap().0).unwrap();
        let sender = std::thread::spawn(move || {
            dl_net::transport::NetTransport::send(&mut host, &NetMessage::StateSnapshot(written))
        });
        let received = dl_net::transport::NetTransport::recv(&mut join).expect("snapshot arrives");
        sender.join().unwrap().unwrap();
        assert!(matches!(received, NetMessage::StateSnapshot(b) if b.len() > 0x10000));
    }

    #[test]
    fn computer_units_spring_traps() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let bytes = std::fs::read(root.join("game/SLOT0.QGM")).expect("read SLOT0.QGM");
        let mut s = GameSession::from_saved_game(&SavedGame::parse(&bytes).unwrap()).unwrap();
        s.begin_player_turn(1);
        // Void traps everywhere: every computer unit that moves dies.
        s.board.traps.iter_mut().for_each(|t| *t = 17);
        let alive = |s: &GameSession| s.board.players[1].units.iter().filter(|u| u.hp() > 0).count();
        let before = alive(&s);
        s.run_computer_moves(1);
        assert!(alive(&s) < before);
    }

    #[test]
    fn two_sessions_sync_strategic_move_and_end_turn() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let qgm_bytes = std::fs::read(root.join("game/SLOT0.QGM")).expect("read SLOT0.QGM");
        let saved = SavedGame::parse(&qgm_bytes).expect("parse SLOT0.QGM");

        let mut host = GameSession::from_saved_game(&saved).unwrap();
        let mut peer = GameSession::from_saved_game(&saved).unwrap();
        host.begin_player_turn(0);
        peer.begin_player_turn(0);

        let u = &host.board.players[0].units[0];
        let reach = reachable_tiles(
            &host.board,
            0,
            u.char_type(),
            u.x(),
            u.y(),
            host.turn_moves[0][0],
        );
        let &(tx, ty) = reach.first().unwrap();

        let (mut net_host, mut net_peer) = MemoryTransport::pair();
        host.move_unit_and_sync(0, 0, tx, ty, Some(&mut net_host));
        let msg = net_peer.recv().unwrap();
        peer.apply_remote_message(0, msg);

        assert_eq!(peer.board.players[0].units[0].x(), tx);
        assert_eq!(peer.board.players[0].units[0].y(), ty);

        let sg = host.to_saved_game(0, [true, false]);
        let bytes = sg.to_bytes();
        let reparsed = SavedGame::parse(&bytes).unwrap();
        assert_eq!(reparsed.map_width, host.board.width);
        assert_eq!(reparsed.player_is_human, [1, 0]);
    }

    fn two_peers() -> (GameSession, GameSession) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let bytes = std::fs::read(root.join("game/SLOT0.QGM")).expect("read SLOT0.QGM");
        let saved = SavedGame::parse(&bytes).expect("parse SLOT0.QGM");
        let start = || {
            let mut s = GameSession::from_saved_game(&saved).unwrap();
            // Unit 0 stands among water, where nobody can be summoned.
            let u = &s.board.players[0].units[0];
            let (x, y) = (u.x() as usize, u.y() as usize);
            for x in x - 1..=x + 1 {
                s.board.terrain[x * dl_sim::board::BOARD_DIM + y - 1..][..3].fill(8);
            }
            s.begin_player_turn(0);
            s
        };
        (start(), start())
    }

    fn assert_same_state(a: &GameSession, b: &GameSession) {
        for p in 0..2 {
            assert_eq!(a.board.players[p].to_bytes(), b.board.players[p].to_bytes());
        }
        assert!(a.board.occupancy == b.board.occupancy, "occupancy differs");
        assert!(a.board.traps == b.board.traps, "traps differ");
        assert_eq!(a.turn_moves, b.turn_moves);
        assert_eq!(a.orders.orders, b.orders.orders);
        assert_eq!(a.illusions, b.illusions);
        assert_eq!(a.board.time_of_day, b.board.time_of_day);
    }

    /// An empty tile next to unit 0 of player 0 where `form` can be spawned.
    fn summon_tile(s: &GameSession, form: u8) -> (u8, u8) {
        let u = &s.board.players[0].units[0];
        for dx in -1..=1 {
            for dy in -1..=1 {
                let (x, y) = ((u.x() + dx) as usize, (u.y() + dy) as usize);
                if dl_sim::specials::can_spawn_at(&s.board, 0, x, y, form) {
                    return (x as u8, y as u8);
                }
            }
        }
        panic!("no free tile next to unit 0");
    }

    #[test]
    fn a_computer_shape_shifter_attacks_a_wizard_as_a_fire_elemental() {
        let (mut s, _) = two_peers();
        s.board.players[1].units[90] = dl_sim::placement::new_unit(15, 4).unwrap();
        s.board.players[0].units[91] = dl_sim::placement::new_unit(0, 0).unwrap();
        s.take_form_against(191, 92);
        let u = &s.board.players[1].units[90];
        assert_eq!((u.char_type(), u.true_type(), u.strength()), (10, 15, 5));
    }

    #[test]
    fn actions_leave_both_peers_in_the_same_state() {
        let (mut host, mut peer) = two_peers();
        let (mut net_host, mut net_peer) = MemoryTransport::pair();
        host.board.players[0].units[0].set_hp(60);
        peer.board.players[0].units[0].set_hp(60);
        let (x, y) = summon_tile(&host, 3);
        for s in [&mut host, &mut peer] {
            s.board.players[0].units[0].raw[1] = 15;
        }
        let actions = [
            GameAction::Summon { slot: 0, form: 3, x, y, cost: 8, conjure: false },
            GameAction::IssueOrder { unit_id: 2, order_type: 16, x: 10, y: 10, target_unit_id: 2 },
            GameAction::CancelOrder { unit_id: 2 },
            GameAction::DisarmAttempt { slot: 0 },
            GameAction::DisarmResult { slot: 0, x, y, success: true },
            GameAction::Morph { slot: 0, form: 7 },
        ];
        for action in actions {
            let done = host.perform(0, action, Some(&mut net_host));
            assert!(!matches!(done, ActionOutcome::Rejected(_)), "{action:?}: {done:?}");
            peer.apply_remote_message(0, net_peer.recv().unwrap());
            assert_same_state(&host, &peer);
        }
        host.tick_clock();
        host.begin_player_turn(0);
        peer.apply_remote_message(1, NetMessage::EndTurn);
        assert_same_state(&host, &peer);
    }

    /// Two machines fight a real battle over the wire with lag, each only knowing its own input.
    #[test]
    fn lagged_peers_fight_the_same_battle() {
        use dl_net::rollback::Rollback;
        use dl_sim::battle::{battle_input, BattleState, INPUT_HELD_MASK};
        use dl_sim::combat::{ArenaWalkability, Combatant};

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let amp = std::fs::read(root.join("game/BUR00.AMP")).expect("read BUR00.AMP");
        let amp = dl_assets::amp::ArenaObstacleMap::parse(&amp).unwrap();
        let walk = ArenaWalkability::from_tiles(&amp, 3);
        let open = (0..20)
            .flat_map(|c| (0..11).map(move |r| (c, r)))
            .filter(|&(c, r)| walk.map.tile(c, r) == Some(0))
            .count();
        assert!(open > 150, "arena is mostly walls: {open}/220 open");
        let (host, _) = two_peers();
        let fighter = |player: usize, facing| {
            let (sx, sy) = dl_sim::battle::BATTLE_START[player];
            let mut c = Combatant::from_unit(&host.board.players[player].units[0], sx, sy, facing);
            (c.hp, c.max_hp) = (40, 40);
            walk.place_fighter(&mut c);
            c
        };
        let game = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let art = dl_sim::art::HitArt::load(&game).ok().map(std::sync::Arc::new);
        let start = BattleState::new(fighter(0, 3), fighter(1, 7)).with_art(art);
        let mut peers = [0, 1].map(|side| Rollback::new(start.clone(), side, INPUT_HELD_MASK));
        let step = |s: &mut BattleState, i: [u8; 2]| s.step(&walk, [Some(i[0]), Some(i[1])]);

        let (net_a, net_b) = MemoryTransport::pair();
        let mut nets = [net_a, net_b];
        // Packets still "in flight", per receiving side, by the tick they arrive.
        let mut due: [std::collections::VecDeque<usize>; 2] = Default::default();
        for now in 0..2000 {
            for side in 0..2 {
                while due[side].front().is_some_and(|&t| t <= now) {
                    due[side].pop_front();
                    let Ok(NetMessage::BattleInput { packet, .. }) = nets[side].recv() else {
                        panic!("expected battle input");
                    };
                    peers[side].receive(packet, step);
                }
                if peers[side].confirmed().is_over() {
                    continue;
                }
                // Walk at the foe and keep attacking.
                let s = peers[side].predicted();
                let (me, foe) = if side == 0 { (&s.c0, &s.c1) } else { (&s.c1, &s.c0) };
                let input = battle_input(
                    (foe.x - me.x) / 40,
                    (foe.y - me.y) / 20,
                    now % (9 + side) == 0,
                    false,
                    false,
                    false,
                );
                if let Some(packet) = peers[side].advance(input, step) {
                    nets[side].send(&NetMessage::BattleInput { battle: 1, packet }).unwrap();
                    due[1 - side].push_back(now + 2 + now % 5);
                }
            }
        }
        let [a, b] = peers;
        assert!(a.confirmed().is_over(), "nobody died: {:?}", a.confirmed());
        assert_eq!(a.confirmed(), b.confirmed());
    }

    #[test]
    fn illusions_die_with_their_creator_but_conjurations_do_not() {
        for conjure in [false, true] {
            let (mut s, _) = two_peers();
            s.board.players[0].units[0].set_hp(60);
            let (x, y) = summon_tile(&s, 6);
            let summon = GameAction::Summon { slot: 0, form: 6, x, y, cost: 15, conjure };
            let ActionOutcome::Summoned { slot, .. } = s.perform(0, summon, None) else {
                panic!("summon rejected");
            };
            remove_unit(&mut s.board, 1);
            s.illusions.prune(&mut s.board);
            assert_eq!(s.board.players[0].units[slot].max_hp() > 0, conjure);
        }
    }

    #[test]
    fn a_creature_called_onto_an_enemys_trap_springs_it() {
        // Void and Poison, of the second player and of the first.
        for (trap, conjure) in [(17u8, false), (17, true), (21, true)] {
            let (mut host, mut peer) = two_peers();
            let (x, y) = summon_tile(&host, 6);
            let tile = usize::from(x) * BOARD_DIM + usize::from(y);
            let summon = GameAction::Summon { slot: 0, form: 6, x, y, cost: 15, conjure };
            for s in [&mut host, &mut peer] {
                s.board.players[0].units[0].set_hp(60);
                s.board.traps[tile] = trap;
            }
            // Not on one's own.
            assert!(matches!(host.perform(0, summon, None), ActionOutcome::Rejected(_)));
            for s in [&mut host, &mut peer] {
                s.board.traps[tile] = trap | 0x20;
                s.events = Some(Vec::new());
                let ActionOutcome::Summoned { slot, trap: sprung } = s.perform(0, summon, None) else {
                    panic!("summon rejected");
                };
                assert_eq!(sprung, Some(trap | 0x20));
                assert_eq!(s.board.players[0].units[0].hp(), 45);
                let creature = &s.board.players[0].units[slot];
                assert_eq!((creature.is_empty(), s.board.occupancy[tile] == 0), (trap == 17, trap == 17));
                assert_eq!(s.illusions.entries.iter().any(|&(_, made)| made == unit_id(0, slot)), false);
                // First it is seen to appear, and then what becomes of it.
                let events = s.events.as_ref().unwrap();
                assert!(matches!(events[0].what, Happening::Action(GameAction::Summon { .. })));
                assert!(!events[0].after.players[0].units[slot].is_empty());
                assert!(matches!(events[1].what, Happening::Trap { .. }));
            }
            assert_same_state(&host, &peer);
        }
    }

    #[test]
    fn the_insane_wander_far_and_only_go_mad_once() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let saved = SavedGame::parse(&std::fs::read(root.join("game/SLOT0.QGM")).unwrap()).unwrap();
        let mut s = GameSession::from_saved_game(&saved).unwrap();
        let sound = |u: &dl_sim::unit::Unit| u.hp() > 0 && dl_sim::traps::is_mind_trap_susceptible(u) && !u.is_illusion();
        let slot = s.board.players[0].units.iter().position(sound).unwrap();
        s.spring_trap(0, slot, 0x33);
        let u = &s.board.players[0].units[slot];
        assert!(u.is_insane());
        let order = s.orders.find_by_unit(unit_id(0, slot)).unwrap().clone();
        let (dx, dy) = ((order.target_x - u.x()).abs(), (order.target_y - u.y()).abs());
        assert!(dx >= s.board.width as i16 / 4 && dy >= s.board.height as i16 / 4, "{dx} {dy}");
        for _ in 0..5 {
            s.tick_clock();
            s.spring_trap(0, slot, 0x33);
            assert_eq!(s.orders.find_by_unit(unit_id(0, slot)), Some(&order));
        }
    }

    #[test]
    fn unspent_moves_stay_and_are_saved() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let saved = SavedGame::parse(&std::fs::read(root.join("game/SLOT0.QGM")).unwrap()).unwrap();
        let mut session = GameSession::from_saved_game(&saved).unwrap();
        // The original's own save knows them too.
        assert!(session.turn_moves[saved.active_player as usize].iter().any(|&m| m > 0));
        session.begin_player_turn(0);
        let (slot, dest, moves) = (0..100)
            .find_map(|slot| {
                let u = &session.board.players[0].units[slot];
                let moves = session.turn_moves[0][slot];
                let reach = reachable_tiles(&session.board, 0, u.char_type(), u.x(), u.y(), moves);
                (moves > 1 && !reach.is_empty()).then(|| (slot, reach[0], moves))
            })
            .unwrap();
        let route = session.plan_move(0, slot, dest, false).unwrap();
        session.move_unit_and_sync(0, slot, dest.0, dest.1, None);
        assert_eq!(session.turn_moves[0][slot], moves - route.cost);
        assert!(session.board.players[0].units[slot].has_moved());
        let again = SavedGame::parse(&session.to_saved_game(0, [true, false]).to_bytes()).unwrap();
        let again = GameSession::from_saved_game(&again).unwrap();
        assert_eq!(again.turn_moves, session.turn_moves);
    }

    #[test]
    fn traps_stay_and_a_teleport_lands_nearby() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let saved = SavedGame::parse(&std::fs::read(root.join("game/SLOT0.QGM")).unwrap()).unwrap();
        let mut session = GameSession::from_saved_game(&saved).unwrap();
        session.begin_player_turn(0);
        let slot = session.board.players[0].units.iter().position(|u| u.max_hp() > 0).unwrap();
        let from = (session.board.players[0].units[slot].x(), session.board.players[0].units[slot].y());
        let tile = from.0 as usize * BOARD_DIM + from.1 as usize;
        session.board.traps[tile] = 0x20 | TrapType::Teleport as u8;
        let mut peer = GameSession::from_board(session.board.clone());
        for s in [&mut session, &mut peer] {
            assert!(!s.spring_trap(0, slot, 0x36));
        }
        let unit = &session.board.players[0].units[slot];
        let (x, y) = (unit.x(), unit.y());
        assert_ne!((x, y), from);
        assert!((-10..10).contains(&(x - from.0)) && (-10..10).contains(&(y - from.1)));
        assert_eq!(session.board.occupancy_at(x as usize, y as usize), Some(unit_id(0, slot)));
        assert_eq!(session.board.occupancy[tile], 0);
        assert_eq!(session.board.traps[tile], 0x36);
        // Both sides of a network game agree.
        assert_eq!(peer.board.players[0].units[slot], *unit);
    }

    /// Two computers play the original's saved game against each other over a field of traps, with
    /// the dice for battles. Every turn ends, and the board stays in order.
    #[test]
    fn computers_play_each_other() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let saved = SavedGame::parse(&std::fs::read(root.join("game/SLOT0.QGM")).unwrap()).unwrap();
        let (mut turns, mut battles, mut springs, mut made) = (0, 0, 0, 0);
        for game in 0..6u32 {
            let mut session = GameSession::from_saved_game(&saved).unwrap();
            for tile in (game as usize..session.board.traps.len()).step_by(17) {
                if session.board.occupancy[tile] == 0 {
                    session.board.traps[tile] = 16 + (tile % 7) as u8 | if tile % 2 == 0 { 0x20 } else { 0 };
                }
            }
            session.computers[0].stir(game * 7919);
            let mut dice = game + 1;
            'game: for turn in 0..60 {
                let player = turn % 2;
                session.tick_clock();
                session.begin_player_turn(player);
                let mut fights = 0;
                while let Some((attacker, defender, x, y)) = session.run_computer_moves(player) {
                    fights += 1;
                    assert!(fights < 300, "turn {turn} does not end");
                    assert_ne!(attacker > 100, defender > 100);
                    dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    if dice >> 16 & 1 == 0 {
                        remove_unit(&mut session.board, defender);
                        let (p, slot) = decode_unit_id(attacker).unwrap();
                        enter_tile(&mut session.board, p, slot, x, y);
                    } else {
                        remove_unit(&mut session.board, attacker);
                    }
                    session.illusions.prune(&mut session.board);
                }
                battles += fights;
                turns += 1;
                made += session.illusions.entries.len();
                for (tile, &id) in session.board.occupancy.iter().enumerate() {
                    if let Some((p, slot)) = decode_unit_id(id) {
                        let u = &session.board.players[p].units[slot];
                        assert_eq!((u.x() as usize * BOARD_DIM + u.y() as usize, u.is_empty()), (tile, false));
                    }
                }
                if session.board.orb_alive.contains(&0) {
                    break 'game;
                }
            }
            springs += session.board.traps.iter().filter(|&&t| t & 0x40 != 0).count();
        }
        eprintln!("turns {turns} battles {battles} springs {springs} made {made}");
        assert!(battles > 20 && springs > 0);
    }

    /// The original's own saved games keep what their computer knew.
    #[test]
    fn a_computer_remembers_the_originals_saved_games() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let mut played = 0;
        for slot in 0..10 {
            let Ok(bytes) = std::fs::read(root.join(format!("SLOT{slot}.GAM"))) else { continue };
            let Ok(saved) = SavedGame::parse(&bytes) else { continue };
            let human = saved.player_is_human.map(|h| h != 0);
            if human == [true, true] || saved.ai_threat_grid.iter().all(|&b| b == 0) {
                continue;
            }
            let again = GameSession::from_saved_game(&saved).unwrap().to_saved_game(0, human);
            assert!(again.ai_threat_grid == saved.ai_threat_grid, "{slot}");
            assert_eq!((&again.d1470_raw, again.d1656_raw), (&saved.d1470_raw, saved.d1656_raw), "{slot}");
            assert_eq!(again.d98540, saved.d98540, "{slot}");
            played += 1;
        }
        eprintln!("{played} saved games with a computer that has played");
    }

    #[test]
    fn nobody_takes_over_the_orders_of_the_dead() {
        let (mut s, _) = two_peers();
        let order = |unit_id, order_type, target_unit_id| StandingOrder {
            player: 0,
            unit_id,
            order_type,
            target_x: 20,
            target_y: 20,
            target_unit_id,
            is_insanity: false,
        };
        let friends: Vec<u16> = (1..100).filter(|&id| !s.board.players[0].units[id as usize].is_empty()).map(|slot| slot + 1).collect();
        let (dies, escort) = (friends[0], friends[1]);
        s.orders.orders = vec![order(dies, OrderType::MoveToTile, 0), order(escort, OrderType::EscortUnit, dies)];
        remove_unit(&mut s.board, dies);
        s.bury_dead();
        assert_eq!(s.orders.orders, [order(escort, OrderType::EscortUnit, 0)]);
        s.begin_player_turn(0);
        assert_eq!(s.notices, ["YOUR ESCORTEE HAS BEEN KILLED. ORDER CANCELLED."]);
    }

    /// A Seer and an illusion eight tiles away.
    fn seer_and_illusion(limit: i32) -> GameSession {
        let mut session = crate::board_show::tests::field(&[(0, 7, (20, 20)), (0, 13, (12, 12)), (1, 3, (28, 20))]);
        session.board.players[1].units[0].raw[0x15] = 1;
        (session.moves_per_turn_limit, session.moves_remaining) = (limit, limit);
        session
    }

    #[test]
    fn a_seer_sees_through_illusions_where_it_arrives() {
        let mut session = seer_and_illusion(0);
        session.move_unit_and_sync(0, 0, 21, 20, None);
        assert!(session.board.players[1].units[0].hp() > 0, "seven tiles off");
        session.move_unit_and_sync(0, 0, 22, 20, None);
        assert_eq!(session.board.players[1].units[0].hp(), 0);
        assert_eq!(session.board.occupancy_at(28, 20), Some(0));
    }

    #[test]
    fn a_scream_does_not_dispel_illusions() {
        let mut session = seer_and_illusion(0);
        session.board.players[0].units[0].set_char_type(14);
        session.board.players[0].units[0].raw[1] = 14;
        session.board.players[0].units[0].set_max_hp(100);
        session.board.players[0].units[0].set_hp(100);
        enter_tile(&mut session.board, 0, 0, 23, 20);
        assert_eq!(session.perform(0, GameAction::DemonScream { slot: 0 }, None), ActionOutcome::Scream { hits: 0 });
        assert!(session.board.players[1].units[0].hp() > 0);
    }

    #[test]
    fn a_teleport_is_one_of_the_turns_moves() {
        let mut session = seer_and_illusion(3);
        let outcome = session.perform(0, GameAction::Teleport { slot: 1, x: 14, y: 12 }, None);
        assert!(matches!(outcome, ActionOutcome::Teleported(MoveOutcome::Moved)), "{outcome:?}");
        assert_eq!(session.moves_remaining, 2);
    }

    #[test]
    fn nobody_teleports_with_no_moves_left() {
        let mut session = seer_and_illusion(1);
        session.move_unit_and_sync(0, 0, 21, 20, None);
        assert!(session.out_of_moves());
        let life = session.board.players[0].units[1].hp();
        let outcome = session.perform(0, GameAction::Teleport { slot: 1, x: 14, y: 12 }, None);
        assert!(matches!(outcome, ActionOutcome::Rejected(_)), "{outcome:?}");
        let unit = &session.board.players[0].units[1];
        assert_eq!((unit.x(), unit.y(), unit.hp(), session.moves_remaining), (12, 12, life, 0));
    }
}
