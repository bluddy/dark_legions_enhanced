//! The end of a game (`check_game_over_0` `0x3B8AC`).

use std::path::Path;
use std::time::{Duration, Instant};

use dl_assets::col::Palette;
use dl_assets::gif::GifImage;

use crate::font::draw_og_text;
use crate::menu::blit_indexed_rgb8;
use crate::shop::{answer, draw_notice};
use crate::viewport::Framebuffer;

/// The picture is alone for 1000 ticks, unless one presses something.
const ALONE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Picture(Instant),
    PressKey,
    Result,
}

pub struct GameOverState {
    gif: Option<GifImage>,
    pal: Option<[[u8; 3]; 256]>,
    message: String,
    stage: Stage,
}

impl GameOverState {
    /// `viewer` is the one whose victory or defeat is shown.
    pub fn load(game_dir: &Path, winner: Option<usize>, human: [bool; 2], viewer: usize) -> Self {
        let message = match winner {
            None => "THE GAME IS A DRAW.".to_string(),
            Some(w) if human == [true, true] => format!("PLAYER {} WINS...", w + 1),
            Some(w) if human[w] => "CONGRATULATIONS ON YOUR VICTORY.".to_string(),
            Some(_) => "YOU HAVE BEEN DEFEATED.".to_string(),
        };
        let name = if winner == Some(viewer) { "VICTORY" } else { "DEFEAT" };
        let read = |ending: &str| std::fs::read(game_dir.join(format!("{name}.{ending}"))).ok();
        Self {
            gif: read("GIF").and_then(|b| GifImage::parse(&b).ok()),
            pal: read("COL").and_then(|b| Palette::parse(&b).ok()).map(|p| p.rgb8),
            message,
            // A draw has no picture.
            stage: if winner.is_some() { Stage::Picture(Instant::now()) } else { Stage::Result },
        }
    }

    /// A key, or a click somewhere. Whether that was the last of it.
    pub fn go_on(&mut self, click: Option<(i32, i32)>) -> bool {
        match self.stage {
            Stage::Picture(_) => self.stage = Stage::PressKey,
            Stage::PressKey => self.stage = Stage::Result,
            Stage::Result => return click.map_or(true, |(x, y)| answer(false, x, y).is_some()),
        }
        false
    }

    /// Returns how long to wait, if anything is to come by itself.
    pub fn tick(&mut self, now: Instant) -> Option<Duration> {
        let Stage::Picture(since) = self.stage else { return None };
        let left = ALONE.saturating_sub(now.saturating_duration_since(since));
        if left.is_zero() {
            self.stage = Stage::PressKey;
        }
        Some(left)
    }

    pub fn render(&self, fb: &mut Framebuffer) {
        fb.clear(0);
        if self.stage == Stage::Result {
            draw_notice(fb, &self.message, false);
            return;
        }
        if let Some(gif) = &self.gif {
            let pal = self.pal.as_ref().unwrap_or(&gif.palette);
            blit_indexed_rgb8(fb, &gif.pixels, pal, gif.width as usize, gif.height as usize);
        }
        if self.stage == Stage::PressKey {
            draw_og_text(fb, 56, 180, 1, "PRESS ANY KEY TO CONTINUE");
        }
    }
}

/// Writes a picture for one to look at, if `SHOW_DIR` says where.
#[cfg(test)]
pub fn keep_picture(fb: &Framebuffer, name: &str) {
    if let Ok(to) = std::env::var("SHOW_DIR") {
        let mut out = format!("P6 {} {} 255\n", fb.width, fb.height).into_bytes();
        out.extend(fb.pixels.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
        std::fs::write(Path::new(&to).join(format!("{name}.ppm")), out).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::ViewMode;

    #[test]
    fn the_picture_then_a_key_then_the_result() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        crate::font::init_og_font(&dir);
        let mut fb = Framebuffer::new(ViewMode::Battle);
        let mut end = GameOverState::load(&dir, Some(0), [true, false], 0);
        assert_eq!(end.message, "CONGRATULATIONS ON YOUR VICTORY.");
        assert!(end.tick(Instant::now()).is_some());
        end.tick(Instant::now() + ALONE);
        end.render(&mut fb);
        keep_picture(&fb, "over-key");
        assert!(!end.go_on(None));
        end.render(&mut fb);
        keep_picture(&fb, "over-result");
        // Only its button closes the box, or a key.
        assert!(!end.go_on(Some((5, 5))) && end.go_on(None));

        // The one who lost sees a defeat, though the other is a person too.
        let end = GameOverState::load(&dir, Some(0), [true, true], 1);
        assert_eq!(end.message, "PLAYER 1 WINS...");
        end.render(&mut fb);
        keep_picture(&fb, "over-defeat");
        let mut draw = GameOverState::load(&dir, None, [true, false], 0);
        assert!(draw.tick(Instant::now()).is_none() && draw.go_on(None));
    }
}
