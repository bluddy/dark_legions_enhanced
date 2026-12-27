//! OG Setup (`setup_game_l2` `0x407FC`), Army Purchase (`VIEWARMY.GIF`), and Placement Bar (`0x36CC0`, `0x39050`).

use std::path::Path;

use dl_assets::gif::GifImage;
use dl_assets::map::StrategicMap;
use dl_sim::board::StrategicBoard;
use dl_sim::placement::setup_credits_scale;
use dl_sim::traps::TrapType;

use crate::font::{draw_og_text, draw_text, init_og_font};
use crate::shop::Shop;
use crate::sprites::{load_bdm_frames, BdmFrame};
use crate::viewport::Framebuffer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupAction {
    Start,
    /// Ours: buying on the board itself, in place of the buying screen.
    FastBuy,
    BackToMenu,
    ToggleP1,
    ToggleP2,
    CreditsMinus,
    CreditsPlus,
    CycleMoves,
    CycleLevel,
    CycleMap,
}

/// Where the two ways on stand, in place of the original's one check mark: left, top, width
/// and height.
const BUY_AT: [i32; 4] = [219, 26, 84, 21];
const FAST_BUY_AT: [i32; 4] = [219, 50, 84, 21];

fn within(x: i32, y: i32, [left, top, width, height]: [i32; 4]) -> bool {
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}

/// Exact `320x200` hitboxes from `setup_game_l2` (`0x407FC..0x40CDE`).
pub fn hit_test_setup(x: i32, y: i32) -> Option<SetupAction> {
    if within(x, y, BUY_AT) {
        Some(SetupAction::Start)
    } else if within(x, y, FAST_BUY_AT) {
        Some(SetupAction::FastBuy)
    } else if (0x95..=0xAA).contains(&x) && (0xB1..=0xC5).contains(&y) {
        Some(SetupAction::BackToMenu)
    } else if (0x6B..=0xD3).contains(&x) && (0x1B..=0x2B).contains(&y) {
        Some(SetupAction::ToggleP1)
    } else if (0x6B..=0xD3).contains(&x) && (0x32..=0x44).contains(&y) {
        Some(SetupAction::ToggleP2)
    } else if (0xE2..=0xFC).contains(&x) && (0x4B..=0x60).contains(&y) {
        Some(SetupAction::CreditsPlus)
    } else if (0xFD..=0x117).contains(&x) && (0x4B..=0x60).contains(&y) {
        Some(SetupAction::CreditsMinus)
    } else if (0xBB..=0x122).contains(&x) && (0x69..=0x7A).contains(&y) {
        Some(SetupAction::CycleMoves)
    } else if (0xBB..=0x122).contains(&x) && (0x80..=0x94).contains(&y) {
        Some(SetupAction::CycleLevel)
    } else if (0xBB..=0x122).contains(&x) && (0x99..=0xAD).contains(&y) {
        Some(SetupAction::CycleMap)
    } else {
        None
    }
}

pub fn available_maps(game_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(game_dir.join("MAPS")) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("MAP"))
                .unwrap_or(false)
            {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    out.push(name.to_string());
                }
            }
        }
    }
    out.sort();
    if out.is_empty() {
        out.push("SMALL01.MAP".to_string());
    }
    out
}

pub struct SetupState {
    setup_gif: Option<GifImage>,
    pub player_human: [bool; 2],
    pub credits: i32,
    pub moves_idx: usize,
    pub computer_level: u8,
    /// Armies are to be bought on the board.
    pub fast_buy: bool,
    pub maps: Vec<String>,
    pub map_idx: usize,
    pub show_map_list: bool,
    /// The first map shown in the list.
    pub map_list_top: usize,
    pub status_msg: String,
}

