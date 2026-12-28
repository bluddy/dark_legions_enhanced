//! The screen on which one buys an army (`ui_stuff` `0x41580`), with its cards, list and files.

use std::path::Path;
use std::time::{Duration, Instant};

use dl_assets::gif::GifImage;
use dl_assets::save::{SavedArmy, PLAYER_UNITS_SIZE};

use crate::font::{blit_sup1, draw_og_paragraph, draw_og_text};
use crate::keys::Action;
use crate::lore::{LORE, NAMES};
use crate::menu::{hit_test_save_load, SaveLoadDialogState, SaveLoadHit};
use crate::setup::{hit_test_buy_screen, ArmyPurchaseState, BuyAction, Placed, CATALOG, CATALOG_LEN};
use crate::viewport::{Framebuffer, ViewMode};

/// The original draws these as fast as it can. We take one tick of its timer for a picture of the
/// row that slides, and two for one of a card that grows.
const SLIDE: Duration = Duration::from_millis(10);
pub const ZOOM: Duration = Duration::from_millis(20);
/// How long a button stays in after a click. The original waits for the mouse button.
const PRESS: Duration = Duration::from_millis(120);
/// How long each picture of the door stays (`0x41CFB`).
const DOOR: Duration = Duration::from_millis(100);

/// A click on an arrow goes on by three, in eleven pictures each (`0x42E4C`).
const SLIDES: usize = 3;
const SLIDE_PICTURES: usize = 11;

/// Nobody can have more characters than this (`0x41DD2`).
const MOST: u32 = 75;
/// Where in an army's file the numbers of things are, after its price.
const NUMBERS_AT: usize = 0x10D4;

/// Something the player is told, or asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    Nobody,
    TooMany,
    Leave,
    TooDear,
    NotLoaded,
    NotSaved,
}

impl Notice {
    fn text(self) -> &'static str {
        match self {
            Self::Nobody => "YOU MUST CHOOSE AT LEAST 1 CHARACTER BEFORE ADVANCING.",
            Self::TooMany => "YOU HAVE CHOSEN THE MAXIMUM NUMBER OF CHARACTERS!",
            Self::Leave => "DO YOU WANT TO RETURN TO THE MAIN MENU?",
            Self::TooDear => "THIS ARMY IS TOO EXPENSIVE.",
            Self::NotLoaded => "ARMY COULD NOT BE LOADED. CHECK YOUR DISK.",
            Self::NotSaved => "ARMY COULD NOT BE SAVED. CHECK YOUR DISK.",
        }
    }

    /// Whether it has two buttons. The one about too many has them for no reason, as in the original.
    fn has_choice(self) -> bool {
        matches!(self, Self::Leave | Self::TooMany)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    /// Fewer and more, for each of the three.
    Number(usize),
    Arrow(usize),
    /// Save, load, list.
    Side(usize),
    Done,
}

#[derive(Debug, Clone, Copy)]
enum Motion {
    Press(Press),
    Slide { from: usize, right: bool },
}

struct Card {
    item: usize,
    /// Where it grows from.
    from: (i32, i32),
    since: Instant,
    closes: bool,
}

struct Files {
    dialog: SaveLoadDialogState,
    /// Where an army is being saved, and the name typed so far.
    naming: Option<(usize, String)>,
}

/// What is going on on the screen.
#[derive(Default)]
pub struct Shop {
    motion: Option<(Motion, Instant)>,
    card: Option<Card>,
    /// The line that is picked in the list.
    list: Option<usize>,
    files: Option<Files>,
    notice: Option<Notice>,
    leaves: Option<Instant>,
}

/// What comes of a click or a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    /// The same, with the sound of a button.
    Click,
    /// Everybody is ready: with their armies bought, or placed.
    Place,
    /// Back to the main menu.
    Leave,
}

fn steps(since: Instant, now: Instant, step: Duration) -> usize {
    (now.saturating_duration_since(since).as_millis() / step.as_millis()) as usize
}

fn inside(x: i32, y: i32, [left, top, right, bottom]: [i32; 4]) -> bool {
    (left..=right).contains(&x) && (top..=bottom).contains(&y)
}

