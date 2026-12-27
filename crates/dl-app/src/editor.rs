//! The map editor. The original has none; the maps made here are in its own form, `MAPS/*.MAP`.

use std::path::{Path, PathBuf};

use dl_assets::map::{MapObject, StrategicMap};
use dl_sim::board::StrategicBoard;
use dl_sim::movement::terrain_class;
use dl_sim::placement::is_in_placement_zone;
use dl_sim::tiles::{Ground, Terrain};
use winit::keyboard::KeyCode;

use crate::board_geometry::Geometry;
use crate::font::{draw_og_text, draw_og_text_in, init_og_font};
use crate::renderer::{compose_wide, render_strategic_og_7x7};
use crate::sprites::{DecodedSprite, SpriteAtlas};
use crate::viewport::{Framebuffer, ViewMode};

/// The most trees and rocks a saved game has room for.
const MOST_OBJECTS: usize = 101;
/// Strokes that can be taken back.
const UNDOS: usize = 50;
/// The bar across the top, in the original's pixels.
const BAR: i32 = 36;
const SIZES: [(&str, u32, u32); 5] =
    [("TINY 20X20", 20, 20), ("SMALL 30X30", 30, 30), ("MEDIUM 40X45", 40, 45), ("LARGE 60X60", 60, 60), ("HUGE 100X100", 100, 100)];
/// Where the maps to open are listed: left, top, columns, rows, and the size of a place.
const LIST: (i32, i32, usize, usize, i32, i32) = (8, 72, 4, 10, 78, 11);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brush {
    Ground(Ground),
    Tree,
    Rock,
    Stump,
}

