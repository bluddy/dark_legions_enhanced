//! Placing one's army on the board before the game (`place_pieces` `0x39050`).

use std::path::Path;
use std::time::{Duration, Instant};

use dl_ai::turn::Computer;
use dl_assets::gif::GifImage;
use dl_sim::board::{StrategicBoard, BOARD_CELLS, BOARD_DIM};
use dl_sim::board_ext::{demote_from_templar, equip_ring, promote_to_templar, BoardViewport};
use dl_sim::movement::{decode_unit_id, in_playable_bounds, terrain_class};
use dl_sim::orders::{OrderQueue, OrderType, StandingOrder};
use dl_sim::placement::{is_in_placement_zone, new_unit, place_trap, place_unit, take_back_unit};

use crate::board_geometry::Geometry;
use crate::font::{blit_sup1, draw_og_text, draw_og_text_in};
use crate::keys::Action;
use crate::picker::{self, Event, Picker, PickerButton};
use crate::renderer::{og_3d_tile_at_with_mask, render_unit_stats_card, render_strategic_og_7x7, STRAT_PAL_TICK};
use crate::setup::{chance, ArmyPurchaseState, Placed, PurchaseKind, CATALOG, CATALOG_LEN};
use crate::shop::{answer, army_list_click, copy, draw_army_list, draw_notice, write_card, Next};
use crate::sprites::SpriteAtlas;
use crate::viewport::{Framebuffer, ViewMode};

/// How long a button stays in after a click. The original waits for the mouse button.
const PRESS: Duration = Duration::from_millis(120);
const SHAPE_SHIFTER: usize = 15;
const FIRST_RING: usize = 23;
/// How many things the bar shows at once.
const SHOWN: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarButton {
    Back,
    Forth,
    Done,
    OrbHolder,
    Restart,
}

/// What is hit in the bar above the board (`0x39050`): a button, or one of the things shown.
pub fn hit_test_bar(x: i32, y: i32) -> Option<Result<BarButton, usize>> {
    if !(0..53).contains(&y) {
        return None;
    }
    if (17..239).contains(&x) {
        return Some(Err(((x - 14) / 45) as usize));
    }
    let buttons = [
        (BarButton::Back, [251, 17, 267, 34]),
        (BarButton::Forth, [293, 17, 309, 34]),
        (BarButton::Done, [274, 21, 286, 31]),
        (BarButton::OrbHolder, [266, 35, 294, 47]),
        (BarButton::Restart, [266, 7, 294, 16]),
    ];
    let hit = |&&(_, [left, top, right, bottom]): &&(_, [i32; 4])| (left..=right).contains(&x) && (top..=bottom).contains(&y);
    buttons.iter().find(hit).map(|&(button, _)| Ok(button))
}

/// Something the player is told, or asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    Turn(usize),
    WrongHalf(usize),
    OutsideZone(usize),
    TrapOnWater,
    OnVoid,
    OnWater,
    OrbMissing,
    Unplaced,
    Restart,
    SelectHolder,
    NotYours,
    Cancelled,
    HolderRing,
    FiveRings,
    /// This ring does nothing more for them.
    RingFull(usize),
    /// Ours: a ring was clicked with no character selected to wear it.
    NobodySelected,
    /// Ours: the original cannot be left here.
    Leave,
    /// Buying on the board: not enough money, or as many characters as an army may have.
    TooDear,
    ArmyFull,
}

impl Notice {
    fn text(self) -> &'static str {
        match self {
            Self::Turn(0) => "PLAYER 1",
            Self::Turn(_) => "PLAYER 2",
            Self::WrongHalf(0) => "YOU ARE LIMITED TO THE BOTTOM HALF OF THE MAP.",
            Self::WrongHalf(_) => "YOU ARE LIMITED TO THE TOP HALF OF THE MAP.",
            Self::OutsideZone(0) => "YOU MUST PLACE YOUR CHARACTER IN THE LOWER ZONE.",
            Self::OutsideZone(_) => "YOU MUST PLACE YOUR CHARACTER IN THE UPPER ZONE.",
            Self::TrapOnWater => "TRAPS CAN NOT BE PLACED ON WATER OR VOID AREAS!",
            Self::OnVoid => "YOU CAN'T PLACE ANYTHING ON VOID TILES.",
            Self::OnWater => "ONLY WATER ELEMENTALS CAN BE PLACED ON WATER.",
            Self::OrbMissing => "YOUR ORB KEEPER HAS NOT BEEN CHOSEN!",
            Self::Unplaced => "YOU HAVE NOT PLACED ALL OF YOUR CHARACTERS!  DO YOU STILL WISH TO EXIT ?",
            Self::Restart => "DO YOU WISH TO RESTART PLACEMENT ?",
            Self::SelectHolder => "SELECT YOUR ORB HOLDER.",
            Self::NotYours => "NOT ONE OF YOUR CHARACTERS!",
            Self::Cancelled => "CANCELLED!",
            Self::HolderRing => "YOU CAN NOT MODIFY YOUR ORB HOLDER.",
            Self::FiveRings => "YOU CAN ONLY HAVE UP TO FIVE RINGS PER CHARACTER!",
            Self::RingFull(0) => "CHARACTER IS AT FULL SPEED!",
            Self::RingFull(1) => "CHARACTER IS AT FULL STRENGTH!",
            Self::RingFull(2) => "CHARACTER IS AT FULL STAMINA REGENERATION!",
            Self::RingFull(3) => "CHARACTER IS AT MAXIMUM PROTECTION!",
            Self::RingFull(4) => "CHARACTER IS AT FULL LIFEFORCE REGENERATION!",
            Self::RingFull(_) => "YOU CAN ONLY HAVE ONE RING OF LIFEFORCE PER CHARACTER!",
            Self::NobodySelected => "SELECT A CHARACTER FIRST.",
            Self::Leave => "DO YOU WANT TO RETURN TO THE MAIN MENU?",
            Self::TooDear => "YOU DO NOT HAVE ENOUGH GOLD FOR THAT!",
            Self::ArmyFull => "YOUR ARMY CAN NOT HAVE MORE CHARACTERS!",
        }
    }

    fn has_choice(self) -> bool {
        matches!(self, Self::Unplaced | Self::Restart | Self::Leave)
    }
}

/// A Shape Shifter waiting for its first form.
#[derive(Debug, Clone)]
struct Newcomer {
    at: (usize, usize),
    picker: Picker,
}

/// Buying on the board (the wide view's way): nothing is bought beforehand, but each thing is paid
/// for as it is put down and paid back as it is taken up.
struct Purse {
    credits: [i32; 2],
    /// The buying screen, for its sign of the army list, and that list's picture.
    screen: Option<GifImage>,
    viewarmy: Option<GifImage>,
    /// Its card of statistics: the board it lies on, and the large picture of each thing.
    charbord: Option<GifImage>,
    large: Vec<Option<GifImage>>,
    /// The thing whose card is being read.
    card: Option<usize>,
}

/// The most characters an army may have, as on the buying screen.
const MOST_UNITS: usize = 75;

/// Where the sign of the army list stands: at the foot of the screen, to the right.
const ARMY_SIGN: [i32; 4] = [300, 171, 16, 27];

/// Where in a slot of the bar its picture goes, on the original's screen: `[x, y, width, height]`.
const PORTRAIT: [i32; 4] = [20, 6, 32, 34];

fn within(x: i32, y: i32, [left, top, width, height]: [i32; 4]) -> bool {
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}

pub struct PlacementState {
    purse: Option<Purse>,
    /// The buying screen's pictures of everything, eight to a sheet.
    stills: [Option<GifImage>; 4],
    /// The thing last clicked in the bar: a second click on it opens its card.
    tapped: Option<usize>,
    /// The pointer is a looking glass, and a click on a character shows them.
    examining: bool,
    /// The character whose card is being read.
    inspected: Option<u16>,
    /// The character last clicked on the board, whose rings the bar shows.
    selected: Option<u16>,
    /// The line picked in the army list, when that is open.
    army: Option<usize>,
    place_gif: Option<GifImage>,
    selsup_gif: Option<GifImage>,
    pub board: StrategicBoard,
    /// What each player plans and knows, if it is a computer.
    pub computers: [Computer; 2],
    /// The orders a computer gave while placing its army.
    pub orders: OrderQueue,
    atlas: Option<SpriteAtlas>,
    pub player_human: [bool; 2],
    pub moves_limit: i32,
    pub counts: [[u8; CATALOG_LEN]; 2],
    pub active_player: usize,
    /// In a network game: only this side's army is placed here.
    pub solo: bool,
    /// The first thing the bar shows, among what is left to place.
    first: usize,
    /// Which of those shown is framed, and so picked.
    framed: usize,
    overhead: bool,
    /// Lines on the 3D board (`0x362D8`), the same setting as during the game.
    pub grid: bool,
    /// The next click is on whoever shall hold the Orb.
    choosing_holder: bool,
    notice: Option<Notice>,
    newcomer: Option<Newcomer>,
    press: Option<(BarButton, Instant)>,
    camera: (i32, i32),
    /// How much of the board is seen, and whether the mouse wheel changes that: the wide view.
    geo: Geometry,
    zoomable: bool,
}