/// Copies a part of a picture, without what is see-through if asked to.
pub fn copy(fb: &mut Framebuffer, gif: &GifImage, from: [i32; 4], to: (i32, i32), solid: bool) {
    let [left, top, width, height] = from;
    for y in 0..height {
        for x in 0..width {
            let (sx, sy) = (left + x, top + y);
            if sx < 0 || sy < 0 || sx >= gif.width as i32 || sy >= gif.height as i32 {
                continue;
            }
            let index = gif.pixels[sy as usize * gif.width as usize + sx as usize];
            if (solid || index != 0) && to.0 + x >= 0 && to.1 + y >= 0 {
                let [r, g, b] = gif.palette[index as usize];
                fb.put_pixel((to.0 + x) as usize, (to.1 + y) as usize, u32::from_be_bytes([0, r, g, b]));
            }
        }
    }
}

/// Lays a whole screen over another, in some percent of its size (`0x146F8`).
pub fn overlay(fb: &mut Framebuffer, screen: &Framebuffer, percent: i32, at: (i32, i32), clear: Option<u32>) {
    for y in 0..screen.height as i32 * percent / 100 {
        for x in 0..screen.width as i32 * percent / 100 {
            let from = (y * 100 / percent) as usize * screen.width + (x * 100 / percent) as usize;
            if Some(screen.pixels[from]) != clear {
                fb.put_pixel((at.0 + x) as usize, (at.1 + y) as usize, screen.pixels[from]);
            }
        }
    }
}

/// What a card says about something that can be bought (`0x42354`).
pub fn write_card(fb: &mut Framebuffer, item: usize) {
    let name = NAMES[item];
    draw_og_text(fb, 180 + (120 - 8 * name.len() as i32) / 2, 30, 1, name);
    let mut y = 53;
    if let Some(who) = dl_sim::templates::CHAR_TEMPLATES.get(item) {
        let lines = [
            format!("LIFE FORCE  . . . . . . . {}", who.max_life_force),
            format!("LIFE REGENERATION . . . . {}", who.revitalization),
            format!("STRENGTH  . . . . . . . . {}", who.strength),
            format!("STAMINA . . . . . . . . . {}", who.stamina),
            format!("STAMINA REGENERATION  . . {}", who.stamina_regen()),
            format!("MOVEMENT POINTS . . . . . {}", who.move_points),
        ];
        for (i, line) in lines.iter().enumerate() {
            draw_og_text(fb, 180, 45 + 8 * i as i32, 0, line);
        }
        y = 107;
    }
    draw_og_paragraph(fb, 176, y, 304, LORE[item]);
}

/// The list of an army by kinds, with the card of the line that is picked (`0x4D158`).
pub fn draw_army_list(fb: &mut Framebuffer, viewarmy: Option<&GifImage>, counts: &[u8], row: usize) {
    if let Some(gif) = viewarmy {
        copy(fb, gif, [0, 0, 320, 200], (0, 0), true);
    }
    // There is nothing to scroll here, so the arrows are covered.
    fb.fill_rect(36, 28, 27, 46, 0);
    draw_og_text(fb, 119, 2, 2, "VIEW ARMY");
    for (i, name) in NAMES[..16].iter().enumerate() {
        let dots = &".................."[..18 - name.len().saturating_sub(3)];
        let line = format!("{name} {dots} {}", counts[i]);
        draw_og_text(fb, 50, 33 + 7 * i as i32, 0, &line);
    }
    blit_sup1(fb, [222, 81, 5, 7], (42, 32 + 7 * row as i32), false);
    write_card(fb, row);
}

/// What a click on that list does: `Some(None)` closes it, `Some(row)` picks a line.
pub fn army_list_click(x: i32, y: i32) -> Option<Option<usize>> {
    if inside(x, y, [160, 178, 180, 196]) {
        return Some(None);
    }
    // The gaps between the lines do nothing (`0x4D6F4`).
    let row = ((y - 33) / 7) as usize;
    (inside(x, y, [40, 33, 160, 170]) && row < 16 && (y - 33) % 7 <= 4).then_some(Some(row))
}

const NOTICE_AT: (i32, i32) = (93, 49);

/// Draws a box with a question or something to know (`0x46EAC`).
pub fn draw_notice(fb: &mut Framebuffer, text: &str, has_choice: bool) {
    let (x, y) = NOTICE_AT;
    blit_sup1(fb, [0, 0, 134, 103], (x, y), true);
    draw_og_paragraph(fb, x + 16, y + 16, x + 110, text);
    if has_choice {
        blit_sup1(fb, [135, 0, 31, 27], (x + 31, y + 70), false);
        blit_sup1(fb, [166, 0, 31, 27], (x + 72, y + 70), false);
    } else {
        blit_sup1(fb, [135, 0, 31, 27], (x + 52, y + 70), false);
    }
}

/// What the game menu offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuChoice {
    MainMenu,
    Retire,
    Resume,
}

