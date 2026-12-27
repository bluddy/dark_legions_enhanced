//! The ground of a strategic map as something to paint. Not from the original, which has no editor:
//! its maps hold picture numbers, and these are chosen here from what is under each tile's corners.

use dl_assets::map::{StrategicMap, TERRAIN_GRID_BYTES};

/// Cells to a side of the grid a map is kept in.
const DIM: usize = 100;

/// What the ground is at a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ground {
    Void,
    Dirt,
    Grass,
    Burnt,
    Rock,
    Water,
}

impl Ground {
    pub const ALL: [Self; 6] = [Self::Dirt, Self::Grass, Self::Burnt, Self::Rock, Self::Water, Self::Void];

    fn letter(self) -> u8 {
        match self {
            Self::Void => b'V',
            Self::Dirt => b'D',
            Self::Grass => b'G',
            Self::Burnt => b'B',
            Self::Rock => b'R',
            Self::Water => b'W',
        }
    }

    fn from_letter(letter: u8) -> Self {
        Self::ALL.into_iter().find(|g| g.letter() == letter).unwrap_or(Self::Dirt)
    }
}

/// The ground at each tile's corners (north-west, north-east, south-west, south-east: `V` void,
/// `D` dirt, `G` grass, `B` burnt, `R` rock, `W` water), and how often the original's maps use
/// it. Worked out from the pictures and from what those maps put next to what; a tile never
/// chosen has a `0`.
#[rustfmt::skip]
const TILES: [([u8; 4], u16); 238] = [
    (*b"VVVV", 4330), (*b"WWWG", 2), (*b"WBBB", 1), (*b"WWWB", 1), (*b"DDDD", 3481), (*b"GGWW", 10), (*b"GGWG", 41),
    (*b"DDDD", 3436), (*b"DDDD", 3564), (*b"DDDD", 3538), (*b"DDDD", 3302), (*b"DDDV", 35), (*b"GGWW", 17), (*b"GGGW", 42),
    (*b"WDWW", 0), (*b"GGGD", 128), (*b"GGDD", 116), (*b"GGDD", 127), (*b"GGDG", 150), (*b"GWGW", 21), (*b"GWGW", 13),
    (*b"DDVV", 38), (*b"GDGD", 156), (*b"DDVV", 35), (*b"DDDD", 0), (*b"DGDG", 87), (*b"GWGG", 32), (*b"WWGG", 9),
    (*b"GGGG", 2560), (*b"GDGD", 174), (*b"DDDD", 0), (*b"DDVV", 38), (*b"DGDG", 218), (*b"WWGG", 8), (*b"WGWG", 11),
    (*b"GGGG", 1566), (*b"GDGG", 149), (*b"DDGG", 163), (*b"DDGG", 151), (*b"DGGG", 156), (*b"WGGG", 33), (*b"WGWG", 4),
    (*b"DDDD", 209), (*b"DGDD", 166), (*b"DDGD", 165), (*b"GDDD", 153), (*b"DDDG", 168), (*b"DDDD", 341), (*b"WWGW", 19),
    (*b"WWDW", 145), (*b"DWWW", 117), (*b"WDWW", 145), (*b"WWWD", 122), (*b"WDWD", 117), (*b"WGWG", 10), (*b"DDWW", 221),
    (*b"WWDD", 215), (*b"GWWW", 33), (*b"WGWW", 35), (*b"WWGG", 30), (*b"WDGG", 8), (*b"DWGG", 10), (*b"WDDD", 230),
    (*b"WWWG", 23), (*b"BWBB", 1), (*b"GGWW", 12), (*b"DWDW", 206), (*b"DWDD", 268), (*b"WWWW", 1080), (*b"DDWD", 256),
    (*b"GDGD", 38), (*b"DGDG", 33), (*b"GGGD", 45), (*b"GGDD", 58), (*b"WWWW", 1720), (*b"DDDW", 237), (*b"WDWD", 86),
    (*b"GDGG", 47), (*b"DGGG", 41), (*b"GGDD", 32), (*b"GGDG", 54), (*b"DDDG", 89), (*b"DDGD", 91), (*b"GDDD", 78),
    (*b"WDWD", 74), (*b"WWDW", 70), (*b"DGDD", 97), (*b"DDDG", 85), (*b"DGGG", 85), (*b"GDGG", 90), (*b"DDGD", 90),
    (*b"WWBW", 1), (*b"DWDD", 70), (*b"WWDW", 71), (*b"DGDD", 94), (*b"GGDG", 93), (*b"GGGD", 77), (*b"GDDD", 77),
    (*b"WDWW", 65), (*b"DDWD", 60), (*b"DDDD", 181), (*b"WWWD", 55), (*b"DDDW", 69), (*b"DWWW", 67), (*b"WWWG", 10),
    (*b"WWGW", 15), (*b"WDWW", 58), (*b"WWWD", 57), (*b"WDDD", 57), (*b"DWWW", 68), (*b"WWWG", 9), (*b"WGGG", 10),
    (*b"GWGG", 15), (*b"WWGW", 14), (*b"DRDR", 176), (*b"DRDR", 155), (*b"DDDR", 199), (*b"GGDB", 0), (*b"GGWG", 6),
    (*b"GGGW", 12), (*b"GWWW", 12), (*b"RRRR", 627), (*b"RRDR", 143), (*b"RRRD", 131), (*b"RDRD", 166), (*b"WGWW", 6),
    (*b"GWWW", 12), (*b"DRDD", 215), (*b"DDDD", 234), (*b"RDDD", 195), (*b"RDRD", 163), (*b"RDRR", 153), (*b"DDRD", 221),
    (*b"RRDD", 138), (*b"BDBB", 1), (*b"RRDD", 155), (*b"DRRR", 134), (*b"BBBW", 1), (*b"DDRR", 173), (*b"DDDD", 0),
    (*b"BWWW", 1), (*b"RRRR", 0), (*b"RRRR", 531), (*b"BWWW", 1), (*b"DDRR", 111), (*b"BDDD", 1), (*b"DDDD", 3491),
    (*b"BBBD", 9), (*b"BBDD", 14), (*b"BBDB", 9), (*b"WWWB", 1), (*b"WWBB", 0), (*b"BBWW", 0), (*b"BBWB", 4),
    (*b"BDBB", 2), (*b"DDBB", 9), (*b"DBBB", 8), (*b"DBDB", 18), (*b"WBWB", 3), (*b"BBWW", 1), (*b"BBBW", 6),
    (*b"BDBD", 8), (*b"BBBB", 160), (*b"BBBB", 126), (*b"WBWW", 0), (*b"DWBB", 0), (*b"BWBW", 4), (*b"BWBW", 3),
    (*b"BDBD", 1), (*b"DGDB", 1), (*b"WWBW", 1), (*b"BBWW", 2), (*b"DBDD", 2), (*b"BWBB", 7), (*b"WWBB", 3),
    (*b"BDBB", 8), (*b"BBBB", 0), (*b"BBBD", 2), (*b"DDDB", 1), (*b"BDDD", 1), (*b"WBBB", 6), (*b"WBWB", 1),
    (*b"DBDD", 2), (*b"BBBB", 0), (*b"BBBD", 1), (*b"BBDB", 1), (*b"DDDB", 2), (*b"DBBB", 2), (*b"WBWB", 1),
    (*b"DDBD", 1), (*b"DBDD", 8), (*b"DDBD", 6), (*b"BDDD", 9), (*b"DDDB", 7), (*b"DDDD", 0), (*b"WWBW", 1),
    (*b"VVVD", 55), (*b"VVDD", 55), (*b"VVDD", 376), (*b"VVDD", 396), (*b"VVDD", 125), (*b"VVDD", 53), (*b"VVDV", 54),
    (*b"VDVD", 514), (*b"DDDD", 0), (*b"GGWD", 7), (*b"GGDW", 9), (*b"DVDD", 37), (*b"DDDD", 0), (*b"DVDV", 523),
    (*b"VDVD", 546), (*b"DDDD", 0), (*b"VDDD", 38), (*b"DDVV", 30), (*b"DDVD", 30), (*b"DDDD", 0), (*b"DVDV", 527),
    (*b"VDVV", 47), (*b"DDVD", 47), (*b"DDVV", 295), (*b"DDVV", 332), (*b"DDVV", 289), (*b"DDDV", 52), (*b"DVVV", 53),
    (*b"VVVD", 47), (*b"VDDV", 47), (*b"DDVV", 296), (*b"DDVV", 329), (*b"DDVV", 292), (*b"DVVD", 52), (*b"VVDV", 52),
    (*b"VDVV", 47), (*b"DVVV", 47), (*b"VVVV", 0), (*b"VVVV", 0), (*b"VVVV", 0), (*b"VDVV", 52), (*b"DVVV", 52),
];

