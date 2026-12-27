//! A screen that sets up any fight directly, for testing the characters.

use crate::font::draw_text;
use crate::keys::{Action, KeyMap};
use crate::viewport::Framebuffer;
use dl_sim::board::{StrategicBoard, BOARD_CELLS, BOARD_DIM};
use dl_sim::board_ext::{equip_ring, orb_holder_bonus};
use dl_sim::placement::new_unit;
use dl_sim::templates::CHAR_TEMPLATES;
use dl_sim::tune::{specs, usual_walk_start, Spec, Tune};
use std::path::{Path, PathBuf};
use dl_sim::unit::{PlayerUnits, Unit};

/// Where the changes to attacks are kept from one run to the next.
pub const TUNE_FILE: &str = "balance_debug.txt";

/// The board tile the fight is over.
pub const TILE: (i16, i16) = (10, 10);

const CHARACTERS: [&str; 15] = [
    "WIZARD", "ILLUSIONIST", "CONJURER", "ORC", "BERSERKER", "PHANTOM", "TROLL", "SEER", "TEMPLAR",
    "WATER ELEMENTAL", "FIRE ELEMENTAL", "THIEF", "VAMPIRE", "WRAITH", "DEMON",
];
const TERRAINS: [&str; 6] = ["DESERT", "GRASS", "WATER", "BURNT", "ROCK", "FOREST"];
const TIMES: [&str; 4] = ["DAWN", "DAY", "DUSK", "NIGHT"];
/// A clock reading that falls in each of `TIMES`.
const CLOCKS: [u8; 4] = [0, 2, 8, 10];
const STATUSES: [&str; 3] = ["NORMAL", "ZOMBIE", "ILLUSION"];
const RINGS: [&str; 6] = ["SPEED", "STRENGTH", "STAMINA", "PROTECTION", "REJUVENATION", "LIFE"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Side {
    pub character: u8,
    pub computer: bool,
    hp: u8,
    stamina: u8,
    /// As on the army card: 100 less the frames between gains.
    regen: u8,
    strength: u8,
    protection: u8,
    agility: u8,
    status: u8,
    /// How many of each ring it wears, and whether it holds the Orb, which rules rings out.
    rings: [u8; 6],
    orb: bool,
}

impl Side {
    fn new(character: u8, computer: bool) -> Self {
        let t = &CHAR_TEMPLATES[character as usize];
        Self {
            character,
            computer,
            hp: t.max_life_force,
            stamina: t.stamina,
            regen: t.stamina_regen(),
            strength: t.strength,
            protection: 0,
            agility: t.agility,
            status: 0,
            rings: [0; 6],
            orb: false,
        }
    }

    fn unit(&self) -> Unit {
        let mut u = new_unit(self.character, self.character).expect("a listed character");
        u.raw[0x05] = self.hp;
        u.raw[0x06] = u.raw[0x06].max(self.hp);
        u.raw[0x08] = self.stamina;
        u.raw[0x09] = self.stamina;
        u.raw[0x0A] = 100 - self.regen;
        u.raw[0x0B] = self.strength;
        u.raw[0x0C] = self.protection;
        u.raw[0x0F] = self.agility;
        u.raw[0x14] = u8::from(self.status == 1);
        u.raw[0x15] = u8::from(self.status == 2);
        u.set_x(TILE.0);
        u.set_y(TILE.1);
        if self.orb {
            orb_holder_bonus(&mut u);
        }
        for (ring, &count) in self.rings.iter().enumerate() {
            for _ in 0..count {
                // Unit 1 wears it, and somebody else has the Orb.
                equip_ring(&mut u, 1, 0, ring);
            }
        }
        u
    }

    /// Puts on or takes off one ring, within the game's own limits.
    fn change_ring(&mut self, ring: usize, by: i32) {
        if by < 0 {
            self.rings[ring] = self.rings[ring].saturating_sub(1);
        } else if !self.orb {
            let mut more = *self;
            more.rings[ring] += 1;
            if more.unit().rings()[ring] == more.rings[ring] {
                *self = more;
            }
        }
    }

    /// Changes a line of the panel: the Orb, then the rings.
    fn change_gear(&mut self, line: usize, by: i32) {
        match line.checked_sub(1) {
            Some(ring) => self.change_ring(ring, by),
            None => {
                self.orb = !self.orb;
                if self.orb {
                    self.rings = [0; 6];
                }
            }
        }
    }
}

/// The fields of one side, in the order their rows appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Character,
    Control,
    Hp,
    Stamina,
    Regen,
    Strength,
    Protection,
    Agility,
    Status,
    Gear,
    Attacks,
}

const FIELDS: [(Field, &str); 11] = [
    (Field::Character, "CHARACTER"),
    (Field::Control, "PLAYED BY"),
    (Field::Hp, "LIFEFORCE"),
    (Field::Stamina, "STAMINA"),
    (Field::Regen, "STAMINA REGEN"),
    (Field::Strength, "STRENGTH"),
    (Field::Protection, "PROTECTION"),
    (Field::Agility, "AGILITY"),
    (Field::Status, "STATUS"),
    (Field::Gear, "RINGS, ORB"),
    (Field::Attacks, "ATTACKS, WALK"),
];
const SHARED: [&str; 4] = ["TERRAIN", "ARENA", "TIME OF DAY", "COMPUTER LEVEL"];
/// Rows: each side's fields, the shared settings, then the start button.
const START_ROW: usize = 2 * FIELDS.len() + SHARED.len();