const MENU_CHOICES: [(MenuChoice, &str); 3] =
    [(MenuChoice::MainMenu, "MAIN MENU"), (MenuChoice::Retire, "RETIRE"), (MenuChoice::Resume, "RESUME")];

/// The place of a button in the game menu: left, top, width, height.
fn menu_button(i: usize) -> [i32; 4] {
    [NOTICE_AT.0 + 20, NOTICE_AT.1 + 26 + 12 * i as i32, 94, 11]
}

/// The game menu that the keyboard brings up, which is ours, in the original's box.
pub fn draw_game_menu(fb: &mut Framebuffer) {
    let (x, y) = NOTICE_AT;
    blit_sup1(fb, [0, 0, 134, 103], (x, y), true);
    // The small font is four pixels a letter.
    let centred = |text: &str| x + 67 - 2 * text.len() as i32;
    draw_og_text(fb, centred("GAME MENU"), y + 17, 0, "GAME MENU");
    for (i, (_, label)) in MENU_CHOICES.iter().enumerate() {
        let [left, top, width, height] = menu_button(i);
        fb.fill_rect(left, top, width, height, 0x0030_2418);
        fb.stroke_rect(left, top, width, height, 0x008A_6A30);
        draw_og_text(fb, centred(label), top + 3, 0, label);
    }
}

/// The button of the game menu at a place.
pub fn game_menu_choice(x: i32, y: i32) -> Option<MenuChoice> {
    MENU_CHOICES.iter().enumerate().find_map(|(i, &(choice, _))| {
        let [left, top, width, height] = menu_button(i);
        inside(x - left, y - top, [0, 0, width - 1, height - 1]).then_some(choice)
    })
}

/// Whether a click says yes, or no, or neither (`0x471E4`).
pub fn answer(has_choice: bool, x: i32, y: i32) -> Option<bool> {
    let hit = |left: i32| inside(x - NOTICE_AT.0, y - NOTICE_AT.1, [left, 70, left + 30, 96]);
    match has_choice {
        true if hit(31) => Some(true),
        true if hit(72) => Some(false),
        false if hit(52) => Some(true),
        _ => None,
    }
}

impl ArmyPurchaseState {
    fn is_full(&self) -> bool {
        self.counts[self.active_buyer][..16].iter().map(|&n| u32::from(n)).sum::<u32>() >= MOST
    }

    fn press(&mut self, press: Press) {
        self.shop.motion = Some((Motion::Press(press), Instant::now()));
    }

    fn slide(&mut self, right: bool) {
        let from = self.scroll_offset;
        self.shop.motion = Some((Motion::Slide { from, right }, Instant::now()));
        self.scroll_offset = (from + if right { SLIDES } else { CATALOG_LEN - SLIDES }) % CATALOG_LEN;
    }

    fn go_on(&mut self) -> Next {
        self.press(Press::Done);
        match self.done() {
            Placed::Start => return Next::Place,
            Placed::NotYet => self.shop.notice = Some(Notice::Nobody),
            Placed::NextPlayer => {}
        }
        Next::Stay
    }

    fn open_files(&mut self, game_dir: &Path, is_save: bool) {
        self.press(Press::Side(usize::from(!is_save)));
        self.shop.files = Some(Files { dialog: SaveLoadDialogState::load_army(game_dir, is_save), naming: None });
    }

    fn act(&mut self, action: BuyAction, at: (i32, i32), game_dir: &Path) -> Next {
        match action {
            BuyAction::ScrollLeft => self.slide(false),
            BuyAction::ScrollRight => self.slide(true),
            BuyAction::BuySlot(slot) => {
                self.press(Press::Number(2 * slot + 1));
                let item = (self.scroll_offset + slot) % CATALOG_LEN;
                if item < 16 && self.is_full() && self.credits_left[self.active_buyer] >= CATALOG[item].cost {
                    self.shop.notice = Some(Notice::TooMany);
                } else {
                    self.buy(item);
                }
            }
            BuyAction::SellSlot(slot) => {
                self.press(Press::Number(2 * slot));
                self.sell((self.scroll_offset + slot) % CATALOG_LEN);
            }
            BuyAction::SaveArmy => {
                self.open_files(game_dir, true);
                return Next::Stay;
            }
            BuyAction::LoadArmy => {
                self.open_files(game_dir, false);
                return Next::Stay;
            }
            BuyAction::ViewRoster => {
                self.press(Press::Side(2));
                self.shop.list = Some(0);
                return Next::Stay;
            }
            BuyAction::Done => return self.go_on(),
            BuyAction::BackToMenu => {
                self.shop.notice = Some(Notice::Leave);
                return Next::Stay;
            }
            BuyAction::InfoCard(slot) => {
                let item = (self.scroll_offset + slot) % CATALOG_LEN;
                self.shop.card = Some(Card { item, from: at, since: Instant::now(), closes: false });
                return Next::Stay;
            }
        }
        Next::Click
    }