/// The drop under the void's southern edge goes on down into the tile below.
fn drop_below(above: u8) -> u8 {
    match above {
        226..=228 => above + 7,
        _ => 0,
    }
}

/// A map as it is painted: the ground at every corner of its cells, and the tiles that show it.
#[derive(Debug, Clone)]
pub struct Terrain {
    pub width: usize,
    pub height: usize,
    /// `101 x 101` points, column by column.
    corners: Vec<Ground>,
    /// As a `.MAP` has them: `100 x 100`, column by column.
    pub tiles: Vec<u8>,
}

impl Terrain {
    /// Bare dirt with the void all round it, as the original's maps are.
    pub fn new(width: usize, height: usize) -> Self {
        let (width, height) = (width.clamp(12, DIM), height.clamp(12, DIM));
        let mut new = Self { width, height, corners: vec![Ground::Void; (DIM + 1) * (DIM + 1)], tiles: vec![0; TERRAIN_GRID_BYTES] };
        for x in 2..=width - 2 {
            for y in 2..=height - 2 {
                new.corners[x * (DIM + 1) + y] = Ground::Dirt;
            }
        }
        let all: Vec<(usize, usize)> = (0..width).flat_map(|x| (0..height).map(move |y| (x, y))).collect();
        new.retile(&all);
        new
    }