const TOP: i32 = 70;
const ROW_H: i32 = 20;
const LABEL_X: i32 = 40;
const VALUE_X: i32 = 340;
/// The column beside the settings, for the network and the start button.
const SIDE_X: i32 = 520;
const SIDE_W: i32 = 420;
const NET_ROW: usize = START_ROW + 1;
const ADDRESS_ROW: usize = START_ROW + 2;
const ROWS: usize = START_ROW + 3;
/// The drop-down list of characters.
const LIST_W: i32 = 240;
const LIST_ROW_H: i32 = 20;
/// The panel of the Orb and the rings.
const GEAR_W: i32 = 300;
const GEAR_LINES: usize = 1 + RINGS.len();
/// The panel of a character's attacks, beside the rest.
const TUNE_X: i32 = 520;
const TUNE_W: i32 = 400;
/// What can be changed about an attack.
const SETTINGS: [&str; 5] = ["COST", "POWER", "WIND-UP, PERCENT", "RECOVERY, PERCENT", "UNINTERRUPTIBLE"];

/// A line of the panel of attacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TuneLine {
    Attack(usize),
    Setting(usize, usize),
    Walking,
    WalkStart,
    Reset,
}

/// Whether the fight is on this machine alone, or with another.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Network {
    #[default]
    Off,
    Host,
    Join,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugFight {
    pub network: Network,
    /// The address to join.
    pub address: String,
    /// What the connection is doing.
    pub link_status: String,
    /// The settings shown are the host's, not to be kept.
    borrowed: bool,
    pub sides: [Side; 2],
    pub terrain: u8,
    pub variant: u8,
    time: u8,
    level: u8,
    row: usize,
    /// The side whose list of characters is down, and the one picked out in it.
    list: Option<(usize, u8)>,
    /// The side whose panel of the Orb and rings is down, and the line picked out in it.
    gear: Option<(usize, usize)>,
    /// The side whose attacks are being tuned, and the line picked out.
    tuning: Option<(usize, usize)>,
    /// The changes to each character's attacks.
    tunes: [[Option<Tune>; 3]; 15],
    /// And to how long it takes to get moving.
    walks: [Option<u8>; 15],
    new_balance: bool,
    file: Option<PathBuf>,
}

impl Default for DebugFight {
    fn default() -> Self {
        Self {
            network: Network::Off,
            address: "127.0.0.1".to_string(),
            link_status: String::new(),
            borrowed: false,
            sides: [Side::new(0, false), Side::new(3, true)],
            terrain: 1,
            variant: 0,
            time: 0,
            level: 2,
            row: START_ROW,
            list: None,
            gear: None,
            tuning: None,
            tunes: [[None; 3]; 15],
            walks: [None; 15],
            new_balance: false,
            file: None,
        }
    }
}

/// Where the rows of the side column stand.
fn side_y(row: usize) -> i32 {
    match row {
        NET_ROW => TOP,
        ADDRESS_ROW => TOP + ROW_H,
        _ => TOP + 3 * ROW_H,
    }
}

fn wrap(value: u8, by: i32, count: i32) -> u8 {
    (value as i32 + by).rem_euclid(count) as u8
}

fn step(value: u8, by: i32, min: i32, max: i32) -> u8 {
    (value as i32 + by).clamp(min, max) as u8
}

impl DebugFight {
    /// The screen with the changes to attacks that `file` holds, where they are saved again.
    pub fn load(file: &Path, new_balance: bool) -> Self {
        let mut screen = Self { new_balance, file: Some(file.to_owned()), ..Self::default() };
        let text = std::fs::read_to_string(file).unwrap_or_default();
        for line in text.lines() {
            if let Some(walk) = line.strip_prefix("walk ") {
                let mut numbers = walk.split_whitespace().map_while(|n| n.parse::<u8>().ok());
                if let (Some(character), Some(frames)) = (numbers.next(), numbers.next()) {
                    if let Some(slot) = screen.walks.get_mut(usize::from(character)) {
                        *slot = Some(frames);
                    }
                }
                continue;
            }
            let numbers: Vec<u16> = line.split_whitespace().map_while(|n| n.parse().ok()).collect();
            let &[character, attack, cost, power, windup, recovery, firm] = &numbers[..] else { continue };
            if let Some(slot) = screen.tunes.get_mut(usize::from(character)).and_then(|t| t.get_mut(usize::from(attack))) {
                let (cost, power) = (cost.min(255) as u8, power.min(255) as u8);
                *slot = Some(Tune { cost, power, windup, recovery, firm: firm != 0 });
            }
        }
        screen
    }

    /// Fills in the address last used.
    pub fn at(mut self, address: &str) -> Self {
        self.address = address.to_string();
        self
    }

    fn save(&self) {
        let Some(file) = self.file.as_ref().filter(|_| !self.borrowed) else { return };
        let mut text = String::from("# character attack cost power windup% recovery% uninterruptible\n");
        for (character, attacks) in self.tunes.iter().enumerate() {
            for (attack, t) in attacks.iter().enumerate() {
                if let Some(t) = t {
                    let (name, firm) = (CHARACTERS[character], u8::from(t.firm));
                    text += &format!("{character} {attack} {} {} {} {} {firm} # {name}\n", t.cost, t.power, t.windup, t.recovery);
                }
            }
        }
        for (character, walk) in self.walks.iter().enumerate() {
            if let Some(frames) = walk {
                text += &format!("walk {character} {frames} # {}\n", CHARACTERS[character]);
            }
        }
        // Losing the file only loses the tuning, and the screen still holds it.
        let _ = std::fs::write(file, text);
    }