impl SetupState {
    pub fn load(game_dir: &Path) -> Self {
        let setup_gif = std::fs::read(game_dir.join("SETUP.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let maps = available_maps(game_dir);
        let map_idx = maps
            .iter()
            .position(|m| m.eq_ignore_ascii_case("MEDIUM05.MAP"))
            .or_else(|| maps.iter().position(|m| m.eq_ignore_ascii_case("SMALL01.MAP")))
            .unwrap_or(0);
        Self {
            setup_gif,
            player_human: [true, false],
            credits: 1000,
            moves_idx: 5,
            computer_level: 2,
            fast_buy: false,
            maps,
            map_idx,
            show_map_list: false,
            map_list_top: 0,
            status_msg: String::new(),
        }
    }

    /// Moves a turn allows, `0` for no limit.
    pub fn moves_limit(&self) -> i32 {
        match self.moves_idx {
            0 => 0,
            1 => 1,
            2 => 3,
            3 => 5,
            4 => 10,
            _ => 20,
        }
    }

    pub fn selected_map(&self) -> &str {
        self.maps
            .get(self.map_idx)
            .map(String::as_str)
            .unwrap_or("MEDIUM05.MAP")
    }

    /// Renders up to 20 `.MAP` filenames starting at `scroll_offset` using OG Font 0
    /// at `(50, 33 + 7 * i)` (`map_check? @ 0x521E4`).
    pub fn render_map_select_list(&self, fb: &mut Framebuffer, scroll_offset: usize) {
        let mut y = 33i32;
        for i in 0..20usize {
            let idx = scroll_offset + i;
            if idx >= self.maps.len() {
                break;
            }
            draw_og_text(fb, 50, y, 0, &self.maps[idx]);
            y += 7;
        }
    }

    /// The mouse wheel: along the list of maps if it is open, else to the next battle ground.
    pub fn wheel(&mut self, down: bool) {
        let count = self.maps.len();
        if count == 0 {
            return;
        }
        if self.show_map_list {
            let last = count.saturating_sub(20);
            self.map_list_top = if down { (self.map_list_top + 1).min(last) } else { self.map_list_top.saturating_sub(1) };
        } else {
            self.map_idx = (self.map_idx + if down { 1 } else { count - 1 }) % count;
        }
    }

    pub fn handle_action(&mut self, action: SetupAction) -> Result<bool, String> {
        self.status_msg.clear();
        match action {
            SetupAction::Start | SetupAction::FastBuy => {
                self.fast_buy = action == SetupAction::FastBuy;
                if !self.player_human[0] && !self.player_human[1] {
                    self.status_msg = "YOU MUST SELECT ONE HUMAN PLAYER.".to_string();
                    return Ok(false);
                }
                return Ok(true);
            }
            SetupAction::ToggleP1 => self.player_human[0] = !self.player_human[0],
            SetupAction::ToggleP2 => self.player_human[1] = !self.player_human[1],
            SetupAction::CreditsMinus => self.credits = (self.credits - 100).max(100),
            SetupAction::CreditsPlus => self.credits = (self.credits + 100).min(5000),
            SetupAction::CycleMoves => self.moves_idx = (self.moves_idx + 1) % 6,
            SetupAction::CycleLevel => self.computer_level = (self.computer_level + 1) % 5,
            SetupAction::CycleMap => {
                if !self.maps.is_empty() {
                    self.map_idx = (self.map_idx + 1) % self.maps.len();
                }
            }
            SetupAction::BackToMenu => {}
        }
        Ok(false)
    }

    /// Covers the check mark with the background from below it, and draws the two buttons,
    /// each made of the two ends of the screen's own first button.
    fn draw_ways_on(&self, fb: &mut Framebuffer) {
        if self.setup_gif.is_none() || fb.width != 320 || fb.height != 200 {
            return;
        }
        let art = fb.pixels.clone();
        for y in 24..72 {
            let from = (60 + (y - 24) % 10) * 320;
            fb.pixels[y * 320 + 219..y * 320 + 303].copy_from_slice(&art[from + 219..from + 303]);
        }
        for ([x, y, w, h], label) in [(BUY_AT, "BUY"), (FAST_BUY_AT, "FAST BUY")] {
            let (x, y, w, half) = (x as usize, y as usize, w as usize, w as usize / 2);
            for row in 0..h as usize {
                let from = (25 + row) * 320;
                let to = (y + row) * 320 + x;
                fb.pixels[to..to + half].copy_from_slice(&art[from + 107..from + 107 + half]);
                fb.pixels[to + half..to + w].copy_from_slice(&art[from + 211 - half..from + 211]);
            }
            draw_og_text(fb, (x + half - 4 * label.len()) as i32, y as i32 + 7, 1, label);
        }
    }

    pub fn render(&self, fb: &mut Framebuffer) {
        if let Some(gif) = &self.setup_gif {
            let cw = (gif.width as usize).min(fb.width);
            let ch = (gif.height as usize).min(fb.height);
            for y in 0..ch {
                for x in 0..cw {
                    let idx = gif.pixels[y * (gif.width as usize) + x] as usize;
                    let [r, g, b] = gif.palette[idx];
                    fb.pixels[y * fb.width + x] =
                        ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                }
            }
        } else {
            fb.clear(0x00141822);
        }

        let p1_label = if self.player_human[0] { "HUMAN" } else { "COMPUTER" };
        let p2_label = if self.player_human[1] { "HUMAN" } else { "COMPUTER" };
        let moves_label = match self.moves_idx {
            0 => "ALL",
            1 => "1",
            2 => "3",
            3 => "5",
            4 => "10",
            _ => "20",
        };
        let level_label = match self.computer_level {
            0 => "HOPELESS",
            1 => "WEAK",
            2 => "AVERAGE",
            3 => "DIFFICULT",
            _ => "MERCILESS",
        };
        let map_stem = self
            .selected_map()
            .strip_suffix(".MAP")
            .or_else(|| self.selected_map().strip_suffix(".map"))
            .unwrap_or(self.selected_map());

        self.draw_ways_on(fb);

        // Exact `setup_game` (0x40F68) OG Font 2 headings + Font 1 button values:
        draw_og_text(fb, 0x84, 2, 2, "SETUP");
        draw_og_text(fb, 0x11, 0x1E, 2, "PLAYER 1");
        draw_og_text(fb, 0x11, 0x37, 2, "PLAYER 2");
        draw_og_text(fb, 0x11, 0x51, 2, "CREDITS");
        draw_og_text(fb, 0x11, 0x6C, 2, "MOVES PER TURN");
        draw_og_text(fb, 0x11, 0x85, 2, "COMPUTER LEVEL");
        draw_og_text(fb, 0x11, 0x9E, 2, "BATTLE GROUND");

        let center_in_101 = |text: &str| -> i32 {
            190 + (101 - (text.len() as i32) * 8).max(0) / 2
        };
        draw_og_text(fb, 0x82, 0x20, 1, p1_label);
        draw_og_text(fb, 0x82, 0x39, 1, p2_label);
        draw_og_text(fb, 0x8C, 0x52, 1, &format!("{}", self.credits));
        draw_og_text(fb, center_in_101(moves_label), 110, 1, moves_label);
        draw_og_text(fb, center_in_101(level_label), 135, 1, level_label);
        draw_og_text(fb, center_in_101(map_stem), 160, 1, map_stem);

        if self.show_map_list {
            fb.fill_rect(42, 26, 236, 152, 0x0010141E);
            fb.stroke_rect(42, 26, 236, 152, 0x00FFD700);
            self.render_map_select_list(fb, self.map_list_top);
        }

        if !self.status_msg.is_empty() {
            let line_x = if crate::og_ui::word_fits_line(&self.status_msg, 26, 294) {
                22
            } else {
                26
            };
            fb.fill_rect(20, 178, 280, 16, 0x0010141E);
            draw_text(fb, line_x, 182, 1, 0x00FF8080, &self.status_msg);
        }
    }
}

/// Army purchase catalog entry (`CHAR_TEMPLATES` 0..16 + traps + rings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurchaseKind {
    Unit(u8),
    Trap(TrapType),
    Ring(usize),
}

#[derive(Debug, Clone, Copy)]
pub struct CatalogItem {
    pub label: &'static str,
    pub cost: i32,
    pub kind: PurchaseKind,
}

pub const CATALOG_LEN: usize = 29;

pub const CATALOG: [CatalogItem; CATALOG_LEN] = [
    CatalogItem { label: "WIZARD", cost: 60, kind: PurchaseKind::Unit(0) },
    CatalogItem { label: "ILLUSIONIST", cost: 50, kind: PurchaseKind::Unit(1) },
    CatalogItem { label: "CONJURER", cost: 100, kind: PurchaseKind::Unit(2) },
    CatalogItem { label: "ORC", cost: 30, kind: PurchaseKind::Unit(3) },
    CatalogItem { label: "BERSERKER", cost: 20, kind: PurchaseKind::Unit(4) },
    CatalogItem { label: "PHANTOM", cost: 50, kind: PurchaseKind::Unit(5) },
    CatalogItem { label: "TROLL", cost: 40, kind: PurchaseKind::Unit(6) },
    CatalogItem { label: "SEER", cost: 65, kind: PurchaseKind::Unit(7) },
    CatalogItem { label: "TEMPLAR", cost: 40, kind: PurchaseKind::Unit(8) },
    CatalogItem { label: "WATER ELEM", cost: 60, kind: PurchaseKind::Unit(9) },
    CatalogItem { label: "FIRE ELEM", cost: 65, kind: PurchaseKind::Unit(10) },
    CatalogItem { label: "THIEF", cost: 35, kind: PurchaseKind::Unit(11) },
    CatalogItem { label: "VAMPIRE", cost: 70, kind: PurchaseKind::Unit(12) },
    CatalogItem { label: "WRAITH", cost: 50, kind: PurchaseKind::Unit(13) },
    CatalogItem { label: "DEMON", cost: 80, kind: PurchaseKind::Unit(14) },
    CatalogItem { label: "SHAPESHIFT", cost: 65, kind: PurchaseKind::Unit(15) },
    CatalogItem { label: "FIRE TRAP", cost: 30, kind: PurchaseKind::Trap(TrapType::Fire) },
    CatalogItem { label: "VOID TRAP", cost: 60, kind: PurchaseKind::Trap(TrapType::Void) },
    CatalogItem { label: "POISON TRAP", cost: 30, kind: PurchaseKind::Trap(TrapType::Poison) },
    CatalogItem { label: "INSANE TRAP", cost: 20, kind: PurchaseKind::Trap(TrapType::Insanity) },
    CatalogItem { label: "STONE TRAP", cost: 25, kind: PurchaseKind::Trap(TrapType::Stone) },
    CatalogItem { label: "SLOW TRAP", cost: 20, kind: PurchaseKind::Trap(TrapType::Slow) },
    CatalogItem { label: "TELEP TRAP", cost: 15, kind: PurchaseKind::Trap(TrapType::Teleport) },
    CatalogItem { label: "RING SPEED", cost: 30, kind: PurchaseKind::Ring(0) },
    CatalogItem { label: "RING POWER", cost: 20, kind: PurchaseKind::Ring(1) },
    CatalogItem { label: "RING STAM", cost: 20, kind: PurchaseKind::Ring(2) },
    CatalogItem { label: "RING PROT", cost: 20, kind: PurchaseKind::Ring(3) },
    CatalogItem { label: "RING REJUV", cost: 25, kind: PurchaseKind::Ring(4) },
    CatalogItem { label: "RING LIFE", cost: 30, kind: PurchaseKind::Ring(5) },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuyAction {
    ScrollLeft,
    ScrollRight,
    SellSlot(usize),
    BuySlot(usize),
    SaveArmy,
    LoadArmy,
    ViewRoster,
    Done,
    BackToMenu,
    InfoCard(usize),
}

/// Exact `320x200` hitboxes from `ui_stuff` (`0x41580`).
pub fn hit_test_buy_screen(x: i32, y: i32) -> Option<BuyAction> {
    if (50..=81).contains(&x) && (150..=168).contains(&y) {
        Some(BuyAction::ScrollLeft)
    } else if (234..=267).contains(&x) && (150..=168).contains(&y) {
        Some(BuyAction::ScrollRight)
    } else if (23..=41).contains(&x) && (128..=145).contains(&y) {
        Some(BuyAction::SellSlot(0))
    } else if (92..=110).contains(&x) && (128..=145).contains(&y) {
        Some(BuyAction::BuySlot(0))
    } else if (114..=132).contains(&x) && (128..=145).contains(&y) {
        Some(BuyAction::SellSlot(1))
    } else if (183..=201).contains(&x) && (128..=145).contains(&y) {
        Some(BuyAction::BuySlot(1))
    } else if (206..=224).contains(&x) && (128..=145).contains(&y) {
        Some(BuyAction::SellSlot(2))
    } else if (278..=296).contains(&x) && (128..=145).contains(&y) {
        Some(BuyAction::BuySlot(2))
    } else if (4..=18).contains(&x) && (129..=153).contains(&y) {
        Some(BuyAction::SaveArmy)
    } else if (4..=18).contains(&x) && (165..=190).contains(&y) {
        Some(BuyAction::LoadArmy)
    } else if (301..=316).contains(&x) && (128..=154).contains(&y) {
        Some(BuyAction::ViewRoster)
    } else if (150..=170).contains(&x) && (179..=197).contains(&y) {
        Some(BuyAction::Done)
    } else if (301..=315).contains(&x) && (165..=190).contains(&y) {
        Some(BuyAction::BackToMenu)
    } else if (28..=110).contains(&x) && (37..=121).contains(&y) {
        Some(BuyAction::InfoCard(0))
    } else if (111..=200).contains(&x) && (37..=121).contains(&y) {
        Some(BuyAction::InfoCard(1))
    } else if (201..=293).contains(&x) && (37..=121).contains(&y) {
        Some(BuyAction::InfoCard(2))
    } else {
        None
    }
}

pub struct ArmyPurchaseState {
    pub(crate) thselect_gif: Option<GifImage>,
    pub(crate) selsup_gif: Option<GifImage>,
    pub(crate) stills_gifs: [Option<GifImage>; 4],
    pub(crate) viewarmy_gif: Option<GifImage>,
    pub(crate) charbord_gif: Option<GifImage>,
    pub(crate) unit_stills: Vec<Option<GifImage>>,
    /// The door that leads out.
    pub(crate) door: Vec<BdmFrame>,
    pub(crate) shop: Shop,
    pub map_name: String,
    /// In a network game, the map the host sent; otherwise the named one is read.
    map: Option<StrategicMap>,
    pub player_human: [bool; 2],
    pub computer_level: u8,
    pub moves_limit: i32,
    /// What each had to begin with.
    pub budget: [i32; 2],
    pub credits_left: [i32; 2],
    pub counts: [[u8; CATALOG_LEN]; 2],
    pub scroll_offset: usize,
    pub active_buyer: usize,
    /// In a network game: each side buys only its own army.
    pub solo: bool,
}

pub fn load_board(game_dir: &Path, map_name: &str) -> Result<StrategicBoard, String> {
    let path = game_dir.join("MAPS").join(map_name);
    let bytes = std::fs::read(&path).map_err(|e| format!("READ {}: {e}", path.display()))?;
    let map = StrategicMap::parse(&bytes).map_err(|e| format!("MAP ERROR: {e}"))?;
    StrategicBoard::from_map(&map).map_err(|e| format!("BOARD ERROR: {e}"))
}

/// A number that differs from game to game.
pub fn chance() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos())
}

