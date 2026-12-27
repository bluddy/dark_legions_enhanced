//! The credits, which the original rolls once when one leaves the game (`credits_show` `0x51A3C`).

use std::time::{Duration, Instant};

use crate::font::draw_og_text;
use crate::og_ui::OG_CREDITS;
use crate::viewport::Framebuffer;

/// Two ticks of the original's timer for each pixel they go up.
pub const STEP: Duration = Duration::from_millis(20);
const STEPS: u128 = 2155;
/// The part of the screen in which they are seen.
const TOP: i32 = 35;
const HEIGHT: i32 = 130;
/// Where the first line starts, and how far the next one is below.
const FIRST: i32 = 140;
const LINE: i32 = 10;

pub struct Credits {
    since: Instant,
}

impl Credits {
    pub fn roll() -> Self {
        Self { since: Instant::now() }
    }

    fn risen(&self, now: Instant) -> u128 {
        now.duration_since(self.since).as_millis() / STEP.as_millis()
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.risen(now) >= STEPS
    }

    pub fn render(&self, fb: &mut Framebuffer, now: Instant) {
        let risen = self.risen(now).min(STEPS) as i32;
        let (width, height) = (fb.width as i32, fb.height as i32);
        fb.clear(0);
        for (i, line) in OG_CREDITS.iter().enumerate() {
            let y = FIRST + LINE * i as i32 - risen;
            if (-LINE..HEIGHT).contains(&y) {
                draw_og_text(fb, (width - 8 * line.len() as i32) / 2, TOP + y, 1, line);
            }
        }
        fb.fill_rect(0, 0, width, TOP, 0);
        fb.fill_rect(0, TOP + HEIGHT, width, height - TOP - HEIGHT, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::ViewMode;
    use std::path::Path;

    #[test]
    fn all_the_credits_roll_by() {
        crate::font::init_og_font(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game"));
        let credits = Credits::roll();
        let picture = |risen: u32| {
            let mut fb = Framebuffer::new(ViewMode::Battle);
            credits.render(&mut fb, credits.since + STEP * risen);
            fb
        };
        let lit = |fb: &Framebuffer| fb.pixels.iter().filter(|&&pixel| pixel != 0).count();
        assert_eq!(lit(&picture(0)), 0);
        assert!((20..2000).step_by(100).all(|risen| lit(&picture(risen)) > 100));
        // The last line has gone by the end.
        assert_eq!(lit(&picture(STEPS as u32 - 1)), 0);
        assert!(!credits.is_over(credits.since + STEP * 2154) && credits.is_over(credits.since + STEP * 2155));
        if let Ok(to) = std::env::var("SHOW_DIR") {
            let mut out = b"P6 320 200 255\n".to_vec();
            out.extend(picture(200).pixels.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
            std::fs::write(Path::new(&to).join("credits.ppm"), out).unwrap();
        }
    }
}