    /// What the other machine needs to set up the same fight: the two fighters, with the changes
    /// to their attacks, and where and when.
    pub fn to_wire(&self) -> Vec<u8> {
        let mut out = vec![self.terrain, self.variant, self.time, self.level];
        for (side, s) in self.sides.iter().enumerate() {
            out.extend([s.character, s.hp, s.stamina, s.regen, s.strength, s.protection, s.agility, s.status]);
            out.extend(s.rings);
            out.push(u8::from(s.orb));
            for tune in self.tune_of(side) {
                let t = tune.unwrap_or(Tune { cost: 0, power: 0, windup: 0, recovery: 0, firm: false });
                out.extend([u8::from(tune.is_some()), t.cost, t.power, u8::from(t.firm)]);
                out.extend(t.windup.to_le_bytes());
                out.extend(t.recovery.to_le_bytes());
            }
            let walk = self.walk_of(side);
            out.extend([u8::from(walk.is_some()), walk.unwrap_or(0)]);
        }
        out
    }

    /// Shows the host's fight in place of one's own. Returns `false` if it cannot be read.
    pub fn take_wire(&mut self, bytes: &[u8]) -> bool {
        const SIDE: usize = 15 + 3 * 8 + 2;
        if bytes.len() != 4 + 2 * SIDE || usize::from(bytes[0]) >= TERRAINS.len() || usize::from(bytes[2]) >= TIMES.len() {
            return false;
        }
        if bytes[4..].chunks(SIDE).any(|side| usize::from(side[0]) >= CHARACTERS.len() || usize::from(side[7]) >= STATUSES.len()) {
            return false;
        }
        self.borrowed = true;
        (self.tunes, self.walks) = ([[None; 3]; 15], [None; 15]);
        [self.terrain, self.variant, self.time, self.level] = [bytes[0], bytes[1], bytes[2], bytes[3]];
        for (side, b) in bytes[4..].chunks(SIDE).enumerate() {
            let s = &mut self.sides[side];
            [s.character, s.hp, s.stamina, s.regen, s.strength, s.protection, s.agility, s.status] =
                [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]];
            s.rings.copy_from_slice(&b[8..14]);
            (s.orb, s.computer) = (b[14] != 0, false);
            let character = usize::from(s.character);
            for (attack, t) in b[15..39].chunks(8).enumerate() {
                if t[0] != 0 {
                    let (windup, recovery) = (u16::from_le_bytes([t[4], t[5]]), u16::from_le_bytes([t[6], t[7]]));
                    self.tunes[character][attack] = Some(Tune { cost: t[1], power: t[2], windup, recovery, firm: t[3] != 0 });
                }
            }
            if b[39] != 0 {
                self.walks[character] = Some(b[40]);
            }
        }
        true
    }

    pub fn borrowed(&self) -> bool {
        self.borrowed
    }

    /// Puts one's own settings back after showing the host's.
    pub fn restore(&mut self) {
        let Some(file) = self.file.clone() else { return };
        let mut own = Self::load(&file, self.new_balance);
        (own.network, own.address, own.row) = (self.network, std::mem::take(&mut self.address), self.row);
        *self = own;
    }

    /// Takes what is typed while the address is picked out. Returns `false` otherwise.
    pub fn type_address(&mut self, text: &str) -> bool {
        if self.row != ADDRESS_ROW {
            return false;
        }
        let mut took = false;
        for c in text.chars() {
            if c == '\u{8}' {
                took = true;
                self.address.pop();
            } else if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                took = true;
                if self.address.len() < 30 {
                    self.address.push(c);
                }
            }
        }
        took
    }

    /// The changes to the attacks of one side's character.
    pub fn tune_of(&self, side: usize) -> [Option<Tune>; 3] {
        self.tunes[usize::from(self.sides[side].character)]
    }

    /// The change to how long one side's character takes to get moving.
    pub fn walk_of(&self, side: usize) -> Option<u8> {
        self.walks[usize::from(self.sides[side].character)]
    }

    fn specs_of(&self, side: usize) -> Vec<Spec> {
        specs(self.sides[side].character.into(), self.new_balance)
    }

    fn tune_lines(&self, side: usize) -> Vec<TuneLine> {
        let attacks = 0..self.specs_of(side).len();
        let lines = attacks.flat_map(|a| {
            std::iter::once(TuneLine::Attack(a)).chain((0..SETTINGS.len()).map(move |s| TuneLine::Setting(a, s)))
        });
        lines.chain([TuneLine::Walking, TuneLine::WalkStart, TuneLine::Reset]).collect()
    }

    /// Changes what a line of the panel holds, one notch.
    fn change_tune(&mut self, side: usize, line: TuneLine, by: i32) {
        let character = usize::from(self.sides[side].character);
        match line {
            TuneLine::Attack(_) | TuneLine::Walking => return,
            TuneLine::Reset => (self.tunes[character], self.walks[character]) = ([None; 3], None),
            TuneLine::WalkStart => {
                let usual = usual_walk_start(character as u16, self.new_balance);
                let frames = step(self.walks[character].unwrap_or(usual), by, 0, 24);
                self.walks[character] = (frames != usual).then_some(frames);
            }
            TuneLine::Setting(attack, setting) => {
                let spec = self.specs_of(side)[attack];
                let mut t = self.tunes[character][attack].unwrap_or_else(|| spec.unchanged());
                let percent = |v: u16| (i32::from(v) + 25 * by).clamp(25, 300) as u16;
                match setting {
                    0 if spec.cost.is_some() => t.cost = step(t.cost, by, 0, 60),
                    1 if spec.power.is_some() => t.power = step(t.power, by, 0, if spec.rounds { 40 } else { 20 }),
                    2 => t.windup = percent(t.windup),
                    3 => t.recovery = percent(t.recovery),
                    4 if !spec.firm => t.firm = !t.firm,
                    _ => return,
                }
                self.tunes[character][attack] = (t != spec.unchanged()).then_some(t);
            }
        }
        self.save();
    }

    /// A line of the panel as it reads, and whether it has been changed.
    fn tune_text(&self, side: usize, line: TuneLine) -> (String, String, bool) {
        let tunes = self.tune_of(side);
        match line {
            TuneLine::Attack(a) => {
                let spec = self.specs_of(side)[a];
                let button = match spec.buttons {
                    (true, true) => "BOTH",
                    (true, false) => "FIRST",
                    _ => "SECOND",
                };
                (format!("{} ({button})", spec.name), String::new(), tunes[a].is_some())
            }
            TuneLine::Walking => ("WALKING".to_string(), String::new(), self.walk_of(side).is_some()),
            TuneLine::WalkStart => {
                let usual = usual_walk_start(self.sides[side].character.into(), self.new_balance);
                let frames = self.walk_of(side).unwrap_or(usual);
                ("  WIND-UP, FRAMES".to_string(), frames.to_string(), frames != usual)
            }
            TuneLine::Reset => ("AS THE GAME HAS THEM".to_string(), String::new(), false),
            TuneLine::Setting(a, setting) => {
                let spec = self.specs_of(side)[a];
                let usual = spec.unchanged();
                let t = tunes[a].unwrap_or(usual);
                let lands = u32::from(spec.lands);
                let (value, changed) = match setting {
                    0 => (spec.cost.map_or("-".to_string(), |_| t.cost.to_string()), t.cost != usual.cost),
                    1 => (spec.power.map_or("-".to_string(), |_| t.power.to_string()), t.power != usual.power),
                    2 => {
                        let frames = (lands * u32::from(t.windup) + 50) / 100;
                        (format!("{} ({frames})", t.windup), t.windup != 100)
                    }
                    3 => (t.recovery.to_string(), t.recovery != 100),
                    _ if spec.firm => ("ALWAYS".to_string(), false),
                    _ => ((if t.firm { "YES" } else { "NO" }).to_string(), t.firm),
                };
                let label = match setting {
                    0 if spec.rounds => "COST A SECOND",
                    1 if spec.rounds => "LIFE A SECOND",
                    _ => SETTINGS[setting],
                };
                (format!("  {label}"), value, changed)
            }
        }
    }

    fn tune_at(&self, x: i32, y: i32) -> Option<usize> {
        let (side, _) = self.tuning?;
        let at = (y - TOP) / LIST_ROW_H;
        let inside = (TUNE_X..TUNE_X + TUNE_W).contains(&x) && y >= TOP && (at as usize) < self.tune_lines(side).len();
        inside.then_some(at as usize)
    }

    /// The side whose attacks the row names.
    fn tune_row(row: usize) -> Option<usize> {
        (row < 2 * FIELDS.len() && FIELDS[row % FIELDS.len()].0 == Field::Attacks).then_some(row / FIELDS.len())
    }

    pub fn move_row(&mut self, by: i32) {
        self.row = (self.row as i32 + by).rem_euclid(ROWS as i32) as usize;
    }

    /// Changes the selected setting one notch.
    pub fn change(&mut self, by: i32) {
        let row = self.row;
        if row < 2 * FIELDS.len() {
            let s = &mut self.sides[row / FIELDS.len()];
            match FIELDS[row % FIELDS.len()].0 {
                Field::Character => {
                    *s = Side::new(wrap(s.character, by, CHARACTERS.len() as i32), s.computer)
                }
                Field::Control => s.computer = !s.computer,
                Field::Hp => s.hp = step(s.hp, 5 * by, 1, 255),
                Field::Stamina => s.stamina = step(s.stamina, by, 1, 127),
                Field::Regen => s.regen = step(s.regen, 5 * by, 0, 99),
                Field::Strength => s.strength = step(s.strength, by, 1, 127),
                Field::Protection => s.protection = step(s.protection, by, 0, 127),
                Field::Agility => s.agility = step(s.agility, by, 1, 7),
                Field::Status => s.status = wrap(s.status, by, STATUSES.len() as i32),
                Field::Gear | Field::Attacks => {}
            }
        } else if row == NET_ROW {
            const ALL: [Network; 3] = [Network::Off, Network::Host, Network::Join];
            let at = ALL.iter().position(|&n| n == self.network).unwrap_or(0);
            self.network = ALL[usize::from(wrap(at as u8, by, 3))];
        } else {
            match row - 2 * FIELDS.len() {
                0 => self.terrain = wrap(self.terrain, by, TERRAINS.len() as i32),
                1 => self.variant = wrap(self.variant, by, 10),
                2 => self.time = wrap(self.time, by, TIMES.len() as i32),
                3 => self.level = wrap(self.level, by, 5),
                _ => {}
            }
        }
    }

    /// The side whose character the row names.
    fn character_row(row: usize) -> Option<usize> {
        (row < 2 * FIELDS.len() && FIELDS[row % FIELDS.len()].0 == Field::Character)
            .then_some(row / FIELDS.len())
    }

    fn open(&mut self, side: usize) {
        self.list = Some((side, self.sides[side].character));
    }

    /// The side whose Orb and rings the row names.
    fn gear_row(row: usize) -> Option<usize> {
        (row < 2 * FIELDS.len() && FIELDS[row % FIELDS.len()].0 == Field::Gear).then_some(row / FIELDS.len())
    }

    fn gear_top(side: usize) -> i32 {
        row_y(side * FIELDS.len() + FIELDS.len() - 2) + ROW_H
    }

    /// The line of the open panel at a point.
    fn gear_at(&self, x: i32, y: i32) -> Option<usize> {
        let (side, _) = self.gear?;
        let down = y - Self::gear_top(side);
        let at = (down / LIST_ROW_H) as usize;
        ((VALUE_X..VALUE_X + GEAR_W).contains(&x) && down >= 0 && at < GEAR_LINES).then_some(at)
    }

    fn pick(&mut self, side: usize, character: u8) {
        let s = &mut self.sides[side];
        // Picking the same one again keeps what has been set for it.
        if s.character != character {
            *s = Side::new(character, s.computer);
        }
        self.list = None;
    }

    /// The top of a side's list, which hangs under its row.
    fn list_top(side: usize) -> i32 {
        row_y(side * FIELDS.len()) + ROW_H
    }

    /// The character in the open list at a point.
    fn listed_at(&self, x: i32, y: i32) -> Option<u8> {
        let (side, _) = self.list?;
        let down = y - Self::list_top(side);
        let at = down / LIST_ROW_H;
        let inside = (VALUE_X..VALUE_X + LIST_W).contains(&x) && down >= 0 && (at as usize) < CHARACTERS.len();
        inside.then_some(at as u8)
    }

    /// Picks out what the mouse is over. Says whether the screen changed.
    pub fn hover(&mut self, x: i32, y: i32) -> bool {
        if let (Some(over), Some((_, at))) = (self.tune_at(x, y), &mut self.tuning) {
            return std::mem::replace(at, over) != over;
        }
        if let (Some(over), Some((_, at))) = (self.gear_at(x, y), &mut self.gear) {
            return std::mem::replace(at, over) != over;
        }
        match (self.listed_at(x, y), &mut self.list) {
            (Some(over), Some((_, at))) if *at != over => {
                *at = over;
                true
            }
            _ => false,
        }
    }

    /// The mouse wheel moves through the open list.
    pub fn wheel(&mut self, down: bool) {
        if let Some((side, at)) = self.tuning {
            let last = self.tune_lines(side).len() - 1;
            self.tuning = Some((side, if down { (at + 1).min(last) } else { at.saturating_sub(1) }));
        }
        if let Some((_, at)) = &mut self.gear {
            *at = if down { (*at + 1).min(GEAR_LINES - 1) } else { at.saturating_sub(1) };
        }
        if let Some((_, at)) = &mut self.list {
            *at = step(*at, if down { 1 } else { -1 }, 0, CHARACTERS.len() as i32 - 1);
        }
    }

    /// Takes a key meant for the list. Returns `false` if it is for the screen.
    pub fn list_key(&mut self, action: Action) -> bool {
        if let Some((side, at)) = self.tuning {
            let line = self.tune_lines(side)[at];
            match action {
                Action::MenuUp => self.wheel(false),
                Action::MenuDown => self.wheel(true),
                Action::MenuLeft => self.change_tune(side, line, -1),
                Action::MenuRight => self.change_tune(side, line, 1),
                Action::Confirm if line == TuneLine::Reset => self.change_tune(side, line, 1),
                Action::Confirm | Action::Back => self.tuning = None,
                _ => {}
            }
            return true;
        }
        if let Some(side) = Self::tune_row(self.row).filter(|_| action == Action::Confirm) {
            self.tuning = Some((side, 0));
            return true;
        }
        if let Some((side, at)) = self.gear {
            match action {
                Action::MenuUp => self.wheel(false),
                Action::MenuDown => self.wheel(true),
                Action::MenuLeft => self.sides[side].change_gear(at, -1),
                Action::MenuRight => self.sides[side].change_gear(at, 1),
                Action::Confirm | Action::Back => self.gear = None,
                _ => {}
            }
            return true;
        }
        if let Some(side) = Self::gear_row(self.row).filter(|_| action == Action::Confirm) {
            self.gear = Some((side, 0));
            return true;
        }
        let Some((side, at)) = self.list else {
            let side = Self::character_row(self.row).filter(|_| action == Action::Confirm);
            side.map(|side| self.open(side));
            return side.is_some();
        };
        match action {
            Action::MenuUp => self.wheel(false),
            Action::MenuDown => self.wheel(true),
            Action::Confirm => self.pick(side, at),
            Action::Back => self.list = None,
            _ => {}
        }
        true
    }

    pub fn on_start(&self) -> bool {
        self.row == START_ROW
    }

    /// Selects and changes the row under the mouse: `by` is up for the left button and down for
    /// the right. A character's opens the list of them. Returns `true` if the start button was
    /// clicked.
    pub fn click(&mut self, x: i32, y: i32, by: i32) -> bool {
        if let Some((side, _)) = self.tuning {
            match self.tune_at(x, y) {
                Some(at) => {
                    self.tuning = Some((side, at));
                    self.change_tune(side, self.tune_lines(side)[at], by);
                }
                None => self.tuning = None,
            }
            return false;
        }
        if let Some((side, _)) = self.gear {
            match self.gear_at(x, y) {
                Some(line) => self.sides[side].change_gear(line, by),
                None => self.gear = None,
            }
            return false;
        }
        if let Some((side, _)) = self.list {
            // A click outside only puts the list away.
            match self.listed_at(x, y).filter(|_| by > 0) {
                Some(character) => self.pick(side, character),
                None => self.list = None,
            }
            return false;
        }
        if x >= SIDE_X {
            let row = [NET_ROW, ADDRESS_ROW, START_ROW]
                .into_iter()
                .find(|&r| (side_y(r)..side_y(r) + ROW_H).contains(&y));
            let Some(row) = row else { return false };
            self.row = row;
            if row == NET_ROW {
                self.change(by);
            }
            return row == START_ROW && by > 0;
        }
        let row = (0..START_ROW).find(|&r| (row_y(r)..row_y(r) + ROW_H).contains(&y));
        let Some(row) = row else {
            return false;
        };
        self.row = row;
        if x >= VALUE_X {
            if let Some(side) = Self::character_row(row) {
                self.open(side);
                return false;
            }
            if let Some(side) = Self::tune_row(row) {
                self.tuning = Some((side, 0));
                return false;
            }
            if let Some(side) = Self::gear_row(row) {
                self.gear = Some((side, 0));
                return false;
            }
            self.change(by);
        }
        false
    }

    fn label(&self, row: usize) -> (String, String) {
        if row < 2 * FIELDS.len() {
            let side = row / FIELDS.len();
            let s = &self.sides[side];
            let (field, name) = FIELDS[row % FIELDS.len()];
            let value = match field {
                Field::Character => {
                    CHARACTERS[s.character as usize].to_string()
                }
                Field::Control if self.network != Network::Off => ["THE HOST", "THE JOINER"][side].to_string(),
                Field::Control => (if s.computer { "COMPUTER" } else { "HUMAN" }).to_string(),
                Field::Hp => s.hp.to_string(),
                Field::Stamina => s.stamina.to_string(),
                Field::Regen => s.regen.to_string(),
                Field::Strength => s.strength.to_string(),
                Field::Protection => s.protection.to_string(),
                Field::Agility => s.agility.to_string(),
                Field::Status => STATUSES[s.status as usize].to_string(),
                Field::Attacks => match self.tune_of(side).iter().flatten().count() + usize::from(self.walk_of(side).is_some()) {
                    0 => "UNCHANGED".to_string(),
                    1 => "1 CHANGED".to_string(),
                    changed => format!("{changed} CHANGED"),
                },
                Field::Gear => match s.rings.iter().sum::<u8>() {
                    _ if s.orb => "ORB KEEPER".to_string(),
                    0 => "NONE".to_string(),
                    1 => "1 RING".to_string(),
                    worn => format!("{worn} RINGS"),
                },
            };
            let who = ["ATTACKER", "DEFENDER"][side];
            (format!("{who} {name}"), value)
        } else if row < START_ROW {
            let i = row - 2 * FIELDS.len();
            let value = match i {
                0 => TERRAINS[self.terrain as usize].to_string(),
                // The game itself only ever picks the first six.
                1 if self.variant >= 6 => format!("{} (UNUSED BY THE GAME)", self.variant),
                1 => self.variant.to_string(),
                2 => TIMES[self.time as usize].to_string(),
                _ => self.level.to_string(),
            };
            (SHARED[i].to_string(), value)
        } else {
            ("START FIGHT".to_string(), String::new())
        }
    }

    /// A board holding just the two units: the attacker is unit 1, the defender unit 101.
    pub fn board(&self) -> StrategicBoard {
        let empty = Unit::from_bytes(&[0; 43]).expect("unit size");
        let players = [0, 1].map(|i| {
            let mut units = vec![empty.clone(); 100];
            units[0] = self.sides[i].unit();
            PlayerUnits {
                remaining_credits: 0,
                num_units: 1,
                units,
                tail: vec![0; 68],
            }
        });
        StrategicBoard {
            width: BOARD_DIM as u32,
            height: BOARD_DIM as u32,
            occupancy: vec![0; BOARD_CELLS],
            terrain: vec![0; BOARD_CELLS],
            traps: vec![0; BOARD_CELLS],
            players,
            neutral_objects: Vec::new(),
            orb_alive: [1, 101],
            active_player: 0,
            time_of_day: CLOCKS[self.time as usize],
            computer_level: self.level,
        }
    }

    pub fn render(&self, fb: &mut Framebuffer, keys: &KeyMap, status_msg: &str) {
        fb.clear(0x00141822);
        draw_text(fb, LABEL_X, 24, 3, 0x00FFD700, "DEBUG FIGHT");
        for row in 0..START_ROW {
            let (label, value) = self.label(row);
            let color = if row == self.row { 0x00FFD700 } else { 0x00D8E2EE };
            draw_text(fb, LABEL_X, row_y(row), 2, color, &label);
            if !value.is_empty() {
                draw_text(fb, VALUE_X, row_y(row), 2, color, &value);
            }
        }
        for side in 0..2 {
            // What shows that the name drops a list.
            for row in [0, FIELDS.len() - 2, FIELDS.len() - 1] {
                let y = row_y(side * FIELDS.len() + row);
                for i in 0..5 {
                    fb.fill_rect(VALUE_X - 20 + i, y + 4 + i, 9 - 2 * i, 1, 0x007E8FA6);
                }
            }
        }
        let network = match self.network {
            Network::Off => "OFF",
            Network::Host => "HOST",
            Network::Join => "JOIN",
        };
        let colour = |row| if row == self.row { 0x00FFD700 } else { 0x00D8E2EE };
        draw_text(fb, SIDE_X, side_y(NET_ROW), 2, colour(NET_ROW), &format!("NETWORK: {network}"));
        if self.network == Network::Join {
            let mark = if self.row == ADDRESS_ROW { "_" } else { "" };
            let address = format!("ADDRESS: {}{mark}", self.address);
            draw_text(fb, SIDE_X, side_y(ADDRESS_ROW), 2, colour(ADDRESS_ROW), &address);
        }
        if self.network != Network::Off {
            draw_text(fb, SIDE_X, side_y(START_ROW) + 28, 1, 0x007EC8FF, &self.link_status);
            draw_text(fb, SIDE_X, side_y(START_ROW) + 44, 1, 0x007E8FA6, "THE HOST ATTACKS. BOTH USE THE PLAYER 1 KEYS.");
        }
        let start = format!("START FIGHT ({})", keys.name(Action::Confirm));
        draw_text(fb, SIDE_X, side_y(START_ROW), 2, colour(START_ROW), &start);
        fb.stroke_rect(SIDE_X - 8, side_y(START_ROW) - 6, SIDE_W - 120, ROW_H + 6, 0x004B6690);
        let y = row_y(START_ROW) + 32;
        let help = format!(
            "{} OR {} CHANGES A VALUE. OR CLICK: LEFT RAISES, RIGHT LOWERS. A NAME OPENS A LIST. {}: BACK.",
            keys.name(Action::MenuLeft),
            keys.name(Action::MenuRight),
            keys.name(Action::Back)
        );
        draw_text(fb, LABEL_X, y, 1, 0x007E8FA6, &help);
        let fight = [
            Action::P1Attack1,
            Action::P1Attack2,
            Action::P1Attack3,
            Action::P1Attack4,
            Action::P1Attack5,
            Action::Pause,
        ]
        .map(|a| format!("{}: {}", a.label().trim_start_matches("P1 "), keys.name(a)))
        .join("  ")
        .replace("PAUSE", "END FIGHT");
        draw_text(fb, LABEL_X, y + 16, 1, 0x007E8FA6, &fight);
        draw_text(fb, LABEL_X, y + 32, 2, 0x00FF7777, status_msg);
        if let Some((side, at)) = self.gear {
            let s = &self.sides[side];
            let top = Self::gear_top(side);
            let height = LIST_ROW_H * GEAR_LINES as i32;
            fb.fill_rect(VALUE_X, top, GEAR_W, height, 0x00242C3D);
            fb.stroke_rect(VALUE_X, top, GEAR_W, height, 0x004B6690);
            for line in 0..GEAR_LINES {
                let y = top + LIST_ROW_H * line as i32;
                if line == at {
                    fb.fill_rect(VALUE_X + 1, y, GEAR_W - 2, LIST_ROW_H, 0x004B6690);
                }
                let (name, value) = match line.checked_sub(1) {
                    Some(ring) => (format!("{} RING", RINGS[ring]), s.rings[ring].to_string()),
                    None => ("ORB KEEPER".to_string(), (if s.orb { "YES" } else { "NO" }).to_string()),
                };
                let color = if line == at { 0x00FFD700 } else if s.orb && line > 0 { 0x007E8FA6 } else { 0x00D8E2EE };
                draw_text(fb, VALUE_X + 8, y + 3, 2, color, &name);
                draw_text(fb, VALUE_X + GEAR_W - 70, y + 3, 2, color, &value);
            }
        }
        if let Some((side, at)) = self.tuning {
            let lines = self.tune_lines(side);
            let height = LIST_ROW_H * lines.len() as i32;
            fb.fill_rect(TUNE_X, TOP, TUNE_W, height, 0x00242C3D);
            fb.stroke_rect(TUNE_X, TOP, TUNE_W, height, 0x004B6690);
            let name = CHARACTERS[usize::from(self.sides[side].character)];
            draw_text(fb, TUNE_X, TOP - 24, 2, 0x00FFD700, &format!("{name} ATTACKS"));
            for (i, &line) in lines.iter().enumerate() {
                let y = TOP + LIST_ROW_H * i as i32;
                if i == at {
                    fb.fill_rect(TUNE_X + 1, y, TUNE_W - 2, LIST_ROW_H, 0x004B6690);
                }
                let (label, value, changed) = self.tune_text(side, line);
                let heading = matches!(line, TuneLine::Attack(_) | TuneLine::Walking);
                let color = if changed { 0x00FFD700 } else if heading { 0x007EC8FF } else { 0x00D8E2EE };
                draw_text(fb, TUNE_X + 8, y + 3, 2, color, &label);
                draw_text(fb, TUNE_X + TUNE_W - 110, y + 3, 2, color, &value);
            }
        }
        if let Some((side, at)) = self.list {
            let top = Self::list_top(side);
            let height = LIST_ROW_H * CHARACTERS.len() as i32;
            fb.fill_rect(VALUE_X, top, LIST_W, height, 0x00242C3D);
            fb.stroke_rect(VALUE_X, top, LIST_W, height, 0x004B6690);
            for (i, name) in CHARACTERS.iter().enumerate() {
                let y = top + LIST_ROW_H * i as i32;
                let picked = i == usize::from(at);
                if picked {
                    fb.fill_rect(VALUE_X + 1, y, LIST_W - 2, LIST_ROW_H, 0x004B6690);
                }
                draw_text(fb, VALUE_X + 8, y + 3, 2, if picked { 0x00FFD700 } else { 0x00D8E2EE }, name);
            }
        }
    }
}

