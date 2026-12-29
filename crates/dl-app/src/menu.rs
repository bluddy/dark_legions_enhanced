//! OG Intro (`intro_show` `0x13A34`) and Main Menu (`main_loop_0` `0x13090`, `game_init` `0x12FB8`).

use std::path::Path;
use std::time::{Duration, Instant};

use dl_assets::col::Palette;
use dl_assets::decompress::expand_data;
use dl_assets::flc::FlcDecoder;
use dl_assets::frames::FrameTable;
use dl_assets::gif::GifImage;

use crate::font::{blit_sup1, draw_og_text, draw_text};
use crate::shop::copy;
use crate::viewport::{Framebuffer, BATTLE_HEIGHT, BATTLE_WIDTH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OgMenuAction {
    Start,
    Load,
    Link,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkAction {
    Host,
    Join,
    EditAddress,
    EditPort,
    Back,
}

/// The link screen, ours but on the original's picture and in its places (`0x3F5EC`).
pub fn hit_test_link_screen(x: i32, y: i32) -> Option<LinkAction> {
    if (24..=148).contains(&x) && (28..=44).contains(&y) {
        Some(LinkAction::Host)
    } else if (171..=296).contains(&x) && (28..=44).contains(&y) {
        Some(LinkAction::Join)
    } else if (21..=151).contains(&x) && (134..=142).contains(&y) {
        Some(LinkAction::EditAddress)
    } else if (168..=297).contains(&x) && (134..=142).contains(&y) {
        Some(LinkAction::EditPort)
    } else if (150..=170).contains(&x) && (178..=194).contains(&y) {
        Some(LinkAction::Back)
    } else {
        None
    }
}

/// Maps a `320x200` OG screen coordinate to the 4 `main_loop_0` (`0x13090`) menu buttons:
/// `x in [0x86, 0xB8]` (`134..=184`), `y` in `[26..=36]`, `[45..=55]`, `[65..=75]`, `[85..=95]`.
pub fn hit_test_og_menu(x: i32, y: i32) -> Option<OgMenuAction> {
    if !(0x86..=0xB8).contains(&x) {
        return None;
    }
    if (0x1A..=0x24).contains(&y) {
        Some(OgMenuAction::Start)
    } else if (0x2D..=0x37).contains(&y) {
        Some(OgMenuAction::Load)
    } else if (0x41..=0x4B).contains(&y) {
        Some(OgMenuAction::Link)
    } else if (0x55..=0x5F).contains(&y) {
        Some(OgMenuAction::Quit)
    } else {
        None
    }
}

/// Converts window pixel coordinates to OG `320x200` coordinates.
pub fn window_to_og_coords(px: f64, py: f64, win_w: u32, win_h: u32) -> (i32, i32) {
    if win_w == 0 || win_h == 0 {
        return (0, 0);
    }
    let ox = ((px / win_w as f64) * BATTLE_WIDTH as f64).floor() as i32;
    let oy = ((py / win_h as f64) * BATTLE_HEIGHT as f64).floor() as i32;
    (ox, oy)
}

pub fn blit_indexed_rgb8(
    fb: &mut Framebuffer,
    pixels: &[u8],
    palette: &[[u8; 3]; 256],
    w: usize,
    h: usize,
) {
    let cw = w.min(fb.width);
    let ch = h.min(fb.height);
    for y in 0..ch {
        let src_row = y * w;
        let dst_row = y * fb.width;
        for x in 0..cw {
            let idx = pixels[src_row + x] as usize;
            let [r, g, b] = palette[idx];
            fb.pixels[dst_row + x] = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
        }
    }
}

fn blit_indexed_transparent_rgb8(
    fb: &mut Framebuffer,
    pixels: &[u8],
    palette: &[[u8; 3]; 256],
    dx: i32,
    dy: i32,
    w: usize,
    h: usize,
) {
    for sy in 0..h {
        let ty = dy + sy as i32;
        if ty < 0 || ty >= fb.height as i32 {
            continue;
        }
        for sx in 0..w {
            let tx = dx + sx as i32;
            if tx < 0 || tx >= fb.width as i32 {
                continue;
            }
            let Some(&idx) = pixels.get(sy * w + sx) else {
                continue;
            };
            if idx == 0 {
                continue;
            }
            let [r, g, b] = palette[idx as usize];
            fb.pixels[(ty as usize) * fb.width + (tx as usize)] =
                ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IntroPhase {
    IntfincFlc,
    SsiGif,
    DlIntroFlc,
    DoorsFlc,
    Done,
}

fn film_sound(film: IntroPhase, picture: u16) -> Option<&'static str> {
    Some(match (film, picture) {
        (IntroPhase::IntfincFlc, 0 | 310) => "SK3.RAW",
        (IntroPhase::IntfincFlc, 75) => "SK1.RAW",
        (IntroPhase::IntfincFlc, 180) => "EDGE.RAW",
        (IntroPhase::IntfincFlc, 265) => "SPEC21.RAW",
        (IntroPhase::DlIntroFlc, 15 | 28 | 42 | 55 | 56 | 61 | 69 | 76 | 83 | 90 | 97 | 182 | 256) => "LETTERS.RAW",
        (IntroPhase::DlIntroFlc, TITLE) => "CHOIR2.RAW",
        (IntroPhase::DlIntroFlc, 334) => "WALLS.RAW",
        (IntroPhase::DlIntroFlc, 359) => "SPEC140.RAW",
        (IntroPhase::DoorsFlc, 1) => "DOORS.RAW",
        _ => return None,
    })
}

/// The picture of `DL_INTRO.FLC` that stays for a while. The film then goes twice as fast.
const TITLE: u16 = 104;

/// How long a picture stays, in milliseconds. The original goes by its own clock, not by what the
/// films say.
fn film_wait(film: IntroPhase, picture: u16) -> u64 {
    match (film, picture) {
        (IntroPhase::DlIntroFlc, TITLE) => 4500,
        (IntroPhase::DlIntroFlc, TITLE..) => 20,
        _ => 40,
    }
}

/// Plays `INTFINC.FLC` -> `SSI.GIF` (`SSI.COL`) -> `DL_INTRO.FLC` -> `DOORS03.FLC`.
pub struct IntroPlayer {
    intfinc_bytes: Option<Vec<u8>>,
    dl_intro_bytes: Option<Vec<u8>>,
    doors_bytes: Option<Vec<u8>>,
    ssi_gif: Option<GifImage>,
    ssi_pal: Option<[[u8; 3]; 256]>,
    phase: IntroPhase,
    flc_pos: usize,
    pos_frame: u16,
    flc_total_frames: u16,
    current_pixels: Vec<u8>,
    current_palette: [[u8; 3]; 256],
    last_tick: Instant,
    phase_started: Instant,
}

impl IntroPlayer {
    pub fn load(game_dir: &Path) -> Self {
        let intfinc_bytes = std::fs::read(game_dir.join("INTFINC.FLC")).ok();
        let dl_intro_bytes = std::fs::read(game_dir.join("DL_INTRO.FLC")).ok();
        let doors_bytes = std::fs::read(game_dir.join("DOORS03.FLC")).ok();
        let ssi_gif = std::fs::read(game_dir.join("SSI.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let ssi_pal = std::fs::read(game_dir.join("SSI.COL"))
            .ok()
            .and_then(|b| Palette::parse(&b).ok())
            .map(|p| p.rgb8);

        let now = Instant::now();
        let mut player = Self {
            intfinc_bytes,
            dl_intro_bytes,
            doors_bytes,
            ssi_gif,
            ssi_pal,
            phase: IntroPhase::IntfincFlc,
            flc_pos: 0,
            pos_frame: 0,
            flc_total_frames: 0,
            current_pixels: vec![0u8; BATTLE_WIDTH * BATTLE_HEIGHT],
            current_palette: [[0u8; 3]; 256],
            last_tick: now,
            phase_started: now,
        };
        player.advance_phase_if_missing();
        player.init_current_flc();
        player.step_next_flc_frame();
        player
    }

    pub fn is_done(&self) -> bool {
        self.phase == IntroPhase::Done
    }

    /// What is heard with the picture now shown (`0x4BFCC`).
    pub fn sound(&self) -> Option<&'static str> {
        film_sound(self.phase, self.pos_frame.checked_sub(1)?)
    }

    pub fn skip(&mut self) {
        self.phase = IntroPhase::Done;
    }

    pub fn tick(&mut self) -> bool {
        if self.phase == IntroPhase::Done {
            return false;
        }
        let now = Instant::now();
        match self.phase {
            IntroPhase::SsiGif => {
                if now.duration_since(self.phase_started) >= Duration::from_millis(4000) {
                    self.phase = IntroPhase::DlIntroFlc;
                    self.phase_started = now;
                    self.advance_phase_if_missing();
                    self.init_current_flc();
                    self.step_next_flc_frame();
                    return true;
                }
                false
            }
            IntroPhase::IntfincFlc | IntroPhase::DlIntroFlc | IntroPhase::DoorsFlc => {
                if now.duration_since(self.last_tick)
                    < Duration::from_millis(film_wait(self.phase, self.pos_frame.saturating_sub(1)))
                {
                    return false;
                }
                self.last_tick = now;
                if !self.step_next_flc_frame() {
                    self.phase = match self.phase {
                        IntroPhase::IntfincFlc => IntroPhase::SsiGif,
                        IntroPhase::DlIntroFlc => IntroPhase::Done,
                        IntroPhase::DoorsFlc => IntroPhase::Done,
                        other => other,
                    };
                    self.phase_started = now;
                    self.advance_phase_if_missing();
                    if matches!(
                        self.phase,
                        IntroPhase::DlIntroFlc | IntroPhase::DoorsFlc
                    ) {
                        self.init_current_flc();
                        self.step_next_flc_frame();
                    }
                }
                true
            }
            IntroPhase::Done => false,
        }
    }

    pub fn render(&self, fb: &mut Framebuffer) {
        match self.phase {
            IntroPhase::SsiGif => {
                if let Some(gif) = &self.ssi_gif {
                    let pal = self.ssi_pal.as_ref().unwrap_or(&gif.palette);
                    blit_indexed_rgb8(
                        fb,
                        &gif.pixels,
                        pal,
                        gif.width as usize,
                        gif.height as usize,
                    );
                }
            }
            IntroPhase::IntfincFlc | IntroPhase::DlIntroFlc | IntroPhase::DoorsFlc => {
                blit_indexed_rgb8(
                    fb,
                    &self.current_pixels,
                    &self.current_palette,
                    BATTLE_WIDTH,
                    BATTLE_HEIGHT,
                );
            }
            IntroPhase::Done => fb.clear(0),
        }
    }

    fn advance_phase_if_missing(&mut self) {
        loop {
            match self.phase {
                IntroPhase::IntfincFlc if self.intfinc_bytes.is_none() => {
                    self.phase = IntroPhase::SsiGif;
                }
                IntroPhase::SsiGif if self.ssi_gif.is_none() => {
                    self.phase = IntroPhase::DlIntroFlc;
                }
                IntroPhase::DlIntroFlc if self.dl_intro_bytes.is_none() => {
                    self.phase = IntroPhase::DoorsFlc;
                }
                IntroPhase::DoorsFlc if self.doors_bytes.is_none() => {
                    self.phase = IntroPhase::Done;
                }
                _ => break,
            }
        }
    }

    fn current_flc_bytes(&self) -> Option<&[u8]> {
        match self.phase {
            IntroPhase::IntfincFlc => self.intfinc_bytes.as_deref(),
            IntroPhase::DlIntroFlc => self.dl_intro_bytes.as_deref(),
            IntroPhase::DoorsFlc => self.doors_bytes.as_deref(),
            _ => None,
        }
    }

    fn init_current_flc(&mut self) {
        self.pos_frame = 0;
        self.flc_pos = 0;
        self.flc_total_frames = 0;
        self.current_pixels.fill(0);
        let hdr = self
            .current_flc_bytes()
            .and_then(|bytes| FlcDecoder::new(bytes).ok())
            .map(|dec| (dec.header.oframe1, dec.header.frames));
        if let Some((oframe1, frames)) = hdr {
            self.flc_pos = if oframe1 >= 128 { oframe1 as usize } else { 128 };
            self.flc_total_frames = frames;
        }
    }

    fn step_next_flc_frame(&mut self) -> bool {
        let state = {
            let Some(bytes) = self.current_flc_bytes() else {
                return false;
            };
            if self.pos_frame >= self.flc_total_frames {
                return false;
            }
            let Ok(mut dec) = FlcDecoder::from_state(
                bytes,
                self.flc_pos,
                self.pos_frame,
                self.current_pixels.clone(),
                self.current_palette,
            ) else {
                return false;
            };
            match dec.next_frame() {
                Ok(true) => (
                    dec.current_pos(),
                    dec.current_frame_index(),
                    dec.pixels,
                    dec.palette,
                ),
                _ => return false,
            }
        };
        self.flc_pos = state.0;
        self.pos_frame = state.1;
        self.current_pixels = state.2;
        self.current_palette = state.3;
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorState {
    Closed,
    Opening,
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickStartAction {
    QuickStart,
    Setup,
}

/// A button that is in for a moment, before it does what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    Main(OgMenuAction),
    Quick(QuickStartAction),
}

const PRESS: Duration = Duration::from_millis(120);

/// Exact `320x200` hitboxes from `quick_start` (`0x516CC`).
pub fn hit_test_quick_start(x: i32, y: i32) -> Option<QuickStartAction> {
    if (46..=151).contains(&x) && (68..=89).contains(&y) {
        Some(QuickStartAction::QuickStart)
    } else if (175..=279).contains(&x) && (68..=89).contains(&y) {
        Some(QuickStartAction::Setup)
    } else {
        None
    }
}

/// Exact `320x200` hitbox for clicking the closed door on `MAINSCR.GIF` (`main_screen` `0x1394C`).
pub fn hit_test_closed_door(x: i32, y: i32) -> bool {
    (105..=212).contains(&x) && (82..=142).contains(&y)
}

/// OG Main Menu (`main_screen` `0x1394C`, `main_loop_0` `0x13090`, `game_init` `0x12FB8`).
pub struct OgMainMenu {
    opendoor: Option<GifImage>,
    mainscr: Option<GifImage>,
    link_gif: Option<GifImage>,
    quick_gif: Option<GifImage>,
    doors_bytes: Option<Vec<u8>>,
    doors_pos: usize,
    doors_frame: u16,
    doors_total_frames: u16,
    doors_pixels: Vec<u8>,
    doors_palette: [[u8; 3]; 256],
    last_door_tick: Instant,
    pub door_state: DoorState,
    flame_frames: Vec<(u16, u16, i16, i16, Vec<u8>)>,
    /// Has the buttons, let out and pressed.
    linksup: Option<GifImage>,
    pressed: Option<(Pressed, Instant)>,
    flame_idx: usize,
    last_flame_tick: Instant,
    pub show_quick_start: bool,
    pub show_link_screen: bool,
    pub link_host_addr: String,
    pub link_port: String,
    /// Where the other machine can find this one.
    pub link_mine: String,
    pub link_active_field: Option<usize>,
    pub confirm_quit: bool,
    pub status_msg: String,
}

impl OgMainMenu {
    /// Takes what was typed into the box that was clicked, or the address if none was.
    pub fn type_link(&mut self, text: &str, erase: bool) {
        let (field, longest, takes): (&mut String, usize, fn(char) -> bool) = match self.link_active_field {
            Some(1) => (&mut self.link_port, 5, |c| c.is_ascii_digit()),
            _ => (&mut self.link_host_addr, 30, |c| c.is_ascii_alphanumeric() || c == '.' || c == '-'),
        };
        if erase {
            field.pop();
        }
        for c in text.chars().filter(|&c| takes(c)) {
            if field.len() < longest {
                field.push(c);
            }
        }
    }

    pub fn load(game_dir: &Path) -> Self {
        let opendoor = std::fs::read(game_dir.join("OPENDOOR.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let mainscr = std::fs::read(game_dir.join("MAINSCR.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let link_gif = std::fs::read(game_dir.join("LINK.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let quick_gif = std::fs::read(game_dir.join("QUICK.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let linksup = std::fs::read(game_dir.join("LINKSUP.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let doors_bytes = std::fs::read(game_dir.join("DOORS03.FLC")).ok();

        let mut flame_frames = Vec::new();
        if let (Ok(bdt), Ok(bdm)) = (
            std::fs::read(game_dir.join("FLAME.BDT")),
            std::fs::read(game_dir.join("FLAME.BDM")),
        ) {
            if let (Ok(expanded), Ok(table)) = (expand_data(&bdt), FrameTable::parse_bdm(&bdm)) {
                let h1 = table.header1 as i16;
                let h2 = table.header2 as i16;
                for rec in table.records.iter().take(12) {
                    if let Some((w, h, x_off, y_off)) = rec.as_bdm_rect() {
                        if w == 0 || h == 0 {
                            continue;
                        }
                        let start = rec.data_offset as usize;
                        let byte_len = (w as usize) * (h as usize);
                        let end = start.saturating_add(byte_len);
                        if end <= expanded.len() {
                            // `bdm_frame_blit_at` (0x1F08C) called at (159, 93) in `main_loop_0` (0x13090).
                            let dst_x = 159 + x_off - h1;
                            let dst_y = 93 + y_off - h2;
                            flame_frames.push((w, h, dst_x, dst_y, expanded[start..end].to_vec()));
                        }
                    }
                }
            }
        }

        let door_state = if mainscr.is_some() {
            DoorState::Closed
        } else {
            DoorState::Open
        };
        let now = Instant::now();
        Self {
            opendoor,
            mainscr,
            link_gif,
            quick_gif,
            doors_bytes,
            doors_pos: 0,
            doors_frame: 0,
            doors_total_frames: 0,
            doors_pixels: vec![0u8; BATTLE_WIDTH * BATTLE_HEIGHT],
            doors_palette: [[0u8; 3]; 256],
            last_door_tick: now,
            door_state,
            flame_frames,
            linksup,
            pressed: None,
            flame_idx: 0,
            last_flame_tick: now,
            show_quick_start: false,
            show_link_screen: false,
            link_host_addr: "127.0.0.1".to_string(),
            link_port: "7777".to_string(),
            link_mine: String::new(),
            link_active_field: None,
            confirm_quit: false,
            status_msg: String::new(),
        }
    }

    pub fn begin_open_door(&mut self) {
        if self.door_state != DoorState::Closed {
            return;
        }
        if let Some(bytes) = &self.doors_bytes {
            if let Ok(dec) = FlcDecoder::new(bytes) {
                self.doors_total_frames = dec.header.frames;
                self.doors_pos = if dec.header.oframe1 >= 128 {
                    dec.header.oframe1 as usize
                } else {
                    128
                };
                self.doors_frame = 0;
                self.last_door_tick = Instant::now();
                self.door_state = DoorState::Opening;
                let _ = self.step_door_frame();
                return;
            }
        }
        self.door_state = DoorState::Open;
    }

    fn step_door_frame(&mut self) -> bool {
        let state = {
            let Some(bytes) = &self.doors_bytes else {
                return false;
            };
            if self.doors_frame >= self.doors_total_frames {
                return false;
            }
            let Ok(mut dec) = FlcDecoder::from_state(
                bytes,
                self.doors_pos,
                self.doors_frame,
                self.doors_pixels.clone(),
                self.doors_palette,
            ) else {
                return false;
            };
            match dec.next_frame() {
                Ok(true) => (
                    dec.current_pos(),
                    dec.current_frame_index(),
                    dec.pixels,
                    dec.palette,
                ),
                _ => return false,
            }
        };
        self.doors_pos = state.0;
        self.doors_frame = state.1;
        self.doors_pixels = state.2;
        self.doors_palette = state.3;
        true
    }

    pub fn press(&mut self, what: Pressed) {
        self.pressed = Some((what, Instant::now()));
    }

    pub fn is_pressed(&self) -> bool {
        self.pressed.is_some()
    }

    /// What a button does, once it is out again.
    pub fn take_pressed(&mut self, now: Instant) -> Option<Pressed> {
        self.pressed
            .take_if(|(_, since)| now.saturating_duration_since(*since) >= PRESS)
            .map(|(what, _)| what)
    }

    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        if self.door_state == DoorState::Opening {
            if now.duration_since(self.last_door_tick)
                >= Duration::from_millis(40)
            {
                self.last_door_tick = now;
                if !self.step_door_frame() {
                    self.door_state = DoorState::Open;
                }
                return true;
            }
            return false;
        }
        if self.door_state != DoorState::Open || self.flame_frames.is_empty() {
            return false;
        }
        if now.duration_since(self.last_flame_tick) >= Duration::from_millis(90) {
            self.last_flame_tick = now;
            self.flame_idx = (self.flame_idx + 1) % self.flame_frames.len();
            return true;
        }
        false
    }

    pub fn render(&self, fb: &mut Framebuffer) {
        if self.door_state == DoorState::Closed {
            if let Some(img) = &self.mainscr {
                blit_indexed_rgb8(
                    fb,
                    &img.pixels,
                    &img.palette,
                    img.width as usize,
                    img.height as usize,
                );
            } else {
                fb.clear(0x00141822);
            }
            return;
        }
        if self.door_state == DoorState::Opening {
            blit_indexed_rgb8(
                fb,
                &self.doors_pixels,
                &self.doors_palette,
                BATTLE_WIDTH,
                BATTLE_HEIGHT,
            );
            return;
        }

        if self.show_quick_start {
            // `quick_start` (`0x516CC`).
            fb.clear(0);
            if let Some(gif) = &self.quick_gif {
                copy(fb, gif, [0, 0, 288, 81], (20, 40), true);
            }
            for (what, x, label) in
                [(QuickStartAction::QuickStart, 46, "QUICK START"), (QuickStartAction::Setup, 175, "SETUP")]
            {
                if self.pressed.is_some_and(|(it, _)| it == Pressed::Quick(what)) {
                    blit_sup1(fb, [0, 118, 105, 22], (x, 68), false);
                }
                draw_og_text(fb, x + 2 + (101 - 8 * label.len() as i32) / 2, 75, 1, label);
            }
            return;
        }

        if self.show_link_screen {
            if let Some(img) = &self.link_gif {
                blit_indexed_rgb8(
                    fb,
                    &img.pixels,
                    &img.palette,
                    img.width as usize,
                    img.height as usize,
                );
            } else {
                fb.clear(0x00141822);
            }
            // The original's other buttons are for its modem: they are covered with a clean
            // strip of its own background.
            const CLEAN: usize = 108;
            if fb.width == 320 && fb.height == 200 {
                for (top, bottom) in [(52, 108), (153, 177)] {
                    for y in top..bottom {
                        let from = (CLEAN + (y - top) % 10) * 320;
                        fb.pixels.copy_within(from + 14..from + 306, y * 320 + 14);
                    }
                }
            }

            draw_og_text(fb, 88, 2, 2, "LINK OPTIONS");
            draw_og_text(fb, 50, 33, 1, "HOST GAME");
            draw_og_text(fb, 197, 33, 1, "JOIN GAME");
            let mine = format!("YOUR ADDRESS  {}", self.link_mine);
            draw_og_text(fb, 160 - 2 * mine.len() as i32, 70, 0, &mine);

            draw_og_text(fb, 28, 120, 1, "ADDRESS TO JOIN");
            draw_og_text(fb, 210, 120, 1, "PORT");
            for (field, x, text) in [(0, 28, &self.link_host_addr), (1, 175, &self.link_port)] {
                draw_og_text(fb, x, 137, 0, text);
                // A mark where one types.
                if self.link_active_field.unwrap_or(0) == field {
                    fb.fill_rect(x + 4 * text.len() as i32, 141, 3, 1, 0x00FF_D700);
                }
            }
            return;
        }

        let bg = self.opendoor.as_ref().or(self.mainscr.as_ref());
        if let Some(img) = bg {
            blit_indexed_rgb8(
                fb,
                &img.pixels,
                &img.palette,
                img.width as usize,
                img.height as usize,
            );
            if !self.flame_frames.is_empty() {
                let (w, h, x, y, ref px) = self.flame_frames[self.flame_idx];
                blit_indexed_transparent_rgb8(
                    fb,
                    px,
                    &img.palette,
                    x as i32,
                    y as i32,
                    w as usize,
                    h as usize,
                );
            }
        } else {
            fb.clear(0x00141822);
            draw_text(fb, 90, 28, 1, 0x00FFD700, "START");
            draw_text(fb, 90, 47, 1, 0x00FFD700, "LOAD");
            draw_text(fb, 90, 67, 1, 0x00FFD700, "LINK");
            draw_text(fb, 90, 87, 1, 0x00FFD700, "QUIT");
        }

        // QUIT stays in while it is asked about.
        let quits = self.confirm_quit.then_some(Pressed::Main(OgMenuAction::Quit));
        if let (Some(Pressed::Main(what)), Some(gif)) = (self.pressed.map(|(it, _)| it).or(quits), &self.linksup) {
            let from = crate::og_ui::main_menu_button_rect(what as i32, true);
            // `draw_frame_` takes the last column and row too.
            copy(fb, gif, [from.src_x, from.src_y, from.width, from.height], (from.dst_x, from.dst_y), false);
        }
        if self.confirm_quit {
            // The original's own box and buttons (`0x13475`).
            crate::shop::draw_notice(fb, "ARE YOU SURE YOU WANT TO QUIT?", true);
        } else if !self.status_msg.is_empty() {
            fb.fill_rect(12, 178, 296, 16, 0x0010141E);
            draw_text(fb, 18, 182, 1, 0x00FF8080, &self.status_msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::ViewMode;

    #[test]
    fn og_menu_hit_test_matches_disassembly_bounds() {
        assert_eq!(hit_test_og_menu(150, 30), Some(OgMenuAction::Start));
        assert_eq!(hit_test_og_menu(150, 50), Some(OgMenuAction::Load));
        assert_eq!(hit_test_og_menu(150, 70), Some(OgMenuAction::Link));
        assert_eq!(hit_test_og_menu(150, 90), Some(OgMenuAction::Quit));
        assert_eq!(hit_test_og_menu(133, 30), None);
        assert_eq!(hit_test_og_menu(185, 30), None);
        assert_eq!(hit_test_og_menu(150, 40), None);
    }

    #[test]
    fn intro_and_og_menu_load_real_assets() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        if !game_dir.join("OPENDOOR.GIF").exists() {
            return;
        }
        let mut fb = Framebuffer::new(ViewMode::Battle);
        let mut intro = IntroPlayer::load(&game_dir);
        assert!(!intro.is_done());
        intro.render(&mut fb);
        assert!(fb.pixels.iter().any(|&p| p != 0));
        assert!(intro.step_next_flc_frame());
        intro.skip();
        assert!(intro.is_done());

        let menu = OgMainMenu::load(&game_dir);
        assert!(menu.opendoor.is_some());
        assert_eq!(menu.flame_frames.len(), 12);
        assert_eq!(menu.flame_frames[0].0, 94);
        assert_eq!(menu.flame_frames[0].1, 84);
        assert_eq!((menu.flame_frames[0].2, menu.flame_frames[0].3), (113, 57));
        menu.render(&mut fb);
        assert!(fb.pixels.iter().any(|&p| p != 0));

        assert_eq!(hit_test_quick_start(90, 78), Some(QuickStartAction::QuickStart));
        assert_eq!(hit_test_quick_start(220, 78), Some(QuickStartAction::Setup));
        assert!(hit_test_closed_door(150, 110));
        assert!(!hit_test_closed_door(10, 10));
        assert_eq!(hit_test_link_screen(80, 35), Some(LinkAction::Host));
        assert_eq!(hit_test_link_screen(220, 35), Some(LinkAction::Join));
        assert_eq!(hit_test_link_screen(80, 138), Some(LinkAction::EditAddress));
        assert_eq!(hit_test_link_screen(220, 138), Some(LinkAction::EditPort));
        assert_eq!(hit_test_link_screen(160, 185), Some(LinkAction::Back));
    }

    #[test]
    fn a_button_goes_in_before_it_acts() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        crate::font::init_og_font(&game_dir);
        let mut menu = OgMainMenu::load(&game_dir);
        menu.door_state = DoorState::Open;
        let mut fb = Framebuffer::new(ViewMode::Battle);
        menu.render(&mut fb);
        let before = fb.pixels.clone();
        for (what, name) in [
            (Pressed::Main(OgMenuAction::Load), "load"),
            (Pressed::Quick(QuickStartAction::Setup), "setup"),
        ] {
            menu.show_quick_start = matches!(what, Pressed::Quick(_));
            menu.press(what);
            menu.render(&mut fb);
            assert!(fb.pixels != before);
            crate::game_over::keep_picture(&fb, &format!("menu-{name}"));
            assert_eq!(menu.take_pressed(Instant::now()), None);
            assert_eq!(menu.take_pressed(Instant::now() + PRESS), Some(what));
            assert!(!menu.is_pressed());
        }
        (menu.show_quick_start, menu.confirm_quit) = (false, true);
        menu.render(&mut fb);
        crate::game_over::keep_picture(&fb, "menu-quit");
    }
}