    /// Closes a notice.
    fn hear(&mut self, yes: bool) -> Next {
        if self.shop.notice.take() == Some(Notice::Leave) && yes {
            self.shop.leaves = Some(Instant::now());
        }
        Next::Click
    }

    fn close_card(&mut self) {
        if let Some(card) = self.shop.card.as_mut().filter(|card| !card.closes) {
            (card.closes, card.since) = (true, Instant::now());
        }
    }

    fn pick_file(&mut self, slot: usize, game_dir: &Path) {
        let Some(files) = &mut self.shop.files else { return };
        if files.dialog.is_save {
            files.naming = Some((slot, String::new()));
            return;
        }
        self.shop.files = None;
        self.shop.notice = self.load_army_slot(game_dir, slot).err();
    }

    pub fn click(&mut self, x: i32, y: i32, game_dir: &Path) -> Next {
        if self.shop.leaves.is_some() {
            return Next::Stay;
        }
        if let Some(notice) = self.shop.notice {
            return answer(notice.has_choice(), x, y).map_or(Next::Stay, |yes| self.hear(yes));
        }
        if self.shop.card.is_some() {
            self.close_card();
            return Next::Stay;
        }
        if let Some(files) = &self.shop.files {
            // Not while a name is being typed.
            match hit_test_save_load(x, y).filter(|_| files.naming.is_none()) {
                Some(SaveLoadHit::Slot(slot)) => self.pick_file(slot, game_dir),
                Some(SaveLoadHit::Cancel) => {
                    self.shop.files = None;
                    return Next::Click;
                }
                None => {}
            }
            return Next::Stay;
        }
        if self.shop.list.is_some() {
            match army_list_click(x, y) {
                Some(None) => self.shop.list = None,
                Some(row) => self.shop.list = row,
                None => {}
            }
            return Next::Stay;
        }
        match hit_test_buy_screen(x, y) {
            Some(action) => self.act(action, (x, y), game_dir),
            None => Next::Stay,
        }
    }

    /// Whether every key belongs to the name of an army.
    /// The mouse wheel turns the catalogue, as its arrows do.
    pub fn wheel(&mut self, down: bool) {
        let free = self.shop.leaves.is_none() && self.shop.notice.is_none() && self.shop.files.is_none();
        if free {
            self.slide(down);
        }
    }

    pub fn is_typing(&self) -> bool {
        self.shop.files.as_ref().is_some_and(|files| files.naming.is_some())
    }

    /// Types into the name of an army (`0x46758`). Enter saves it, Escape does not.
    pub fn type_name(&mut self, text: &str, game_dir: &Path) {
        let Some(files) = &mut self.shop.files else { return };
        let Some((slot, name)) = &mut files.naming else { return };
        for c in text.chars().map(|c| c.to_ascii_uppercase()) {
            match c {
                '\r' | '\n' => {
                    let (slot, name) = (*slot, std::mem::take(name));
                    if !name.is_empty() {
                        files.dialog.update_slot_name(game_dir, slot, &name);
                    }
                    self.shop.files = None;
                    if !self.save_army_slot(game_dir, slot) {
                        self.shop.notice = Some(Notice::NotSaved);
                    }
                    return;
                }
                '\u{1b}' => {
                    files.naming = None;
                    return;
                }
                '\u{8}' => {
                    name.pop();
                }
                'A'..='Z' | '0'..='9' | '&' | '-' | '=' | ' ' if name.len() < 13 => name.push(c),
                _ => {}
            }
        }
    }