fn is_ring(item: usize) -> bool {
    matches!(CATALOG[item].kind, PurchaseKind::Ring(_))
}

/// Puts rings back among those still to be given out.
fn return_rings(counts: &mut [u8; CATALOG_LEN], rings: [u16; 6]) {
    for (r, back) in rings.into_iter().enumerate() {
        counts[FIRST_RING + r] = counts[FIRST_RING + r].saturating_add(back as u8);
    }
}

impl PlacementState {
    pub fn from_purchase(game_dir: &Path, purchase: &ArmyPurchaseState) -> Result<Self, String> {
        let mut board = purchase.board(game_dir)?;
        board.computer_level = purchase.computer_level;
        let mut counts = purchase.counts;
        let mut computers: [Computer; 2] = Default::default();
        let mut orders = OrderQueue::default();
        for p in 0..2 {
            if purchase.player_human[p] {
                continue;
            }
            computers[p].stir(chance() ^ p as u32);
            let escorts = computers[p].place_army(&mut board, p, &counts[p]);
            let holder = board.orb_alive[p];
            orders.orders.extend(escorts.into_iter().map(|unit_id| StandingOrder {
                player: p,
                unit_id,
                order_type: OrderType::EscortUnit,
                target_x: 0,
                target_y: 0,
                target_unit_id: holder,
                is_insanity: false,
            }));
            counts[p] = [0; CATALOG_LEN];
        }
        let gif = |name| std::fs::read(game_dir.join(name)).ok().and_then(|b| GifImage::parse(&b).ok());
        let mut state = Self {
            purse: None,
            stills: [1, 2, 3, 4].map(|n| {
                std::fs::read(game_dir.join(format!("STILLS{n:02}.GIF"))).ok().and_then(|b| GifImage::parse(&b).ok())
            }),
            tapped: None,
            examining: false,
            inspected: None,
            selected: None,
            army: None,
            place_gif: gif("PLACE.GIF"),
            selsup_gif: gif("SEL_SUP.GIF"),
            board,
            computers,
            orders,
            atlas: SpriteAtlas::load_from_game_dir(game_dir).ok(),
            player_human: purchase.player_human,
            moves_limit: purchase.moves_limit,
            counts,
            active_player: if purchase.solo { purchase.active_buyer } else { usize::from(!purchase.player_human[0]) },
            solo: purchase.solo,
            first: 0,
            framed: 0,
            overhead: false,
            grid: false,
            choosing_holder: false,
            notice: None,
            newcomer: None,
            press: None,
            camera: (0, 0),
            geo: Geometry::ORIGINAL,
            zoomable: false,
        };
        state.start_placing();
        Ok(state)
    }

    /// The first player starts at the lower left of the board, the second at the upper left (`0x12E34`).
    fn start_placing(&mut self) {
        self.pick_first();
        self.selected = None;
        self.choosing_holder = false;
        self.camera = (0, if self.active_player == 0 { 42 } else { 0 });
        self.clamp_camera();
        if self.player_human == [true, true] && !self.solo {
            self.notice = Some(Notice::Turn(self.active_player));
        }
    }

    fn pick_first(&mut self) {
        (self.first, self.framed) = (0, 0);
    }

    /// What there is left to place, in order.
    fn left(&self) -> Vec<usize> {
        // With a purse everything is always to be had.
        if self.purse.is_some() {
            return (0..CATALOG_LEN).collect();
        }
        // A ring the selected character wears stays in the bar, to be taken off there.
        (0..CATALOG_LEN).filter(|&i| self.counts[self.active_player][i] > 0 || self.worn(i) > 0).collect()
    }

    /// What the bar shows in one of its places.
    fn in_bar(&self, slot: usize) -> Option<usize> {
        self.left().get((self.first + slot) % self.places_in_bar()).copied()
    }

    /// How many of this the selected character wears.
    fn worn(&self, item: usize) -> u8 {
        let Some((owner, slot)) = self.selected.and_then(decode_unit_id) else { return 0 };
        let rings = self.board.players[owner].units[slot].rings();
        item.checked_sub(FIRST_RING).and_then(|ring| rings.get(ring)).copied().unwrap_or(0)
    }

    /// Takes one ring of a kind off the selected character. The character is made anew and given
    /// the rest, which leaves everything as if that one had never been worn.
    fn take_ring_off(&mut self, item: usize) -> bool {
        let Some((id, (owner, slot))) = self.selected.and_then(|id| Some((id, decode_unit_id(id)?))) else { return false };
        if self.worn(item) == 0 {
            return false;
        }
        let old = &self.board.players[owner].units[slot];
        let Some(mut fresh) = new_unit(old.true_type(), old.char_type()) else { return false };
        fresh.set_x(old.x());
        fresh.set_y(old.y());
        let mut rings: [u8; 6] = std::array::from_fn(|r| old.rings()[r]);
        rings[item - FIRST_RING] -= 1;
        for (ring, &count) in rings.iter().enumerate() {
            for _ in 0..count {
                equip_ring(&mut fresh, id, self.board.orb_alive[owner], ring);
            }
        }
        self.board.players[owner].units[slot] = fresh;
        self.counts[owner][item] += 1;
        self.settle_purse();
        true
    }

    fn places_in_bar(&self) -> usize {
        self.left().len().max(SHOWN)
    }

    /// Where in the list what is picked stands. It goes by the frame, so that what is framed is what
    /// is put down, however the list closes up.
    fn picked(&self) -> usize {
        (self.first + self.framed) % self.places_in_bar()
    }

    /// What a click on the board puts down. A ring is never that: it goes to whoever is selected.
    fn picked_item(&self) -> Option<usize> {
        self.left().get(self.picked()).copied().filter(|&item| !is_ring(item))
    }

    /// Buys what is put down, with what `purchase` has left unspent.
    pub fn shop_here(&mut self, game_dir: &Path, purchase: &ArmyPurchaseState) {
        let gif = |name: String| std::fs::read(game_dir.join(name)).ok().and_then(|b| GifImage::parse(&b).ok());
        self.purse = Some(Purse {
            credits: purchase.credits_left,
            screen: gif("SELECT.GIF".to_string()),
            viewarmy: gif("VIEWARMY.GIF".to_string()),
            charbord: gif("CHARBORD.GIF".to_string()),
            large: (0..CATALOG_LEN).map(|i| gif(format!("STILL{i:02}.GIF"))).collect(),
            card: None,
        });
    }

    /// The pointer to show: the looking glass while examining.
    pub fn pointer(&self) -> usize {
        usize::from(self.examining)
    }

    /// How many of each character stand on the board.
    fn army_by_kind(&self) -> [u8; 16] {
        let mut kinds = [0u8; 16];
        for unit in self.board.players[self.active_player].units.iter().filter(|unit| !unit.is_empty()) {
            kinds[usize::from(unit.true_type()).min(15)] += 1;
        }
        kinds
    }

    fn units_placed(&self) -> usize {
        self.board.players[self.active_player].units.iter().filter(|u| u.max_hp() > 0).count()
    }

    /// Pays for one of `item` and hands it over to be put down. Whatever is not put down is paid
    /// back by [`Self::settle_purse`].
    fn lend(&mut self, item: usize) {
        let (p, full) = (self.active_player, self.units_placed() >= MOST_UNITS);
        let Some(purse) = &mut self.purse else { return };
        let cost = CATALOG[item].cost;
        if purse.credits[p] >= cost && !(full && matches!(CATALOG[item].kind, PurchaseKind::Unit(_))) {
            purse.credits[p] -= cost;
            self.counts[p][item] += 1;
        }
    }

    /// Everything not on the board is money again.
    fn settle_purse(&mut self) {
        let p = self.active_player;
        let Some(purse) = &mut self.purse else { return };
        for (item, count) in self.counts[p].iter_mut().enumerate() {
            purse.credits[p] += CATALOG[item].cost * i32::from(std::mem::take(count));
        }
    }

    /// With `on`, the board is seen as widely as during the game.
    pub fn set_wide(&mut self, on: bool) {
        (self.zoomable, self.geo) = (on, if on { Geometry::WIDE } else { Geometry::ORIGINAL });
        self.clamp_camera();
    }

    /// The size of the frame the board is drawn on, if it is not the original's.
    pub fn wide_frame(&self) -> Option<(usize, usize)> {
        (self.geo != Geometry::ORIGINAL && !self.overhead).then(|| self.geo.frame())
    }