impl ArmyPurchaseState {
    pub fn from_setup(game_dir: &Path, setup: &SetupState) -> Self {
        let load_gif = |name: &str| {
            std::fs::read(game_dir.join(name))
                .ok()
                .and_then(|b| GifImage::parse(&b).ok())
        };
        init_og_font(game_dir);
        let thselect_gif = load_gif("SELECT.GIF");
        let selsup_gif = load_gif("SEL_SUP.GIF");
        let stills_gifs = [
            load_gif("STILLS01.GIF"),
            load_gif("STILLS02.GIF"),
            load_gif("STILLS03.GIF"),
            load_gif("STILLS04.GIF"),
        ];
        let viewarmy_gif = load_gif("VIEWARMY.GIF");
        let charbord_gif = load_gif("CHARBORD.GIF");
        let unit_stills = (0..29)
            .map(|i| load_gif(&format!("STILL{i:02}.GIF")))
            .collect();
        let p0_credits = if setup.player_human[0] {
            setup.credits
        } else {
            setup_credits_scale(setup.credits, setup.computer_level)
        };
        let p1_credits = if setup.player_human[1] {
            setup.credits
        } else {
            setup_credits_scale(setup.credits, setup.computer_level)
        };

        let mut counts = [[0u8; CATALOG_LEN]; 2];
        let mut credits_left = [p0_credits, p1_credits];

        // A computer buys its own, by what the map is like (`0x2B290`).
        let board = load_board(game_dir, setup.selected_map());
        for p in 0..2 {
            if let (false, Ok(board)) = (setup.player_human[p], &board) {
                let (bought, left) =
                    dl_ai::army_setup::buy_army_units(board, credits_left[p], &mut (chance() ^ p as u32));
                counts[p] = bought.map(|n| n as u8);
                credits_left[p] = left;
            }
        }

        let moves_limit = setup.moves_limit();
        let active_buyer = if setup.player_human[0] { 0 } else { 1 };
        Self {
            thselect_gif,
            selsup_gif,
            stills_gifs,
            viewarmy_gif,
            charbord_gif,
            unit_stills,
            door: load_bdm_frames(game_dir, "SELDR"),
            shop: Shop::default(),
            map_name: setup.selected_map().to_string(),
            map: None,
            player_human: setup.player_human,
            computer_level: setup.computer_level,
            moves_limit,
            budget: [p0_credits, p1_credits],
            credits_left,
            counts,
            scroll_offset: 0,
            active_buyer,
            solo: false,
        }
    }