/// Top of a row, with a gap before each block.
fn row_y(row: usize) -> i32 {
    let block = (row >= FIELDS.len()) as i32
        + (row >= 2 * FIELDS.len()) as i32
        + (row >= START_ROW) as i32;
    TOP + ROW_H * row as i32 + 8 * block
}

#[cfg(test)]
mod tests {
    use super::*;
    use dl_sim::combat::Combatant;

    #[test]
    fn choices_reach_the_fighters() {
        let mut d = DebugFight::default();
        d.row = 0;
        d.change(-1); // Wizard wraps to Demon.
        d.row = 2;
        d.change(-1);
        let board = d.board();
        assert_eq!(board.day_phase(), 0);
        let units = [&board.players[0].units[0], &board.players[1].units[0]];
        let [a, b] = Combatant::pair(units, [(0, 0), (100, 0)], 0, [false, true], 2);
        assert_eq!((a.char_type, b.char_type), (14, 3));
        assert_eq!(a.hp, CHAR_TEMPLATES[14].max_life_force as i32 - 5);
    }

    #[test]
    fn a_character_is_picked_from_the_list_by_mouse_or_keys() {
        let mut d = DebugFight::default();
        let row = row_y(FIELDS.len()) + 2;
        d.click(VALUE_X + 5, row, 1);
        // The thirteenth name is the Vampire.
        d.click(VALUE_X + 5, DebugFight::list_top(1) + 12 * LIST_ROW_H + 2, 1);
        assert_eq!((d.sides[1].character, d.sides[1].computer, d.list), (12, true, None));

        d.click(VALUE_X + 5, row, 1);
        d.click(0, 0, 1);
        assert_eq!((d.sides[1].character, d.list), (12, None));

        d.row = 0;
        for action in [Action::Confirm, Action::MenuDown, Action::MenuDown, Action::Confirm] {
            assert!(d.list_key(action));
        }
        assert_eq!((d.sides[0].character, d.list), (2, None));
        assert!(!d.list_key(Action::Back));
    }

