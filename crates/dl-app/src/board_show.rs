//! Shows what happens on the board, picture by picture, to whoever is watching.
//!
//! The walks are `board_3d_animate_step` (`0x16058`), the powers `0x1B450`, `0x194B4`, `0x19F1C`,
//! `0x1C674`, `0x1CC20`, `0x1B2C0` and `0x1CF88`, the traps `0x3AA84`. What the watcher gets to see
//! is our own (BF-16 to BF-20): all that happens within sight of their army, whoever does it, and
//! nothing else. What is out of sight takes no time either.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dl_assets::audio::OG_SAMPLE_RATE_HZ;
use dl_net::protocol::GameAction;
use dl_sim::board::{StrategicBoard, BOARD_DIM, TRUE_SIGHT};
use dl_sim::board_ext::BoardViewport;
use dl_sim::unit::Unit;

use crate::board_reels::*;
use crate::renderer::{Shadow, SCENERY};
use crate::board_geometry::Geometry;
use crate::session::{Event, Happening};
use crate::sprites::{board_sprite_stem, figure_of, load_sheet, portrait_sprite_stem, Sheet};

type Tile = (i16, i16);

/// One tick of the original's timer.
const TICK: Duration = Duration::from_millis(10);
/// Some pictures have no time of their own: they were left up for as long as drawing took.
const QUICKEST: u32 = 6;

/// What a picture from the sheet `stem` casts.
fn shadow_of(stem: &str, picture: u8) -> Shadow {
    // Traps (`TRFIR`, `TRM1B`, `TR1B`), blasts and gates are not anybody. `TROS` is the Troll.
    let trap = stem.starts_with("TR") && !stem.starts_with("TRO");
    if trap || ["EXPL", "CGAT", "INSAN"].contains(&stem) {
        return Shadow::Absent;
    }
    // A Phantom casts one only when it is wholly out of the ground, and a Water Elemental
    // none when it is a puddle or a splash.
    if stem.starts_with("PHAS") && !matches!(picture, 20..=33 | 54..=60) || stem.starts_with("WATS") && matches!(picture, 0..=2 | 19..=29 | 41) {
        return Shadow::Absent;
    }
    let form = match stem {
        // The standing figures, two for each character.
        "ALLFB" => picture / 2,
        _ if stem.starts_with("WRA") => 13,
        _ if stem.starts_with("DEM") => 14,
        _ => 0,
    };
    Shadow::of_form(form)
}

/// A picture that is not simply a unit standing there.
#[derive(Clone)]
pub struct Puppet {
    pub sheet: Rc<Sheet>,
    pub picture: usize,
    pub x: i32,
    pub y: i32,
    /// Where its feet are, and in which row, for what it hides.
    pub feet: i32,
    pub row: i16,
    /// Clockwise, in radians.
    pub turned: f32,
    pub shadow: Shadow,
}

/// One picture of the whole board.
pub struct Shot {
    pub viewer: usize,
    /// Whether it is the viewer's own doing, so that the view stays there.
    pub own: bool,
    pub scene: Rc<StrategicBoard>,
    pub cam: (i32, i32),
    pub puppets: Vec<Puppet>,
    pub ticks: u32,
    pub sounds: Vec<String>,
    /// Steps and the like, which go with this one picture.
    pub noises: Vec<String>,
    /// How far the ground shakes, in pixels.
    pub shake: i32,
    /// How many steps darker the whole picture is, out of [`DARKEST`].
    pub dark: u32,
    /// How far the screen has gone up to make way for the void, in pixels. At 200 only that is
    /// seen, with the puppets in it.
    pub risen: i32,
    /// How much of the puppets has dissolved, out of [`DISSOLVED`].
    pub dissolved: u32,
}

/// The pictures it takes for the dead to dissolve. The original did it as fast as it could.
pub const DISSOLVED: u32 = 6;

/// The steps it takes the brightest colour to get to three quarters (`0x142B8`).
pub const DARKEST: u32 = 16;

/// Sheets, loaded when they are first needed.
pub struct Sheets {
    dir: PathBuf,
    loaded: HashMap<String, Rc<Sheet>>,
}

impl Sheets {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, loaded: HashMap::new() }
    }

    fn get(&mut self, stem: &str) -> Rc<Sheet> {
        if let Some(sheet) = self.loaded.get(stem) {
            return sheet.clone();
        }
        let sheet = load_sheet(&self.dir, stem).unwrap_or_default();
        self.loaded.entry(stem.to_string()).or_insert(Rc::new(sheet)).clone()
    }
}

/// What is being shown. Each event can be skipped by itself.
pub struct Show {
    events: VecDeque<VecDeque<Shot>>,
    since: Instant,
    heard: bool,
    /// In percent of the original's.
    pub speed: u32,
}

impl Show {
    /// Puts events on stage, or nothing if none of them is seen. Without a `viewer`, whoever does
    /// something is the one watching.
    pub fn stage(
        events: Vec<Event>,
        viewer: Option<usize>,
        cam: (i32, i32),
        geo: Geometry,
        sheets: &mut Sheets,
    ) -> Option<Self> {
        let mut cam = cam;
        let mut staged = VecDeque::new();
        for event in events {
            let mut stage = Stage::new(event.before.clone(), viewer.unwrap_or(event.player), event.player, cam, sheets);
            stage.geo = geo;
            stage.play(&event);
            cam = stage.cam;
            if !stage.shots.is_empty() {
                staged.push_back(stage.shots);
            }
        }
        (!staged.is_empty()).then(|| Self { events: staged, since: Instant::now(), heard: false, speed: 100 })
    }

    pub fn shot(&self) -> Option<&Shot> {
        self.events.front()?.front()
    }

    /// Sounds that are due now.
    pub fn sounds(&mut self) -> Vec<String> {
        if std::mem::replace(&mut self.heard, true) {
            return Vec::new();
        }
        self.shot().map(|shot| [&shot.sounds[..], &shot.noises].concat()).unwrap_or_default()
    }

    /// When the next picture is due.
    pub fn due(&self) -> Instant {
        self.since + self.shot().map_or(Duration::ZERO, |shot| TICK * shot.ticks * 100 / self.speed)
    }

    /// Goes on to the next picture if it is time. Returns whether it did.
    pub fn advance(&mut self, now: Instant) -> bool {
        if now < self.due() {
            return false;
        }
        if let Some(event) = self.events.front_mut() {
            event.pop_front();
            if event.is_empty() {
                self.events.pop_front();
            }
        }
        (self.since, self.heard) = (now, false);
        true
    }

    /// All that the last event has to be heard, for those who do not want to see it.
    pub fn last_sounds(&self) -> Vec<String> {
        self.events.back().into_iter().flatten().flat_map(|shot| shot.sounds.clone()).collect()
    }

    /// Has a trap's lock play its last notes again before the last event (`0x52D8C`).
    pub fn ring(&mut self, notes: &[u8]) {
        let Some(event) = self.events.back_mut() else { return };
        for note in notes.iter().rev() {
            let Some(first) = event.front() else { return };
            let still = Shot {
                scene: first.scene.clone(),
                puppets: Vec::new(),
                ticks: 100,
                sounds: vec![format!("SPELL{note}.RAW")],
                noises: Vec::new(),
                ..*first
            };
            event.push_front(still);
        }
    }

    /// Goes on to the next event, as a key or a click did in the original.
    pub fn skip(&mut self) {
        self.events.pop_front();
        (self.since, self.heard) = (Instant::now(), false);
    }
}

/// Makes up the pictures of one event.
struct Stage<'a> {
    sheets: &'a mut Sheets,
    viewer: usize,
    actor: usize,
    scene: Rc<StrategicBoard>,
    sight: Vec<u8>,
    cam: (i32, i32),
    shots: VecDeque<Shot>,
    /// To be heard with the next picture.
    sounds: Vec<String>,
    /// Pictures that make a noise whenever they are shown (`0x18850`).
    noisy: Vec<(&'static [u8], String)>,
    shake: i32,
    dark: u32,
    geo: Geometry,
}

fn at((x, y): Tile) -> usize {
    x as usize * BOARD_DIM + y as usize
}

fn place(unit: &Unit) -> Tile {
    (unit.x(), unit.y())
}

fn alive(unit: &Unit) -> bool {
    !unit.is_empty() && unit.hp() > 0
}

/// Pictures that follow each other in a sheet.
fn run(from: u8, count: u8) -> Vec<u8> {
    (from..from + count).collect()
}

/// Where a creature's gate opens (`0x194B4`).
fn gate_at(form: u8) -> (i32, i32) {
    match form {
        5 => (1, -7),
        9 => (-1, -5),
        14 => (2, -10),
        _ => (1, -1),
    }
}

fn special(char_type: u8, n: u8) -> String {
    format!("SPEC{char_type}{n}.RAW")
}

/// A way cut down to where it starts, turns and ends: a straight run is walked in one go (`0x38344`).
fn corners(path: &[Tile]) -> Vec<Tile> {
    let turns = |i: usize| i == 0 || i + 1 == path.len() || way(path[i - 1], path[i]) != way(path[i], path[i + 1]);
    (0..path.len()).filter(|&i| turns(i)).map(|i| path[i]).collect()
}

/// Which way a step leads: 1 up, 3 right, 5 down, 7 left.
fn way(from: Tile, to: Tile) -> u8 {
    match (to.0 - from.0, to.1 - from.1) {
        (1.., _) => 3,
        (..=-1, _) => 7,
        (0, 1..) => 5,
        _ => 1,
    }
}

impl<'a> Stage<'a> {
    fn new(scene: StrategicBoard, viewer: usize, actor: usize, cam: (i32, i32), sheets: &'a mut Sheets) -> Self {
        let sight = scene.compute_visibility_grid(viewer);
        Self { sheets, viewer, actor, scene: Rc::new(scene), sight, cam, shots: VecDeque::new(), sounds: Vec::new(), noisy: Vec::new(), shake: 0, dark: 0, geo: Geometry::ORIGINAL }
    }