    fn view(&self) -> BoardViewport {
        let mut view = BoardViewport::new(self.board.width as i32, self.board.height as i32);
        view.is_2d_mode = self.overhead;
        view.span = self.geo.tiles;
        (view.cam_x, view.cam_y) = self.camera;
        view
    }

    fn clamp_camera(&mut self) {
        let mut view = self.view();
        view.clamp();
        self.camera = (view.cam_x, view.cam_y);
    }

    /// Moves what is seen of the board. Returns whether it did.
    pub fn scroll(&mut self, x: i32, y: i32) -> bool {
        if self.notice.is_some() || self.newcomer.is_some() {
            return false;
        }
        let before = self.camera;
        self.camera = (before.0 + x, before.1 + y);
        self.clamp_camera();
        self.camera != before
    }

    fn tile_at(&self, x: i32, y: i32) -> Option<(usize, usize)> {
        let (tx, ty) = if self.overhead {
            let view = self.view();
            if x <= view.origin_2d_x as i32 || x >= 320 - view.origin_2d_x as i32 {
                return None;
            }
            view.click_to_tile(x, y, None)?
        } else if let Some((width, height)) = self.wide_frame() {
            let (dx, dy) = self.geo.tile_at(x * width as i32 / 320, y * height as i32 / 200)?;
            ((self.camera.0 + dx) as i16, (self.camera.1 + dy) as i16)
        } else {
            let mask = self.atlas.as_ref().and_then(|a| a.tilenum_gif.as_ref());
            let (dx, dy) = og_3d_tile_at_with_mask(x, y, mask)?;
            ((self.camera.0 + dx) as i16, (self.camera.1 + dy) as i16)
        };
        in_playable_bounds(&self.board, tx, ty).then_some((tx as usize, ty as usize))
    }

    /// Whose unit stands there, and which.
    fn unit_at(&self, x: usize, y: usize) -> Option<(usize, usize, u16)> {
        let id = self.board.occupancy_at(x, y).filter(|&id| id != 0)?;
        decode_unit_id(id).map(|(owner, slot)| (owner, slot, id))
    }

    /// The player's character whose picture is over this tile. Seen from the side, one stands up
    /// into the two tiles behind theirs, and the nearer is drawn over the farther.
    fn pictured(&self, player: usize, (x, y): (usize, usize)) -> Option<u16> {
        let height = if self.overhead { 0 } else { 2 };
        (y..=y + height)
            .rev()
            .filter(|&y| y < self.board.height as usize)
            .filter_map(|y| self.unit_at(x, y))
            .find(|&(owner, _, _)| owner == player)
            .map(|(_, _, id)| id)
    }

    /// Takes one of the player's units off the board, to place it again. Its rings come back too.
    fn take_back(&mut self, unit_id: u16) {
        if let Some((char_type, rings)) = take_back_unit(&mut self.board, unit_id) {
            let counts = &mut self.counts[self.active_player];
            counts[char_type as usize] = counts[char_type as usize].saturating_add(1);
            return_rings(counts, rings.map(u16::from));
        }
    }

    fn take_back_trap(&mut self, x: usize, y: usize) -> bool {
        let trap = self.board.trap_at(x, y).unwrap_or(0);
        if trap == 0 || usize::from((trap & 0x20) >> 5) != self.active_player {
            return false;
        }
        self.board.traps[x * BOARD_DIM + y] = 0;
        let count = &mut self.counts[self.active_player][usize::from(trap & 0x1F)];
        *count = count.saturating_add(1);
        true
    }

    /// Gives the Orb to one of the player's units (`0x3693C`), which cannot wear rings: the player
    /// gets back any it had.
    pub fn choose_orb_holder(&mut self, unit_id: u16) -> bool {
        let p = self.active_player;
        let Some((owner, slot)) = decode_unit_id(unit_id).filter(|&(owner, _)| owner == p) else {
            return false;
        };
        if let Some((_, old)) = decode_unit_id(self.board.orb_alive[p]) {
            demote_from_templar(&mut self.board.players[p].units[old]);
        }
        let mut rings = [0; 6];
        promote_to_templar(&mut self.board.players[owner].units[slot], &mut rings);
        return_rings(&mut self.counts[p], rings);
        self.board.orb_alive[p] = unit_id;
        self.choosing_holder = false;
        // Whoever holds the Orb wears no rings.
        self.settle_purse();
        true
    }

    fn click_for_holder(&mut self, x: usize, y: usize) {
        let Some((owner, _, id)) = self.unit_at(x, y) else {
            self.choosing_holder = false;
            self.notice = Some(Notice::Cancelled);
            return;
        };
        if owner == self.active_player {
            self.choose_orb_holder(id);
        } else if self.board.compute_visibility_grid(self.active_player)[x * BOARD_DIM + y] != 0 {
            self.notice = Some(Notice::NotYours);
        } else {
            // It does not tell that somebody is there.
            self.choosing_holder = false;
        }
    }

    /// The player is done. Someone must hold the Orb first.
    pub fn done(&mut self) -> Placed {
        if self.board.orb_alive[self.active_player] == 0 {
            self.notice = Some(Notice::OrbMissing);
        } else if self.purse.is_none() && !self.left().is_empty() {
            self.notice = Some(Notice::Unplaced);
        } else {
            return self.finish();
        }
        Placed::NotYet
    }

    fn finish(&mut self) -> Placed {
        if !self.solo && self.active_player == 0 && self.player_human[1] {
            self.active_player = 1;
            self.start_placing();
            return Placed::NextPlayer;
        }
        Placed::Start
    }

    /// Places what is picked, or takes back what is there (`0x39608`).
    pub fn place_at(&mut self, x: usize, y: usize) {
        let p = self.active_player;
        let item = self.picked_item();
        let kind = item.map(|item| CATALOG[item].kind);
        let unit = self.unit_at(x, y);
        match unit {
            // A click selects, and a second one takes the character back.
            Some((owner, _, id)) if owner == p => {
                if self.selected.replace(id) == Some(id) {
                    self.selected = None;
                    self.take_back(id);
                    self.settle_purse();
                    self.settle(item.is_some());
                }
                return;
            }
            Some(_) => {
                self.selected = None;
                return;
            }
            None => {
                self.selected = None;
                // A trap goes on and off with a click, whatever is picked.
                if self.board.trap_at(x, y).unwrap_or(0) != 0 {
                    if self.take_back_trap(x, y) {
                        self.settle_purse();
                        self.settle(item.is_some());
                    }
                    return;
                }
                let (height, trap) = (self.board.height as usize, matches!(kind, Some(PurchaseKind::Trap(_))));
                if !is_in_placement_zone(p, y, height, trap) {
                    let own_half = is_in_placement_zone(p, y, height, true);
                    self.notice = Some(if own_half { Notice::OutsideZone(p) } else { Notice::WrongHalf(p) });
                    return;
                }
            }
        }
        let (Some(item), Some(kind)) = (item, kind) else { return };
        if !self.draw_from_stock(item) {
            return;
        }
        let ground = terrain_class(self.board.terrain_at(x, y).unwrap_or(0));
        let placed = match kind {
            // Never picked up to be put down.
            PurchaseKind::Ring(_) => false,
            PurchaseKind::Trap(_) if ground == 3 || ground == 6 => {
                self.notice = Some(Notice::TrapOnWater);
                false
            }
            PurchaseKind::Trap(trap) => place_trap(&mut self.board, p, trap, x, y),
            PurchaseKind::Unit(_) if item == SHAPE_SHIFTER => {
                // It has to start as someone else, and is asked before the ground is looked at.
                // It costs nothing here, whatever the bars say (`0x39A2E`).
                let picker = Picker::open(SHAPE_SHIFTER as u8, 25, 25, Instant::now());
                self.newcomer = picker.map(|picker| Newcomer { at: (x, y), picker });
                // It is paid for when it is taken.
                self.settle_purse();
                return;
            }
            PurchaseKind::Unit(who) => self.place_character(who, who, x, y),
        };
        if placed {
            self.counts[p][item] -= 1;
        }
        self.settle_purse();
        if placed {
            self.settle(true);
        }
    }

    /// Sees that there is one of these to hand over, buying it if things are bought here.
    fn draw_from_stock(&mut self, item: usize) -> bool {
        let p = self.active_player;
        self.lend(item);
        if self.counts[p][item] > 0 {
            return true;
        }
        self.notice = Some(if self.purse.as_ref().is_some_and(|purse| purse.credits[p] >= CATALOG[item].cost) {
            Notice::ArmyFull
        } else {
            Notice::TooDear
        });
        false
    }

