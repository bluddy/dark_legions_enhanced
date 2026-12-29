//! The list of battle grounds, each with a small picture of it (`0x51CD0` to `0x52284`).

use std::path::Path;
use std::time::{Duration, Instant};

use dl_assets::gif::GifImage;
use dl_assets::map::StrategicMap;
use dl_sim::board::{StrategicBoard, BOARD_DIM};

use crate::font::{blit_sup1, draw_og_text};
use crate::shop::{copy, inside};
use crate::viewport::Framebuffer;

/// How many lines there is room for.
const LINES: usize = 20;
/// How long the list rests between two lines while an arrow is held.
const STEP: Duration = Duration::from_millis(20);
/// The arrows, up and down: where one clicks (`0x52284`), and where they are drawn (`0x4D3AC`).
const ARROWS: [([i32; 4], (i32, i32)); 2] = [([3, 82, 29, 105], (3, 79)), ([3, 106, 29, 127], (3, 102))];

pub struct MapList {
    screen: Option<GifImage>,
    tiles: Vec<GifImage>,
    pub top: usize,
    /// What the map shown is like.
    board: Option<StrategicBoard>,
    /// The arrow that is held down, and when the list moves next.
    held: Option<(bool, Instant)>,
}

/// What a click on the list does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapClick {
    Nothing,
    Arrow,
    Map(usize),
    Close,
}

impl MapList {
    pub fn open(game_dir: &Path, maps: &[String], shown: usize) -> Self {
        let gif = |name: &str| std::fs::read(game_dir.join(name)).ok().and_then(|b| GifImage::parse(&b).ok());
        let mut list = Self {
            screen: gif("MAPVIEW.GIF"),
            tiles: (1..=5).filter_map(|i| gif(&format!("SKTILE0{i}.GIF"))).collect(),
            top: (shown + 1).saturating_sub(LINES),
            board: None,
            held: None,
        };
        list.show(game_dir, maps, shown);
        list
    }

    /// Draws the picture of another map.
    pub fn show(&mut self, game_dir: &Path, maps: &[String], shown: usize) {
        self.board = maps
            .get(shown)
            .and_then(|name| std::fs::read(game_dir.join("MAPS").join(name)).ok())
            .and_then(|bytes| StrategicMap::parse(&bytes).ok())
            .and_then(|map| StrategicBoard::from_map(&map).ok());
    }

    pub fn scroll(&mut self, down: bool, count: usize) {
        self.top = if down { (self.top + 1).min(count.saturating_sub(LINES)) } else { self.top.saturating_sub(1) };
    }

    pub fn click(&mut self, x: i32, y: i32, count: usize) -> MapClick {
        if inside(x, y, [34, 33, 120, 172]) {
            let map = self.top + (y as usize - 33) / 7;
            return if map < count { MapClick::Map(map) } else { MapClick::Nothing };
        }
        if let Some(arrow) = ARROWS.iter().position(|arrow| inside(x, y, arrow.0)) {
            self.held = Some((arrow == 1, Instant::now() + STEP));
            self.scroll(arrow == 1, count);
            return MapClick::Arrow;
        }
        if inside(x, y, [113, 178, 133, 196]) {
            return MapClick::Close;
        }
        MapClick::Nothing
    }

    pub fn release(&mut self) {
        self.held = None;
    }

    /// Moves the list while an arrow is held, and returns when it moves next.
    pub fn tick(&mut self, now: Instant, count: usize) -> Option<Duration> {
        let (down, next) = self.held?;
        if now >= next {
            self.scroll(down, count);
            self.held = Some((down, now + STEP));
        }
        Some(STEP)
    }

    pub fn render(&self, fb: &mut Framebuffer, maps: &[String], shown: usize) {
        fb.clear(0);
        self.draw_map(fb);
        if let Some(screen) = &self.screen {
            copy(fb, screen, [0, 0, screen.width as i32, screen.height as i32], (0, 0), false);
        }
        for (line, name) in maps.iter().skip(self.top).take(LINES).enumerate() {
            draw_og_text(fb, 50, 33 + 7 * line as i32, 0, name);
        }
        if let Some(line) = shown.checked_sub(self.top).filter(|&line| line < LINES) {
            blit_sup1(fb, [222, 81, 5, 7], (42, 32 + 7 * line as i32), false);
        }
        if let Some((down, _)) = self.held {
            let arrow = usize::from(down);
            blit_sup1(fb, [[135, 163][arrow], 65, 27, 22], ARROWS[arrow].1, false);
        }
    }

    /// Two by two dots for every tile, taken from its picture, and trees and rocks (`0x51F88`).
    fn draw_map(&self, fb: &mut Framebuffer) {
        let (Some(board), Some(screen)) = (&self.board, &self.screen) else { return };
        let (left, top) = (219 - i32::from(board.width as i16), 100 - i32::from(board.height as i16));
        let rgb = |[r, g, b]: [u8; 3]| u32::from_be_bytes([0, r, g, b]);
        for x in 0..board.width as usize {
            for y in 0..board.height as usize {
                let tile = usize::from(board.terrain[x * BOARD_DIM + y]);
                let Some(sheet) = self.tiles.get((tile / 49).min(4)) else { continue };
                let (sx, sy) = (44 * (tile % 7), 28 * (tile / 7 % 7));
                for (dx, dy, px, py) in [(0, 0, 11, 3), (1, 0, 33, 3), (0, 1, 33, 25), (1, 1, 11, 25)] {
                    let index = sheet.pixels[(sy + py) * sheet.width as usize + sx + px];
                    let (x, y) = (left + 2 * x as i32 + dx, top + 2 * y as i32 + dy);
                    fb.fill_rect(x, y, 1, 1, rgb(sheet.palette[usize::from(index)]));
                }
            }
        }
        for &(x, y, kind) in &board.neutral_objects {
            let dot = screen.palette[if kind >= 0x5F { 43 } else { 120 }];
            fb.fill_rect(left + 2 * i32::from(x), top + 2 * i32::from(y), 2, 2, rgb(dot));
        }
    }
}