impl Brush {
    const ALL: [Self; 9] = [
        Self::Ground(Ground::Dirt),
        Self::Ground(Ground::Grass),
        Self::Ground(Ground::Burnt),
        Self::Ground(Ground::Rock),
        Self::Ground(Ground::Water),
        Self::Ground(Ground::Void),
        Self::Tree,
        Self::Rock,
        Self::Stump,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Ground(Ground::Dirt) => "DIRT",
            Self::Ground(Ground::Grass) => "GRASS",
            Self::Ground(Ground::Burnt) => "BURNT",
            Self::Ground(Ground::Rock) => "STONY",
            Self::Ground(Ground::Water) => "WATER",
            Self::Ground(Ground::Void) => "VOID",
            Self::Tree => "TREE",
            Self::Rock => "ROCK",
            Self::Stump => "STUMP",
        }
    }

    /// The kinds of object this puts down, as a map numbers them.
    fn kinds(self) -> Option<std::ops::RangeInclusive<u16>> {
        match self {
            Self::Ground(_) => None,
            Self::Tree => Some(1..=5),
            Self::Rock => Some(6..=11),
            Self::Stump => Some(12..=16),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Button {
    Size,
    Undo,
    Save,
    Play,
    Exit,
}

/// Left, top and width of each, ten high.
const BUTTONS: [(Button, [i32; 3]); 5] = [
    (Button::Size, [248, 2, 34]),
    (Button::Undo, [248, 13, 34]),
    (Button::Save, [284, 2, 34]),
    (Button::Play, [284, 13, 34]),
    (Button::Exit, [284, 24, 34]),
];

/// What the program is to do after an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    Stay,
    Leave,
    /// Start a game on this map.
    Play(String),
}

pub struct Editor {
    maps_dir: PathBuf,
    atlas: Option<SpriteAtlas>,
    maps: Vec<String>,
    list_top: usize,
    /// `None` while a map is being chosen.
    terrain: Option<Terrain>,
    objects: Vec<MapObject>,
    /// What is drawn: the terrain and objects as a board.
    board: StrategicBoard,
    /// The file it is saved to, once it has one of its own.
    name: Option<String>,
    brush: Brush,
    /// Cells to a side of what a stroke covers.
    size: usize,
    camera: (i32, i32),
    geo: Geometry,
    /// A button is held: `true` for the one that clears.
    stroke: Option<bool>,
    last_cell: Option<(usize, usize)>,
    hover: (i32, i32),
    undo: Vec<(Terrain, Vec<MapObject>)>,
    unsaved: bool,
    leaving: bool,
    message: String,
}

impl Editor {
    pub fn open(game_dir: &Path) -> Result<Self, String> {
        init_og_font(game_dir);
        let atlas = SpriteAtlas::load_from_game_dir(game_dir).map_err(|e| format!("NO GAME FILES: {e}"))?;
        let maps_dir = game_dir.join("MAPS");
        let terrain = Terrain::new(30, 30);
        let board = board_of(&terrain, &[])?;
        Ok(Self {
            maps: maps_in(&maps_dir),
            maps_dir,
            atlas: Some(atlas),
            list_top: 0,
            terrain: None,
            objects: Vec::new(),
            board,
            name: None,
            brush: Brush::Ground(Ground::Grass),
            size: 1,
            camera: (0, 0),
            geo: Geometry::WIDE,
            stroke: None,
            last_cell: None,
            hover: (0, 0),
            undo: Vec::new(),
            unsaved: false,
            leaving: false,
            message: String::new(),
        })
    }

    fn begin(&mut self, terrain: Terrain, objects: Vec<MapObject>, name: Option<String>) {
        self.camera = ((terrain.width as i32 - self.geo.tiles) / 2, (terrain.height as i32 - self.geo.tiles) / 2);
        self.terrain = Some(terrain);
        self.objects = objects;
        self.name = name;
        self.undo.clear();
        self.unsaved = false;
        self.refresh();
    }

    /// Opens a map. One of the original's is only copied: saving it makes a new one.
    fn load(&mut self, name: &str) {
        let read = std::fs::read(self.maps_dir.join(name))
            .map_err(|e| e.to_string())
            .and_then(|bytes| StrategicMap::parse(&bytes).map_err(|e| e.to_string()));
        match read {
            Ok(map) => {
                let own = name.to_ascii_uppercase().starts_with("CUSTOM").then(|| name.to_string());
                self.message = if own.is_some() { name.to_string() } else { format!("A COPY OF {name}") };
                self.begin(Terrain::from_map(&map), map.objects, own);
            }
            Err(why) => self.message = format!("CANNOT READ {name}: {why}"),
        }
    }

    /// Brings the board that is drawn up to date.
    fn refresh(&mut self) {
        let Some(terrain) = &self.terrain else { return };
        if let Ok(board) = board_of(terrain, &self.objects) {
            self.board = board;
        }
        self.clamp_camera();
    }

    fn clamp_camera(&mut self) {
        let clamp = |at: i32, length: u32| {
            let spare = length as i32 - self.geo.tiles;
            // A map smaller than the view sits in the middle of it.
            at.clamp(spare.min(spare / 2), spare.max(spare / 2))
        };
        self.camera = (clamp(self.camera.0, self.board.width), clamp(self.camera.1, self.board.height));
    }

    pub fn scroll(&mut self, x: i32, y: i32) -> bool {
        if self.terrain.is_none() {
            return false;
        }
        let before = self.camera;
        self.camera = (before.0 + x, before.1 + y);
        self.clamp_camera();
        self.camera != before
    }

    pub fn wheel(&mut self, down: bool) {
        if self.terrain.is_none() {
            let step = LIST.2;
            self.list_top = if down { (self.list_top + step).min(self.maps.len().saturating_sub(1) / step * step) } else { self.list_top.saturating_sub(step) };
            return;
        }
        let before = self.geo.tiles;
        self.geo = self.geo.zoomed(if down { -1 } else { 1 });
        let shift = (before - self.geo.tiles) / 2;
        self.camera = (self.camera.0 + shift, self.camera.1 + shift);
        self.clamp_camera();
    }

    /// The cell under a point of the 320x200 screen.
    fn cell_at(&self, (x, y): (i32, i32)) -> Option<(usize, usize)> {
        if y < BAR {
            return None;
        }
        let (width, height) = self.geo.frame();
        let (dx, dy) = self.geo.tile_at(x * width as i32 / 320, y * height as i32 / 200)?;
        let (cx, cy) = (self.camera.0 + dx, self.camera.1 + dy);
        (cx >= 0 && cy >= 0 && cx < self.board.width as i32 && cy < self.board.height as i32).then_some((cx as usize, cy as usize))
    }

    /// The cells a stroke at `(x, y)` covers.
    fn footprint(&self, (x, y): (usize, usize)) -> impl Iterator<Item = (usize, usize)> {
        let size = if self.brush.kinds().is_some() { 1 } else { self.size };
        let (left, top) = (x.saturating_sub(size / 2), y.saturating_sub(size / 2));
        (left..left + size).flat_map(move |x| (top..top + size).map(move |y| (x, y)))
    }

    fn apply(&mut self, cell: (usize, usize), clearing: bool) {
        let cells: Vec<_> = self.footprint(cell).collect();
        let Some(terrain) = &mut self.terrain else { return };
        for (x, y) in cells {
            if !terrain.can_paint(x, y) {
                continue;
            }
            let here = |o: &MapObject| (o.x, o.y) == (x as i16, y as i16);
            if clearing {
                // What stands there goes first; the ground is cleared where nothing does.
                if self.objects.iter().any(here) {
                    self.objects.retain(|o| !here(o));
                } else {
                    terrain.paint(x, y, Ground::Dirt);
                }
            } else if let Brush::Ground(ground) = self.brush {
                terrain.paint(x, y, ground);
            } else if let Some(kinds) = self.brush.kinds() {
                let taken = self.objects.iter().any(|o| here(o) && kinds.contains(&o.obj_type));
                let ground = terrain_class(terrain.tiles[x * 100 + y]);
                if ground == 3 || ground == 6 {
                    self.message = "NOTHING STANDS ON WATER OR VOID".to_string();
                } else if !taken {
                    self.objects.retain(|o| !here(o));
                    if self.objects.len() >= MOST_OBJECTS {
                        self.message = "NO ROOM FOR MORE TREES AND ROCKS".to_string();
                        continue;
                    }
                    // A kind that goes with the place, so that neighbours differ.
                    let count = kinds.end() - kinds.start() + 1;
                    let obj_type = kinds.start() + ((x * 7 + y * 3) as u16 % count);
                    self.objects.push(MapObject { obj_type, x: x as i16, y: y as i16 });
                }
            }
        }
        // Nothing is left standing in water or over the void.
        self.objects.retain(|o| !matches!(terrain_class(terrain.tiles[o.x as usize * 100 + o.y as usize]), 3 | 6));
        self.unsaved = true;
        self.refresh();
    }

    pub fn press(&mut self, at: (i32, i32), clearing: bool) -> Out {
        self.hover = at;
        if self.terrain.is_none() {
            return if clearing { Out::Stay } else { self.choose(at) };
        }
        let (x, y) = at;
        if y < BAR {
            return if clearing { Out::Stay } else { self.press_bar(x, y) };
        }
        self.leaving = false;
        if let (Some(cell), Some(terrain)) = (self.cell_at(at), &self.terrain) {
            self.undo.push((terrain.clone(), self.objects.clone()));
            if self.undo.len() > UNDOS {
                self.undo.remove(0);
            }
            self.message.clear();
            self.stroke = Some(clearing);
            self.last_cell = Some(cell);
            self.apply(cell, clearing);
        }
        Out::Stay
    }

    pub fn moved(&mut self, at: (i32, i32)) {
        self.hover = at;
        let (Some(clearing), Some(cell)) = (self.stroke, self.cell_at(at)) else { return };
        if self.last_cell != Some(cell) {
            self.last_cell = Some(cell);
            self.apply(cell, clearing);
        }
    }

    pub fn release(&mut self) {
        self.stroke = None;
        self.last_cell = None;
    }

    fn press_bar(&mut self, x: i32, y: i32) -> Out {
        if let Some(&brush) = Brush::ALL.get(((x - 3) / 27) as usize).filter(|_| x >= 3 && (x - 3) % 27 < 26) {
            self.brush = brush;
            self.leaving = false;
            return Out::Stay;
        }
        let hit = |&&(_, [left, top, width]): &&(Button, [i32; 3])| (left..left + width).contains(&x) && (top..top + 10).contains(&y);
        let Some(&(button, _)) = BUTTONS.iter().find(hit) else { return Out::Stay };
        if button != Button::Exit {
            self.leaving = false;
        }
        match button {
            Button::Size => self.size = if self.size >= 5 { 1 } else { self.size + 2 },
            Button::Undo => self.take_back(),
            Button::Save => {
                self.save();
            }
            Button::Play => {
                if let Some(name) = self.save() {
                    return Out::Play(name);
                }
            }
            Button::Exit => return self.leave(),
        }
        Out::Stay
    }

    fn take_back(&mut self) {
        if let Some((terrain, objects)) = self.undo.pop() {
            self.terrain = Some(terrain);
            self.objects = objects;
            self.unsaved = true;
            self.refresh();
        }
    }

    /// Out to the start page, or from it, out of the editor.
    fn leave(&mut self) -> Out {
        if self.terrain.is_none() {
            return Out::Leave;
        }
        if self.unsaved && !self.leaving {
            self.leaving = true;
            self.message = "NOT SAVED. EXIT AGAIN TO LOSE IT".to_string();
            return Out::Stay;
        }
        self.terrain = None;
        self.leaving = false;
        self.message.clear();
        self.maps = maps_in(&self.maps_dir);
        Out::Stay
    }

    pub fn key(&mut self, code: KeyCode) -> Out {
        match code {
            KeyCode::Escape => return self.leave(),
            KeyCode::ArrowLeft => {
                self.scroll(-1, 0);
            }
            KeyCode::ArrowRight => {
                self.scroll(1, 0);
            }
            KeyCode::ArrowUp => {
                self.scroll(0, -1);
            }
            KeyCode::ArrowDown => {
                self.scroll(0, 1);
            }
            KeyCode::KeyZ => self.take_back(),
            _ => {}
        }
        Out::Stay
    }

    fn choose(&mut self, (x, y): (i32, i32)) -> Out {
        if (36..48).contains(&y) {
            if let Some(&(_, width, height)) = SIZES.get((x / 64) as usize) {
                self.message = "A NEW MAP".to_string();
                self.begin(Terrain::new(width as usize, height as usize), Vec::new(), None);
            }
            return Out::Stay;
        }
        let (left, top, columns, rows, width, height) = LIST;
        if x >= left && y >= top {
            let (column, row) = (((x - left) / width) as usize, ((y - top) / height) as usize);
            if column < columns && row < rows {
                if let Some(name) = self.maps.get(self.list_top + row * columns + column).cloned() {
                    self.load(&name);
                }
                return Out::Stay;
            }
        }
        if y >= 188 && x < 60 {
            return Out::Leave;
        }
        Out::Stay
    }

    /// What a game on this map would find wrong with it.
    fn faults(&self) -> Option<&'static str> {
        let (width, height) = (self.board.width as usize, self.board.height as usize);
        let open = |x: usize, y: usize| {
            !matches!(terrain_class(self.board.terrain_at(x, y).unwrap_or(0)), 3 | 6) && !self.board.object_at(x as i16, y as i16)
        };
        let inside = |x: usize, y: usize| (3..width - 3).contains(&x) && (3..height - 3).contains(&y);
        let zone = |player| {
            (3..width - 3).flat_map(move |x| (3..height - 3).map(move |y| (x, y))).filter(move |&(x, y)| is_in_placement_zone(player, y, height, false) && open(x, y))
        };
        if [0, 1].into_iter().any(|player| zone(player).count() < 20) {
            return Some("LITTLE ROOM TO PLACE AN ARMY");
        }
        // Whether one side can walk to the other.
        let mut seen = vec![false; 10_000];
        let mut queue: Vec<(usize, usize)> = zone(0).collect();
        queue.iter().for_each(|&(x, y)| seen[x * 100 + y] = true);
        while let Some((x, y)) = queue.pop() {
            if is_in_placement_zone(1, y, height, false) {
                return None;
            }
            for (x, y) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                if inside(x, y) && open(x, y) && !seen[x * 100 + y] {
                    seen[x * 100 + y] = true;
                    queue.push((x, y));
                }
            }
        }
        Some("THE SIDES CANNOT WALK TO EACH OTHER")
    }

    /// Saves to the map's own file, or to the first number free, and returns its name.
    fn save(&mut self) -> Option<String> {
        let terrain = self.terrain.as_ref()?;
        let name = self.name.clone().or_else(|| (1..100).map(|n| format!("CUSTOM{n:02}.MAP")).find(|n| !self.maps_dir.join(n).exists()))?;
        let map = StrategicMap {
            width: terrain.width as u32,
            height: terrain.height as u32,
            terrain: terrain.tiles.clone(),
            objects: self.objects.clone(),
        };
        match std::fs::write(self.maps_dir.join(&name), map.to_bytes()) {
            Ok(()) => {
                self.unsaved = false;
                self.message = match self.faults() {
                    Some(fault) => format!("SAVED {name}, BUT {fault}"),
                    None => format!("SAVED {name}"),
                };
                self.name = Some(name.clone());
                Some(name)
            }
            Err(why) => {
                self.message = format!("NOT SAVED: {why}");
                None
            }
        }
    }

    /// The whole picture on a screen of the window's size.
    pub fn render_window(&self, width: usize, height: usize) -> Framebuffer {
        let mut whole = Framebuffer::new(ViewMode::Strategic { width, height });
        if self.terrain.is_none() {
            let mut page = Framebuffer::new(ViewMode::Battle);
            self.draw_start(&mut page);
            whole.lay_over(&page);
            return whole;
        }
        let under: Vec<(i16, i16)> = match self.cell_at(self.hover) {
            Some(cell) => self.footprint(cell).map(|(x, y)| (x as i16, y as i16)).collect(),
            None => Vec::new(),
        };
        let (w, h) = self.geo.frame();
        let mut board = if self.geo == Geometry::ORIGINAL {
            Framebuffer::new(ViewMode::Battle)
        } else {
            Framebuffer::new(ViewMode::Strategic { width: w, height: h })
        };
        let atlas = self.atlas.as_ref();
        render_strategic_og_7x7(&mut board, &self.board, atlas, self.camera.0, self.camera.1, 0, None, &under, false, &[], &[], false);
        if self.geo == Geometry::ORIGINAL {
            whole.lay_over(&board);
        } else {
            compose_wide(&mut whole, &board, &self.board, atlas, false, self.camera.0);
        }
        let mut bar = Framebuffer::layer();
        self.draw_bar(&mut bar);
        whole.lay_over(&bar);
        whole
    }

    fn draw_start(&self, fb: &mut Framebuffer) {
        fb.clear(0x0014_1822);
        draw_og_text(fb, 8, 8, 1, "MAP EDITOR");
        draw_og_text(fb, 120, 11, 0, "LEFT PAINTS, RIGHT CLEARS, WHEEL ZOOMS, Z UNDOES");
        draw_og_text(fb, 8, 26, 0, "A NEW MAP");
        for (i, (name, ..)) in SIZES.iter().enumerate() {
            button(fb, 64 * i as i32 + 2, 36, 60, 12, name, false);
        }
        draw_og_text(fb, 8, 60, 0, "OR ONE TO CHANGE: THE ORIGINAL ONES ARE SAVED AS COPIES");
        let (left, top, columns, rows, width, height) = LIST;
        for (i, name) in self.maps.iter().skip(self.list_top).take(columns * rows).enumerate() {
            let (column, row) = ((i % columns) as i32, (i / columns) as i32);
            button(fb, left + column * width, top + row * height, width - 3, height - 1, name.trim_end_matches(".MAP"), false);
        }
        button(fb, 4, 188, 52, 10, "BACK", false);
        draw_og_text(fb, 70, 191, 0, &self.message);
    }

    fn draw_bar(&self, fb: &mut Framebuffer) {
        fb.fill_rect(0, 0, 320, BAR, 0x0014_1822);
        for (i, brush) in Brush::ALL.into_iter().enumerate() {
            let x = 3 + 27 * i as i32;
            self.draw_swatch(fb, brush, x + 1, 2);
            let lit = brush == self.brush;
            if lit {
                fb.stroke_rect(x, 1, 26, 26, 0x00FF_D700);
            }
            let name = brush.name();
            let colour = if lit { 0x00FF_D700 } else { 0x00C0_C8D8 };
            draw_og_text_in(fb, x + 13 - 2 * name.len() as i32, 29, 0, name, colour);
        }
        let size = format!("SIZE {}", self.size);
        for (b, [left, top, width]) in BUTTONS {
            let label = match b {
                Button::Size => size.as_str(),
                Button::Undo => "UNDO",
                Button::Save => "SAVE",
                Button::Play => "PLAY",
                Button::Exit => "EXIT",
            };
            button(fb, left, top, width, 10, label, b == Button::Exit && self.leaving);
        }
        if !self.message.is_empty() {
            let width = 4 * self.message.len() as i32;
            fb.fill_rect(158 - width / 2, 189, width + 4, 9, 0);
            draw_og_text(fb, 160 - width / 2, 191, 0, &self.message);
        }
    }

    /// A 24x24 picture of what a brush puts down.
    fn draw_swatch(&self, fb: &mut Framebuffer, brush: Brush, x: i32, y: i32) {
        let Some(atlas) = &self.atlas else { return };
        let ground = match brush {
            Brush::Ground(ground) => ground,
            _ => Ground::Dirt,
        };
        // A plain tile of the ground, squeezed.
        let tile: usize = match ground {
            Ground::Dirt => 7,
            Ground::Grass => 28,
            Ground::Burnt => 162,
            Ground::Rock => 121,
            Ground::Water => 68,
            Ground::Void => 0,
        };
        if let Some(sheet) = atlas.sktiles.get(tile / 49) {
            let (ox, oy) = ((tile % 49 % 7) * 44, (tile % 49 / 7) * 28);
            for dy in 0..24 {
                for dx in 0..24 {
                    let index = sheet.pixels[(oy + dy) * sheet.width as usize + ox + dx];
                    let [r, g, b] = sheet.palette[index as usize];
                    fb.put_pixel(x as usize + dx, y as usize + dy, u32::from_be_bytes([0, r, g, b]));
                }
            }
        }
        let figure = match brush {
            Brush::Tree => 90,
            Brush::Rock => 98,
            Brush::Stump => 101,
            Brush::Ground(_) => return,
        };
        if let Some(Some(sprite)) = atlas.figures.get(figure) {
            draw_fitted(fb, sprite, atlas, x, y, 24);
        }
    }
}