    fn unit(&self, player: usize, slot: usize) -> Unit {
        self.scene.players[player].units[slot].clone()
    }

    fn change(&mut self, change: impl FnOnce(&mut StrategicBoard)) {
        change(Rc::make_mut(&mut self.scene));
        self.sight = self.scene.compute_visibility_grid(self.viewer);
    }

    /// Takes away whoever stands somewhere, to have a puppet act in their place.
    fn lift(&mut self, tile: Tile) {
        self.change(|scene| scene.occupancy[at(tile)] = 0);
    }

    fn sees(&self, tile: Tile) -> bool {
        self.sight.get(at(tile)).is_some_and(|&seen| seen != 0)
    }

    /// Whether the viewer would see this unit if it were there.
    fn sees_unit(&self, player: usize, unit: &Unit, tile: Tile) -> bool {
        let phantom = unit.char_type() == 5;
        player == self.viewer || self.sees(tile) && (!phantom || self.sight[at(tile)] & TRUE_SIGHT != 0)
    }

    /// Turns the view so that all of these can be seen, or if they are too far apart, the first.
    fn look_at(&mut self, tiles: &[Tile]) {
        let span = |f: fn(&Tile) -> i16| {
            let (low, high) = (tiles.iter().map(f).min(), tiles.iter().map(f).max());
            high.zip(low).map_or(0, |(high, low)| high - low)
        };
        let last = (self.geo.tiles - 1) as i16;
        let tiles = if span(|t| t.0) > last || span(|t| t.1) > last { &tiles[..1] } else { tiles };
        let mut view = BoardViewport::new(self.scene.width as i32, self.scene.height as i32);
        view.span = self.geo.tiles;
        (view.cam_x, view.cam_y) = self.cam;
        if view.center_on_path(tiles) {
            self.cam = (view.cam_x, view.cam_y);
        }
    }

    /// Where on the screen a unit of this player stands. It may be between tiles, or off the view.
    fn spot(&self, player: usize, x: f32, y: f32) -> (f32, f32) {
        let (column, row) = (x - self.cam.0 as f32, y - self.cam.1 as f32);
        let last = self.geo.tiles - 2;
        let upper = (row.floor() as i32).clamp(0, last);
        let left = (column.floor() as i32).clamp(0, last);
        let mix = |a: i32, b: i32, part: f32| a as f32 + (b - a) as f32 * part;
        let across = |row: i32| {
            let (a, b) = (self.geo.anchor(left, row, player).0, self.geo.anchor(left + 1, row, player).0);
            mix(a, b, column - left as f32)
        };
        let part = row - upper as f32;
        let (high, low) = (across(upper), across(upper + 1));
        let y = mix(self.geo.anchor(0, upper, player).1, self.geo.anchor(0, upper + 1, player).1, part);
        (high + (low - high) * part, y)
    }

    fn shoot(&mut self, puppets: Vec<Puppet>, ticks: u32) {
        self.shots.push_back(Shot {
            viewer: self.viewer,
            own: self.viewer == self.actor,
            scene: self.scene.clone(),
            cam: self.cam,
            puppets,
            ticks: if ticks < 2 { QUICKEST } else { ticks },
            sounds: std::mem::take(&mut self.sounds),
            noises: Vec::new(),
            shake: self.shake,
            dark: self.dark,
            risen: 0,
            dissolved: 0,
        });
    }

    /// What is left of somebody who burnt, froze or shattered dissolves (`0x34BF8`, `0x3EFAC`).
    fn dissolve(&mut self) {
        let Some(last) = self.shots.back() else { return };
        let puppets = last.puppets.clone();
        for dissolved in 1..DISSOLVED {
            self.shoot(puppets.clone(), 3);
            self.shots.back_mut().unwrap().dissolved = dissolved;
        }
    }

    /// Adds the noise that goes with the last picture.
    fn make_noise(&mut self, picture: u8) {
        if let Some(shot) = self.shots.back_mut() {
            let noises = self.noisy.iter().filter(|(pictures, _)| pictures.contains(&picture));
            shot.noises.extend(noises.map(|(_, sound)| sound.clone()));
        }
    }

    /// How long a sound lasts.
    fn length(&self, sound: &str) -> u32 {
        let bytes = std::fs::metadata(self.sheets.dir.join(sound)).map_or(0, |file| file.len());
        (bytes * 100 / OG_SAMPLE_RATE_HZ as u64) as u32
    }

    fn puppet(&mut self, stem: &str, picture: u8, player: usize, tile: Tile, (dx, dy): (i32, i32)) -> Puppet {
        let (x, y) = self.spot(player, tile.0.into(), tile.1.into());
        Puppet {
            sheet: self.sheets.get(stem),
            picture: picture.into(),
            x: x.round() as i32 + dx,
            y: y.round() as i32 + dy,
            feet: y.round() as i32,
            row: tile.1,
            turned: 0.0,
            // Effects which hang well above whom they befall cast nothing.
            shadow: if dy > -20 { shadow_of(stem, picture) } else { Shadow::Absent },
        }
    }

    /// Plays pictures of a sheet on a tile.
    fn act(&mut self, stem: &str, pictures: &[u8], ticks: u32, player: usize, tile: Tile, off: (i32, i32)) {
        for &picture in pictures {
            let puppet = self.puppet(stem, picture, player, tile, off);
            self.shoot(vec![puppet], ticks);
            self.make_noise(picture);
        }
    }

    fn play(&mut self, event: &Event) {
        let player = event.player;
        match event.what {
            Happening::Walk { slot, ref path } => self.walk(player, slot, path),
            Happening::Trap { slot, trap_byte } => self.trap(event, slot, trap_byte),
            Happening::Action(action) => match action {
                GameAction::WizardFreeze { slot, x, y } => {
                    self.freeze(event, slot.into(), (x.into(), y.into()));
                }
                GameAction::TemplarHeal { slot, .. } => self.heal(player, slot.into()),
                GameAction::Summon { slot, form, x, y, conjure, .. } => {
                    self.summon(player, slot.into(), form, (x.into(), y.into()), conjure);
                }
                GameAction::Teleport { slot, x, y } => {
                    let from = place(&self.unit(player, slot.into()));
                    self.walk(player, slot.into(), &[from, (x.into(), y.into())]);
                }
                GameAction::FireNova { slot } => self.nova(event, slot.into()),
                GameAction::DemonScream { slot } => self.scream(event, slot.into()),
                GameAction::TrollToggle { slot } => self.troll(event, slot.into()),
                GameAction::Morph { slot, form } => self.morph(player, slot.into(), form),
                GameAction::DisarmResult { x, y, success: true, .. } => self.disarm((x.into(), y.into())),
                _ => {}
            },
            Happening::Payment => self.dismiss(event),
            Happening::Recovery => {}
        }
        let shown = matches!(
            event.what,
            Happening::Trap { .. } | Happening::Action(GameAction::FireNova { .. } | GameAction::WizardFreeze { .. })
        );
        if !shown {
            self.vanish(event);
        }
    }

    /// Illusions that were seen through fade away (`0x1A2FC`).
    fn vanish(&mut self, event: &Event) {
        for player in 0..2 {
            for (slot, is) in event.after.players[player].units.iter().enumerate() {
                let was = self.unit(player, slot);
                let tile = place(&was);
                if was.is_illusion() && alive(&was) && !alive(is) && self.sees_unit(player, &was, tile) {
                    self.look_at(&[tile]);
                    self.lift(tile);
                    self.dream(player, was.form(), tile, true);
                }
            }
        }
    }

    /// Conjured creatures with no life left go back through their gate (`0x1A6BC`).
    fn dismiss(&mut self, event: &Event) {
        let player = event.player;
        for (slot, is) in event.after.players[player].units.iter().enumerate() {
            let was = self.unit(player, slot);
            let (tile, form) = (place(&was), was.form());
            if was.state_flag_15() != 2 || !alive(&was) || alive(is) || !self.sees_unit(player, &was, tile) {
                continue;
            }
            let Some(&(_, stem, pictures, off)) = SENT_BACK.iter().find(|sent| sent.0 == form) else { continue };
            self.look_at(&[tile]);
            self.lift(tile);
            if player == 1 {
                self.turn_its_back(form, player, tile);
            }
            self.sounds.push(special(2, 0));
            for &picture in GATE[0] {
                let gate = self.puppet("CGAT", picture, player, tile, gate_at(form));
                let figure = self.puppet("ALLFB", 2 * form + 1, player, tile, (0, 0));
                self.shoot(vec![gate, figure], 10);
            }
            self.sounds.push(special(2, 1));
            self.act(stem, pictures, 10, player, tile, off);
            self.sounds.push(special(2, 0));
            self.act("CGAT", GATE[1], 10, player, tile, gate_at(form));
        }
    }

    /// An illusion takes shape, or fades.
    fn dream(&mut self, player: usize, form: u8, tile: Tile, fades: bool) {
        let Some(name) = portrait_sprite_stem(form) else { return };
        // Theirs is the only name that differs.
        let name = if form == 2 { "CON" } else { name };
        let mut pictures = run(if player == 1 { 0 } else { 37 }, 37);
        if fades {
            pictures.reverse();
        }
        self.sounds.push(special(1, 1));
        self.act(&format!("I{name}A"), &pictures, 10, player, tile, (0, 0));
    }

    /// A trap whose lock was opened blows up (`0x1D824`).
    fn disarm(&mut self, tile: Tile) {
        if self.sees(tile) {
            self.look_at(&[tile]);
            self.sounds.push(special(0, 2));
            self.act("EXPL", &run(0, 12), 4, 0, tile, (0, 0));
        }
    }

    // Moves.