    /// Keys, which the original's screen does not have, do what the buttons do.
    pub fn key(&mut self, action: Action, game_dir: &Path) -> Next {
        if self.shop.leaves.is_some() {
            return Next::Stay;
        }
        let back = action == Action::Back;
        if back || action == Action::Confirm {
            if self.shop.notice.is_some() {
                return self.hear(!back);
            }
            if self.shop.card.is_some() {
                self.close_card();
                return Next::Stay;
            }
            if self.shop.files.is_some() || self.shop.list.is_some() {
                (self.shop.files, self.shop.list) = (None, None);
                return Next::Stay;
            }
        }
        let shop = &mut self.shop;
        if let Some(row) = &mut shop.list {
            match action {
                Action::MenuUp => *row = row.saturating_sub(1),
                Action::MenuDown => *row = (*row + 1).min(15),
                Action::ViewArmy => shop.list = None,
                _ => {}
            }
            return Next::Stay;
        }
        if shop.notice.is_some() || shop.card.is_some() || shop.files.is_some() {
            return Next::Stay;
        }
        let action = match action {
            Action::Back => BuyAction::BackToMenu,
            Action::Confirm => BuyAction::Done,
            Action::MenuUp | Action::MenuLeft => BuyAction::ScrollLeft,
            Action::MenuDown | Action::MenuRight => BuyAction::ScrollRight,
            Action::SaveArmy => BuyAction::SaveArmy,
            Action::LoadArmy => BuyAction::LoadArmy,
            Action::ViewArmy => BuyAction::ViewRoster,
            Action::Buy1 => BuyAction::BuySlot(0),
            Action::Buy2 => BuyAction::BuySlot(1),
            Action::Buy3 => BuyAction::BuySlot(2),
            _ => return Next::Stay,
        };
        self.act(action, (160, 100), game_dir)
    }

    /// Whether the door has been shown to open, and the player is out.
    pub fn has_left(&self, now: Instant) -> bool {
        self.shop.leaves.is_some_and(|since| steps(since, now, DOOR) >= 6)
    }

    /// Ends what is over, and returns when there is a next picture to draw.
    pub fn tick(&mut self, now: Instant) -> Option<Duration> {
        let shop = &mut self.shop;
        if shop.card.as_ref().is_some_and(|card| card.closes && steps(card.since, now, ZOOM) >= 9) {
            shop.card = None;
            return Some(Duration::ZERO);
        }
        if shop.card.as_ref().is_some_and(|card| card.closes || steps(card.since, now, ZOOM) <= 10) {
            return Some(ZOOM);
        }
        if shop.leaves.is_some() {
            return Some(DOOR / 4);
        }
        let (motion, since) = shop.motion?;
        let (step, over) = match motion {
            Motion::Press(_) => (PRESS / 4, now.duration_since(since) >= PRESS),
            Motion::Slide { .. } => (SLIDE, steps(since, now, SLIDE) >= SLIDES * SLIDE_PICTURES),
        };
        if over {
            shop.motion = None;
            return Some(Duration::ZERO);
        }
        Some(step)
    }

    /// Writes an army the way the original does (`0x48808`): its price, the credits left, the number
    /// of things, and at the end how many there are of each.
    pub fn save_army_slot(&self, game_dir: &Path, slot: usize) -> bool {
        let counts = &self.counts[self.active_buyer];
        let left = self.credits_left[self.active_buyer];
        let mut raw = vec![0u8; PLAYER_UNITS_SIZE];
        raw[..4].copy_from_slice(&left.to_le_bytes());
        raw[4..8].copy_from_slice(&counts.iter().map(|&n| i32::from(n)).sum::<i32>().to_le_bytes());
        for (i, &n) in counts.iter().enumerate() {
            raw[NUMBERS_AT + 2 * i..][..2].copy_from_slice(&i16::from(n).to_le_bytes());
        }
        let army = SavedArmy { army_cost: self.budget[self.active_buyer] - left, player_units_raw: raw };
        std::fs::write(game_dir.join(format!("SLOT{slot}.ARM")), army.to_bytes()).is_ok()
    }

    /// Takes a saved army in place of what has been bought (`0x48754`).
    pub fn load_army_slot(&mut self, game_dir: &Path, slot: usize) -> Result<(), Notice> {
        let bytes = std::fs::read(game_dir.join(format!("SLOT{slot}.ARM"))).map_err(|_| Notice::NotLoaded)?;
        let army = SavedArmy::parse(&bytes).map_err(|_| Notice::NotLoaded)?;
        let budget = self.budget[self.active_buyer];
        if army.army_cost > budget {
            return Err(Notice::TooDear);
        }
        self.counts[self.active_buyer] = std::array::from_fn(|i| {
            let at = NUMBERS_AT + 2 * i;
            let n = i16::from_le_bytes([army.player_units_raw[at], army.player_units_raw[at + 1]]);
            n.clamp(0, 255) as u8
        });
        self.credits_left[self.active_buyer] = budget - army.army_cost;
        Ok(())
    }