/// A picture shrunk, if need be, into a square.
fn draw_fitted(fb: &mut Framebuffer, sprite: &DecodedSprite, atlas: &SpriteAtlas, x: i32, y: i32, side: usize) {
    let longest = sprite.width.max(sprite.height).max(side);
    let (w, h) = (sprite.width * side / longest, sprite.height * side / longest);
    for dy in 0..h {
        for dx in 0..w {
            let index = sprite.pixels[dy * longest / side * sprite.width + dx * longest / side];
            if index != 0 {
                let [r, g, b] = atlas.palette.rgb8[index as usize];
                fb.put_pixel(x as usize + (side - w) / 2 + dx, y as usize + (side - h) + dy, u32::from_be_bytes([0, r, g, b]));
            }
        }
    }
}

fn button(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32, label: &str, warning: bool) {
    fb.fill_rect(x, y, w, h, if warning { 0x004A_2A2A } else { 0x0024_2C3D });
    fb.stroke_rect(x, y, w, h, if warning { 0x00D1_6666 } else { 0x004B_6690 });
    draw_og_text(fb, x + (w - 4 * label.len() as i32) / 2, y + (h - 5) / 2, 0, label);
}

/// The `.MAP` files there are.
fn maps_in(dir: &Path) -> Vec<String> {
    let mut maps: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.to_ascii_uppercase().ends_with(".MAP"))
        .collect();
    // One's own come first.
    maps.sort_by_key(|name| (!name.to_ascii_uppercase().starts_with("CUSTOM"), name.clone()));
    maps
}