    /// An existing map, its tiles left as they are. Where tiles disagree about a point, most win.
    pub fn from_map(map: &StrategicMap) -> Self {
        let (width, height) = (map.width as usize, map.height as usize);
        let mut corners = vec![Ground::Void; (DIM + 1) * (DIM + 1)];
        for px in 0..=width {
            for py in 0..=height {
                let mut votes = [0; 6];
                // The point is a different corner of each of the four cells round it.
                for (dx, dy, corner) in [(1, 1, 3), (0, 1, 2), (1, 0, 1), (0, 0, 0)] {
                    let (Some(x), Some(y)) = (px.checked_sub(dx), py.checked_sub(dy)) else { continue };
                    if x < width && y < height {
                        if let Some((letters, _)) = TILES.get(map.terrain[x * DIM + y] as usize) {
                            let ground = Ground::from_letter(letters[corner]);
                            votes[Ground::ALL.iter().position(|&g| g == ground).unwrap_or(0)] += 1;
                        }
                    }
                }
                if let Some((best, &count)) = votes.iter().enumerate().max_by_key(|v| v.1) {
                    if count > 0 {
                        corners[px * (DIM + 1) + py] = Ground::ALL[best];
                    }
                }
            }
        }
        Self { width, height, corners, tiles: map.terrain.clone() }
    }

    /// Whether a cell is one that can be painted: those the game can be played on.
    pub fn can_paint(&self, x: usize, y: usize) -> bool {
        (3..self.width - 3).contains(&x) && (3..self.height - 3).contains(&y)
    }