    fn walk(&mut self, player: usize, slot: usize, path: &[Tile]) {
        let unit = self.unit(player, slot);
        let form = unit.char_type();
        let (Some(&from), Some(&to), Some(name)) = (path.first(), path.last(), portrait_sprite_stem(form)) else {
            return;
        };
        let stem = format!("{name}S{}", if unit.is_zombie() { "Z" } else { "" });
        let seen: Vec<Tile> = path.iter().copied().filter(|&tile| self.sees_unit(player, &unit, tile)).collect();
        if !seen.is_empty() {
            self.look_at(&seen);
        }
        // Whoever attacks shouts first (`0x5546C`), so the attacked hear it even if they see nobody.
        if self.scene.occupancy[at(to)] != 0 {
            let cry = format!("VOC{form}.RAW");
            let ticks = self.length(&cry);
            self.sounds.push(cry);
            self.shoot(Vec::new(), ticks);
        }
        self.lift(from);
        if let Some(&Some(tread)) = TREAD.get(form as usize) {
            self.noisy = vec![(STEPS[form as usize], format!("CHR{tread}0.RAW"))];
        }
        match form {
            5 | 9 | 13 => self.leap(player, slot, &stem, from, to),
            12 => self.fly(player, slot, &stem, from, to),
            _ => self.step(player, slot, &stem, &corners(path)),
        }
        self.noisy.clear();
        // A Seer looks about where it stops (`0x1E204`).
        let still = self.scene.occupancy[at(to)] == 0 && self.scene.traps[at(to)] == 0;
        if form == 7 && still && self.sees_unit(player, &unit, to) {
            self.act(&stem, GAZE[player], 20, player, to, (0, 0));
        }
        // Whoever attacks is not there yet.
        if self.scene.occupancy[at(to)] == 0 {
            self.change(|scene| scene.occupancy[at(to)] = (player * 100 + slot + 1) as u16);
        }
    }

    fn arrive(&mut self, player: usize, slot: usize, (x, y): Tile) {
        self.change(|scene| {
            let unit = &mut scene.players[player].units[slot];
            unit.set_x(x);
            unit.set_y(y);
        });
    }

    /// Phantoms, Water Elementals and Wraiths go in one place and come up in another.
    fn leap(&mut self, player: usize, slot: usize, stem: &str, from: Tile, to: Tile) {
        let unit = self.unit(player, slot);
        let (gone, back, ticks) = match unit.char_type() {
            5 => (PHANTOM_OUT, PHANTOM_IN, 20),
            9 => (WATER_OUT, WATER_IN, 20),
            _ => (WRAITH_OUT, WRAITH_IN, 6),
        };
        if self.sees_unit(player, &unit, from) {
            self.look_at(&[from]);
            self.pass(unit.char_type(), stem, gone[player], ticks, player, from, false);
            if unit.char_type() == 5 {
                self.shoot(Vec::new(), 50);
            }
        }
        // Even a Phantom shows itself to whom it attacks.
        let attacks = self.scene.occupancy[at(to)] != 0;
        self.arrive(player, slot, to);
        if self.sees_unit(player, &unit, to) || attacks && self.sees(to) {
            self.look_at(&[to]);
            if attacks && unit.char_type() == 5 {
                // The original plays the wind here, left where this sound belongs (BF-23).
                self.sounds.push("CHR53.RAW".to_string());
            }
            self.pass(unit.char_type(), stem, back[player], ticks, player, to, true);
        }
    }

    /// One of them goes, or comes, and is heard to.
    #[allow(clippy::too_many_arguments)]
    fn pass(&mut self, form: u8, stem: &str, pictures: &[u8], ticks: u32, player: usize, tile: Tile, comes: bool) {
        // Sounds, by how many pictures come before them.
        let sounds: &[(usize, u8)] = match (form, comes) {
            (5, false) => &[(0, 51)],
            (5, true) => &[(0, 50), (0, 52)],
            (9, false) => &[(0, 90)],
            (9, true) => &[(0, 91)],
            _ => &[(0, 130), (10, 132), (pictures.len() - 8, 131)],
        };
        for (i, &picture) in pictures.iter().enumerate() {
            self.sounds.extend(sounds.iter().filter(|sound| sound.0 == i).map(|sound| format!("CHR{}.RAW", sound.1)));
            self.act(stem, &[picture], ticks, player, tile, (0, 0));
        }
    }

    /// One picture on the way between two places, if it is in sight there.
    #[allow(clippy::too_many_arguments)]
    fn between(&mut self, stem: &str, picture: u8, player: usize, unit: &Unit, from: Tile, to: Tile, part: f32, ticks: u32) {
        let mix = |a: i16, b: i16| a as f32 + (b - a) as f32 * part;
        let (x, y) = (mix(from.0, to.0), mix(from.1, to.1));
        let tile = (x.round() as i16, y.round() as i16);
        if !self.sees_unit(player, unit, tile) {
            return;
        }
        self.look_at(&[tile]);
        let mut puppet = self.puppet(stem, picture, player, tile, (0, 0));
        let (x, y) = self.spot(player, x, y);
        (puppet.x, puppet.y, puppet.feet) = (x.round() as i32, y.round() as i32, y.round() as i32);
        self.shoot(vec![puppet], ticks);
        self.make_noise(picture);
    }

    /// Vampires fly straight there, over anything, for all to see.
    fn fly(&mut self, player: usize, slot: usize, stem: &str, from: Tile, to: Tile) {
        let unit = self.unit(player, slot);
        let walk = &WALKS[12];
        let ticks = walk.ticks[0].into();
        let lists = &walk.lists[if player == 1 { DOWN } else { UP }..][..3];
        if self.sees_unit(player, &unit, from) {
            self.act(stem, lists[0], ticks, player, from, (0, 0));
        }
        // Tiles get larger towards the front, but one should not fly faster for it.
        let across = (to.0 - from.0).abs() as i32 * 36 / walk.speed[0];
        let along = (to.1 - from.1).abs() as i32 * 20 / walk.speed[2];
        let count = across.max(along).max(1);
        for i in 0..count {
            let picture = lists[1][i as usize % lists[1].len()];
            self.between(stem, picture, player, &unit, from, to, i as f32 / count as f32, ticks);
        }
        self.arrive(player, slot, to);
        if self.sees_unit(player, &unit, to) {
            self.look_at(&[to]);
            self.act(stem, lists[2], ticks, player, to, (0, 0));
        }
    }