    /// Puts a ring on the selected character.
    fn give_ring(&mut self, item: usize) {
        let PurchaseKind::Ring(ring) = CATALOG[item].kind else { return };
        let Some((id, (p, slot))) = self.selected.and_then(|id| Some((id, decode_unit_id(id)?))) else {
            self.notice = Some(Notice::NobodySelected);
            return;
        };
        if !self.draw_from_stock(item) {
            return;
        }
        let holder = self.board.orb_alive[p];
        let wearer = &mut self.board.players[p].units[slot];
        let worn: u32 = wearer.rings().iter().map(|&n| u32::from(n)).sum();
        if equip_ring(wearer, id, holder, ring) {
            self.counts[p][item] -= 1;
        } else {
            self.notice = Some(match () {
                () if id == holder => Notice::HolderRing,
                () if worn >= 5 => Notice::FiveRings,
                () => Notice::RingFull(ring),
            });
        }
        self.settle_purse();
        self.first %= self.places_in_bar();
    }

    fn place_character(&mut self, who: u8, form: u8, x: usize, y: usize) -> bool {
        match terrain_class(self.board.terrain_at(x, y).unwrap_or(0)) {
            6 => self.notice = Some(Notice::OnVoid),
            3 if form != 9 => self.notice = Some(Notice::OnWater),
            _ => return place_unit(&mut self.board, self.active_player, who, form, x, y).is_some(),
        }
        false
    }

    /// When the last of the list has been placed, the first is picked. Otherwise the next one has
    /// taken its place.
    /// `held` says there was something to put down before: a bar that is showing rings is
    /// left where it is.
    fn settle(&mut self, held: bool) {
        self.first %= self.places_in_bar();
        if held && self.picked_item().is_none() {
            self.pick_first();
        }
    }

    fn pick_form(&mut self, button: PickerButton) {
        if let Some(newcomer) = &mut self.newcomer {
            newcomer.picker.press(button, Instant::now());
        }
    }

    /// Goes on with the box for a Shape Shifter's form. Returns whether there is something new to draw.
    fn tick_newcomer(&mut self, now: Instant) -> bool {
        let Some(newcomer) = &mut self.newcomer else { return false };
        match newcomer.picker.tick(now) {
            Event::Nothing => return false,
            Event::Changed | Event::TooDear => {}
            Event::Closed(taken) => {
                let (x, y) = newcomer.at;
                self.newcomer = None;
                let Some(form) = taken else { return true };
                self.lend(SHAPE_SHIFTER);
                if self.counts[self.active_player][SHAPE_SHIFTER] == 0 {
                    return true;
                }
                if self.place_character(SHAPE_SHIFTER as u8, form.who, x, y) {
                    self.counts[self.active_player][SHAPE_SHIFTER] -= 1;
                    self.settle_purse();
                    self.settle(true);
                }
                self.settle_purse();
            }
        }
        true
    }

    /// Takes everything back, to start again.
    fn restart(&mut self) {
        for x in 0..self.board.width as usize {
            for y in 0..self.board.height as usize {
                match self.unit_at(x, y) {
                    Some((owner, _, id)) if owner == self.active_player => self.take_back(id),
                    _ => {
                        self.take_back_trap(x, y);
                    }
                }
            }
        }
        self.settle_purse();
        self.start_placing();
    }

    fn hear(&mut self, yes: bool) -> Next {
        match self.notice.take() {
            Some(Notice::Leave) if yes => return Next::Leave,
            Some(Notice::Restart) if yes => self.restart(),
            Some(Notice::Unplaced) if yes => {
                if self.finish() == Placed::Start {
                    return Next::Place;
                }
            }
            // It asks once more.
            Some(Notice::NotYours) => self.notice = Some(Notice::SelectHolder),
            _ => {}
        }
        Next::Click
    }

    fn press(&mut self, button: BarButton) -> Next {
        self.press = Some((button, Instant::now()));
        let places = self.places_in_bar();
        self.tapped = None;
        match button {
            BarButton::Back | BarButton::Forth => {
                self.first = match button {
                    BarButton::Forth => (self.first + SHOWN) % places,
                    _ if self.first < SHOWN => self.first + places - SHOWN,
                    _ => self.first - SHOWN,
                };
                self.framed = 0;
            }
            BarButton::OrbHolder => {
                self.choosing_holder = true;
                self.notice = Some(Notice::SelectHolder);
            }
            BarButton::Restart => self.notice = Some(Notice::Restart),
            BarButton::Done => {
                if self.done() == Placed::Start {
                    return Next::Place;
                }
            }
        }
        Next::Click
    }

    /// The mouse wheel turns the bar, as its arrows do. Below the bar it brings the wide view
    /// closer or takes it further off.
    pub fn wheel(&mut self, down: bool, y: i32) {
        if self.notice.is_some() || self.newcomer.is_some() || self.covered() {
            return;
        }
        if y >= 53 && self.zoomable && !self.overhead {
            self.zoom(if down { -1 } else { 1 });
        } else {
            self.press(if down { BarButton::Forth } else { BarButton::Back });
        }
    }

    /// Keeps what is in the middle there.
    fn zoom(&mut self, closer: i32) {
        let (old, new) = (self.geo, self.geo.zoomed(closer));
        let by = old.tiles / 2 - new.tiles / 2;
        self.geo = new;
        self.camera = (self.camera.0 + by, self.camera.1 + by);
        self.clamp_camera();
    }

    /// What the open card of a thing is about.
    fn reading(&self) -> Option<usize> {
        self.purse.as_ref().and_then(|purse| purse.card)
    }

    /// Whether a card or the list covers everything.
    fn covered(&self) -> bool {
        self.reading().is_some() || self.inspected.is_some() || self.army.is_some()
    }

    fn close_card(&mut self) -> bool {
        let thing = self.purse.as_mut().is_some_and(|purse| purse.card.take().is_some());
        thing | self.inspected.take().is_some()
    }

    pub fn click(&mut self, x: i32, y: i32) -> Next {
        if self.close_card() {
            return Next::Click;
        }
        if self.army.is_some() {
            match army_list_click(x, y) {
                Some(row) => self.army = row,
                None => return Next::Stay,
            }
            return Next::Click;
        }
        if let Some(notice) = self.notice {
            return answer(notice.has_choice(), x, y).map_or(Next::Stay, |yes| self.hear(yes));
        }
        if self.newcomer.is_some() {
            let Some(button) = picker::button_at(x, y) else { return Next::Stay };
            self.pick_form(button);
            return Next::Click;
        }
        if self.choosing_holder {
            match self.tile_at(x, y) {
                Some((x, y)) => self.click_for_holder(x, y),
                None => self.choosing_holder = false,
            }
            return Next::Stay;
        }
        match hit_test_bar(x, y) {
            Some(Ok(button)) => return self.press(button),
            // A ring is given to whoever is selected, and the frame stays where it was. Under
            // the looking glass it is read about instead.
            Some(Err(slot)) if self.in_bar(slot).is_some_and(is_ring) => {
                let item = self.in_bar(slot);
                self.tapped = None;
                match self.purse.as_mut().filter(|_| self.examining) {
                    Some(purse) => purse.card = item,
                    None if !self.examining => item.into_iter().for_each(|item| self.give_ring(item)),
                    None => {}
                }
                return Next::Click;
            }
            Some(Err(slot)) => {
                (self.framed, self.examining) = (slot, false);
                // The first click picks, the next on the same opens its card.
                let item = self.picked_item();
                let again = std::mem::replace(&mut self.tapped, item) == item;
                if let Some(purse) = self.purse.as_mut().filter(|_| again) {
                    purse.card = item;
                    return Next::Click;
                }
            }
            None if self.purse.is_some() && within(x, y, ARMY_SIGN) => {
                self.army = Some(0);
                return Next::Click;
            }
            None if y >= 53 && self.examining => {
                // Only one's own: the others are not to be seen.
                let p = self.active_player;
                if let Some(id) = self.tile_at(x, y).and_then(|tile| self.pictured(p, tile)) {
                    self.inspected = Some(id);
                    return Next::Click;
                }
            }
            None if y >= 53 => {
                if let Some((x, y)) = self.tile_at(x, y) {
                    self.place_at(x, y);
                }
            }
            None => {}
        }
        Next::Stay
    }

    /// The other mouse button takes a ring off the selected character, on that ring in the bar.
    /// Anywhere else it takes up the looking glass, or puts it down.
    pub fn right_click(&mut self, x: i32, y: i32) {
        if self.close_card() || self.army.take().is_some() {
            return;
        }
        if self.notice.is_none() && self.newcomer.is_none() {
            if let Some(Err(slot)) = hit_test_bar(x, y) {
                if self.in_bar(slot).is_some_and(|item| self.take_ring_off(item)) {
                    return;
                }
            }
            (self.examining, self.choosing_holder) = (!self.examining, false);
        }
    }