    #[test]
    fn rings_and_the_orb_keep_to_the_games_limits() {
        let mut d = DebugFight::default();
        d.row = FIELDS.len() - 2;
        assert!(d.list_key(Action::Confirm));
        d.list_key(Action::MenuDown);
        d.list_key(Action::MenuDown);
        // Six tries at strength: five rings are all anyone wears.
        (0..6).for_each(|_| assert!(d.list_key(Action::MenuRight)));
        assert_eq!(d.sides[0].rings, [0, 5, 0, 0, 0, 0]);
        assert_eq!(d.board().players[0].units[0].strength(), CHAR_TEMPLATES[0].strength + 5);
        d.sides[0].change_gear(0, 1);
        d.sides[0].change_gear(2, 1);
        assert_eq!(d.sides[0].rings, [0; 6]);
        let keeper = d.board().players[0].units[0].clone();
        assert_eq!((keeper.strength(), keeper.raw[0x0C]), (CHAR_TEMPLATES[0].strength + 2, 2));
        // One Life ring at most.
        let mut side = Side::new(3, false);
        side.change_ring(5, 1);
        side.change_ring(5, 1);
        assert_eq!((side.rings[5], side.unit().hp()), (1, 75));
    }

    #[test]
    fn attacks_are_tuned_by_character_and_kept_in_a_file() {
        let file = std::env::temp_dir().join(format!("dl_tune_{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut d = DebugFight::load(&file, true);
        // The defending Orc's charge: twice as long to wind up.
        d.row = 2 * FIELDS.len() - 1;
        assert!(d.list_key(Action::Confirm));
        let charge = d.tune_lines(1).iter().position(|&l| l == TuneLine::Setting(2, 2)).unwrap();
        (0..charge).for_each(|_| d.wheel(true));
        (0..4).for_each(|_| assert!(d.list_key(Action::MenuRight)));
        assert_eq!(d.tune_of(1)[2].map(|t| (t.cost, t.windup)), Some((8, 200)));
        assert_eq!(d.tune_of(0), [None; 3]);
        assert_eq!(DebugFight::load(&file, true).tune_of(1), d.tune_of(1));
        // How long the Orc takes to get moving is kept too.
        let walk = d.tune_lines(1).iter().position(|&l| l == TuneLine::WalkStart).unwrap();
        (charge..walk).for_each(|_| d.wheel(true));
        assert!(d.list_key(Action::MenuRight));
        assert_eq!(DebugFight::load(&file, true).walk_of(1), Some(3));
        assert!(d.list_key(Action::MenuLeft));
        assert_eq!(DebugFight::load(&file, true).walk_of(1), None);
        (charge..walk).for_each(|_| d.wheel(false));
        // Back to what it was, nothing is kept.
        (0..4).for_each(|_| assert!(d.list_key(Action::MenuLeft)));
        assert_eq!(DebugFight::load(&file, true).tune_of(1), [None; 3]);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn the_left_button_raises_and_the_right_lowers() {
        let mut d = DebugFight::default();
        let row = FIELDS.iter().position(|f| f.0 == Field::Agility).unwrap();
        let was = d.sides[0].agility;
        d.click(VALUE_X + 5, row_y(row) + 2, 1);
        d.click(VALUE_X + 5, row_y(row) + 2, 1);
        d.click(VALUE_X + 5, row_y(row) + 2, -1);
        assert_eq!(d.sides[0].agility, was + 1);
        d.row = row - 3;
        assert_eq!(FIELDS[d.row].0, Field::Regen);
        d.change(1);
        assert_eq!(d.board().players[0].units[0].stamina_regen_delay(), 15);
    }

    #[test]
    fn every_time_of_day_maps_to_its_phase() {
        let mut d = DebugFight::default();
        for phase in 0..4 {
            d.time = phase;
            assert_eq!(d.board().day_phase(), phase);
        }
    }
}