fn board_of(terrain: &Terrain, objects: &[MapObject]) -> Result<StrategicBoard, String> {
    let map = StrategicMap {
        width: terrain.width as u32,
        height: terrain.height as u32,
        terrain: terrain.tiles.clone(),
        objects: objects.to_vec(),
    };
    StrategicBoard::from_map(&map).map_err(|e| format!("BOARD ERROR: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The point of the screen over a cell.
    fn over(editor: &Editor, (x, y): (usize, usize)) -> (i32, i32) {
        (0..200)
            .flat_map(|py| (0..320).map(move |px| (px, py)))
            .find(|&at| editor.cell_at(at) == Some((x, y)))
            .expect("in view")
    }

    #[test]
    fn what_is_painted_is_saved_and_opened_again() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let dir = std::env::temp_dir().join(format!("dl-editor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut editor = Editor::open(&game_dir).unwrap();
        editor.maps_dir = dir.clone();
        // A tiny new map.
        editor.press((10, 40), false);
        assert_eq!(editor.board.width, 20);
        let water = over(&editor, (8, 9));
        editor.press_bar(3 + 27 * 4, 5);
        editor.press(water, false);
        editor.release();
        editor.press_bar(3 + 27 * 6, 5);
        let tree = over(&editor, (11, 9));
        editor.press(tree, false);
        editor.release();
        // Nothing stands in water.
        editor.press(water, false);
        editor.release();
        assert_eq!(editor.objects.len(), 1);
        assert_eq!(editor.press_bar(290, 4), Out::Stay);
        assert_eq!(editor.name.as_deref(), Some("CUSTOM01.MAP"));
        let tiles = editor.terrain.as_ref().unwrap().tiles.clone();

        let mut again = Editor::open(&game_dir).unwrap();
        again.maps_dir = dir.clone();
        again.load("CUSTOM01.MAP");
        assert_eq!((&again.terrain.as_ref().unwrap().tiles, again.objects.len()), (&tiles, 1));
        assert_eq!(terrain_class(again.board.terrain_at(8, 9).unwrap()), 3);
        // Taking back, and leaving with something unsaved.
        again.press(over(&again, (8, 9)), true);
        again.release();
        assert_eq!(again.key(KeyCode::Escape), Out::Stay);
        assert!(again.terrain.is_some(), "it asks first");
        again.key(KeyCode::KeyZ);
        assert_eq!(again.terrain.as_ref().unwrap().tiles, tiles);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_map_the_sides_cannot_cross_is_told_of() {
        let mut editor = Editor::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game")).unwrap();
        editor.begin(Terrain::new(20, 20), Vec::new(), None);
        assert_eq!(editor.faults(), None);
        for x in 3..17 {
            editor.terrain.as_mut().unwrap().paint(x, 10, Ground::Water);
        }
        editor.refresh();
        assert_eq!(editor.faults(), Some("THE SIDES CANNOT WALK TO EACH OTHER"));
    }
}