    pub fn key(&mut self, action: Action) -> Next {
        if self.close_card() || self.army.take().is_some() {
            return Next::Stay;
        }
        if action == Action::Back && std::mem::take(&mut self.examining) {
            return Next::Stay;
        }
        if self.notice.is_some() {
            return match action {
                Action::Confirm => self.hear(true),
                Action::Back => self.hear(false),
                _ => Next::Stay,
            };
        }
        if self.newcomer.is_some() {
            if let Some(button) = PickerButton::from_key(action) {
                self.pick_form(button);
            }
            return Next::Stay;
        }
        match action {
            Action::PlacementOverhead => {
                self.overhead = !self.overhead;
                self.clamp_camera();
            }
            Action::PlacementGrid => self.grid = !self.grid,
            Action::ResetPlacement => return self.press(BarButton::Restart),
            Action::Confirm => return self.press(BarButton::Done),
            Action::Back if self.choosing_holder => self.choosing_holder = false,
            Action::Back => self.notice = Some(Notice::Leave),
            Action::MenuLeft => drop(self.scroll(-1, 0)),
            Action::MenuRight => drop(self.scroll(1, 0)),
            Action::MenuUp => drop(self.scroll(0, -1)),
            Action::MenuDown => drop(self.scroll(0, 1)),
            _ => {}
        }
        Next::Stay
    }

    /// Lets a button out again. Returns whether there is something new to draw.
    pub fn tick(&mut self, now: Instant) -> bool {
        let let_out = self.press.take_if(|(_, since)| now.saturating_duration_since(*since) >= PRESS).is_some();
        self.tick_newcomer(now) || let_out
    }

    /// How long the screen can wait for the next `tick`.
    pub fn wait(&self, now: Instant) -> Duration {
        let due = self.newcomer.as_ref().and_then(|newcomer| newcomer.picker.due(now));
        let usual = Duration::from_millis(60);
        due.map_or(usual, |due| due.saturating_duration_since(now).min(usual))
    }

    /// The rows that mark how far units and traps may go, for both players (`0x3CC10`).
    fn marked_rows(&self) -> Vec<(i16, i16)> {
        let height = self.board.height as i16;
        let rows = [height / 2, height / 2 - 1, height / 4 + 1, height - height / 4 - 2];
        // The original marks a column more on each side, which the view from above shows, but
        // draws no square off the ground that can be played on (`0x34BF8`).
        let edge = if self.overhead { 2 } else { 3 };
        (edge..self.board.width as i16 - edge).flat_map(|x| rows.map(|y| (x, y))).collect()
    }

    #[cfg(test)]
    pub fn render(&self, fb: &mut Framebuffer) {
        self.render_board(fb);
        self.draw_bar(fb);
        self.draw_portraits(fb);
        self.render_over(fb);
    }

    /// The whole picture on a screen of the window's size, everything fitted to it by itself: the
    /// board, the bar, the large pictures in the bar at their own sharpness, and what lies on top.
    pub fn render_window(&self, width: usize, height: usize) -> Framebuffer {
        let mut whole = Framebuffer::new(ViewMode::Strategic { width, height });
        if let Some((w, h)) = self.wide_frame() {
            let mut board = Framebuffer::new(ViewMode::Strategic { width: w, height: h });
            self.render_board(&mut board);
            self.compose(&mut whole, &board);
        } else {
            let mut board = Framebuffer::new(ViewMode::Battle);
            self.render_board(&mut board);
            whole.lay_over(&board);
        }
        let mut bar = Framebuffer::layer();
        self.draw_bar(&mut bar);
        whole.lay_over(&bar);
        self.draw_portraits(&mut whole);
        let mut over = Framebuffer::layer();
        self.render_over(&mut over);
        whole.lay_over(&over);
        whole
    }

    /// The board alone, on a frame of the size [`Self::wide_frame`] asks for if it does.
    pub fn render_board(&self, fb: &mut Framebuffer) {
        let (cam_x, cam_y) = self.camera;
        if self.overhead {
            fb.clear(0);
            let mut marked = vec![0u8; BOARD_CELLS];
            for (x, y) in self.marked_rows() {
                marked[x as usize * BOARD_DIM + y as usize] = 1;
            }
            let mut seen = self.board.compute_visibility_grid(self.active_player);
            for (cell, &trap) in seen.iter_mut().zip(self.board.traps.iter()) {
                if trap != 0 && usize::from((trap & 0x20) >> 5) == self.active_player {
                    *cell |= 4;
                }
            }
            let tiles = self.atlas.as_ref().map_or(&[][..], |a| &a.sktiles);
            crate::board_fx::render_2d_map(fb, &self.board, tiles, self.place_gif.as_ref(), &seen, &marked, self.camera);
            if let Some((owner, slot)) = self.selected.and_then(decode_unit_id) {
                let unit = &self.board.players[owner].units[slot];
                let view = self.view();
                let x = view.origin_2d_x as i32 + 11 * (i32::from(unit.x()) - cam_x);
                let y = 53 + view.origin_2d_y as i32 + 7 * (i32::from(unit.y()) - cam_y);
                if y >= 53 {
                    fb.stroke_rect(x, y, 11, 7, 0x00FF_FFFF);
                }
            }
        } else {
            let mut marked = self.marked_rows();
            let mut squares = Vec::new();
            if let Some((owner, slot)) = self.selected.and_then(decode_unit_id) {
                let unit = &self.board.players[owner].units[slot];
                // The zone's own outline would take the place of the frame.
                marked.retain(|&tile| tile != (unit.x(), unit.y()));
                // The palette's whitest, among those that hold still.
                let white = self.atlas.as_ref().map_or(15, |atlas| {
                    let light = |i: &usize| atlas.palette.rgb8[*i].iter().map(|&c| u32::from(c)).sum::<u32>();
                    (1..0xF0).max_by_key(light).unwrap_or(15) as u8
                });
                squares.push((self.selected.unwrap_or(0), white, white));
            }
            let atlas = self.atlas.as_ref();
            render_strategic_og_7x7(fb, &self.board, atlas, cam_x, cam_y, self.active_player, None, &marked, self.grid, &[], &squares, true);
        }
    }

    /// Puts a wide board on the screen, with what is round it.
    fn compose(&self, screen: &mut Framebuffer, board: &Framebuffer) {
        crate::renderer::compose_wide(screen, board, &self.board, self.atlas.as_ref(), false, self.camera.0);
    }

    /// What lies over the board and the bar, at the original's size.
    fn render_over(&self, fb: &mut Framebuffer) {
        // The frame has the button that ends a turn, and here there are no turns: the stones
        // beside it go over it.
        if !self.overhead {
            blit_sup1(fb, [95, 107, 31, 10], (147, 190), true);
        }
        self.draw_money(fb);
        self.draw_army_sign(fb);
        if let (Some(newcomer), Some(atlas)) = (&self.newcomer, &self.atlas) {
            // It costs nothing here, whatever the bars say (`0x39A2E`).
            newcomer.picker.draw(fb, atlas, Instant::now());
        }
        if let Some(notice) = self.notice {
            draw_notice(fb, notice.text(), notice.has_choice());
        }
        self.draw_card(fb);
        self.draw_inspected(fb);
        if let (Some(purse), Some(row)) = (&self.purse, self.army) {
            fb.clear(0);
            draw_army_list(fb, purse.viewarmy.as_ref(), &self.army_by_kind(), row);
        }
    }

    fn draw_army_sign(&self, fb: &mut Framebuffer) {
        if let Some(gif) = self.purse.as_ref().and_then(|purse| purse.screen.as_ref()) {
            // The buying screen's own, from where it has it.
            let [x, y, w, h] = ARMY_SIGN;
            copy(fb, gif, [301, 128, w, h], (x, y), true);
        }
    }

    /// The card of a character on the board, with their rings.
    fn draw_inspected(&self, fb: &mut Framebuffer) {
        let Some((owner, slot)) = self.inspected.and_then(decode_unit_id) else { return };
        let holds_orb = self.inspected == Some(self.board.orb_alive[owner]);
        render_unit_stats_card(fb, self.atlas.as_ref(), &self.board.players[owner].units[slot], holds_orb);
    }

    fn draw_money(&self, fb: &mut Framebuffer) {
        let Some(purse) = &self.purse else { return };
        let text = format!("PLAYER {}   GOLD {}", self.active_player + 1, purse.credits[self.active_player]);
        fb.fill_rect(2, 189, 4 * text.len() as i32 + 5, 9, 0);
        draw_og_text(fb, 5, 191, 0, &text);
    }

    /// The buying screen's card of the thing that was clicked.
    fn draw_card(&self, fb: &mut Framebuffer) {
        let (Some(purse), Some(item)) = (&self.purse, self.reading()) else { return };
        fb.clear(0);
        if let Some(gif) = &purse.charbord {
            copy(fb, gif, [0, 0, 320, 200], (0, 0), true);
        }
        if let Some(gif) = purse.large.get(item).and_then(Option::as_ref) {
            copy(fb, gif, [0, 0, 156, 175], (12, 15), false);
        }
        draw_og_text(fb, 108, 2, 2, "STATISTICS");
        write_card(fb, item);
    }