    fn points(x: usize, y: usize) -> [usize; 4] {
        let at = |x: usize, y: usize| x * (DIM + 1) + y;
        [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)]
    }

    fn letters(&self, x: usize, y: usize) -> [u8; 4] {
        Self::points(x, y).map(|p| self.corners[p].letter())
    }

    /// The ground of a cell all of one kind.
    pub fn ground_at(&self, x: usize, y: usize) -> Option<Ground> {
        let [a, b, c, d] = self.letters(x, y);
        (a == b && b == c && c == d).then(|| Ground::from_letter(a))
    }

    fn drawable(&self, x: usize, y: usize) -> bool {
        let letters = self.letters(x, y);
        TILES.iter().any(|t| t.0 == letters && t.1 > 0)
    }

    /// Makes a cell all of one ground, and sees to the edges round it. Where two grounds have no
    /// tile to meet in, dirt comes between them.
    pub fn paint(&mut self, x: usize, y: usize, ground: Ground) {
        if !self.can_paint(x, y) {
            return;
        }
        let painted = Self::points(x, y);
        for p in painted {
            self.corners[p] = ground;
        }
        let mut changed = Vec::new();
        let around = |x: usize, y: usize| (x - 1..=x + 1).flat_map(move |x| (y - 1..=y + 1).map(move |y| (x, y)));
        let mut queue: Vec<(usize, usize)> = around(x, y).collect();
        while let Some((x, y)) = queue.pop() {
            changed.push((x, y));
            if x == 0 || y == 0 || x + 1 >= self.width || y + 1 >= self.height || self.drawable(x, y) {
                continue;
            }
            let mut moved = false;
            for p in Self::points(x, y) {
                if !painted.contains(&p) && self.corners[p] != Ground::Dirt {
                    self.corners[p] = Ground::Dirt;
                    moved = true;
                }
            }
            if moved {
                queue.extend(around(x, y));
            }
        }
        self.retile(&changed);
    }

    /// Gives these cells, and those under them, pictures that fit their corners. A tile that fits
    /// already is kept, so that what decorates a map stays.
    fn retile(&mut self, cells: &[(usize, usize)]) {
        let mut cells: Vec<(usize, usize)> = cells.iter().flat_map(|&(x, y)| [(y, x), (y + 1, x)]).collect();
        // From the top down: what is under an edge depends on it.
        cells.sort_unstable();
        cells.dedup();
        for (y, x) in cells {
            if x >= self.width || y >= self.height {
                continue;
            }
            let (at, letters) = (x * DIM + y, self.letters(x, y));
            let current = self.tiles[at];
            if letters == *b"VVVV" {
                self.tiles[at] = if y == 0 { 0 } else { drop_below(self.tiles[at - 1]) };
                continue;
            }
            if TILES.get(current as usize).is_some_and(|t| t.0 == letters && t.1 > 0) {
                continue;
            }
            // Any that fits, the common ones oftenest, and the same one each time for a place.
            let fitting = || TILES.iter().enumerate().filter(|(_, t)| t.0 == letters);
            let total: u32 = fitting().map(|(_, t)| u32::from(t.1)).sum();
            if total == 0 {
                continue;
            }
            let mut pick = (x as u32).wrapping_mul(0x9E37_79B1).wrapping_add((y as u32).wrapping_mul(0x85EB_CA77)).rotate_left(13) % total;
            for (tile, t) in fitting() {
                if pick < u32::from(t.1) {
                    self.tiles[at] = tile as u8;
                    break;
                }
                pick -= u32::from(t.1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::terrain_class;

    fn assert_tiles_fit(terrain: &Terrain) {
        for x in 1..terrain.width - 1 {
            for y in 1..terrain.height - 1 {
                let letters = terrain.letters(x, y);
                if letters != *b"VVVV" {
                    let tile = terrain.tiles[x * DIM + y] as usize;
                    assert_eq!(TILES[tile].0, letters, "at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn whatever_is_painted_there_is_a_tile_for_it() {
        let mut terrain = Terrain::new(30, 24);
        assert_tiles_fit(&terrain);
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        for _ in 0..3000 {
            let (x, y, ground) = (3 + next(24) as usize, 3 + next(18) as usize, Ground::ALL[next(6) as usize]);
            terrain.paint(x, y, ground);
            assert_eq!(terrain.ground_at(x, y), Some(ground));
            assert_tiles_fit(&terrain);
        }
    }

    #[test]
    fn a_painted_cell_plays_as_its_ground() {
        let mut terrain = Terrain::new(20, 20);
        for (ground, class) in [(Ground::Dirt, 1), (Ground::Grass, 2), (Ground::Water, 3), (Ground::Burnt, 4), (Ground::Rock, 5), (Ground::Void, 6)] {
            terrain.paint(10, 10, ground);
            assert_eq!(terrain_class(terrain.tiles[10 * DIM + 10]), class, "{ground:?}");
        }
        // The border is the game's own.
        terrain.paint(2, 10, Ground::Water);
        assert_ne!(terrain.ground_at(2, 10), Some(Ground::Water));
    }
}
