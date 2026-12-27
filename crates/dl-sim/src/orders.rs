//! Strategic standing orders (`0x14954`..`0x14FF4`, `0x151C8`..`0x15CB0`).

use crate::board::{StrategicBoard, BOARD_DIM};
use crate::movement::{decode_unit_id, plan_march, reachable_tiles, March};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OrderType {
    FollowLord = 13,
    ChaseTemplar = 14,
    EscortUnit = 15,
    MoveToTile = 16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandingOrder {
    pub player: usize,
    pub unit_id: u16,
    pub order_type: OrderType,
    pub target_x: i16,
    pub target_y: i16,
    pub target_unit_id: u16,
    pub is_insanity: bool,
}

impl StandingOrder {
    /// Where it sends its unit now, or why it is over.
    fn goal(&self, board: &StrategicBoard) -> Result<(i16, i16), Option<&'static str>> {
        let (target, lost) = match self.order_type {
            OrderType::MoveToTile => return Ok((self.target_x, self.target_y)),
            OrderType::FollowLord => (board.orb_alive[self.player], None),
            OrderType::ChaseTemplar => (self.target_unit_id, Some("YOUR TEMPLAR HAS DIED. ORDER IS CANCELLED.")),
            OrderType::EscortUnit => (self.target_unit_id, Some("YOUR ESCORTEE HAS BEEN KILLED. ORDER CANCELLED.")),
        };
        decode_unit_id(target)
            .and_then(|(owner, slot)| board.players[owner].units.get(slot))
            .filter(|unit| unit.hp() > 0)
            .map(|unit| (unit.x(), unit.y()))
            .ok_or(lost)
    }

    /// Whether a unit there need go no further: it is on the tile, or next to whom it follows.
    fn is_done(&self, at: (i16, i16), goal: (i16, i16)) -> bool {
        let near = i16::from(self.order_type != OrderType::MoveToTile);
        (at.0 - goal.0).abs() <= near && (at.1 - goal.1).abs() <= near
    }

    /// (`0x14FF4`)
    fn done_message(&self) -> &'static str {
        if self.is_insanity { "SANITY IS REGAINED!" } else { "ORDER COMPLETED!" }
    }
}

#[derive(Debug, Default, Clone)]
pub struct OrderQueue {
    pub orders: Vec<StandingOrder>,
}

impl OrderQueue {
    pub fn find_by_unit(&self, unit_id: u16) -> Option<&StandingOrder> {
        self.orders.iter().find(|o| o.unit_id == unit_id)
    }

    /// Returns the standing order type for `unit_id` (`order_get_unit_type @ 0x15EA4`).
    pub fn order_type_for_unit(&self, unit_id: u16) -> Option<OrderType> {
        self.find_by_unit(unit_id).map(|o| o.order_type)
    }

    /// Finds `(slot, x, y)` for `unit_id` on `player`'s roster (`unit_find_by_id @ 0x15B68`).
    pub fn find_unit_xy_by_id(
        board: &StrategicBoard,
        player: usize,
        unit_id: u16,
    ) -> Option<(usize, i16, i16)> {
        let base = if player == 0 { 1u16 } else { 101u16 };
        let slot = unit_id.checked_sub(base)? as usize;
        let u = board.players.get(player)?.units.get(slot)?;
        (u.max_hp() > 0 && u.hp() > 0).then_some((slot, u.x(), u.y()))
    }

    /// Finds the nearest living friendly unit of `char_type` by Manhattan distance
    /// (`unit_find_nearest_by_type @ 0x15BD4`).
    pub fn find_nearest_friendly_by_type(
        board: &StrategicBoard,
        player: usize,
        from_x: i16,
        from_y: i16,
        char_type: u8,
    ) -> Option<u16> {
        let base = if player == 0 { 1u16 } else { 101u16 };
        let mut best_id: Option<u16> = None;
        let mut best_dist = i32::MAX;
        for (slot, u) in board.players.get(player)?.units.iter().enumerate().take(100) {
            if u.max_hp() == 0 || u.hp() == 0 || u.char_type() != char_type {
                continue;
            }
            let d = (u.x() as i32 - from_x as i32).abs() + (u.y() as i32 - from_y as i32).abs();
            if d < best_dist {
                best_dist = d;
                best_id = Some(base + slot as u16);
            }
        }
        best_id
    }

