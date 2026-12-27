//! Resolution & software framebuffer (`0x00RRGGBB` for `softbuffer`) for strategic (high-res, `DD-3`)
//! and battle (`320x200`, `DD-3`) views.

use dl_assets::col::Palette;

/// OG battle-mode logical resolution (`DD-3`: battle mode stays at 320x200).
pub const BATTLE_WIDTH: usize = 320;
pub const BATTLE_HEIGHT: usize = 200;

/// Default higher-resolution strategic viewport (`DD-3`: main animation view > 320x200).
pub const DEFAULT_STRATEGIC_WIDTH: usize = 960;
pub const DEFAULT_STRATEGIC_HEIGHT: usize = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Strategic { width: usize, height: usize },
    Battle,
}

impl ViewMode {
    pub fn dimensions(&self) -> (usize, usize) {
        match *self {
            Self::Strategic { width, height } => (width, height),
            Self::Battle => (BATTLE_WIDTH, BATTLE_HEIGHT),
        }
    }
}

/// A pixel of a layer that nothing was drawn on. No colour has the top byte set.
const CLEAR: u32 = 0xFF00_0000;

/// `0x00RRGGBB` software framebuffer for `softbuffer` presentation and deterministic tests.
#[derive(Debug, Clone)]
pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

impl Framebuffer {
    pub fn new(mode: ViewMode) -> Self {
        let (width, height) = mode.dimensions();
        Self {
            width,
            height,
            pixels: vec![0; width * height],
        }
    }

    pub fn clear(&mut self, rgb: u32) {
        self.pixels.fill(rgb);
    }

    pub fn put_pixel(&mut self, x: usize, y: usize, rgb: u32) {
        if x < self.width && y < self.height {
            self.pixels[y * self.width + x] = rgb;
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = (x + w).min(self.width as i32).max(0) as usize;
        let y1 = (y + h).min(self.height as i32).max(0) as usize;
        for py in y0..y1 {
            let row = py * self.width;
            for px in x0..x1 {
                self.pixels[row + px] = rgb;
            }
        }
    }

    pub fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill_rect(x, y, w, 1, rgb);
        self.fill_rect(x, y + h - 1, w, 1, rgb);
        self.fill_rect(x, y, 1, h, rgb);
        self.fill_rect(x + w - 1, y, 1, h, rgb);
    }

    /// Blits an 8-bit indexed sprite buffer using an OG `Palette` (`color 0` transparent).
    pub fn blit_indexed(&mut self, dst_x: i32, dst_y: i32, w: usize, h: usize, src: &[u8], pal: &Palette) {
        for sy in 0..h {
            let py = dst_y + sy as i32;
            if py < 0 || py >= self.height as i32 {
                continue;
            }
            for sx in 0..w {
                let px = dst_x + sx as i32;
                if px < 0 || px >= self.width as i32 {
                    continue;
                }
                let idx = src.get(sy * w + sx).copied().unwrap_or(0);
                if idx == 0 {
                    continue;
                }
                let [r, g, b] = pal.rgb8[idx as usize];
                let rgb = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                self.put_pixel(px as usize, py as usize, rgb);
            }
        }
    }

    /// Darkens what was drawn at a pixel, leaving alone one with nothing on it.
    pub fn shade(&mut self, x: usize, y: usize) {
        let pixel = &mut self.pixels[y * self.width + x];
        if *pixel != CLEAR {
            // Half of each of red, green and blue, and a little less.
            *pixel = ((*pixel >> 1) & 0x007F_7F7F) - ((*pixel >> 4) & 0x000F_0F0F);
        }
    }

    /// Nearest-neighbor blits this framebuffer into a `softbuffer` destination buffer.
    /// A 320x200 sheet with nothing on it, to draw on and lay over a frame with [`Self::lay_over`].
    pub fn layer() -> Self {
        let mut layer = Self::new(ViewMode::Battle);
        layer.pixels.fill(CLEAR);
        layer
    }

    /// Leaves nothing drawn, to be laid over something else.
    pub fn make_clear(&mut self) {
        self.pixels.fill(CLEAR);
    }

    /// Lays what was drawn on a layer over this frame, blown up to fit.
    pub fn lay_over(&mut self, layer: &Framebuffer) {
        let (width, height) = (self.width, self.height);
        for (y, row) in self.pixels.chunks_exact_mut(width.max(1)).enumerate() {
            let from = &layer.pixels[y * layer.height / height * layer.width..][..layer.width];
            for (x, pixel) in row.iter_mut().enumerate() {
                let over = from[x * layer.width / width];
                if over != CLEAR {
                    *pixel = over;
                }
            }
        }
    }

    pub fn present_to(&self, dst: &mut [u32], dst_w: usize, dst_h: usize) {
        if dst_w == 0 || dst_h == 0 || self.width == 0 || self.height == 0 {
            return;
        }
        if dst_w == self.width && dst_h == self.height && dst.len() == self.pixels.len() {
            dst.copy_from_slice(&self.pixels);
            return;
        }
        for dy in 0..dst_h {
            let sy = (dy * self.height) / dst_h;
            let dst_row = dy * dst_w;
            let src_row = sy * self.width;
            for dx in 0..dst_w {
                let sx = (dx * self.width) / dst_w;
                dst[dst_row + dx] = self.pixels[src_row + sx];
            }
        }
    }
}