    /// The pictures of what is in the bar, drawn straight onto the window's screen so that they are
    /// as sharp as it allows. What cannot be paid for is dim.
    fn draw_portraits(&self, screen: &mut Framebuffer) {
        let left = self.left();
        let [x, y, w, h] = PORTRAIT;
        let (sw, sh) = (screen.width as i32, screen.height as i32);
        for slot in 0..SHOWN {
            let Some(&item) = left.get((self.first + slot) % self.places_in_bar()) else { continue };
            let Some(sheet) = &self.stills[item / 8] else { continue };
            let place = (item % 8) as i32;
            let from = (80 * (place % 4), 100 * (place / 4) + 14);
            let at = x + 45 * slot as i32;
            let (x0, x1) = (at * sw / 320, (at + w) * sw / 320);
            let (y0, y1) = (y * sh / 200, (y + h) * sh / 200);
            let dim = self.purse.as_ref().is_some_and(|purse| purse.credits[self.active_player] < CATALOG[item].cost);
            for py in y0..y1 {
                for px in x0..x1 {
                    let sx = from.0 + (px - x0) * 80 / (x1 - x0);
                    let sy = from.1 + (py - y0) * 85 / (y1 - y0);
                    let Some(&index) = sheet.pixels.get((sy * sheet.width as i32 + sx) as usize) else { continue };
                    let [r, g, b] = sheet.palette[index as usize].map(|c| if dim { c / 3 } else { c });
                    screen.put_pixel(px as usize, py as usize, u32::from_be_bytes([0, r, g, b]));
                }
            }
        }
        // The frame round what is picked stays on top of its picture.
        if let Some(atlas) = self.atlas.as_ref().filter(|_| self.picked_item().is_some()) {
            let mut frame = Framebuffer::layer();
            let tick = STRAT_PAL_TICK.load(std::sync::atomic::Ordering::Relaxed);
            crate::og_ui::draw_slot_frame(&mut frame, self.framed, &crate::pal_cycle::cycled_palette(&atlas.palette, tick));
            screen.lay_over(&frame);
        }
        let mut green = Framebuffer::layer();
        for slot in 0..SHOWN {
            let Some(&item) = left.get((self.first + slot) % self.places_in_bar()) else { continue };
            let count = self.worn(item);
            if count > 0 {
                let x = 45 * slot as i32 + 17;
                green.stroke_rect(x, 5, 39, 35, 0x0040_E040);
                green.stroke_rect(x + 1, 6, 37, 33, 0x0040_E040);
                if count > 1 {
                    draw_og_text_in(&mut green, x + 4, 32, 0, &format!("X{count}"), 0x0040_E040);
                }
            }
        }
        screen.lay_over(&green);
    }

    /// The bar with what there is left to place (`0x36CC0`).
    fn draw_bar(&self, fb: &mut Framebuffer) {
        let Some(gif) = &self.place_gif else { return };
        copy(fb, gif, [0, 0, 320, 53], (0, 0), true);
        let left = self.left();
        let palette = self.atlas.as_ref().map(|a| {
            let tick = STRAT_PAL_TICK.load(std::sync::atomic::Ordering::Relaxed);
            crate::pal_cycle::cycled_palette(&a.palette, tick)
        });
        for slot in 0..SHOWN {
            let x = 45 * slot as i32;
            let item = left.get((self.first + slot) % self.places_in_bar()).copied();
            let count = item.map_or(0, |item| self.counts[self.active_player][item]);
            match (&self.purse, item) {
                // The price, red if it is more than there is.
                (Some(purse), Some(item)) if purse.credits[self.active_player] < CATALOG[item].cost => {
                    draw_og_text_in(fb, x + 22, 45, 0, &CATALOG[item].cost.to_string(), 0x00C0_3020);
                }
                (Some(_), Some(item)) => draw_og_text(fb, x + 22, 45, 0, &CATALOG[item].cost.to_string()),
                _ => draw_og_text(fb, x + 22, 45, 0, &count.to_string()),
            }
            if let Some(item) = item {
                // Its sign on the map from above (`0x3B674`).
                let from = [7 * item as i32 + 1, 54 + 7 * self.active_player as i32, 5, 5];
                copy(fb, gif, from, (x + 44, 45), true);
            }
        }
        if let Some(palette) = palette.as_ref().filter(|_| self.picked_item().is_some()) {
            crate::og_ui::draw_slot_frame(fb, self.framed, palette);
        }
        let pressed = self.press.map(|(button, _)| button);
        if self.choosing_holder || pressed == Some(BarButton::OrbHolder) {
            self.draw_pressed(fb, BarButton::OrbHolder);
        }
        if let Some(button) = pressed {
            self.draw_pressed(fb, button);
        }
    }