    /// Highlights eligible friendly unit tiles (`order_pick_friendly_unit @ 0x155F0`):
    /// either Templars (`char_type == 8`) or any non-self friendly unit.
    pub fn eligible_friendly_order_targets(
        board: &StrategicBoard,
        player: usize,
        self_unit_id: u16,
        templar_only: bool,
    ) -> Vec<(i16, i16)> {
        let base = if player == 0 { 1u16 } else { 101u16 };
        let mut out = Vec::new();
        let Some(pl) = board.players.get(player) else {
            return out;
        };
        for (slot, u) in pl.units.iter().enumerate().take(100) {
            if u.max_hp() == 0 || u.hp() == 0 {
                continue;
            }
            let uid = base + slot as u16;
            if uid == self_unit_id {
                continue;
            }
            if templar_only && (u.char_type() != 8 || u.state_flag_15() != 0 || u.state_flag_02() != 0) {
                continue;
            }
            out.push((u.x(), u.y()));
        }
        out
    }

    /// Returns valid destination tiles for `MoveToTile` standing orders
    /// (`order_pick_destination @ 0x158B8`): excludes impassable terrain (`6`) and,
    /// for non-Water-Elementals (`char_type != 9`), excludes water (`3`).
    pub fn valid_order_destinations(board: &StrategicBoard, char_type: u8) -> Vec<(i16, i16)> {
        use crate::movement::terrain_class;

        let mut out = Vec::new();
        for x in 0..(board.width as usize) {
            for y in 0..(board.height as usize) {
                let tile = board.terrain.get(x * BOARD_DIM + y).copied().unwrap_or(0);
                let cls = terrain_class(tile);
                if cls == 6 || (cls == 3 && char_type != 9) {
                    continue;
                }
                out.push((x as i16, y as i16));
            }
        }
        out
    }

    /// Assigns an Insanity-trap random `MoveToTile` standing order (`is_insanity = true`)
    /// at least `width / 4` and `height / 4` away from the unit (`order_insanity_wander @ 0x15CB0`).
    pub fn issue_insanity_wander(
        &mut self,
        board: &StrategicBoard,
        player: usize,
        unit_id: u16,
        mut rng_state: u32,
    ) -> Option<StandingOrder> {
        let (slot, ux, uy) = Self::find_unit_xy_by_id(board, player, unit_id)?;
        let ct = board.players[player].units[slot].char_type();
        let min_dx = (board.width as i32) / 4;
        let min_dy = (board.height as i32) / 4;
        let candidates: Vec<(i16, i16)> = Self::valid_order_destinations(board, ct)
            .into_iter()
            .filter(|&(tx, ty)| {
                (tx as i32 - ux as i32).abs() >= min_dx || (ty as i32 - uy as i32).abs() >= min_dy
            })
            .collect();
        if candidates.is_empty() {
            return None;
        }
        rng_state = rng_state.wrapping_mul(1103515245).wrapping_add(12345);
        let idx = ((rng_state >> 16) as usize) % candidates.len();
        let (tx, ty) = candidates[idx];
        let order = StandingOrder {
            player,
            unit_id,
            order_type: OrderType::MoveToTile,
            target_x: tx,
            target_y: ty,
            target_unit_id: 0,
            is_insanity: true,
        };
        self.orders.retain(|o| o.unit_id != unit_id);
        self.orders.push(order.clone());
        Some(order)
    }

    /// Where a unit that has just been given an order sets off to, if it has to go anywhere
    /// (`0x14E1C`, `0x33034`). It moves there like any other unit, and fights whoever it meets.
    pub fn first_step(&self, board: &StrategicBoard, unit_id: u16, moves: u8) -> Option<(i16, i16)> {
        let order = self.find_by_unit(unit_id)?;
        let slot = (unit_id as usize - 1) % 100;
        let unit = board.players[order.player].units.get(slot)?;
        if moves == 0 || unit.is_empty() || order.is_done((unit.x(), unit.y()), order.goal(board).ok()?) {
            return None;
        }
        Some(step_toward(board, slot, order, order.goal(board).ok()?, moves, false)?.0)
    }

