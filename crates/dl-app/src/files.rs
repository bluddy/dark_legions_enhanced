//! The window for saving and loading games and armies (`save_load_dialog` `0x47CB4`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dl_assets::gif::GifImage;
use dl_assets::save::SlotNames;

use crate::font::{blit_sup1, draw_og_text};
use crate::shop::{answer, copy, draw_notice, inside};
use crate::viewport::Framebuffer;

const PRESS: Duration = Duration::from_millis(120);
const SLOTS: usize = 10;
/// The slot that the game writes by itself.
const AUTO_SAVE: usize = 9;
const EMPTY: &str = "EMPTY SLOT";
/// The most letters in a name.
const LETTERS: usize = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    SaveGame,
    LoadGame,
    SaveArmy,
    LoadArmy,
    QuickStart,
}

impl Kind {
    pub fn is_save(self) -> bool {
        matches!(self, Self::SaveGame | Self::SaveArmy)
    }

    /// The file with the names of the slots.
    fn names(self) -> &'static str {
        match self {
            Self::SaveGame | Self::LoadGame => "SAVES.GAM",
            Self::SaveArmy | Self::LoadArmy => "SAVES.ARM",
            Self::QuickStart => "QSTART.GAM",
        }
    }

    fn title(self) -> (i32, &'static str) {
        match self {
            Self::SaveGame => (111, "SAVE GAME"),
            Self::LoadGame => (111, "LOAD GAME"),
            Self::SaveArmy => (111, "SAVE ARMY"),
            Self::LoadArmy => (111, "LOAD ARMY"),
            Self::QuickStart => (100, "QUICK START"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    Nothing,
    /// A button that makes its sound.
    Button,
    /// Something to load.
    Slot(usize),
}

pub struct Files {
    bg: Option<GifImage>,
    kind: Kind,
    names: [String; SLOTS],
    /// Where something is being saved, and the name typed so far.
    naming: Option<(usize, String)>,
    notice: Option<String>,
    leaves: Option<Instant>,
}

fn read_names(game_dir: &Path, kind: Kind) -> SlotNames {
    std::fs::read(game_dir.join(kind.names()))
        .ok()
        .and_then(|bytes| SlotNames::parse(&bytes).ok())
        .unwrap_or_else(|| {
            let mut names: [String; SLOTS] = std::array::from_fn(|_| EMPTY.to_string());
            if kind.names() == "SAVES.GAM" {
                names[AUTO_SAVE] = "RECOVER GAME".to_string();
            }
            SlotNames { names, trailing: Some(0) }
        })
}

fn place(slot: usize) -> (i32, i32) {
    (if slot < 5 { 74 } else { 193 }, 63 + 18 * (slot as i32 % 5))
}

/// The slot at a point (`0x47E30`). Ours reaches a little above and below the line.
fn slot_at(x: i32, y: i32) -> Option<usize> {
    (0..SLOTS).find(|&slot| {
        let (left, top) = place(slot);
        inside(x, y, [left - 17, top - 4, left + 72, top + 8])
    })
}

impl Files {
    pub fn load(game_dir: &Path, kind: Kind) -> Self {
        Self {
            bg: std::fs::read(game_dir.join("LOAD.GIF")).ok().and_then(|b| GifImage::parse(&b).ok()),
            kind,
            names: read_names(game_dir, kind).names,
            naming: None,
            notice: None,
            leaves: None,
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn path(&self, game_dir: &Path, slot: usize) -> PathBuf {
        let ending = match self.kind {
            Kind::SaveGame | Kind::LoadGame => "GAM",
            Kind::SaveArmy | Kind::LoadArmy => "ARM",
            Kind::QuickStart => "QGM",
        };
        game_dir.join(format!("SLOT{slot}.{ending}"))
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.notice = Some(text.into());
    }

    pub fn click(&mut self, x: i32, y: i32, now: Instant) -> Picked {
        if self.leaves.is_some() {
            return Picked::Nothing;
        }
        if self.notice.is_some() {
            if answer(false, x, y).is_none() {
                return Picked::Nothing;
            }
            self.notice = None;
            return Picked::Button;
        }
        // Not while a name is being typed.
        if self.naming.is_some() {
            return Picked::Nothing;
        }
        if inside(x, y, [151, 150, 171, 168]) {
            self.leaves = Some(now);
            return Picked::Button;
        }
        let Some(slot) = slot_at(x, y) else { return Picked::Nothing };
        match self.kind {
            Kind::SaveGame if slot == AUTO_SAVE => self.say("THIS SLOT IS RESERVED FOR AUTO SAVE."),
            // The name alone says so (`0x47F78`).
            Kind::LoadGame if self.names[slot] == EMPTY => self.say("MUST LOAD A VALID GAME!"),
            kind if kind.is_save() => self.naming = Some((slot, String::new())),
            _ => return Picked::Slot(slot),
        }
        Picked::Nothing
    }

    /// Escape, which the original does not have here. Whether the window is to be closed.
    pub fn back(&mut self) -> bool {
        if self.notice.take().is_some() || self.naming.take().is_some() {
            return false;
        }
        true
    }

    /// Whether what is typed belongs to a name.
    pub fn is_typing(&self) -> bool {
        self.naming.is_some()
    }

    /// Whether something is said that has to be answered first.
    pub fn is_telling(&self) -> bool {
        self.notice.is_some()
    }

    /// Types into a name (`0x47AA4`). Enter gives the slot to save to, and the name.
    pub fn type_name(&mut self, text: &str) -> Option<(usize, String)> {
        for c in text.chars().map(|c| c.to_ascii_uppercase()) {
            let (_, name) = self.naming.as_mut()?;
            match c {
                '\r' | '\n' => return self.naming.take(),
                '\u{1b}' => self.naming = None,
                '\u{8}' => {
                    name.pop();
                }
                'A'..='Z' | '0'..='9' | '&' | '-' | '=' | ' ' if name.len() < LETTERS => name.push(c),
                _ => {}
            }
        }
        None
    }

    /// Writes down the name of a slot. Without one it keeps the name that it had.
    pub fn name_slot(&mut self, game_dir: &Path, slot: usize, name: &str) {
        // What is saved never counts as empty (BF-45).
        let what = if self.kind == Kind::SaveArmy { "ARMY" } else { "GAME" };
        let name = match name.trim() {
            "" | EMPTY if self.names[slot] == EMPTY => format!("{what} {}", slot + 1),
            "" | EMPTY => return,
            _ => name.to_string(),
        };
        let mut table = read_names(game_dir, self.kind);
        table.names[slot].clone_from(&name);
        self.names[slot] = name;
        let _ = std::fs::write(game_dir.join(self.kind.names()), table.to_bytes());
    }

    /// Whether the button for leaving has gone in and out.
    pub fn has_left(&self, now: Instant) -> bool {
        self.leaves.is_some_and(|since| now.saturating_duration_since(since) >= PRESS)
    }

    /// How long until there is something new.
    pub fn wait(&self) -> Option<Duration> {
        self.leaves.map(|_| PRESS / 4)
    }

    pub fn render(&self, fb: &mut Framebuffer) {
        fb.clear(0);
        if let Some(gif) = &self.bg {
            copy(fb, gif, [0, 0, 285, 146], (18, 30), true);
        }
        let (x, title) = self.kind.title();
        draw_og_text(fb, x, 37, 2, title);
        for (slot, name) in self.names.iter().enumerate() {
            let (x, y) = place(slot);
            match &self.naming {
                Some((to, typed)) if *to == slot => {
                    draw_og_text(fb, x, y, 0, typed);
                    // Ours: a mark where one types.
                    fb.fill_rect(x + 4 * typed.len() as i32, y + 4, 3, 1, 0x00FF_D700);
                }
                _ => {
                    draw_og_text(fb, x, y, 0, name);
                }
            }
        }
        if self.leaves.is_some() {
            blit_sup1(fb, [135, 28, 21, 19], (151, 150), false);
        }
        if let Some(text) = &self.notice {
            draw_notice(fb, text, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::init_og_font;
    use crate::viewport::ViewMode;

    fn game_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game")
    }

    fn picture(files: &Files, name: &str) {
        init_og_font(&game_dir());
        let mut fb = Framebuffer::new(ViewMode::Battle);
        files.render(&mut fb);
        assert!(fb.pixels.iter().any(|&p| p != 0));
        crate::game_over::keep_picture(&fb, &format!("files-{name}"));
    }

    #[test]
    fn a_game_is_given_a_name() {
        let to = std::env::temp_dir().join(format!("dl-files-{}", std::process::id()));
        std::fs::create_dir_all(&to).unwrap();
        let now = Instant::now();
        let mut files = Files::load(&to, Kind::SaveGame);
        files.bg = Files::load(&game_dir(), Kind::SaveGame).bg;
        assert_eq!(files.click(193, 135, now), Picked::Nothing);
        assert!(files.is_telling() && !files.is_typing());
        picture(&files, "reserved");
        assert!(!files.back());

        files.click(200, 64, now);
        assert!(files.is_typing());
        assert_eq!(files.type_name("my, gamee\u{8} 2"), None);
        picture(&files, "naming");
        let (slot, name) = files.type_name("\r").unwrap();
        files.name_slot(&to, slot, &name);
        files.name_slot(&to, 0, "");
        files.name_slot(&to, slot, "");
        let mut again = Files::load(&to, Kind::LoadGame);
        assert_eq!((again.names[5].as_str(), again.names[0].as_str()), ("MY GAME 2", "GAME 1"));
        assert_eq!(again.click(200, 64, now), Picked::Slot(5));
        // One without a name is empty.
        assert_eq!(again.click(74, 82, now), Picked::Nothing);
        assert!(again.is_telling());
        std::fs::remove_dir_all(to).unwrap();
    }

    #[test]
    fn the_button_goes_in_before_one_leaves() {
        let now = Instant::now();
        let mut files = Files::load(&game_dir(), Kind::QuickStart);
        picture(&files, "quick");
        assert_eq!(files.click(74, 63, now), Picked::Slot(0));
        assert_eq!(files.click(160, 158, now), Picked::Button);
        assert!(!files.has_left(now) && files.has_left(now + PRESS));
        picture(&files, "leaving");
    }
}
