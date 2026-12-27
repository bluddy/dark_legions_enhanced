//! Where the tiles of the 3D board lie on the screen. The original shows 7x7 of them at 320x200.
//! The wide view draws up to 14x14 on a frame that grows with them, so that each tile and figure
//! keeps its size in pixels, and the frame is then fitted to the window.

use crate::renderer::{OG_3D_ROW_Y, OG_UNIT_X, OG_UNIT_Y};
use crate::viewport::Framebuffer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    /// Tiles along each side of the view.
    pub tiles: i32,
}

impl Geometry {
    pub const ORIGINAL: Geometry = Geometry { tiles: 7 };
    pub const WIDE: Geometry = Geometry { tiles: 14 };

    /// The geometry for a frame of this width.
    pub fn for_frame(fb: &Framebuffer) -> Geometry {
        Geometry { tiles: ((fb.width as i32 * 7 + 160) / 320).clamp(Self::ORIGINAL.tiles, Self::WIDE.tiles) }
    }

    /// Size of the frame this is drawn on.
    pub fn frame(self) -> (usize, usize) {
        let grown = |length: i32| ((length * self.tiles + 3) / 7) as usize;
        (grown(320), grown(200))
    }

    /// With the view this many tiles closer, or if negative, further away.
    pub fn zoomed(self, closer: i32) -> Geometry {
        Geometry { tiles: (self.tiles - closer).clamp(Self::ORIGINAL.tiles, Self::WIDE.tiles) }
    }

    /// Frame pixels to one of the original's.
    fn scale(self) -> f32 {
        self.tiles as f32 / 7.0
    }

    /// The top of a row, or past the last one, the foot of the board.
    pub fn row_top(self, row: i32) -> i32 {
        // Where this lies among the original's seven rows, in sevenths of one.
        let at = row * 7;
        let (whole, part) = ((at / self.tiles) as usize, at % self.tiles);
        let top = OG_3D_ROW_Y[whole];
        let height = OG_3D_ROW_Y[(whole + 1).min(7)] - top;
        ((top as f32 + height as f32 * part as f32 / self.tiles as f32) * self.scale()).round() as i32
    }

    /// The left and right edge of the board at a height.
    pub fn span(self, y: i32) -> (f32, f32) {
        let k = self.scale();
        let t = (y as f32 / k - 52.0) / (190.0 - 52.0);
        (k * (51.0 - t * 42.0), k * (270.0 + t * 42.0))
    }

    /// Where the figure of a player's unit stands on a tile.
    pub fn anchor(self, column: i32, row: i32, owner: usize) -> (i32, i32) {
        if self == Self::ORIGINAL {
            return (OG_UNIT_X[(row * 7 + column) as usize], OG_UNIT_Y[owner][row as usize]);
        }
        let (top, foot) = (self.row_top(row), self.row_top(row + 1));
        let (left, right) = self.span((top + foot) / 2);
        let x = left + (column as f32 + 0.5) * (right - left) / self.tiles as f32;
        // Figures keep their size, so they stand as far above the foot of a tile as ever.
        let like = (row * 7 / self.tiles) as usize;
        let lift = OG_3D_ROW_Y[like + 1] - OG_UNIT_Y[owner][like];
        (x.round() as i32, foot - lift)
    }

    /// The column and row of the tile at a point of the frame.
    pub fn tile_at(self, x: i32, y: i32) -> Option<(i32, i32)> {
        let row = (0..self.tiles).find(|&row| y >= self.row_top(row) && y < self.row_top(row + 1))?;
        let (left, right) = self.span(y);
        let across = (x as f32 - left) / (right - left);
        (0.0..1.0).contains(&across).then(|| ((across * self.tiles as f32) as i32, row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_zoom_has_its_own_frame_and_tiles() {
        let near = Geometry::ORIGINAL;
        assert_eq!((near.frame(), Geometry::WIDE.frame()), ((320, 200), (640, 400)));
        for row in 0..=7 {
            assert_eq!(near.row_top(row), OG_3D_ROW_Y[row as usize]);
        }
        for tiles in 7..=14 {
            let geo = Geometry { tiles };
            let (width, height) = geo.frame();
            let mut fb = Framebuffer::layer();
            (fb.width, fb.height) = (width, height);
            assert_eq!(Geometry::for_frame(&fb), geo);
            for row in 0..tiles {
                assert!(geo.row_top(row + 1) > geo.row_top(row));
                for column in 0..tiles {
                    let (x, y) = geo.anchor(column, row, 0);
                    assert_eq!(geo.tile_at(x, y - 2), Some((column, row)), "{tiles}");
                }
            }
        }
        assert_eq!((near.zoomed(1), Geometry::WIDE.zoomed(-1)), (near, Geometry::WIDE));
    }
}