    pub fn issue_order(&mut self, board: &StrategicBoard, order: StandingOrder) -> Result<(), &'static str> {
        if order.order_type == OrderType::FollowLord && order.player < 2 {
            if board.orb_alive[order.player] == order.unit_id {
                return Err("THAT IS YOUR ORB KEEPER!");
            }
        }
        if let Some(existing) = self.orders.iter().find(|o| o.unit_id == order.unit_id) {
            if existing.is_insanity {
                return Err("THIS CREATURE IS INSANE!");
            }
            self.orders.retain(|o| o.unit_id != order.unit_id);
        }
        self.orders.push(order);
        Ok(())
    }

    pub fn cancel_order(&mut self, unit_id: u16, force: bool) -> Result<bool, &'static str> {
        if let Some(pos) = self.orders.iter().position(|o| o.unit_id == unit_id) {
            if self.orders[pos].is_insanity && !force {
                return Err("THIS CREATURE IS INSANE!");
            }
            self.orders.remove(pos);
            return Ok(true);
        }
        Ok(false)
    }

    /// Executes one turn's standing-order step for `player` (`0x14954`, `0x14AC4`, `0x14BA0`, `0x14D04`).
    /// Returns status messages (e.g. `"ORDER COMPLETED!"`).
    pub fn step_orders_for_player(
        &mut self,
        board: &mut StrategicBoard,
        player: usize,
        turn_moves: &mut [u8],
    ) -> Vec<&'static str> {
        let mut messages = Vec::new();
        let mut completed_or_cancelled = Vec::new();

        for order in self.orders.iter().filter(|o| o.player == player) {
            let slot = if order.unit_id <= 100 {
                (order.unit_id - 1) as usize
            } else {
                (order.unit_id - 101) as usize
            };
            let Some(unit) = board.players.get(player).and_then(|p| p.units.get(slot)) else {
                completed_or_cancelled.push(order.unit_id);
                continue;
            };
            if unit.hp() == 0 {
                completed_or_cancelled.push(order.unit_id);
                continue;
            }
            let moves = turn_moves.get(slot).copied().unwrap_or(0);
            if moves == 0 {
                continue;
            }

            let ux = unit.x();
            let uy = unit.y();
            let (tx, ty) = match order.goal(board) {
                Ok(goal) => goal,
                Err(message) => {
                    messages.extend(message);
                    completed_or_cancelled.push(order.unit_id);
                    continue;
                }
            };

            if order.order_type == OrderType::MoveToTile && ux == tx && uy == ty {
                messages.push(order.done_message());
                completed_or_cancelled.push(order.unit_id);
                continue;
            }
            if order.is_done((ux, uy), (tx, ty)) {
                continue;
            }

            if let Some(((bx, by), cost)) = step_toward(board, slot, order, (tx, ty), moves, true) {
                relocate(board, player, slot, order.unit_id, (bx, by));
                turn_moves[slot] -= cost;
                if order.order_type == OrderType::MoveToTile && bx == tx && by == ty {
                    messages.push(order.done_message());
                    completed_or_cancelled.push(order.unit_id);
                }
            }
        }

        // A unit that finishes its insanity wander comes to its senses (`0x14FF4`).
        for order in self.orders.iter().filter(|o| o.is_insanity && completed_or_cancelled.contains(&o.unit_id)) {
            let slot = (order.unit_id as usize - 1) % 100;
            if let Some(u) = board.players[order.player].units.get_mut(slot) {
                u.set_is_insane(false);
            }
        }
        self.orders.retain(|o| !completed_or_cancelled.contains(&o.unit_id));
        messages
    }
}

/// Where a unit under orders gets this turn, and the moves it takes: on its way to the target, or
/// if there is none, to the tile it can reach that is closest to it (`0x33034`).
fn step_toward(
    board: &StrategicBoard,
    slot: usize,
    order: &StandingOrder,
    to: (i16, i16),
    moves: u8,
    halts: bool,
) -> Option<((i16, i16), u8)> {
    let player = order.player;
    // Whoever is sent to a tile goes round everybody (`byte_95FE6`).
    let march = March { fights: order.order_type != OrderType::MoveToTile, halts };
    if let Some(route) = plan_march(board, player, slot, to, moves, march) {
        return Some((route.end(), route.cost));
    }
    let unit = &board.players[player].units[slot];
    let from = (unit.x(), unit.y());
    let away = |(x, y): (i16, i16)| (x - to.0).abs() + (y - to.1).abs();
    reachable_tiles(board, player, unit.char_type(), from.0, from.1, moves)
        .into_iter()
        .filter(|&(x, y)| board.occupancy_at(x as usize, y as usize) == Some(0))
        .min_by_key(|&tile| away(tile))
        .filter(|&tile| away(tile) < away(from))
        .map(|tile| (tile, moves))
}