    fn draw_pressed(&self, fb: &mut Framebuffer, button: BarButton) {
        let Some(gif) = &self.selsup_gif else { return };
        let (from, to) = match button {
            BarButton::Back => ([25, 92, 24, 41], (248, 6)),
            BarButton::Forth => ([0, 92, 24, 41], (285, 6)),
            BarButton::OrbHolder => ([0, 134, 43, 15], (257, 32)),
            BarButton::Restart => ([0, 150, 43, 15], (257, 6)),
            BarButton::Done => return blit_sup1(fb, [135, 28, 21, 19], (268, 17), false),
        };
        copy(fb, gif, from, to, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::{SetupAction, SetupState};

    fn placing(bought: &[(usize, u8)], human: [bool; 2]) -> PlacementState {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        crate::font::init_og_font(&game_dir);
        let mut setup = SetupState::load(&game_dir);
        setup.handle_action(SetupAction::Start).unwrap();
        let mut purchase = ArmyPurchaseState::from_setup(&game_dir, &setup);
        purchase.player_human = human;
        for p in 0..2 {
            purchase.counts[p] = [0; CATALOG_LEN];
            for &(item, n) in bought {
                purchase.counts[p][item] = n;
            }
        }
        PlacementState::from_purchase(&game_dir, &purchase).unwrap()
    }

    fn picture(state: &PlacementState, name: &str) -> Vec<u32> {
        let mut fb = Framebuffer::new(ViewMode::Battle);
        state.render(&mut fb);
        if let Ok(to) = std::env::var("SHOW_DIR") {
            let mut out = b"P6 320 200 255\n".to_vec();
            out.extend(fb.pixels.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
            std::fs::write(Path::new(&to).join(format!("place-{name}.ppm")), out).unwrap();
        }
        fb.pixels
    }

    /// The first tile of the first player's zone with that ground, or any that can be walked on.
    fn free(state: &PlacementState, ground: Option<u8>) -> (usize, usize) {
        let (w, h) = (state.board.width as usize, state.board.height as usize);
        let fits = |x: usize, y: usize| {
            let class = terrain_class(state.board.terrain_at(x, y).unwrap());
            ground.map_or(class != 3 && class != 6, |g| u32::from(g) == class as u32)
                && state.unit_at(x, y).is_none()
                && state.board.trap_at(x, y) == Some(0)
                && !state.board.object_at(x as i16, y as i16)
        };
        let rows = (h - h / 4 - 1)..(h - 3);
        rows.flat_map(|y| (3..w - 3).map(move |x| (x, y))).find(|&(x, y)| fits(x, y)).expect("such a tile")
    }

    fn put(state: &mut PlacementState) -> (usize, usize) {
        let (x, y) = free(state, None);
        state.place_at(x, y);
        (x, y)
    }

    const YES: (i32, i32) = (93 + 40, 49 + 80);
    const NO: (i32, i32) = (93 + 80, 49 + 80);
    const FINE: (i32, i32) = (93 + 60, 49 + 80);

    fn click(state: &mut PlacementState, (x, y): (i32, i32)) -> Next {
        state.click(x, y)
    }

    #[test]
    fn a_right_click_takes_one_ring_off_the_selected_character() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let shop = ArmyPurchaseState::for_network(&game_dir, "SMALL01.MAP", &std::fs::read(game_dir.join("MAPS/SMALL01.MAP")).unwrap(), 500, 3, 0).unwrap();
        let mut state = PlacementState::from_purchase(&game_dir, &shop).unwrap();
        state.shop_here(&game_dir, &shop);
        let gold = |state: &PlacementState| state.purse.as_ref().unwrap().credits[0];
        let (w, h) = (state.board.width as usize, state.board.height as usize);
        state.framed = 3;
        let at = (0..w)
            .flat_map(|x| (0..h).map(move |y| (x, y)))
            .find(|&(x, y)| {
                state.place_at(x, y);
                state.notice = None;
                state.unit_at(x, y).is_some()
            })
            .unwrap();
        let bare = |state: &PlacementState| {
            let (_, slot, _) = state.unit_at(at.0, at.1).unwrap();
            state.board.players[0].units[slot].clone()
        };
        let before = (bare(&state).raw, gold(&state));
        // Two rings of life force's neighbour and one of strength.
        let show = |state: &mut PlacementState, item: usize| (state.first, state.framed) = (item, 0);
        // With nobody selected a ring goes nowhere.
        show(&mut state, 23);
        state.click(35, 20);
        assert_eq!((state.notice.take(), gold(&state)), (Some(Notice::NobodySelected), before.1));
        state.place_at(at.0, at.1);
        // A click on a ring in the bar gives it, and leaves the frame and the pick alone.
        for item in [24, 23, 23] {
            show(&mut state, item);
            state.click(35, 20);
        }
        assert_eq!((state.worn(23), state.worn(24), state.picked_item()), (2, 1, None));
        // Under the looking glass it is read about, not given.
        state.right_click(160, 100);
        state.click(35, 20);
        assert_eq!((state.reading(), state.worn(23)), (Some(23), 2));
        state.click(160, 100);
        state.right_click(160, 100);
        show(&mut state, 23);
        state.right_click(20, 20);
        assert_eq!((state.worn(23), state.worn(24), state.pointer()), (1, 1, 0));
        state.right_click(20, 20);
        state.right_click(65, 20);
        assert_eq!((state.worn(23), state.worn(24)), (0, 0));
        assert_eq!((bare(&state).raw, gold(&state)), before);
        // With nothing left to take off it is the looking glass again.
        state.right_click(20, 20);
        assert_eq!(state.pointer(), 1);
    }

    #[test]
    fn a_trap_is_seen_before_anyone_stands_near_it() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let shop = ArmyPurchaseState::for_network(&game_dir, "SMALL01.MAP", &std::fs::read(game_dir.join("MAPS/SMALL01.MAP")).unwrap(), 500, 3, 0).unwrap();
        let mut state = PlacementState::from_purchase(&game_dir, &shop).unwrap();
        state.shop_here(&game_dir, &shop);
        let picture = |state: &PlacementState| {
            let mut fb = Framebuffer::new(ViewMode::Battle);
            state.render_board(&mut fb);
            fb.pixels
        };
        let empty = picture(&state);
        (state.first, state.framed) = (16, 0);
        let (w, h) = (state.board.width as usize, state.board.height as usize);
        for (x, y) in (0..w).flat_map(|x| (0..h).map(move |y| (x, y))) {
            if (3..10).contains(&x) && (h - 10..h - 3).contains(&y) {
                state.place_at(x, y);
                state.notice = None;
                if state.board.trap_at(x, y).unwrap_or(0) != 0 {
                    break;
                }
            }
        }
        assert_ne!(picture(&state), empty);
    }

    #[test]
    fn two_armies_placed_apart_meet_on_one_board() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let armies: Vec<_> = (0..2)
            .map(|player| {
                let mut shop = ArmyPurchaseState::for_network(&game_dir, "SMALL01.MAP", &std::fs::read(game_dir.join("MAPS/SMALL01.MAP")).unwrap(), 500, 3, player).unwrap();
                assert!(shop.buy(3));
                assert!(shop.buy(16));
                assert_eq!(shop.done(), Placed::Start);
                let mut placing = PlacementState::from_purchase(&game_dir, &shop).unwrap();
                assert_eq!(placing.active_player, player);
                // The trap is put down first, to leave the Orc picked.
                let mut at = (0, 0);
                for item in [16, 3] {
                    placing.framed = placing.left().iter().position(|&i| i == item).unwrap();
                    let (w, h) = (placing.board.width as usize, placing.board.height as usize);
                    let tiles: Vec<_> = (0..w).flat_map(|x| (0..h).map(move |y| (x, y))).collect();
                    for (x, y) in tiles {
                        if placing.board.trap_at(x, y).unwrap_or(0) != 0 {
                            continue;
                        }
                        placing.place_at(x, y);
                        placing.notice = None;
                        if placing.counts[player][item] == 0 {
                            at = (x, y);
                            break;
                        }
                    }
                }
                let (x, y) = at;
                let (_, _, id) = placing.unit_at(x, y).expect("the Orc stands");
                assert!(placing.choose_orb_holder(id));
                assert_eq!(placing.done(), Placed::Start);
                (placing, id, at)
            })
            .collect();
        let session = |p: &PlacementState| crate::session::GameSession::from_board(p.board.clone());
        let theirs = session(&armies[1].0).to_saved_game(0, [true, true]).to_bytes();
        let merged = crate::lobby::with_army(Box::new(session(&armies[0].0)), &theirs).unwrap().board;
        for (player, (placing, id, (x, y))) in armies.iter().enumerate() {
            assert_eq!(merged.orb_alive[player], *id);
            assert_eq!(merged.occupancy_at(*x, *y), Some(*id));
            let traps = |board: &StrategicBoard| {
                board.traps.iter().filter(|&&t| t != 0 && usize::from((t & 0x20) >> 5) == player).count()
            };
            assert_eq!((traps(&merged), traps(&placing.board)), (1, 1));
        }
    }