    /// The three that are shown, wherever the row is on its way (`0x42E4C`).
    fn draw_row(&self, fb: &mut Framebuffer, first: usize, window: i32) {
        // The row starts 45 pixels in, and the frame covers what is between the pictures.
        let mut row = Framebuffer::new(ViewMode::Battle);
        for i in 0..4 {
            let item = (first + i) % CATALOG_LEN;
            let x = 28 + 45 + 90 * i as i32 - window;
            if let Some(sheet) = &self.stills_gifs[item / 8] {
                let place = (item % 8) as i32;
                copy(&mut row, sheet, [80 * (place % 4), 100 * (place / 4) + 14, 80, 85], (x, 35), true);
            }
            draw_og_text(&mut row, x + 55, 35 + 70, 1, &CATALOG[item].cost.to_string());
        }
        if let Some(frame) = &self.thselect_gif {
            copy(&mut row, frame, [10, 35, 280, 85], (10, 35), false);
        }
        for y in 35..=119 {
            let line = y * fb.width;
            fb.pixels[line + 28..=line + 289].copy_from_slice(&row.pixels[line + 28..=line + 289]);
        }
    }

    fn draw_press(&self, fb: &mut Framebuffer, press: Press) {
        if press == Press::Done {
            return blit_sup1(fb, [135, 28, 21, 19], (150, 179), false);
        }
        let Some(gif) = &self.selsup_gif else { return };
        let (from, to) = match press {
            Press::Number(i) => {
                let left = [23, 92, 116, 185, 208, 277][i];
                ([if i % 2 == 0 { 175 } else { 154 }, 0, 20, 20], (left, 128))
            }
            Press::Arrow(i) => ([38 * i as i32, 0, 37, 21], ([50, 234][i], 150)),
            Press::Side(i) => ([34 * i as i32 + 17, 22, 16, 27], [(3, 128), (3, 164), (300, 128)][i]),
            Press::Done => return,
        };
        copy(fb, gif, from, to, false);
    }

    fn draw_door(&self, fb: &mut Framebuffer, picture: usize) {
        let (Some((w, _, dx, dy, pixels)), Some(gif)) = (self.door.get(picture), &self.thselect_gif) else { return };
        for (i, &index) in pixels.iter().enumerate().filter(|(_, &index)| index != 0) {
            let (x, y) = ((i % *w as usize) as i32, (i / *w as usize) as i32);
            let [r, g, b] = gif.palette[index as usize];
            fb.fill_rect(308 + i32::from(*dx) + x, 178 + i32::from(*dy) + y, 1, 1, u32::from_be_bytes([0, r, g, b]));
        }
    }