fn relocate(board: &mut StrategicBoard, player: usize, slot: usize, unit_id: u16, to: (i16, i16)) {
    let unit = &mut board.players[player].units[slot];
    let from = unit.x() as usize * BOARD_DIM + unit.y() as usize;
    unit.set_x(to.0);
    unit.set_y(to.1);
    board.occupancy[from] = 0;
    board.occupancy[to.0 as usize * BOARD_DIM + to.1 as usize] = unit_id;
}

#[cfg(test)]
mod tests {
    use super::*;
    use dl_assets::save::SavedGame;
    use std::path::Path;

    #[test]
    fn standing_order_issue_cancel_and_step() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let bytes = std::fs::read(root.join("game/SLOT0.QGM")).unwrap();
        let saved = SavedGame::parse(&bytes).unwrap();
        let mut board = StrategicBoard::from_saved_game(&saved).unwrap();

        let mut q = OrderQueue::default();
        // Rejects FollowLord on own Orb Keeper
        let orb_id = board.orb_alive[0];
        assert!(q
            .issue_order(
                &board,
                StandingOrder {
                    player: 0,
                    unit_id: orb_id,
                    order_type: OrderType::FollowLord,
                    target_x: 0,
                    target_y: 0,
                    target_unit_id: 0,
                    is_insanity: false,
                }
            )
            .is_err());

        // Insanity order cannot be cancelled without force
        q.issue_order(
            &board,
            StandingOrder {
                player: 0,
                unit_id: 2,
                order_type: OrderType::MoveToTile,
                target_x: 10,
                target_y: 10,
                target_unit_id: 0,
                is_insanity: true,
            },
        )
        .unwrap();
        assert!(q.cancel_order(2, false).is_err());
        assert_eq!(q.cancel_order(2, true), Ok(true));

        let mut moves = vec![4u8; board.players[0].units.len()];
        let _ = q.step_orders_for_player(&mut board, 0, &mut moves);

        // `0x15EA4`, `0x15B68`, `0x15BD4`, `0x155F0`, `0x158B8`, `0x15CB0`, `0x14870`:
        assert!(q.order_type_for_unit(999).is_none());
        let (_, ox, oy) = OrderQueue::find_unit_xy_by_id(&board, 0, orb_id).expect("orb xy");
        let oct = board.players[0].units[(orb_id - 1) as usize].char_type();
        assert_eq!(
            OrderQueue::find_nearest_friendly_by_type(&board, 0, ox, oy, oct),
            Some(orb_id)
        );
        let _ = OrderQueue::eligible_friendly_order_targets(&board, 0, orb_id, false);
        assert!(!OrderQueue::valid_order_destinations(&board, 3).is_empty());
        let ins = q.issue_insanity_wander(&board, 0, orb_id, 42);
        assert!(ins.is_some());
        assert_eq!(q.order_type_for_unit(orb_id), Some(OrderType::MoveToTile));
        assert!(q.first_step(&board, orb_id, 0).is_none());
        assert!(q.first_step(&board, orb_id, 4).is_some_and(|tile| tile != (ox, oy)));
    }

    #[test]
    fn finished_insanity_wander_restores_sanity() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let bytes = std::fs::read(root.join("game/SLOT0.QGM")).unwrap();
        let mut board = StrategicBoard::from_saved_game(&SavedGame::parse(&bytes).unwrap()).unwrap();
        let unit = &mut board.players[0].units[0];
        unit.set_is_insane(true);
        let (x, y) = (unit.x(), unit.y());
        let mut q = OrderQueue::default();
        q.orders.push(StandingOrder {
            player: 0,
            unit_id: 1,
            order_type: OrderType::MoveToTile,
            target_x: x,
            target_y: y,
            target_unit_id: 0,
            is_insanity: true,
        });
        q.step_orders_for_player(&mut board, 0, &mut [4u8; 100]);
        assert!(q.orders.is_empty());
        assert!(!board.players[0].units[0].is_insane());
    }
}