    #[test]
    fn what_is_put_down_is_paid_for_and_what_is_taken_up_paid_back() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let shop = ArmyPurchaseState::for_network(&game_dir, "SMALL01.MAP", &std::fs::read(game_dir.join("MAPS/SMALL01.MAP")).unwrap(), 100, 3, 0).unwrap();
        let mut state = PlacementState::from_purchase(&game_dir, &shop).unwrap();
        state.shop_here(&game_dir, &shop);
        let gold = |s: &PlacementState| s.purse.as_ref().unwrap().credits[0];
        // Picks a thing of the whole list, reading its card on the way.
        let pick = |s: &mut PlacementState, item: usize| {
            (s.first, s.framed) = (item - item % SHOWN, 0);
            let slot = item % SHOWN;
            s.click(35 + 45 * slot as i32, 20);
            assert_eq!((s.reading(), s.picked_item()), (None, Some(item)));
            assert_eq!(s.click(35 + 45 * slot as i32, 20), Next::Click);
            assert_eq!(s.reading(), Some(item));
            s.click(160, 100);
            assert_eq!((s.reading(), s.picked_item()), (None, Some(item)));
        };
        pick(&mut state, 3);
        let at = put(&mut state);
        assert_eq!((gold(&state), state.picked_item()), (70, Some(3)));
        // They are selected, and given a ring of strength.
        state.place_at(at.0, at.1);
        state.give_ring(24);
        assert_eq!(gold(&state), 50);
        // Nothing that costs too much is put down, and nothing is owing for it.
        pick(&mut state, 2);
        let elsewhere = free(&state, None);
        state.place_at(elsewhere.0, elsewhere.1);
        assert_eq!((gold(&state), state.notice), (50, Some(Notice::TooDear)));
        assert!(state.unit_at(elsewhere.0, elsewhere.1).is_none());
        state.notice = None;
        // Taking them up pays back both: the click elsewhere let them go, so one click selects
        // them again and the next takes them up.
        state.place_at(at.0, at.1);
        state.place_at(at.0, at.1);
        assert_eq!(gold(&state), 100);
        // The Orb's holder gives back any ring.
        pick(&mut state, 3);
        let at = put(&mut state);
        state.place_at(at.0, at.1);
        state.give_ring(24);
        let (_, _, id) = state.unit_at(at.0, at.1).unwrap();
        assert!(state.choose_orb_holder(id));
        assert_eq!(gold(&state), 70);
        // The looking glass shows one's own, and the list counts them.
        state.right_click(160, 100);
        assert_eq!(state.pointer(), 1);
        state.inspected = Some(id);
        state.click(160, 100);
        assert_eq!(state.inspected, None);
        // Their body is over the tiles behind theirs, and nothing is in front.
        let (owner, slot) = decode_unit_id(id).unwrap();
        let unit = &state.board.players[owner].units[slot];
        let (x, y) = (unit.x() as usize, unit.y() as usize);
        assert_eq!(state.pictured(owner, (x, y - 2)), Some(id));
        assert_eq!(state.pictured(owner, (x, y + 1)), None);
        state.right_click(160, 100);
        assert_eq!((state.pointer(), state.army_by_kind().iter().sum::<u8>(), state.army_by_kind()[3]), (0, 1, 1));
        state.click(305, 180);
        assert_eq!(state.army, Some(0));
        state.click(170, 185);
        assert_eq!(state.army, None);
        assert_eq!(state.done(), Placed::Start);
    }

    #[test]
    fn the_bar_pages_and_picks() {
        let mut state = placing(&[(0, 1), (3, 2), (4, 1), (6, 1), (9, 1), (16, 1), (23, 1)], [true, false]);
        picture(&state, "start");
        assert_eq!(state.picked_item(), Some(0));
        click(&mut state, (100, 20));
        assert_eq!((state.picked_item(), state.framed), (Some(3), 1));
        picture(&state, "second");
        // By five, and around the end.
        click(&mut state, (300, 20));
        assert_eq!((state.picked_item(), state.framed), (Some(16), 0));
        picture(&state, "paged");
        click(&mut state, (255, 20));
        assert_eq!(state.picked_item(), Some(0));
        click(&mut state, (255, 20));
        assert_eq!(state.picked_item(), Some(4));
        // What is used up makes room for the next, and after the last comes the first.
        state.pick_first();
        put(&mut state);
        assert_eq!(state.picked_item(), Some(3));
        click(&mut state, (100 + 45 * 3, 20));
        assert_eq!(state.picked_item(), Some(16));
        (state.first, state.framed) = (1, 4);
        state.place_at(20, 20);
        (state.first, state.counts[0][23]) = (0, 0);
        put(&mut state);
        assert_eq!(state.picked_item(), Some(3));
    }

    /// Paged on, the right of the bar goes round to the start of the list.
    #[test]
    fn what_is_framed_is_what_is_put_down_when_the_list_closes_up() {
        let mut state = placing(&[(0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1)], [true, false]);
        // The next page shows the sixth and seventh, then the first three.
        click(&mut state, (300, 20));
        click(&mut state, (100 + 45 * 2, 20));
        assert_eq!((state.framed, state.picked_item()), (3, Some(1)));
        for _ in 0..3 {
            let framed = state.left()[(state.first + state.framed) % state.places_in_bar()];
            assert_eq!(state.picked_item(), Some(framed));
            let (x, y) = put(&mut state);
            let (_, slot, _) = state.unit_at(x, y).unwrap();
            assert_eq!(usize::from(state.board.players[0].units[slot].char_type()), framed);
        }
    }

    #[test]
    fn things_go_only_where_they_may() {
        let mut state = placing(&[(3, 2), (15, 1), (16, 1), (23, 6), (28, 2)], [true, false]);
        let h = state.board.height as usize;
        let pick = |state: &mut PlacementState, item| {
            (state.first, state.framed) = (state.left().iter().position(|&i| i == item).unwrap(), 0);
        };
        state.place_at(10, 4);
        assert_eq!(state.notice.take(), Some(Notice::WrongHalf(0)));
        state.place_at(10, h / 2 + 1);
        assert_eq!(state.notice.take(), Some(Notice::OutsideZone(0)));
        let (x, y) = put(&mut state);
        assert!(state.unit_at(x, y).is_some() && state.counts[0][3] == 1);

        // Five rings, one of life, and the message why not.
        state.place_at(x, y);
        state.give_ring(28);
        state.give_ring(28);
        assert_eq!((state.notice.take(), state.counts[0][28]), (Some(Notice::RingFull(5)), 1));
        let mut why = None;
        for _ in 0..6 {
            state.give_ring(23);
            why = why.or(state.notice.take());
        }
        assert!(matches!(why, Some(Notice::RingFull(0) | Notice::FiveRings)));
        // The unit comes back with its rings: it is the one selected, and a click takes it up.
        pick(&mut state, 3);
        state.place_at(x, y);
        assert_eq!((state.counts[0][3], state.counts[0][23], state.counts[0][28]), (2, 6, 2));

        // A trap goes further forward, and comes back on a click.
        pick(&mut state, 16);
        let front = (3..30).find(|&x| ![3, 6].contains(&terrain_class(state.board.terrain_at(x, h / 2 + 1).unwrap())));
        let front = (front.unwrap(), h / 2 + 1);
        state.place_at(front.0, front.1);
        assert_eq!((state.notice, state.counts[0][16]), (None, 0));
        // Whatever is in hand.
        pick(&mut state, 23);
        state.place_at(front.0, front.1);
        assert_eq!(state.counts[0][16], 1);

        // A Shape Shifter is asked who to be.
        pick(&mut state, 15);
        let at = free(&state, None);
        state.place_at(at.0, at.1);
        state.newcomer.as_mut().unwrap().picker.skip_opening();
        click(&mut state, (175, 78));
        picture(&state, "form");
        assert_eq!(state.newcomer.as_ref().unwrap().picker.who(), 1);
        click(&mut state, (95, 135));
        let later = Instant::now() + Duration::from_secs(1);
        assert!(state.tick(later) && state.tick(later + Duration::from_secs(1)));
        assert!(state.newcomer.is_none());
        assert_eq!(state.board.players[0].units[state.unit_at(at.0, at.1).unwrap().1].char_type(), 1);
        assert_eq!(state.counts[0][15], 0);
    }

    #[test]
    fn someone_must_hold_the_orb() {
        let mut state = placing(&[(3, 2)], [true, true]);
        assert_eq!(state.notice, Some(Notice::Turn(0)));
        picture(&state, "turn");
        click(&mut state, FINE);
        let at = put(&mut state);
        click(&mut state, (280, 25));
        assert_eq!(state.notice, Some(Notice::OrbMissing));
        click(&mut state, FINE);
        click(&mut state, (280, 40));
        assert_eq!(state.notice, Some(Notice::SelectHolder));
        picture(&state, "holder");
        click(&mut state, FINE);
        // Nobody is there.
        state.click_for_holder(at.0 + 1, at.1);
        assert!(state.notice.take() == Some(Notice::Cancelled) && !state.choosing_holder);
        state.click_for_holder(at.0, at.1);
        assert_ne!(state.board.orb_alive[0], 0);
        // One is left, and one is asked.
        click(&mut state, (280, 25));
        assert_eq!(state.notice, Some(Notice::Unplaced));
        picture(&state, "unplaced");
        click(&mut state, NO);
        assert_eq!(state.active_player, 0);
        click(&mut state, (280, 25));
        assert_eq!(click(&mut state, YES), Next::Click);
        assert_eq!((state.active_player, state.notice, state.camera), (1, Some(Notice::Turn(1)), (0, 0)));
        click(&mut state, FINE);
        state.place_at(5, state.board.height as usize - 5);
        assert_eq!(state.notice, Some(Notice::WrongHalf(1)));
    }

    #[test]
    fn one_can_start_again_or_leave() {
        let mut state = placing(&[(3, 3), (16, 1)], [true, false]);
        put(&mut state);
        put(&mut state);
        state.choose_orb_holder(1);
        click(&mut state, (280, 10));
        assert_eq!(state.notice, Some(Notice::Restart));
        click(&mut state, YES);
        assert_eq!((state.counts[0][3], state.board.orb_alive[0]), (3, 0));
        state.key(Action::Back);
        assert_eq!(state.key(Action::Back), Next::Click);
        state.key(Action::Back);
        assert_eq!(click(&mut state, YES), Next::Leave);
    }

    #[test]
    fn the_wide_view_is_clicked_and_zoomed_as_it_is_drawn() {
        let mut state = placing(&[(3, 2)], [true, false]);
        state.set_wide(true);
        let (width, height) = state.wide_frame().unwrap();
        assert_eq!((width, height), (640, 400));
        // A click on the middle of a tile finds it.
        let (column, row) = (7, 6);
        let (fx, fy) = state.geo.anchor(column, row, 0);
        let at = (fx * 320 / width as i32, (fy - 8) * 200 / height as i32);
        let tile = ((state.camera.0 + column) as usize, (state.camera.1 + row) as usize);
        assert_eq!(state.tile_at(at.0, at.1), Some(tile));
        // The wheel zooms over the board and turns the list over the bar.
        state.wheel(false, 120);
        assert_eq!(state.geo.tiles, 13);
        state.wheel(true, 120);
        state.wheel(true, 20);
        assert_eq!((state.geo.tiles, state.press.map(|(button, _)| button)), (14, Some(BarButton::Forth)));
        let mut fb = Framebuffer::layer();
        (fb.width, fb.height) = (width, height);
        fb.pixels = vec![0; width * height];
        state.render_board(&mut fb);
    }

    #[test]
    fn the_map_from_above_has_the_games_signs() {
        let mut state = placing(&[(0, 1), (3, 2), (6, 1), (16, 1), (17, 1)], [true, false]);
        for _ in 0..6 {
            put(&mut state);
        }
        let plain = picture(&state, "board");
        state.key(Action::PlacementGrid);
        assert!(picture(&state, "grid") != plain);
        state.key(Action::PlacementGrid);
        assert!(picture(&state, "board") == plain);
        state.key(Action::PlacementOverhead);
        state.scroll(0, 50);
        picture(&state, "above");
        // A click finds the tile that is drawn there.
        let (_, slot, _) = state.unit_at(3, state.board.height as usize - state.board.height as usize / 4 - 1).expect("the first");
        let unit = &state.board.players[0].units[slot];
        let view = state.view();
        let x = view.origin_2d_x as i32 + 11 * (i32::from(unit.x()) - state.camera.0) + 5;
        let y = view.origin_2d_y as i32 + 53 + 7 * (i32::from(unit.y()) - state.camera.1) + 3;
        assert_eq!(state.tile_at(x, y), Some((unit.x() as usize, unit.y() as usize)));
    }
}