    pub fn render(&self, fb: &mut Framebuffer, now: Instant) {
        if let Some(files) = &self.shop.files {
            files.dialog.render(fb);
            if let Some((slot, name)) = &files.naming {
                let (x, y) = (if *slot > 4 { 193 } else { 74 }, 63 + 18 * (*slot as i32 % 5));
                fb.fill_rect(x, y, 65, 6, 0);
                draw_og_text(fb, x, y, 0, name);
                // Ours: a mark where one types.
                fb.fill_rect(x + 4 * name.len() as i32, y + 4, 3, 1, 0x00FFD700);
            }
            return;
        }
        fb.clear(0);
        if let Some(row) = self.shop.list {
            draw_army_list(fb, self.viewarmy_gif.as_ref(), &self.counts[self.active_buyer], row);
            return;
        }

        if let Some(gif) = &self.thselect_gif {
            copy(fb, gif, [0, 0, 320, 200], (0, 0), true);
        }
        let mut shown = self.scroll_offset;
        match self.shop.motion {
            Some((Motion::Slide { from, right }, since)) if steps(since, now, SLIDE) < SLIDES * SLIDE_PICTURES => {
                let step = steps(since, now, SLIDE);
                let (gone, part) = (step / SLIDE_PICTURES, 9 * (step % SLIDE_PICTURES) as i32);
                if right {
                    shown = (from + gone) % CATALOG_LEN;
                    self.draw_row(fb, shown, 44 + part);
                } else {
                    shown = (from + CATALOG_LEN - gone) % CATALOG_LEN;
                    self.draw_row(fb, (shown + CATALOG_LEN - 1) % CATALOG_LEN, 134 - part);
                }
                if step < SLIDE_PICTURES {
                    self.draw_press(fb, Press::Arrow(usize::from(right)));
                }
            }
            _ => self.draw_row(fb, shown, 44),
        }
        if let Some((Motion::Press(press), _)) = self.shop.motion {
            self.draw_press(fb, press);
        }
        for slot in 0..3 {
            let count = self.counts[self.active_buyer][(shown + slot) % CATALOG_LEN];
            let x = 93 * slot as i32;
            fb.fill_rect(x + 46, 130, 33, 14, 0);
            draw_og_text(fb, 0x5B * slot as i32 + 0x37, 0x85, 1, &count.to_string());
        }
        fb.fill_rect(120, 154, 78, 10, 0);
        draw_og_text(fb, 0x8E, 0x9B, 1, &self.credits_left[self.active_buyer].to_string());

        if let Some(since) = self.shop.leaves {
            self.draw_door(fb, 2 + steps(since, now, DOOR).min(5));
        }
        if let Some(notice) = self.shop.notice {
            if notice == Notice::Leave {
                self.draw_door(fb, 1);
            }
            draw_notice(fb, notice.text(), notice.has_choice());
        }
        if let Some(card) = &self.shop.card {
            let mut screen = Framebuffer::new(ViewMode::Battle);
            if let Some(gif) = &self.charbord_gif {
                copy(&mut screen, gif, [0, 0, 320, 200], (0, 0), true);
            }
            if let Some(gif) = &self.unit_stills[card.item] {
                copy(&mut screen, gif, [0, 0, 156, 175], (12, 15), false);
            }
            draw_og_text(&mut screen, 108, 2, 2, "STATISTICS");
            write_card(&mut screen, card.item);
            // It grows out of where one clicked, and goes back there (`0x42A74`, `0x42BB4`).
            let (x, y) = (card.from.0 / 10, card.from.1 / 10);
            let step = steps(card.since, now, ZOOM).min(10) as i32;
            let (size, from) = if card.closes { (90 - 10 * step, step + 1) } else { (10 * step, 10 - step) };
            if size > 0 {
                overlay(fb, &screen, size, (x * from, y * from), None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::{SetupAction, SetupState};
    use std::path::PathBuf;

    fn game_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game")
    }

    fn shop() -> ArmyPurchaseState {
        let mut setup = SetupState::load(&game_dir());
        setup.handle_action(SetupAction::Start).unwrap();
        ArmyPurchaseState::from_setup(&game_dir(), &setup)
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dl-shop-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn picture(shop: &ArmyPurchaseState, now: Instant, name: &str) -> Vec<u32> {
        let mut fb = Framebuffer::new(ViewMode::Battle);
        shop.render(&mut fb, now);
        if let Ok(to) = std::env::var("SHOW_DIR") {
            let mut out = b"P6 320 200 255\n".to_vec();
            out.extend(fb.pixels.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
            std::fs::write(Path::new(&to).join(format!("shop-{name}.ppm")), out).unwrap();
        }
        fb.pixels
    }

    #[test]
    fn every_part_of_the_screen_can_be_seen() {
        let (dir, mut shop) = (game_dir(), shop());
        let later = Instant::now() + Duration::from_secs(5);
        let still = picture(&shop, later, "still");
        assert_eq!(shop.click(250, 155, &dir), Next::Click);
        assert_eq!(shop.scroll_offset, 3);
        let Some((Motion::Slide { .. }, since)) = shop.shop.motion else { panic!("it slides") };
        assert_eq!(picture(&shop, since, "slide-begins")[35 * 320..120 * 320], still[35 * 320..120 * 320]);
        picture(&shop, since + SLIDE * 5, "slide");
        let there = picture(&shop, since + SLIDE * 33, "slide-ends");
        // Back again, to the same place and further.
        shop.click(60, 155, &dir);
        let Some((_, since)) = shop.shop.motion else { panic!("it slides") };
        let back = picture(&shop, since, "back");
        assert_eq!(back[35 * 320..120 * 320], there[35 * 320..120 * 320]);
        shop.click(60, 155, &dir);
        assert_eq!(shop.scroll_offset, CATALOG_LEN - 3);
        assert!(shop.tick(later).is_some() && shop.tick(later).is_none());

        shop.scroll_offset = 14;
        shop.click(60, 80, &dir);
        let since = shop.shop.card.as_ref().unwrap().since;
        picture(&shop, since + ZOOM * 5, "card-grows");
        picture(&shop, later, "card");
        assert!(shop.tick(later).is_none());
        shop.click(1, 1, &dir);
        assert!(shop.tick(later).is_some() && shop.shop.card.is_none());
        shop.click(230, 80, &dir);
        assert_eq!(shop.shop.card.as_ref().unwrap().item, 16);
        picture(&shop, later, "card-trap");
        shop.shop.card = None;

        shop.click(308, 140, &dir);
        assert_eq!(shop.shop.list, Some(0));
        shop.click(60, 33 + 7 * 14, &dir);
        assert_eq!(shop.shop.list, Some(14));
        picture(&shop, later, "list");
        shop.click(170, 185, &dir);
        assert_eq!(shop.shop.list, None);

        for (name, x, y) in [("less", 30, 135), ("more", 190, 135), ("save", 10, 140), ("done", 160, 185)] {
            shop.click(x, y, &dir);
            shop.shop.files = None;
            shop.shop.notice = None;
            picture(&shop, Instant::now(), &format!("press-{name}"));
        }
    }

    #[test]
    fn one_is_asked_before_leaving() {
        let (dir, mut shop) = (game_dir(), shop());
        shop.click(308, 178, &dir);
        assert_eq!(shop.shop.notice, Some(Notice::Leave));
        let now = Instant::now();
        picture(&shop, now, "leave");
        // Nothing else can be clicked, and no is no.
        assert_eq!(shop.click(250, 155, &dir), Next::Stay);
        assert_eq!(shop.click(93 + 80, 49 + 80, &dir), Next::Click);
        assert!(shop.shop.notice.is_none() && shop.shop.leaves.is_none());
        shop.click(308, 178, &dir);
        shop.click(93 + 40, 49 + 80, &dir);
        let since = shop.shop.leaves.unwrap();
        assert_eq!(shop.door.len(), 8);
        for i in 0..6 {
            picture(&shop, since + DOOR * i, &format!("door{i}"));
        }
        assert!(!shop.has_left(since + DOOR * 5) && shop.has_left(since + DOOR * 6));
    }

    #[test]
    fn an_army_has_its_limits() {
        let (dir, mut shop) = (game_dir(), shop());
        shop.click(160, 185, &dir);
        assert_eq!(shop.shop.notice, Some(Notice::Nobody));
        picture(&shop, Instant::now(), "nobody");
        shop.key(Action::Confirm, &dir);
        shop.credits_left[0] = 10_000;
        for i in 0..80 {
            shop.key(Action::Buy1, &dir);
            assert_eq!(shop.shop.notice, (i >= 75).then_some(Notice::TooMany));
            picture(&shop, Instant::now(), "many");
            shop.shop.notice = None;
        }
        assert_eq!(shop.counts[0][0], 75);
        // Rings are no characters.
        shop.scroll_offset = 23;
        shop.key(Action::Buy1, &dir);
        assert_eq!(shop.counts[0][23], 1);
    }

    #[test]
    fn armies_are_kept_in_the_originals_files() {
        let (dir, to, mut shop) = (game_dir(), scratch("armies"), shop());
        shop.budget[0] = 10_000;
        for slot in 0..9 {
            let file = format!("SLOT{slot}.ARM");
            let theirs = std::fs::read(dir.join(&file)).unwrap();
            shop.load_army_slot(&dir, slot).unwrap();
            let spent: i32 = CATALOG.iter().zip(shop.counts[0]).map(|(item, n)| item.cost * i32::from(n)).sum();
            // The last was made when something in it cost 15 less.
            let older = if slot == 8 { 15 } else { 0 };
            assert_eq!(spent - older, i32::from_le_bytes(theirs[..4].try_into().unwrap()), "{file}");
            assert!(shop.save_army_slot(&to, slot));
            let mut ours = std::fs::read(to.join(&file)).unwrap();
            // Only what is left depends on how much one had.
            ours[4..8].copy_from_slice(&theirs[4..8]);
            assert!(ours == theirs, "{file}");
        }
        shop.budget[0] = 100;
        assert_eq!(shop.load_army_slot(&dir, 0), Err(Notice::TooDear));
        assert_eq!(shop.load_army_slot(&to, 9), Err(Notice::NotLoaded));
        std::fs::remove_dir_all(to).unwrap();
    }

    #[test]
    fn an_army_is_given_a_name() {
        let (to, mut shop) = (scratch("name"), shop());
        shop.shop.files = Some(Files { dialog: SaveLoadDialogState::load_army(&game_dir(), true), naming: None });
        picture(&shop, Instant::now(), "files");
        // The sixth, at the top of the second column.
        shop.click(200, 64, &to);
        assert!(shop.is_typing());
        shop.type_name("my, armyy\u{8} 2", &to);
        picture(&shop, Instant::now(), "naming");
        shop.type_name("\r", &to);
        assert!(!shop.is_typing() && to.join("SLOT5.ARM").exists());
        assert_eq!(SaveLoadDialogState::load_army(&to, false).slot_names[5], "MY ARMY 2");
        std::fs::remove_dir_all(to).unwrap();
    }
}