    /// The buying of `player`'s army in a network game, on the terms the host set.
    pub fn for_network(game_dir: &Path, map_name: &str, map: &[u8], credits: i32, moves_limit: i32, player: usize) -> Result<Self, String> {
        let map = StrategicMap::parse(map).map_err(|e| format!("MAP ERROR: {e}"))?;
        let mut setup = SetupState::load(game_dir);
        (setup.player_human, setup.credits) = ([true, true], credits);
        let mut state = Self::from_setup(game_dir, &setup);
        (state.map_name, state.map) = (map_name.to_string(), Some(map));
        (state.moves_limit, state.active_buyer, state.solo) = (moves_limit, player, true);
        Ok(state)
    }

    /// The bare board the armies will be put on.
    pub fn board(&self, game_dir: &Path) -> Result<StrategicBoard, String> {
        match &self.map {
            Some(map) => StrategicBoard::from_map(map).map_err(|e| format!("BOARD ERROR: {e}")),
            None => load_board(game_dir, &self.map_name),
        }
    }

    /// The player is done buying, for which there has to be someone in the army (`0x41ABB`).
    pub fn done(&mut self) -> Placed {
        if self.counts[self.active_buyer][..16].iter().all(|&n| n == 0) {
            return Placed::NotYet;
        }
        if !self.solo && self.active_buyer == 0 && self.player_human[1] {
            (self.active_buyer, self.scroll_offset) = (1, 0);
            return Placed::NextPlayer;
        }
        Placed::Start
    }