    /// Everybody else goes straight from one corner of the way to the next, and turns there.
    fn step(&mut self, player: usize, slot: usize, stem: &str, path: &[Tile]) {
        let unit = self.unit(player, slot);
        let form = unit.char_type();
        let walk = &WALKS[form as usize];
        let [ticks, aside] = walk.ticks.map(u32::from);
        let home = if player == 1 { 5 } else { 1 };
        let mut facing = home;
        let seer = form == 7;
        if seer && self.sees_unit(player, &unit, path[0]) {
            let rise = if player == 1 { run(0, 12) } else { run(23, 12) };
            self.act(stem, &rise, ticks, player, path[0], (0, 0));
        }
        let steps = path.len() - 1;
        for (i, pair) in path.windows(2).enumerate() {
            let (from, to) = (pair[0], pair[1]);
            let onward = way(from, to);
            let (starts, ends) = (self.sees_unit(player, &unit, from), self.sees_unit(player, &unit, to));
            if starts {
                self.look_at(&[from]);
                self.turn(stem, walk, facing, onward, ticks, player, from);
            }
            facing = onward;
            if starts && ends {
                self.look_at(&[from, to]);
            }
            let (a, b) = (self.spot(player, from.0.into(), from.1.into()), self.spot(player, to.0.into(), to.1.into()));
            let (distance, speed, list) = match onward {
                3 => ((b.0 - a.0).abs(), walk.speed[1], walk.lists[RIGHT_LOOP]),
                7 => ((b.0 - a.0).abs(), walk.speed[0], walk.lists[LEFT_LOOP]),
                5 => ((b.1 - a.1).abs(), walk.speed[3], walk.lists[DOWN + 1]),
                _ => ((b.1 - a.1).abs(), walk.speed[2], walk.lists[UP + 1]),
            };
            let upright = matches!(onward, 1 | 5);
            let first = if onward == 5 { DOWN } else { UP };
            if upright && starts && (!seer || i == 0) {
                // The Seer has done this already, and the Thief mostly does not bother.
                let skip = match form {
                    7 => 6,
                    11 if (from.0 + from.1) % 4 != 0 => 5 + 4 * usize::from(onward == 1) + 5 * usize::from(onward == 5),
                    _ => 0,
                };
                let list = walk.lists[first];
                self.act(stem, &list[skip.min(list.len())..], ticks, player, from, (0, 0));
            }
            let count = (distance / speed as f32).ceil().max(1.0) as usize;
            for n in 0..count {
                let picture = list[n % list.len()];
                let part = n as f32 / count as f32;
                self.between(stem, picture, player, &unit, from, to, part, if upright { ticks } else { aside });
            }
            self.arrive(player, slot, to);
            if upright && self.sees_unit(player, &unit, to) && (!seer || i + 1 == steps) {
                self.act(stem, walk.lists[first + 2], ticks, player, to, (0, 0));
            }
        }
        let end = path[steps];
        if self.sees_unit(player, &unit, end) {
            self.turn(stem, walk, facing, home, ticks, player, end);
            if seer {
                let rest: &[u8] = if player == 1 { &[16, 17, 18, 19, 20, 21, 22, 0] } else { &[39, 40, 28, 41, 42, 43, 44, 45, 23] };
                self.act(stem, rest, ticks, player, end, (0, 0));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn turn(&mut self, stem: &str, walk: &Walk, from: u8, to: u8, ticks: u32, player: usize, tile: Tile) {
        if let Some(&(_, _, list)) = TURNS.iter().find(|turn| (turn.0, turn.1) == (from, to)) {
            self.act(stem, walk.lists[list], ticks, player, tile, (0, 0));
        }
    }

    // Powers.

    /// A Wizard hits somebody from afar, who freezes, or breaks to pieces.
    fn freeze(&mut self, event: &Event, slot: usize, target: Tile) {
        let player = event.player;
        let wizard = self.unit(player, slot);
        let from = place(&wizard);
        let foe = 1 - player;
        let Some(hit) = self.scene.players[foe].units.iter().position(|u| alive(u) && place(u) == target) else {
            return;
        };
        let victim = self.unit(foe, hit);
        let stem = if wizard.is_zombie() { "WIZSZ" } else { "WIZS" };
        let (dx, dy) = (target.0 - from.0, target.1 - from.1);
        let way = match (dx.abs() >= dy.abs(), dx > 0, dy > 0) {
            (true, true, _) => 1,
            (true, false, _) => 3,
            (false, _, true) => 2,
            (false, _, false) => 0,
        };
        let [cast, throw, rest] = WIZARD[player][way];
        let watched = self.sees_unit(player, &wizard, from);
        self.look_at(&[target, from][..1 + usize::from(watched)]);
        if watched {
            self.sounds.push(special(0, 1));
            self.shoot(Vec::new(), 100);
            self.lift(from);
        }
        self.sounds.push(special(0, 0));
        if watched {
            self.act(stem, cast, 6, player, from, (0, 0));
        }

        // The bolt covers 15 pixels a picture.
        let hand = [(0.0, -72.0), (50.0, -50.0), (0.0, 0.0), (-50.0, -50.0)][way];
        let start = self.spot(player, from.0.into(), from.1.into());
        let start = (start.0 + hand.0, start.1 + hand.1);
        let end = self.spot(foe, target.0.into(), target.1.into());
        let end = (end.0, end.1 - 35.0);
        let count = ((end.0 - start.0).abs().max((end.1 - start.1).abs()) / 15.0).ceil().max(1.0);
        let turned = (end.0 - start.0).atan2(start.1 - end.1);
        for i in 0..(count as usize).max(if watched { throw.len() } else { 0 }) {
            let part = (i as f32 / count).min(1.0);
            let tile = (from.0 + (dx as f32 * part).round() as i16, from.1 + (dy as f32 * part).round() as i16);
            let mut puppets = Vec::new();
            if watched {
                let picture = throw.get(i).or(throw.last()).copied().unwrap_or(0);
                puppets.push(self.puppet(stem, picture, player, from, (0, 0)));
            }
            if self.sees(tile) {
                let mut bolt = self.puppet("WIZS", 145, player, tile, (0, 0));
                (bolt.x, bolt.y) = ((start.0 + (end.0 - start.0) * part) as i32, (start.1 + (end.1 - start.1) * part) as i32);
                bolt.turned = turned;
                bolt.shadow = Shadow::Absent;
                puppets.push(bolt);
            }
            if !puppets.is_empty() {
                self.shoot(puppets, 6);
            }
        }
        if watched {
            // It stands while the ice does its work.
            self.change(|scene| scene.occupancy[at(from)] = (player * 100 + slot + 1) as u16);
        }

        if self.sees_unit(foe, &victim, target) {
            self.sounds.push(special(0, 2));
            self.act("WIZS", &run(149, 8), 6, foe, target, (0, -35));
            self.change(|scene| {
                let unit = &mut scene.players[foe].units[hit];
                unit.set_char_type(victim.form() + 30);
                unit.set_frozen_turns(victim.frozen_turns() + 1);
            });
            self.act("WIZS", &run(157, 8), 6, foe, target, (0, -35));
            self.shoot(Vec::new(), 30);
        }
        if watched && !rest.is_empty() {
            self.lift(from);
            self.act(stem, rest, 6, player, from, (0, 0));
            self.change(|scene| scene.occupancy[at(from)] = (player * 100 + slot + 1) as u16);
        }
        let form = victim.form();
        if !alive(&event.after.players[foe].units[hit]) && self.sees_unit(foe, &victim, target) {
            self.lift(target);
            if let Some(name) = portrait_sprite_stem(form) {
                let pictures = run(SHATTER_AT[foe][form as usize], SHATTER[foe][form as usize]);
                let (cracks, pieces) = (CRACKS[form as usize], PIECES[form as usize]);
                self.noisy = vec![(cracks, "ICE1.RAW".to_string()), (pieces, "ICE2.RAW".to_string())];
                self.act(&format!("FD{name}"), &pictures, 6, foe, target, (0, 0));
                self.noisy.clear();
                self.dissolve();
            }
        }
    }

    fn heal(&mut self, player: usize, slot: usize) {
        let templar = self.unit(player, slot);
        let tile = place(&templar);
        if !self.sees_unit(player, &templar, tile) {
            return;
        }
        self.look_at(&[tile]);
        self.sounds.push(special(8, 1));
        self.shoot(Vec::new(), 250);
        self.lift(tile);
        self.sounds.push(special(8, 0));
        self.act(if templar.is_zombie() { "HEASZ" } else { "HEAS" }, HEAL[player], 20, player, tile, (0, 0));
    }

    /// An Illusionist dreams somebody up, or a Conjurer opens a gate for them.
    fn summon(&mut self, player: usize, slot: usize, form: u8, tile: Tile, conjure: bool) {
        let caster = self.unit(player, slot);
        let from = place(&caster);
        let kind = if conjure { 2 } else { 1 };
        if self.sees_unit(player, &caster, from) {
            self.look_at(&[from, tile]);
            self.sounds.push(special(kind, 2));
            self.shoot(Vec::new(), if conjure { 200 } else { 100 });
            self.lift(from);
            self.sounds.push(special(kind, 0));
            let (stem, pictures) = if conjure { ("COJP", CONJURER[player]) } else { ("ILLS", ILLUSIONIST[player]) };
            self.act(stem, pictures, 10, player, from, (0, 0));
            self.change(|scene| scene.occupancy[at(from)] = (player * 100 + slot + 1) as u16);
        }
        let newcomer = Unit { raw: std::array::from_fn(|i| if i < 2 { form } else { 0 }) };
        if !self.sees_unit(player, &newcomer, tile) {
            return;
        }
        self.look_at(&[tile]);
        if !conjure {
            self.dream(player, form, tile, false);
            return;
        }
        let Some(&(_, stem, pictures)) = CALLED.iter().find(|called| called.0 == form) else { return };
        let gate = gate_at(form);
        self.sounds.push(special(2, 0));
        self.act("CGAT", GATE[0], 8, player, tile, gate);
        self.sounds.push(special(2, 1));
        self.act(stem, pictures, 8, player, tile, (0, if form == 14 { -3 } else { -5 }));
        self.sounds.push(special(2, 0));
        for &picture in GATE[1] {
            let gate = self.puppet("CGAT", picture, player, tile, gate);
            let figure = self.puppet("ALLFB", 2 * form, player, tile, (0, 0));
            self.shoot(vec![gate, figure], 8);
        }
        if player == 0 {
            // Not before the gate has fallen silent.
            let rest = self.length("SPEC20.RAW").saturating_sub(8 * GATE[1].len() as u32);
            let figure = self.puppet("ALLFB", 2 * form, player, tile, (0, 0));
            self.shoot(vec![figure], rest);
            self.turn_its_back(form, player, tile);
        }
    }

    /// Whoever comes through the gate looks at us, but the first player's units look away. So they
    /// turn around, as when walking (`0x19BE3`).
    fn turn_its_back(&mut self, form: u8, player: usize, tile: Tile) {
        let Some(name) = portrait_sprite_stem(form) else { return };
        let stem = format!("{name}S");
        let walk = &WALKS[form as usize];
        let ticks = walk.ticks[0].into();
        if let Some(tread) = TREAD[form as usize] {
            self.noisy = vec![(STEPS[form as usize], format!("CHR{tread}0.RAW"))];
        }
        match form {
            5 | 9 | 13 => {
                let (gone, back, ticks) = match form {
                    5 => (PHANTOM_OUT[1], PHANTOM_IN[0], ticks),
                    9 => (WATER_OUT[1], WATER_IN[0], ticks),
                    _ => (WRAITH_OUT[1], WRAITH_IN[0], 6),
                };
                self.pass(form, &stem, gone, ticks, player, tile, false);
                if form == 13 {
                    self.shoot(Vec::new(), 20);
                }
                self.pass(form, &stem, back, ticks, player, tile, true);
            }
            // Up, around and down.
            12 => {
                for list in [DOWN, 17, UP + 2] {
                    self.act(&stem, walk.lists[list], ticks, player, tile, (0, 0));
                }
            }
            _ => self.turn(&stem, walk, 5, 1, ticks, player, tile),
        }
        self.noisy.clear();
    }

    /// A Fire Elemental takes everybody around with it. Whoever is hit in sight is seen to burn,
    /// wherever the fire came from.
    fn nova(&mut self, event: &Event, slot: usize) {
        let player = event.player;
        let caster = self.unit(player, slot);
        let from = place(&caster);
        let watched = self.sees_unit(player, &caster, from);
        if watched {
            self.look_at(&[from]);
            self.sounds.push(special(10, 1));
            self.shoot(Vec::new(), 300);
            self.sounds.push(special(10, 2));
            self.lift(from);
            let (rising, blast) = NOVA[player].split_at(NOVA[player].len() - 4);
            self.act("FIRS", rising, 6, player, from, (0, 0));
            self.sounds.push(special(10, 0));
            // The ground is burnt before the last of the blast.
            self.change(|scene| scene.terrain.clone_from(&event.after.terrain));
            self.shake = 3;
            self.act("FIRS", blast, 6, player, from, (0, 0));
            self.shake = 0;
        } else {
            self.sounds.push(special(10, 0));
        }
        self.lift(from);
        self.change(|scene| scene.terrain.clone_from(&event.after.terrain));
        for dy in -3..=3 {
            for dx in -3..=3 {
                let tile = (from.0 + dx, from.1 + dy);
                if tile == from || !(0..BOARD_DIM as i16).contains(&tile.0) || !(0..BOARD_DIM as i16).contains(&tile.1) {
                    continue;
                }
                self.scorch_tree(event, tile);
                let id = self.scene.occupancy[at(tile)];
                if id == 0 {
                    continue;
                }
                let (owner, slot) = (usize::from(id > 100), (id as usize - 1) % 100);
                let (was, is) = (self.unit(owner, slot), &event.after.players[owner].units[slot]);
                // Illusions go with whoever made them, even out of the fire's reach.
                if was.hp() != is.hp() || !alive(is) {
                    self.burn(owner, &was, !alive(is));
                }
            }
        }
        // Nobody in sight was hit: a blast far away.
        self.sounds.clear();
    }

    fn scorch_tree(&mut self, event: &Event, tile: Tile) {
        let kind = |board: &StrategicBoard| {
            board.neutral_objects.iter().find(|o| (o.0 as i16, o.1 as i16) == tile).map(|o| o.2)
        };
        let (Some(was), Some(is)) = (kind(&event.before), kind(&event.after)) else { return };
        if was == is {
            return;
        }
        let place = self.scene.neutral_objects.iter().position(|o| (o.0 as i16, o.1 as i16) == tile).unwrap();
        self.change(|scene| scene.neutral_objects[place].2 = u8::MAX);
        if self.sees(tile) {
            self.look_at(&[tile]);
            self.sounds.push("FIRET.RAW".to_string());
            let count = HOT_ROCK.get(was as usize - 90).copied().unwrap_or(0);
            self.act(&format!("TR{}B", was - 90), &run(0, count), 4, SCENERY, tile, (0, 0));
        }
        self.change(|scene| scene.neutral_objects[place].2 = is);
    }

    /// Fire around somebody (`0x235D0`).
    fn burn(&mut self, player: usize, unit: &Unit, dies: bool) {
        let tile = place(unit);
        if !self.sees_unit(player, unit, tile) {
            return self.lift_if(dies, tile);
        }
        self.look_at(&[tile]);
        self.sounds.push("FIRET.RAW".to_string());
        self.act("TRFIR", &[0, 1], 15, player, tile, (0, 0));
        if unit.char_type() < 15 {
            self.sounds.push(format!("DGRU{}.RAW", unit.char_type()));
        }
        self.act("TRFIR", &run(2, 7), 15, player, tile, (0, 0));
        self.lift_if(dies, tile);
        let form = unit.form() as usize;
        let Some(stem) = board_sprite_stem(unit.form()).filter(|_| dies) else {
            return self.act("TRFIR", &run(9, 6), 15, player, tile, (0, 0));
        };
        let start = if player == 1 { 0 } else { BURN[1][form] };
        for picture in 9..15 {
            let body = self.puppet(stem, start, player, tile, (0, 0));
            let fire = self.puppet("TRFIR", picture, player, tile, (0, 0));
            self.shoot(vec![body, fire], 15);
        }
        self.act(stem, &[start + 1], 70, player, tile, (0, 0));
        self.act(stem, &run(start + 2, BURN[player][form].saturating_sub(2)), 20, player, tile, (0, 0));
        self.dissolve();
    }

    fn lift_if(&mut self, dies: bool, tile: Tile) {
        if dies {
            self.lift(tile);
        }
    }

    /// A Demon's scream shakes the ground, under its victims too.
    fn scream(&mut self, event: &Event, slot: usize) {
        let player = event.player;
        let demon = self.unit(player, slot);
        let from = place(&demon);
        let hurt: Vec<Tile> = (event.before.players[1 - player].units.iter())
            .zip(&event.after.players[1 - player].units)
            .filter(|(was, is)| was.hp() != is.hp() && self.sees_unit(1 - player, was, place(was)))
            .map(|(was, _)| place(was))
            .collect();
        if self.sees_unit(player, &demon, from) {
            self.look_at(&[from]);
            self.darken();
            self.lift(from);
            self.sounds.push(special(14, 1));
            let stem = if demon.is_zombie() { "DEMSZ" } else { "DEMS" };
            for (i, &picture) in SCREAM[player].iter().enumerate() {
                if i == 5 {
                    self.sounds.push(special(14, 0));
                }
                self.shake = i as i32 / 4;
                self.act(stem, &[picture], 15, player, from, (0, 0));
            }
            self.change(|scene| scene.occupancy[at(from)] = (player * 100 + slot + 1) as u16);
        } else if hurt.is_empty() {
            return;
        } else {
            self.look_at(&hurt);
            self.darken();
            self.sounds.extend([special(14, 1), special(14, 0)]);
        }
        for i in (0..16).rev() {
            self.shake = i / 4;
            self.shoot(Vec::new(), 3);
        }
        self.shake = 0;
        // Light comes back as fast as the screen can show it (`0x14198`).
        for dark in (0..DARKEST).step_by(4).rev() {
            self.dark = dark;
            self.shoot(Vec::new(), 6);
        }
    }

    /// The whole picture goes darker, two ticks a step (`0x142B8`).
    fn darken(&mut self) {
        for dark in (4..=DARKEST).step_by(4) {
            self.dark = dark;
            self.shoot(Vec::new(), 8);
        }
    }

    fn troll(&mut self, event: &Event, slot: usize) {
        let player = event.player;
        let (was, is) = (self.unit(player, slot), &event.after.players[player].units[slot]);
        let tile = place(&was);
        if !self.sees_unit(player, &was, tile) {
            return;
        }
        let rock = if is.is_rock() { is } else { &was };
        let n = rock.char_type() as usize - 95;
        let mut pictures = run(0, ROCK[player].get(n).copied().unwrap_or(0));
        if was.is_rock() {
            pictures.reverse();
        }
        self.look_at(&[tile]);
        self.lift(tile);
        self.sounds.push(special(6, 0));
        self.act(&format!("TRM{}{}", n + 1, ["B", "F"][player]), &pictures, 8, player, tile, (0, 0));
    }

    /// A Shape Shifter melts into another form (`0x1D2FC`).
    fn morph(&mut self, player: usize, slot: usize, form: u8) {
        let unit = self.unit(player, slot);
        let tile = place(&unit);
        if !self.sees_unit(player, &unit, tile) {
            return;
        }
        self.look_at(&[tile]);
        self.lift(tile);
        for (form, melts) in [(unit.form(), true), (form, false)] {
            let Some(&count) = SHIFT[player].get(form as usize) else { continue };
            let mut pictures = run(0, count);
            if melts {
                pictures.reverse();
            }
            self.sounds.push(special(15, if melts { 0 } else { 1 }));
            self.act(&format!("SS{form:X}{}", ["B", "F"][player]), &pictures, 8, player, tile, (0, 0));
        }
    }

    // Traps.

    /// One picture of the void.
    fn in_the_void(&mut self, puppets: Vec<Puppet>, ticks: u32) {
        self.shoot(puppets, ticks);
        if let Some(shot) = self.shots.back_mut() {
            shot.risen = 200;
        }
    }

    /// The screen goes up, or comes back down (`0x2447C`, `0x24560`). The original does not wait
    /// between the steps, which it takes as fast as it can.
    fn roll(&mut self, away: bool) {
        for i in 0..13 {
            self.shoot(Vec::new(), 2);
            if let Some(shot) = self.shots.back_mut() {
                shot.risen = if away { 16 * i } else { 199 - 16 * i };
            }
        }
    }

    /// Somebody falls into the void, and is taken by what lives there (`0x239F8`).
    fn fall(&mut self, player: usize, was: &Unit) {
        let (figures, void) = (self.sheets.get("ALLFB"), self.sheets.get("TVOID"));
        let figure = figure_of(was, player);
        let puppet = |sheet: &Rc<Sheet>, picture: usize, x: i32, y: i32| Puppet {
            sheet: sheet.clone(),
            picture,
            x,
            y,
            feet: y,
            row: 0,
            turned: 0.0,
            shadow: Shadow::Absent,
        };
        let victim = |y: i32| puppet(&figures, figure, 160, y);
        // The pictures of the void are placed by their left edge.
        let part = |i: usize| {
            let ox = void.get(i).and_then(Option::as_ref).map_or(0, |picture| picture.ox);
            puppet(&void, i, 149 - VOID_X[i] + ox, 160)
        };
        self.roll(true);
        self.sounds.push("VOID1A.RAW".to_string());
        self.in_the_void(Vec::new(), 100);

        let (mut fallen, mut speed) = (0, 0.2f64);
        while fallen < 118 {
            self.in_the_void(vec![victim(60 + fallen)], 3);
            fallen += (speed.sqrt() * 14.0) as i32;
            speed += 0.1;
        }
        self.in_the_void(vec![victim(160)], 3);
        self.in_the_void(vec![victim(157)], 3);
        for i in 0..7 {
            self.in_the_void(vec![part(i), victim(156)], 15);
        }
        for i in [7, 9, 11, 13] {
            self.in_the_void(vec![part(3), part(i), part(i + 1), victim(156)], 15);
        }
        self.in_the_void(vec![part(3), part(15), victim(156), part(16)], 15);
        self.in_the_void(vec![part(3), victim(156), part(17)], 3);
        let form = was.form();
        for i in 18..23 {
            if i == 18 {
                self.sounds.push(format!("GRU{form}{}.RAW", was.x() % 3));
            }
            self.in_the_void(vec![part(i)], 15);
        }
        self.sounds.push(format!("DGRU{form}.RAW"));
        self.in_the_void(vec![part(22)], 30);
        self.sounds.push("SQUISH.RAW".to_string());
        self.in_the_void(vec![part(22)], 180);
        self.lift(place(was));
        self.roll(false);
        self.shoot(Vec::new(), 100);
    }

    /// What a trap does is seen where it does it. So one who is teleported into sight is seen to arrive.
    fn trap(&mut self, event: &Event, slot: usize, trap_byte: u8) {
        let player = event.player;
        let (was, is) = (self.unit(player, slot), &event.after.players[player].units[slot]);
        let (tile, form, dies) = (place(&was), was.form() as usize, !alive(is));
        let Some(name) = portrait_sprite_stem(was.form()) else { return };
        let zombie = if was.is_zombie() { "Z" } else { "" };
        let kind = trap_byte & 0x1F;
        let seen = self.sees_unit(player, &was, tile);
        if seen {
            self.look_at(&[tile]);
        }
        if kind == 22 {
            let stem = format!("T{name}{zombie}");
            let start = if player == 1 { 0 } else { TELEPORT[1][form] };
            let pictures = run(start, TELEPORT[player][form]);
            self.lift(tile);
            if seen {
                self.sounds.push("TELE.RAW".to_string());
                self.act(&stem, &pictures, 11, player, tile, (0, 0));
            }
            let to = place(is);
            self.arrive(player, slot, to);
            if self.sees_unit(player, &was, to) {
                self.sounds.push("TELE.RAW".to_string());
                self.look_at(&[to]);
                let back: Vec<u8> = pictures.into_iter().rev().collect();
                self.act(&stem, &back, 11, player, to, (0, 0));
            }
            return;
        }
        if !seen {
            return;
        }
        match kind {
            16 => self.burn(player, &was, dies),
            17 => self.fall(player, &was),
            18 if was.hp() != is.hp() || was.upkeep_damage() != is.upkeep_damage() => {
                self.sounds.push("POIS.RAW".to_string());
                self.lift(tile);
                let stem = format!("PO{name}");
                self.act(&stem, &run(POISON_AT[player][form], POISON[player][form]), 12, player, tile, (0, 0));
                let (from, count, ticks) = if dies { (SUCCUMB_AT, SUCCUMB, 12) } else { (RECOVER_AT, RECOVER, 14) };
                self.act(&stem, &run(from[player][form], count[player][form]), ticks, player, tile, (0, 0));
            }
            19 if was.is_insane() != is.is_insane() => {
                self.sounds.push("CHOIR2.RAW".to_string());
                self.act("INSAN", &run(0, 20), 7, player, tile, (50, 0));
                self.sounds.push("INS.RAW".to_string());
                self.act("INSAN", &run(20, 19), 7, player, tile, (50, 0));
            }
            20 => {
                self.sounds.push("STONE1.RAW".to_string());
                self.noisy = vec![(RUBBLE[form], "STONE2.RAW".to_string())];
                self.lift(tile);
                let stem = format!("ST{name}{zombie}");
                let mut pictures = run(STONE_AT[player][form], STONE[player][form]);
                self.act(&stem, &pictures, 17, player, tile, (0, 0));
                if dies {
                    pictures = run(CRUMBLE_AT[player][form], CRUMBLE[player][form]);
                } else {
                    pictures.reverse();
                }
                self.act(&stem, &pictures, 17, player, tile, (0, 0));
                self.noisy.clear();
                if dies {
                    self.dissolve();
                }
            }
            21 => {
                self.sounds.push("SLOWT.RAW".to_string());
                self.lift(tile);
                let stem = format!("SL{name}{zombie}");
                self.act(&stem, &run(SLOW_AT[player][form], SLOW[player][form]), 12, player, tile, (0, 0));
                // It is heard twice, one after the other.
                let pictures = SLOW[player][form] as usize;
                let again = (self.length("SLOWT.RAW") as usize).div_ceil(12).min(pictures - 1);
                let at = self.shots.len() - pictures + again;
                self.shots[at].sounds.push("SLOWT.RAW".to_string());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod shadow_tests {
    use super::*;

    #[test]
    fn who_casts_a_shadow() {
        assert_eq!(shadow_of("TROS", 5), Shadow::Feet, "a Troll walking");
        assert_eq!(["TRFIR", "TR1B", "TRM2F", "EXPL"].map(|stem| shadow_of(stem, 0)), [Shadow::Absent; 4]);
        // A Phantom digging, then standing.
        assert_eq!([0, 19, 20, 33, 34, 53, 54].map(|p| shadow_of("PHAS", p) != Shadow::Absent), [false, false, true, true, false, false, true]);
        assert_eq!([shadow_of("DEMSZ", 0), shadow_of("WRAS", 0), shadow_of("ALLFB", 28)], [Shadow::Broad; 3]);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::renderer::{render_strategic_og_7x7, render_void, shake};
    use crate::session::GameSession;
    use crate::sprites::SpriteAtlas;
    use crate::viewport::{Framebuffer, ViewMode};
    use dl_sim::movement::{enter_tile, terrain_class};
    use dl_sim::unit::UNIT_SIZE;
    use std::path::Path;

    fn game_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game")
    }

    /// An open field with one unit each: `(player, form, tile)`. Slots follow the order given.
    pub(crate) fn field(units: &[(usize, u8, Tile)]) -> GameSession {
        let bytes = std::fs::read(game_dir().join("SLOT0.QGM")).unwrap();
        let mut board = StrategicBoard::from_saved_game(&dl_assets::save::SavedGame::parse(&bytes).unwrap()).unwrap();
        let grass = (0..=255u8).find(|&t| terrain_class(t) == 1).unwrap();
        (board.width, board.height) = (100, 100);
        board.terrain.fill(grass);
        board.occupancy.fill(0);
        board.traps.fill(0);
        board.neutral_objects.clear();
        for player in &mut board.players {
            player.units.iter_mut().for_each(|unit| *unit = Unit { raw: [0; UNIT_SIZE] });
        }
        let mut slots = [0; 2];
        for &(player, form, (x, y)) in units {
            let slot = slots[player];
            slots[player] += 1;
            let unit = &mut board.players[player].units[slot];
            (unit.raw[0], unit.raw[1], unit.raw[5], unit.raw[6]) = (form, form, 90, 90);
            unit.set_x(x);
            unit.set_y(y);
            board.occupancy[at((x, y))] = (player * 100 + slot + 1) as u16;
        }
        let mut session = GameSession::from_board(board);
        session.turn_moves.iter_mut().for_each(|moves| moves.fill(20));
        session.events = Some(Vec::new());
        session
    }

    fn shots(session: &mut GameSession, viewer: usize) -> Vec<Shot> {
        let events = std::mem::take(session.events.as_mut().unwrap());
        thread_local!(static SHEETS: std::cell::RefCell<Sheets> = Sheets::new(game_dir()).into());
        let show = SHEETS.with_borrow_mut(|sheets| Show::stage(events, Some(viewer), (37, 37), Geometry::ORIGINAL, sheets));
        let shots: Vec<Shot> = show.into_iter().flat_map(|show| show.events).flatten().collect();
        for puppet in shots.iter().flat_map(|shot| &shot.puppets) {
            assert!(puppet.picture < puppet.sheet.len(), "no picture {}", puppet.picture);
        }
        shots
    }

    fn heard(shots: &[Shot], sound: &str) -> bool {
        shots.iter().any(|shot| shot.sounds.iter().any(|s| s == sound))
    }

    fn walk(session: &mut GameSession, player: usize, slot: usize, (x, y): Tile) {
        session.move_unit_and_sync(player, slot, x, y, None);
    }

    /// Puts pictures of a show on one sheet, to look at. Only if `SHOW_DIR` says where.
    fn look(name: &str, shots: &[Shot]) {
        let Ok(dir) = std::env::var("SHOW_DIR") else { return };
        let atlas = SpriteAtlas::load_from_game_dir(&game_dir()).unwrap();
        let (count, across) = (shots.len().min(20), 5);
        let (w, h) = (320, 200);
        let rows = count.div_ceil(across).max(1);
        let mut sheet = vec![0u8; w * across * h * rows * 3];
        for i in 0..count {
            let shot = &shots[i * shots.len() / count];
            let mut fb = Framebuffer::new(ViewMode::Battle);
            let (cam, puppets) = (shot.cam, &shot.puppets);
            render_strategic_og_7x7(&mut fb, &shot.scene, Some(&atlas), cam.0, cam.1, shot.viewer, None, &[], false, puppets, &[], false);
            shake(&mut fb, shot.shake, 0);
            render_void(&mut fb, &atlas, shot.risen, puppets);
            for (p, pixel) in fb.pixels.iter().enumerate() {
                let (x, y) = (p % w + i % across * w, p / w + i / across * h);
                sheet[(y * w * across + x) * 3..][..3].copy_from_slice(&pixel.to_be_bytes()[1..]);
            }
        }
        let mut out = format!("P6 {} {} 255\n", w * across, h * rows).into_bytes();
        out.extend(sheet);
        std::fs::write(Path::new(&dir).join(format!("{name}.ppm")), out).unwrap();
    }

    #[test]
    fn a_players_foe_sees_some_of_a_computers_turns() {
        let bytes = std::fs::read(game_dir().join("SLOT0.QGM")).unwrap();
        let mut session = GameSession::from_saved_game(&dl_assets::save::SavedGame::parse(&bytes).unwrap()).unwrap();
        session.events = Some(Vec::new());
        let (mut happened, mut seen) = (0, 0);
        for turn in 0..24 {
            let player = turn % 2;
            session.begin_player_turn(player);
            // Nobody fights here: whoever attacks stays where it was.
            let _ = session.run_computer_moves(player);
            for event in std::mem::take(session.events.as_mut().unwrap()) {
                happened += 1;
                session.events = Some(vec![event]);
                seen += usize::from(!shots(&mut session, 1 - player).is_empty());
            }
        }
        assert!(seen > 0 && seen < happened, "{seen} of {happened}");
    }

    #[test]
    fn a_straight_run_is_walked_in_one_go() {
        let path = [(5, 5), (5, 6), (5, 7), (6, 7), (7, 7), (7, 6)];
        assert_eq!(corners(&path), [(5, 5), (5, 7), (7, 7), (7, 6)]);
        assert_eq!(corners(&[(5, 5), (5, 6)]), [(5, 5), (5, 6)]);
    }

    #[test]
    fn everybody_can_be_seen_to_move() {
        for form in 0..15 {
            for player in 0..2 {
                let mut session = field(&[(player, form, (40, 40))]);
                // A Water Elemental keeps to the water, so this one is carried.
                let before = session.board.clone();
                enter_tile(&mut session.board, player, 0, 42, 42);
                let path = vec![(40, 40), (41, 40), (42, 40), (42, 41), (42, 42)];
                let what = Happening::Walk { slot: 0, path };
                let after = session.board.clone();
                session.events = Some(vec![Event { player, what, before, after }]);
                let shots = shots(&mut session, player);
                assert!(shots.len() > 10, "form {form}");
                assert!(shots.iter().all(|shot| shot.ticks > 1));
                look(&format!("walk{form}-{player}"), &shots);
            }
        }
    }

    #[test]
    fn a_move_is_seen_only_where_one_can_see() {
        // Sight reaches six tiles, and the way leads out of it.
        let mut session = field(&[(0, 0, (40, 40)), (1, 3, (44, 40))]);
        walk(&mut session, 1, 0, (52, 40));
        let seen = shots(&mut session, 0);
        assert!(!seen.is_empty() && seen.iter().flat_map(|s| &s.puppets).all(|p| p.row == 40));
        let mut session = field(&[(0, 0, (40, 40)), (1, 3, (44, 40))]);
        walk(&mut session, 1, 0, (52, 40));
        assert!(shots(&mut session, 1).len() > seen.len());

        let mut session = field(&[(0, 0, (40, 40)), (1, 3, (60, 40))]);
        walk(&mut session, 1, 0, (63, 40));
        assert!(shots(&mut session, 0).is_empty());
    }

    #[test]
    fn vampires_are_seen_to_pass_and_wraiths_are_not() {
        let pass = |form: u8| {
            let mut session = field(&[(0, 0, (40, 40)), (1, form, (40, 30))]);
            let before = session.board.clone();
            enter_tile(&mut session.board, 1, 0, 40, 50);
            let what = Happening::Walk { slot: 0, path: vec![(40, 30), (40, 50)] };
            let after = session.board.clone();
            session.events = Some(vec![Event { player: 1, what, before, after }]);
            shots(&mut session, 0)
        };
        assert!(!pass(12).is_empty());
        assert!(pass(13).is_empty() && pass(9).is_empty() && pass(5).is_empty());
    }

    #[test]
    fn phantoms_are_seen_only_by_a_seer() {
        for (watcher, seen) in [(0, false), (7, true)] {
            let mut session = field(&[(0, watcher, (40, 40)), (1, 5, (42, 40))]);
            walk(&mut session, 1, 0, (42, 42));
            assert_eq!(!shots(&mut session, 0).is_empty(), seen);
        }
    }

    /// What the first player sees when somebody far away does something to their Orc. Nothing
    /// reaches further than one can see, so this is for when that changes.
    fn from_afar(form: u8, action: GameAction, hp: u8, name: &str) -> Vec<Shot> {
        let mut session = field(&[(0, 3, (40, 40)), (1, form, (if form == 10 { 43 } else { 50 }, 40))]);
        if form == 10 {
            // Its fire is only looked for close by.
            session.board.players[1].units[0].raw[0] = 5;
        }
        let before = session.board.clone();
        session.board.players[0].units[0].set_hp(hp);
        let after = session.board.clone();
        session.events = Some(vec![Event { player: 1, what: Happening::Action(action), before, after }]);
        let shots = shots(&mut session, 0);
        look(name, &shots);
        shots
    }

    #[test]
    fn what_hits_ones_units_is_noticed_wherever_it_comes_from() {
        let scream = GameAction::DemonScream { slot: 0 };
        let shots = from_afar(14, scream, 80, "far-scream");
        assert!(heard(&shots, "SPEC140.RAW") && shots.iter().any(|shot| shot.shake > 0));
        assert!(shots.iter().all(|shot| shot.shake == 0 || shot.dark == DARKEST) && shots.last().unwrap().dark == 0);
        assert!(from_afar(14, scream, 90, "far-scream").is_empty());
        let shots = from_afar(0, GameAction::WizardFreeze { slot: 0, x: 40, y: 40 }, 80, "far-freeze");
        assert!(heard(&shots, "SPEC02.RAW") && shots.last().unwrap().scene.players[0].units[0].is_frozen());
        let shots = from_afar(10, GameAction::FireNova { slot: 0 }, 40, "far-nova");
        assert!(heard(&shots, "SPEC100.RAW") && heard(&shots, "FIRET.RAW"));
    }

    #[test]
    fn only_the_dead_dissolve() {
        for dies in [false, true] {
            let mut session = field(&[(0, 0, (40, 40))]);
            let before = session.board.clone();
            session.board.players[0].units[0].set_hp(if dies { 0 } else { 5 });
            let after = session.board.clone();
            let what = Happening::Trap { slot: 0, trap_byte: 16 };
            session.events = Some(vec![Event { player: 0, what, before, after }]);
            let shots = shots(&mut session, 0);
            let steps: Vec<u32> = shots.iter().map(|shot| shot.dissolved).filter(|&step| step > 0).collect();
            assert_eq!(steps, if dies { (1..DISSOLVED).collect() } else { Vec::new() });
            assert_eq!(shots.last().unwrap().dissolved > 0, dies);
        }
    }

    #[test]
    fn an_illusion_fades_where_it_is_seen_through() {
        let mut session = field(&[(0, 7, (40, 40)), (1, 3, (45, 40))]);
        session.board.players[1].units[0].raw[0x15] = 1;
        let before = session.board.clone();
        session.board.players[1].units[0].set_hp(0);
        session.board.occupancy[at((45, 40))] = 0;
        let what = Happening::Walk { slot: 0, path: vec![(45, 40), (44, 40), (43, 40)] };
        let after = session.board.clone();
        session.events = Some(vec![Event { player: 1, what, before, after }]);
        let shots = shots(&mut session, 0);
        let last = shots.last().unwrap();
        assert_eq!(last.puppets.len(), 1);
        assert!(heard(&shots, "SPEC11.RAW"));
        assert_eq!(last.scene.players[1].units[0].x(), 43);
    }

    #[test]
    fn a_seer_looks_about_where_it_stops() {
        for player in 0..2 {
            let mut session = field(&[(player, 7, (40, 40)), (1 - player, 3, (60, 60))]);
            walk(&mut session, player, 0, (42, 40));
            let shots = shots(&mut session, player);
            let last: Vec<_> = shots.iter().rev().filter(|shot| !shot.puppets.is_empty()).take(GAZE[player].len()).collect();
            look(&format!("gaze-{player}"), &shots);
            assert_eq!(last.len(), GAZE[player].len());
            assert!(last.iter().all(|shot| shot.puppets.len() == 1));
        }
    }

    #[test]
    fn steps_are_heard_and_so_is_an_attacker() {
        let steps = |form| {
            let mut session = field(&[(0, form, (40, 40))]);
            walk(&mut session, 0, 0, (44, 40));
            shots(&mut session, 0).iter().flat_map(|shot| shot.noises.clone()).collect::<Vec<_>>()
        };
        assert!(steps(3).len() > 2 && steps(3).iter().all(|step| step == "CHR60.RAW"));
        assert!(steps(12).contains(&"CHR120.RAW".to_string()) && steps(7).is_empty());

        // A Phantom comes out of nowhere, but not without a sound.
        let mut session = field(&[(0, 3, (40, 40)), (1, 5, (44, 40))]);
        let before = session.board.clone();
        let what = Happening::Walk { slot: 0, path: vec![(44, 40), (40, 40)] };
        session.events = Some(vec![Event { player: 1, what, after: before.clone(), before }]);
        let shots = shots(&mut session, 0);
        assert!(shots[0].sounds == ["VOC5.RAW"] && shots[0].puppets.is_empty() && shots[0].ticks > 300);
        assert!(heard(&shots, "CHR53.RAW") && !heard(&shots, "EDGE.RAW"));
        assert!(heard(&shots, "CHR50.RAW") && !heard(&shots, "CHR51.RAW"));
    }

    #[test]
    fn whom_the_first_player_calls_turns_around() {
        let called = |player: usize, form: u8| {
            let mut session = field(&[(player, 2, (40, 40))]);
            let action = GameAction::Summon { slot: 0, form, x: 40, y: 41, cost: 10, conjure: true };
            session.perform(player, action, None);
            shots(&mut session, player)
        };
        for form in [5, 6, 9, 10, 12, 13, 14] {
            let (first, second) = (called(0, form), called(1, form));
            // The two Conjurers cast in as many pictures.
            let turn = &first[second.len()..];
            assert!(turn.len() >= 6, "form {form}");
            // The last picture of a Wraith that leaves is empty.
            let is_there = |puppet: &Puppet| puppet.sheet[puppet.picture].is_some() || (form, puppet.picture) == (13, 120);
            assert!(turn.iter().flat_map(|shot| &shot.puppets).all(is_there), "form {form}");
            look(&format!("turn{form}"), turn);
        }
    }

    #[test]
    fn what_cannot_be_paid_for_vanishes() {
        for player in 0..2 {
            for form in [5, 6, 9, 10, 12, 13, 14] {
                let mut session = field(&[(player, 2, (40, 40)), (player, form, (40, 42)), (1 - player, 3, (60, 60))]);
                let creature = &mut session.board.players[player].units[1];
                (creature.raw[0x15], creature.raw[0x07]) = (2, -5i8 as u8);
                creature.set_hp(5);
                session.begin_player_turn(player);
                assert!(session.board.players[player].units[1].is_empty());
                let shots = shots(&mut session, player);
                assert!(heard(&shots, "SPEC20.RAW") && heard(&shots, "SPEC21.RAW"));
                assert!(shots.iter().flat_map(|shot| &shot.puppets).all(|puppet| puppet.sheet.iter().any(Option::is_some)));
                look(&format!("dismiss{form}-{player}"), &shots);
            }
            // Its maker cannot keep it.
            let mut session = field(&[(player, 1, (40, 40)), (player, 6, (40, 42))]);
            session.board.players[player].units[0].set_hp(3);
            session.board.players[player].units[1].raw[0x15] = 1;
            let id = (player * 100) as u16;
            session.illusions.append(id + 1, id + 2);
            session.begin_player_turn(player);
            assert!(heard(&shots(&mut session, player), "SPEC11.RAW"));
            assert!(session.illusions.entries.is_empty());
        }
    }

    #[test]
    fn a_rock_does_not_feel_a_nova() {
        let mut session = field(&[(0, 10, (40, 40)), (1, 6, (41, 40))]);
        session.board.players[1].units[0].set_char_type(95);
        let hp = session.board.players[1].units[0].hp();
        session.perform(0, GameAction::FireNova { slot: 0 }, None);
        assert_eq!(session.board.players[1].units[0].hp(), hp);
        assert!(!heard(&shots(&mut session, 0), "FIRET.RAW"));
    }

    #[test]
    fn one_who_falls_into_the_void_is_gone_when_the_board_is_back() {
        for (player, form) in [(0, 0), (1, 14)] {
            let mut session = field(&[(player, form, (40, 40))]);
            let before = session.board.clone();
            session.board.players[player].units[0].set_hp(0);
            let after = session.board.clone();
            let what = Happening::Trap { slot: 0, trap_byte: 17 };
            session.events = Some(vec![Event { player, what, before, after }]);
            let shots = shots(&mut session, player);
            let sounds: Vec<&String> = shots.iter().flat_map(|shot| &shot.sounds).collect();
            let gru = format!("GRU{form}1.RAW");
            assert_eq!(sounds, ["VOID1A.RAW", &gru, &format!("DGRU{form}.RAW"), "SQUISH.RAW"]);
            let (first, last) = (&shots[0], shots.last().unwrap());
            assert!(first.scene.occupancy[at((40, 40))] != 0 && last.scene.occupancy[at((40, 40))] == 0);
            assert!(first.risen == 0 && last.risen == 0);
            look(&format!("void{form}"), &shots);
            let inside: Vec<Shot> = shots.into_iter().filter(|shot| shot.risen == 200).skip(12).collect();
            look(&format!("void{form}-inside"), &inside);
        }
    }

    #[test]
    fn an_opened_lock_plays_its_last_notes_and_the_trap_blows_up() {
        let mut session = field(&[(0, 11, (40, 40))]);
        let before = session.board.clone();
        let what = Happening::Action(GameAction::DisarmResult { slot: 0, x: 41, y: 40, success: true });
        let event = Event { player: 0, what, after: before.clone(), before };
        session.events = None;
        let mut show = Show::stage(vec![event], Some(0), (37, 37), Geometry::ORIGINAL, &mut Sheets::new(game_dir())).unwrap();
        show.ring(&[3, 0, 5, 4]);
        assert_eq!(show.due() - show.since, Duration::from_secs(1));
        show.speed = 200;
        assert_eq!(show.due() - show.since, Duration::from_millis(500));
        let shots: Vec<Shot> = show.events.into_iter().flatten().collect();
        let notes: Vec<&str> = shots[..5].iter().map(|shot| shot.sounds[0].as_str()).collect();
        assert_eq!(notes, ["SPELL3.RAW", "SPELL0.RAW", "SPELL5.RAW", "SPELL4.RAW", "SPEC02.RAW"]);
        look("disarm", &shots);
    }

    #[test]
    fn every_sound_of_the_board_exists() {
        let steps = TREAD.iter().flatten().map(|n| format!("CHR{n}0.RAW"));
        let each = (0..15).flat_map(|n| [format!("VOC{n}.RAW"), format!("DGRU{n}.RAW")]);
        let leaps = [50, 51, 52, 53, 90, 91, 130, 131, 132].map(|n| format!("CHR{n}.RAW"));
        let rest = ["ICE1", "ICE2", "STONE1", "STONE2", "VOID1A", "SQUISH", "POIS", "SLOWT", "TELE", "FIRET"];
        for name in steps.chain(each).chain(leaps).chain(rest.map(|name| format!("{name}.RAW"))) {
            assert!(game_dir().join(&name).exists(), "{name}");
        }
    }

    #[test]
    fn a_nova_is_seen_on_whom_it_burns() {
        let mut session = field(&[(1, 10, (40, 40)), (0, 3, (42, 40)), (0, 0, (43, 41)), (1, 4, (39, 39))]);
        session.board.players[0].units[0].set_hp(5);
        session.board.neutral_objects.push((41, 38, 92));
        session.perform(1, GameAction::FireNova { slot: 0 }, None);
        let shots = shots(&mut session, 0);
        assert!(heard(&shots, "SPEC100.RAW") && heard(&shots, "FIRET.RAW"));
        look("nova", &shots);
    }

    #[test]
    fn a_victim_is_seen_to_freeze_or_break() {
        let mut session = field(&[(0, 3, (40, 40)), (1, 0, (46, 40))]);
        session.perform(1, GameAction::WizardFreeze { slot: 0, x: 40, y: 40 }, None);
        let seen = shots(&mut session, 0);
        assert!(heard(&seen, "SPEC02.RAW"));
        assert!(seen.last().unwrap().scene.players[0].units[0].is_frozen());
        look("frozen", &seen);
        let mut session = field(&[(0, 3, (40, 40)), (1, 0, (44, 41))]);
        session.board.players[0].units[0].set_hp(1);
        session.perform(1, GameAction::WizardFreeze { slot: 0, x: 40, y: 40 }, None);
        look("shattered", &shots(&mut session, 1));
    }

    #[test]
    fn traps_out_of_sight_are_not_seen_unless_they_lead_into_it() {
        for (to, seen) in [((41, 41), true), ((70, 70), false)] {
            let mut session = field(&[(0, 0, (40, 40)), (1, 3, (60, 60))]);
            let before = session.board.clone();
            enter_tile(&mut session.board, 1, 0, to.0, to.1);
            let after = session.board.clone();
            let what = Happening::Trap { slot: 0, trap_byte: 22 };
            session.events = Some(vec![Event { player: 1, what, before, after }]);
            let shots = shots(&mut session, 0);
            assert_eq!(!shots.is_empty(), seen);
            assert_eq!(heard(&shots, "TELE.RAW"), seen);
        }
    }

    #[test]
    fn every_trap_and_power_has_its_pictures() {
        for form in 0..15 {
            for player in 0..2 {
                for (kind, dies) in (16..=22).flat_map(|kind| [(kind, false), (kind, true)]) {
                    // Some are above poison and madness.
                    if matches!(kind, 18 | 19) && matches!(form, 5 | 9 | 10 | 12 | 13) {
                        continue;
                    }
                    for zombie in [0, 1] {
                        // Only those a Templar can raise come as zombies.
                        if zombie == 1 && ZOMBIES[form as usize] == 0 {
                            continue;
                        }
                        let mut session = field(&[(player, form, (40, 40))]);
                        session.board.players[player].units[0].raw[0x14] = zombie;
                        let before = session.board.clone();
                        let unit = &mut session.board.players[player].units[0];
                        unit.set_hp(if dies { 0 } else { 80 });
                        unit.set_is_insane(true);
                        let after = session.board.clone();
                        let what = Happening::Trap { slot: 0, trap_byte: kind };
                        session.events = Some(vec![Event { player, what, before, after }]);
                        let shots = shots(&mut session, player);
                        assert!(!shots.is_empty(), "{kind} on {form}");
                        for puppet in shots.iter().flat_map(|shot| &shot.puppets) {
                            assert!(puppet.sheet.iter().any(Option::is_some));
                        }
                        if form == 3 && zombie == 0 {
                            look(&format!("trap{kind}-{player}-{dies}"), &shots);
                        }
                    }
                }
            }
        }
        let acts = |units: &[(usize, u8, Tile)], action: GameAction, name: &str| {
            let mut session = field(units);
            session.perform(units[0].0, action, None);
            let shots = shots(&mut session, units[0].0);
            assert!(shots.iter().any(|s| !s.puppets.is_empty()), "{name}");
            look(name, &shots);
        };
        for player in 0..2 {
            let me = |form: u8| [(player, form, (40, 40)), (player, 3, (41, 40))];
            for form in [5, 6, 9, 10, 12, 13, 14] {
                let action = GameAction::Summon { slot: 0, form, x: 40, y: 41, cost: 10, conjure: true };
                acts(&me(2), action, &format!("conjure{form}-{player}"));
            }
            for form in 0..15 {
                let action = GameAction::Summon { slot: 0, form, x: 40, y: 41, cost: 10, conjure: false };
                acts(&me(1), action, &format!("illusion{form}-{player}"));
                if form != 3 {
                    let mut session = field(&me(15));
                    session.board.players[player].units[0].raw[0] = 3;
                    session.perform(player, GameAction::Morph { slot: 0, form }, None);
                    look(&format!("morph{form}-{player}"), &shots(&mut session, player));
                }
            }
            acts(&me(6), GameAction::TrollToggle { slot: 0 }, &format!("troll-{player}"));
            acts(&me(14), GameAction::DemonScream { slot: 0 }, &format!("demon-{player}"));
            acts(&me(10), GameAction::FireNova { slot: 0 }, &format!("fire-{player}"));
        }
    }
}