    pub fn buy(&mut self, item_idx: usize) -> bool {
        let Some(item) = CATALOG.get(item_idx) else {
            return false;
        };
        if self.credits_left[self.active_buyer] < item.cost || self.counts[self.active_buyer][item_idx] == u8::MAX {
            return false;
        }
        self.credits_left[self.active_buyer] -= item.cost;
        self.counts[self.active_buyer][item_idx] += 1;
        true
    }

    pub fn sell(&mut self, item_idx: usize) -> bool {
        let Some(item) = CATALOG.get(item_idx) else {
            return false;
        };
        if self.counts[self.active_buyer][item_idx] == 0 {
            return false;
        }
        self.counts[self.active_buyer][item_idx] -= 1;
        self.credits_left[self.active_buyer] += item.cost;
        true
    }
}

/// What follows when a player is done buying or placing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed {
    NotYet,
    NextPlayer,
    Start,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::placing::{hit_test_bar, BarButton, PlacementState};
    use crate::viewport::ViewMode;

    #[test]
    fn buy_hit_tests_match_og_rects() {
        assert_eq!(hit_test_buy_screen(60, 155), Some(BuyAction::ScrollLeft));
        assert_eq!(hit_test_buy_screen(250, 155), Some(BuyAction::ScrollRight));
        assert_eq!(hit_test_buy_screen(30, 135), Some(BuyAction::SellSlot(0)));
        assert_eq!(hit_test_buy_screen(100, 135), Some(BuyAction::BuySlot(0)));
        assert_eq!(hit_test_buy_screen(120, 135), Some(BuyAction::SellSlot(1)));
        assert_eq!(hit_test_buy_screen(190, 135), Some(BuyAction::BuySlot(1)));
        assert_eq!(hit_test_buy_screen(210, 135), Some(BuyAction::SellSlot(2)));
        assert_eq!(hit_test_buy_screen(285, 135), Some(BuyAction::BuySlot(2)));
        assert_eq!(hit_test_buy_screen(10, 140), Some(BuyAction::SaveArmy));
        assert_eq!(hit_test_buy_screen(10, 175), Some(BuyAction::LoadArmy));
        assert_eq!(hit_test_buy_screen(308, 140), Some(BuyAction::ViewRoster));
        assert_eq!(hit_test_buy_screen(160, 188), Some(BuyAction::Done));
        assert_eq!(hit_test_buy_screen(308, 175), Some(BuyAction::BackToMenu));
        assert_eq!(hit_test_buy_screen(50, 60), Some(BuyAction::InfoCard(0)));
        assert_eq!(hit_test_buy_screen(150, 60), Some(BuyAction::InfoCard(1)));
        assert_eq!(hit_test_buy_screen(250, 60), Some(BuyAction::InfoCard(2)));
    }

    #[test]
    fn placement_bar_hit_tests_match_og_rects() {
        assert_eq!(hit_test_bar(260, 25), Some(Ok(BarButton::Back)));
        assert_eq!(hit_test_bar(300, 25), Some(Ok(BarButton::Forth)));
        assert_eq!(hit_test_bar(280, 25), Some(Ok(BarButton::Done)));
        assert_eq!(hit_test_bar(280, 40), Some(Ok(BarButton::OrbHolder)));
        assert_eq!(hit_test_bar(280, 10), Some(Ok(BarButton::Restart)));
        assert_eq!(hit_test_bar(35, 25), Some(Err(0)));
        assert_eq!(hit_test_bar(80, 25), Some(Err(1)));
        assert_eq!(hit_test_bar(215, 25), Some(Err(4)));
    }

    #[test]
    fn setup_hit_tests_match_og_rects() {
        assert_eq!(hit_test_setup(0x110, 0x20), Some(SetupAction::Start));
        assert_eq!(hit_test_setup(0x110, 0x3C), Some(SetupAction::FastBuy));
        assert_eq!(hit_test_setup(0x9E, 0xBA), Some(SetupAction::BackToMenu));
        assert_eq!(hit_test_setup(0x80, 0x20), Some(SetupAction::ToggleP1));
        assert_eq!(hit_test_setup(0x80, 0x3A), Some(SetupAction::ToggleP2));
        assert_eq!(hit_test_setup(0xEE, 0x50), Some(SetupAction::CreditsPlus));
        assert_eq!(hit_test_setup(0x105, 0x50), Some(SetupAction::CreditsMinus));
        assert_eq!(hit_test_setup(0xD0, 0x70), Some(SetupAction::CycleMoves));
        assert_eq!(hit_test_setup(0xD0, 0x8A), Some(SetupAction::CycleLevel));
        assert_eq!(hit_test_setup(0xD0, 0xA0), Some(SetupAction::CycleMap));
    }

    #[test]
    fn setup_purchase_and_placement_flow_works_on_real_assets() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        if !game_dir.join("SETUP.GIF").exists() {
            return;
        }
        let mut setup = SetupState::load(&game_dir);
        assert!(setup.maps.iter().any(|m| m.eq_ignore_ascii_case("SMALL01.MAP")));
        assert!(setup.handle_action(SetupAction::Start).unwrap());

        let mut fb_og = Framebuffer::new(ViewMode::Battle);
        setup.render(&mut fb_og);
        assert!(fb_og.pixels.iter().any(|&p| p != 0));

        let mut purchase = ArmyPurchaseState::from_setup(&game_dir, &setup);
        assert!(purchase.buy(2)); // Buy Conjurer
        assert!(purchase.sell(2));
        // Nobody goes on without a character.
        assert!(!purchase.sell(0));
        assert_eq!(purchase.done(), Placed::NotYet);
        assert!(purchase.buy(2));
        assert_eq!(purchase.done(), Placed::Start);
        let mut placement = PlacementState::from_purchase(&game_dir, &purchase).unwrap();
        let h = placement.board.height as usize;
        for x in 3..placement.board.width as usize - 3 {
            if placement.counts[0][2] > 0 {
                placement.place_at(x, h - 4);
            }
        }
        // Nobody starts without an Orb Holder.
        assert_eq!(placement.done(), Placed::NotYet);
        let slot = placement.board.players[0].units.iter().position(|u| u.max_hp() > 0).unwrap();
        assert!(placement.choose_orb_holder(slot as u16 + 1));
        assert_eq!(placement.done(), Placed::Start);

        // End-to-end transition through GameSession + OG AI turn
        let mut session = crate::session::GameSession::from_board(placement.board.clone());
        session.begin_player_turn(0);
        session.begin_player_turn(1);
        let _ = session.run_computer_moves(1);
    }

    /// Two computers buy and place an army on each map, and play a little.
    #[test]
    fn computers_set_up_on_every_map() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        if !game_dir.join("SETUP.GIF").exists() {
            return;
        }
        let mut setup = SetupState::load(&game_dir);
        setup.player_human = [false, false];
        for map in 0..setup.maps.len() {
            setup.map_idx = map;
            let name = setup.selected_map().to_string();
            let purchase = ArmyPurchaseState::from_setup(&game_dir, &setup);
            let placement = PlacementState::from_purchase(&game_dir, &purchase).unwrap();
            let mut session = crate::session::GameSession::from_board(placement.board.clone());
            (session.computers, session.orders) = (placement.computers.clone(), placement.orders.clone());
            for p in 0..2 {
                let bought: usize = purchase.counts[p][..16].iter().map(|&n| n as usize).sum();
                let placed = session.board.players[p].units.iter().filter(|u| u.max_hp() > 0).count();
                println!("{name} {p}: {placed} of {bought}, {} credits left", purchase.credits_left[p]);
                assert_eq!(placed, bought, "{name}");
                assert_ne!(session.board.orb_alive[p], 0, "{name}");
            }
            for turn in 0..8 {
                session.begin_player_turn(turn % 2);
                // A battle stays undecided, and the turn ends there.
                let _ = session.run_computer_moves(turn % 2);
            }
            // What each of them knows survives saving.
            for p in 0..2 {
                let human = [p != 0, p != 1];
                let saved = session.to_saved_game(0, human);
                assert_ne!(saved.char_moves_left_raw[0], 0, "{name} has waypoints");
                assert!(saved.ai_threat_grid.iter().any(|&b| b != 255), "{name}");
                let again = crate::session::GameSession::from_saved_game(&saved).unwrap();
                assert!(again.to_saved_game(0, human) == saved, "{name} {p}");
            }
        }
    }

    #[test]
    fn a_network_game_is_bought_and_placed_on_the_map_the_host_sent() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let mut map = StrategicMap::parse(&std::fs::read(game_dir.join("MAPS/SMALL01.MAP")).unwrap()).unwrap();
        map.terrain[10 * 100 + 12] = 68; // water, so that it is told apart
        // Under a name there is no file of here.
        let purchase = ArmyPurchaseState::for_network(&game_dir, "NOSUCH.MAP", &map.to_bytes(), 900, 5, 1).unwrap();
        assert_eq!(purchase.map_name, "NOSUCH.MAP");
        assert_eq!(purchase.board(&game_dir).unwrap().terrain, map.terrain);
        assert!(ArmyPurchaseState::for_network(&game_dir, "SMALL01.MAP", &[0; 40], 900, 5, 1).is_err());
    }
}
