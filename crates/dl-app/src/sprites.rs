//! OG `.DAT`/`.DMP` sprite sheet decoding and character sprite atlas.

use std::collections::HashMap;
use std::path::Path;

use dl_assets::col::Palette;
use dl_assets::decompress::expand_data;
use dl_assets::frames::{FrameRecord, FrameTable};
use dl_assets::gif::GifImage;
use dl_assets::AssetError;
use dl_sim::unit::Unit;

use crate::board_reels::ZOMBIES;

/// Decoded 8-bit indexed sprite ready for `Framebuffer::blit_indexed`.
#[derive(Debug, Clone)]
pub struct DecodedSprite {
    pub width: usize,
    pub height: usize,
    pub ox: i32,
    pub oy: i32,
    pub pixels: Vec<u8>,
}

/// Extracts frame `frame_idx` directly from an already zero-RLE-expanded `.DAT` buffer.
///
/// OG `.DAT` files are compressed as a single continuous stream: `rec.data_offset`
/// is an offset into the *expanded* buffer, never into the raw compressed file.
pub fn decode_dm_frame_from_expanded(
    expanded: &[u8],
    table: &FrameTable,
    frame_idx: usize,
) -> Result<DecodedSprite, AssetError> {
    let rec = table.records.get(frame_idx).ok_or_else(|| {
        AssetError::InvalidHeader(format!("frame index {frame_idx} out of range"))
    })?;
    let (w, h) = rec
        .as_dm_dims()
        .ok_or_else(|| AssetError::InvalidHeader("expected 10-byte .DMP record".to_string()))?;
    let ox = rec.raw_meta.get(4).copied().unwrap_or(w / 2) as i32;
    let oy = rec.raw_meta.get(5).copied().unwrap_or(h) as i32;
    let start = rec.data_offset as usize;
    let expected_len = (w as usize) * (h as usize);
    let end = start.saturating_add(expected_len);
    if expected_len == 0 || end > expanded.len() {
        return Err(AssetError::InvalidHeader(format!(
            "invalid expanded .DAT frame range {start}..{end} (len {})",
            expanded.len()
        )));
    }
    Ok(DecodedSprite {
        width: w as usize,
        height: h as usize,
        ox,
        oy,
        pixels: expanded[start..end].to_vec(),
    })
}

/// Decodes frame `frame_idx` from a `.DAT` + `.DMP` pair (`expand_data` + `as_dm_dims`).
pub fn decode_dm_frame(dat: &[u8], table: &FrameTable, frame_idx: usize) -> Result<DecodedSprite, AssetError> {
    let expanded = expand_data(dat)?;
    decode_dm_frame_from_expanded(&expanded, table, frame_idx)
}

/// The sheet a character burns to death in (`B*.DMP`/`.DAT`).
pub fn board_sprite_stem(char_type: u8) -> Option<&'static str> {
    match char_type {
        0 => Some("BWIZ"),
        1 => Some("BILL"),
        2 => Some("BCOJ"),
        3 => Some("BORC"),
        4 => Some("BBER"), // Executioner/Berserker family
        5 => Some("BPHA"),
        6 => Some("BTRO"),
        7 => Some("BSEE"),
        8 => Some("BHEA"), // Templar / Healer
        9 => Some("BWAT"),
        10 => Some("BWIZ"),
        11 => Some("BTHI"),
        12 => Some("BVAM"),
        13 => Some("BWRA"),
        14 => Some("BDEM"),
        15 => Some("BWIZ"),
        _ => None,
    }
}

/// Maps OG character type ID (`0..=14`) to its battle sprite stem (`0x97C2E` in `load_char`).
pub fn battle_sprite_stem(char_type: u8) -> Option<&'static str> {
    dl_sim::art::SHEETS.get(char_type as usize).copied()
}

/// Decoded BDM/BDT animation frame: `(width, height, x_off, y_off, pixels)`.
pub type BdmFrame = (u16, u16, i16, i16, Vec<u8>);

pub fn load_bdm_frames(game_dir: &Path, stem: &str) -> Vec<BdmFrame> {
    let Ok(bdt) = std::fs::read(game_dir.join(format!("{stem}.BDT"))) else {
        return Vec::new();
    };
    let Ok(bdm) = std::fs::read(game_dir.join(format!("{stem}.BDM"))) else {
        return Vec::new();
    };
    let (Ok(expanded), Ok(table)) = (expand_data(&bdt), FrameTable::parse_bdm(&bdm)) else {
        return Vec::new();
    };
    let h1 = table.header1 as i16;
    let h2 = table.header2 as i16;
    let mut out = Vec::with_capacity(table.records.len());
    for rec in &table.records {
        if let Some((w, h, x_off, y_off)) = rec.as_bdm_rect() {
            if w == 0 || h == 0 {
                continue;
            }
            let start = rec.data_offset as usize;
            let end = start.saturating_add((w as usize) * (h as usize));
            if end <= expanded.len() {
                out.push((w, h, x_off - h1, y_off - h2, expanded[start..end].to_vec()));
            }
        }
    }
    out
}

/// Decoded 8-bit indexed outline sprite from `OUTLN.DAC`/`OUTLN.DMC` (`load_outln_files` `0x1F39C`).
#[derive(Debug, Clone)]
pub struct OutlnSprite {
    pub width: usize,
    pub height: usize,
    pub ox: i32,
    pub oy: i32,
    pub pixels: Vec<u8>,
}

/// Decompresses zero-run RLE (`0x00, count` -> `count` zeros; else literal byte) per `rle_decompress_zero_runs` (`0x1EED4`).
fn rle_decompress_zero_runs(src: &[u8], start: usize, out_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(out_len);
    let mut i = start;
    while out.len() < out_len && i < src.len() {
        let b = src[i];
        i += 1;
        if b != 0 {
            out.push(b);
        } else if i < src.len() {
            let count = src[i] as usize;
            i += 1;
            let remain = out_len - out.len();
            out.resize(out.len() + count.min(remain), 0);
        } else {
            break;
        }
    }
    out.resize(out_len, 0);
    out
}

/// Loads the 49 `7x7` perspective tile outline sprites from `OUTLN.DAC` + `OUTLN.DMC` (`load_outln_files` `0x1F39C`).
pub fn load_outln_sprites(game_dir: &Path) -> Vec<OutlnSprite> {
    let Ok(dac) = std::fs::read(game_dir.join("OUTLN.DAC")) else {
        return Vec::new();
    };
    let Ok(dmc) = std::fs::read(game_dir.join("OUTLN.DMC")) else {
        return Vec::new();
    };
    if dmc.len() < 8 + 49 * 10 {
        return Vec::new();
    }
    let body = &dmc[8..];
    let mut out = Vec::with_capacity(49);
    for idx in 0..49 {
        let rec = &body[idx * 10..(idx + 1) * 10];
        let offset = u32::from_le_bytes([rec[0], rec[1], rec[2], rec[3]]) as usize;
        let width = rec[4] as usize;
        let height = rec[5] as usize;
        let ox = rec[8] as i32;
        let oy = rec[9] as i32;
        let pixels = rle_decompress_zero_runs(&dac, offset, width * height);
        out.push(OutlnSprite {
            width,
            height,
            ox,
            oy,
            pixels,
        });
    }
    out
}

/// Maps OG character type ID (`0..=14`) to its battle portrait stem (`*FCL`/`*FCR.DMP`).
pub fn portrait_sprite_stem(char_type: u8) -> Option<&'static str> {
    match char_type {
        0 => Some("WIZ"),
        1 => Some("ILL"),
        2 => Some("COJ"),
        3 => Some("ORC"),
        4 => Some("BER"),
        5 => Some("PHA"),
        6 => Some("TRO"),
        7 => Some("SEE"),
        8 => Some("HEA"),
        9 => Some("WAT"),
        10 => Some("FIR"),
        11 => Some("THI"),
        12 => Some("VAM"),
        13 => Some("WRA"),
        14 => Some("DEM"),
        _ => None,
    }
}

/// Loaded palettes + decoded idle frame 0 per character type for strategic & battle views.
pub struct SpriteAtlas {
    pub palette: Palette,
    pub battle_palette: Palette,
    /// How units, trees and rocks stand on the board (`ALLFB`): see [`figure_of`].
    pub figures: Sheet,
    pub battle_sprites: HashMap<u8, DecodedSprite>,
    pub battle_sprites_z: HashMap<u8, DecodedSprite>,
    pub battle_frames: HashMap<u8, Vec<DecodedSprite>>,
    pub battle_frames_z: HashMap<u8, Vec<DecodedSprite>>,
    pub battle_portraits_left: HashMap<u8, Vec<DecodedSprite>>,
    pub battle_portraits_right: HashMap<u8, Vec<DecodedSprite>>,
    pub battle_portraits_right_z: HashMap<u8, Vec<DecodedSprite>>,
    pub battle_portraits_left_z: HashMap<u8, Vec<DecodedSprite>>,
    pub proj_sprites: HashMap<String, Vec<DecodedSprite>>,
    /// Show blood where shots land, which the original does not.
    pub shot_blood: bool,
    /// Blood splashes by [`blood_stem`].
    pub blood: HashMap<&'static str, Vec<DecodedSprite>>,
    pub sktiles: Vec<GifImage>,
    pub barren_tiles: Vec<GifImage>,
    pub sky_gifs: Vec<GifImage>,
    pub actbot: Option<GifImage>,
    pub overturn_gif: Option<GifImage>,
    pub bkgrnd2_gif: Option<GifImage>,
    pub bckgrid2_gif: Option<GifImage>,
    pub tilenum_gif: Option<GifImage>,
    pub sup1_gif: Option<GifImage>,
    pub charbord_gif: Option<GifImage>,
    pub options_gif: Option<GifImage>,
    pub voidback_gif: Option<GifImage>,
    pub keys_gif: Option<GifImage>,
    pub traplock_gif: Option<GifImage>,
    pub trapsup_gif: Option<GifImage>,
    pub con_spec_gif: Option<GifImage>,
    /// The heads in that box, by character.
    pub heads: Vec<DecodedSprite>,
    pub unit_stills: Vec<Option<GifImage>>,
    pub unit_stilz: Vec<Option<GifImage>>,
    pub overs_frames: Vec<BdmFrame>,
    pub sbuts_frames: Vec<BdmFrame>,
    pub line_frames: Vec<BdmFrame>,
    pub sface_frames: Vec<BdmFrame>,
    pub outln_sprites: Vec<OutlnSprite>,
}

/// Loads `<stem>.DAC` + `<stem>.DMC` frame 0..N sprites (`board_load_char_dac_dmc` `0x1ED50`).
pub fn load_char_dac_dmc(game_dir: &Path, stem: &str) -> Result<(Vec<u8>, FrameTable), AssetError> {
    let dac_path = game_dir.join(format!("{stem}.DAC"));
    let dmc_path = game_dir.join(format!("{stem}.DMC"));
    let dac = std::fs::read(&dac_path).map_err(|e| AssetError::InvalidHeader(e.to_string()))?;
    let dmc = std::fs::read(&dmc_path).map_err(|e| AssetError::InvalidHeader(e.to_string()))?;
    let table = FrameTable::parse(&dmc)?;
    Ok((dac, table))
}

/// A `.DAC`/`.DMC` sheet. Its pictures are looked up by number, and some are blank.
pub type Sheet = Vec<Option<DecodedSprite>>;

pub fn load_sheet(game_dir: &Path, stem: &str) -> Result<Sheet, AssetError> {
    // The other kind of sheet is one stream, not one for each picture.
    if let (Ok(dat), Ok(dmp)) = (
        std::fs::read(game_dir.join(format!("{stem}.DAT"))),
        std::fs::read(game_dir.join(format!("{stem}.DMP"))),
    ) {
        let (table, expanded) = (FrameTable::parse(&dmp)?, expand_data(&dat)?);
        return Ok((0..table.records.len())
            .map(|i| decode_dm_frame_from_expanded(&expanded, &table, i).ok().filter(|s| s.width * s.height > 0))
            .collect());
    }
    let (dac, table) = load_char_dac_dmc(game_dir, stem)?;
    let picture = |rec: &FrameRecord| {
        let &[width, height, _, _, ox, oy] = &rec.raw_meta[..] else { return None };
        let (width, height) = (width as usize, height as usize);
        (width * height > 0 && (rec.data_offset as usize) < dac.len()).then(|| DecodedSprite {
            width,
            height,
            ox: ox.into(),
            oy: oy.into(),
            pixels: rle_decompress_zero_runs(&dac, rec.data_offset as usize, width * height),
        })
    };
    Ok(table.records.iter().map(picture).collect())
}

/// Where a unit's standing picture is in `ALLFB` (`0x18E4C`): the first player's show their backs.
pub fn figure_of(unit: &Unit, owner: usize) -> usize {
    let (shown, back) = (unit.char_type() as usize, usize::from(owner == 0));
    let zombie = ZOMBIES.get(shown).copied().unwrap_or(0) as usize;
    if shown >= 90 {
        shown // a rock
    } else if !unit.is_frozen() && unit.is_zombie() && zombie != 0 {
        zombie + back
    } else {
        2 * shown + back
    }
}

/// Maps battle terrain index (`0..=15`) to `SKY<n>.GIF` index (`byte_9B2ED` in `battle_load_sky_gif` `0x513BC`).
pub fn sky_gif_index(terrain_idx: u8) -> u8 {
    const SKY_LUT: [u8; 8] = [0, 1, 1, 1, 2, 3, 3, 3];
    SKY_LUT[((terrain_idx as usize) >> 1).min(7)]
}

/// Loads `SKY<n>.GIF` for `terrain_idx` (`battle_load_sky_gif` `0x513BC`).
pub fn load_battle_sky_gif(game_dir: &Path, terrain_idx: u8) -> Result<GifImage, AssetError> {
    let idx = sky_gif_index(terrain_idx);
    let bytes = std::fs::read(game_dir.join(format!("SKY{idx}.GIF")))
        .map_err(|e| AssetError::InvalidHeader(e.to_string()))?;
    GifImage::parse(&bytes)
}

fn load_sheet_frames(game_dir: &Path, stem: &str, max_frames: usize) -> Vec<DecodedSprite> {
    let dmp_path = game_dir.join(format!("{stem}.DMP"));
    let dat_path = game_dir.join(format!("{stem}.DAT"));
    if !dmp_path.exists() || !dat_path.exists() {
        return Vec::new();
    }
    let (Ok(dmp), Ok(dat)) = (std::fs::read(&dmp_path), std::fs::read(&dat_path)) else {
        return Vec::new();
    };
    let Ok(table) = FrameTable::parse(&dmp) else {
        return Vec::new();
    };
    let Ok(expanded) = expand_data(&dat) else {
        return Vec::new();
    };
    let count = table.records.len().min(max_frames);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        if let Ok(sp) = decode_dm_frame_from_expanded(&expanded, &table, i) {
            out.push(sp);
        }
    }
    out
}

/// The sheet a character bleeds from (`0x1F99C`): green for Orcs, water for Water Elementals.
pub fn blood_stem(char_type: u16) -> &'static str {
    match char_type {
        3 => "BLDG",
        5 | 10 | 12 | 13 => "BLDU",
        9 => "BLDW",
        _ => "BLDR",
    }
}

/// Loads a sheet of blood splashes (`0x1ED50`): `.DAC` pictures and the `.DMC` table to them.
fn load_blood(game_dir: &Path, stem: &str) -> Vec<DecodedSprite> {
    let read = |ext| std::fs::read(game_dir.join(format!("{stem}.{ext}"))).unwrap_or_default();
    let (dac, dmc) = (read("DAC"), read("DMC"));
    let records = dmc.get(8..).unwrap_or_default().chunks_exact(10);
    records
        .take_while(|r| r[4] != 0)
        .map(|r| {
            let offset = u32::from_le_bytes([r[0], r[1], r[2], r[3]]) as usize;
            let (width, height) = (r[4] as usize, r[5] as usize);
            DecodedSprite {
                width,
                height,
                ox: r[8].into(),
                oy: r[9].into(),
                pixels: rle_decompress_zero_runs(&dac, offset, width * height),
            }
        })
        .collect()
}

impl SpriteAtlas {
    pub fn figure(&self, unit: &Unit, owner: usize) -> Option<&DecodedSprite> {
        self.figures.get(figure_of(unit, owner))?.as_ref()
    }

    /// Loads `MAP.COL`, `SK.COL`, and frame 0 of `B*.DMP`/`.DAT` and `*A.DMP`/`.DAT` in `game_dir`.
    pub fn load_from_game_dir(game_dir: &Path) -> Result<Self, AssetError> {
        let pal_path = if game_dir.join("MAP.COL").exists() {
            game_dir.join("MAP.COL")
        } else {
            game_dir.join("SK.COL")
        };
        let pal_bytes = std::fs::read(&pal_path).map_err(|e| AssetError::InvalidHeader(e.to_string()))?;
        let palette = Palette::parse(&pal_bytes)?;

        let battle_palette = if game_dir.join("SK.COL").exists() {
            let b = std::fs::read(game_dir.join("SK.COL"))
                .map_err(|e| AssetError::InvalidHeader(e.to_string()))?;
            Palette::parse(&b)?
        } else {
            palette.clone()
        };

        let mut battle_sprites = HashMap::new();
        let mut battle_sprites_z = HashMap::new();
        let mut battle_frames = HashMap::new();
        let mut battle_frames_z = HashMap::new();
        let mut battle_portraits_left = HashMap::new();
        let mut battle_portraits_right = HashMap::new();
        let mut battle_portraits_right_z = HashMap::new();
        let mut battle_portraits_left_z = HashMap::new();
        for ct in 0u8..16 {
            if let Some(stem) = battle_sprite_stem(ct) {
                let frames = load_sheet_frames(game_dir, stem, 100);
                if let Some(f0) = frames.first().cloned() {
                    battle_sprites.insert(ct, f0);
                }
                if !frames.is_empty() {
                    battle_frames.insert(ct, frames);
                }
                let z_stem = format!("{stem}Z");
                let frames_z = load_sheet_frames(game_dir, &z_stem, 100);
                if let Some(f0) = frames_z.first().cloned() {
                    battle_sprites_z.insert(ct, f0);
                }
                if !frames_z.is_empty() {
                    battle_frames_z.insert(ct, frames_z);
                }
            }
            if let Some(pstem) = portrait_sprite_stem(ct) {
                let fl = load_sheet_frames(game_dir, &format!("{pstem}FCL"), 4);
                if !fl.is_empty() {
                    battle_portraits_left.insert(ct, fl);
                }
                let fr = load_sheet_frames(game_dir, &format!("{pstem}FCR"), 4);
                if !fr.is_empty() {
                    battle_portraits_right.insert(ct, fr);
                }
                let zl = load_sheet_frames(game_dir, &format!("{pstem}FCZL"), 4);
                if !zl.is_empty() {
                    battle_portraits_left_z.insert(ct, zl);
                }
                let zr = load_sheet_frames(game_dir, &format!("{pstem}FCZR"), 4);
                if !zr.is_empty() {
                    battle_portraits_right_z.insert(ct, zr);
                }
            }
        }

        let mut proj_sprites = HashMap::new();
        for pstem in ["FIRAS", "ICEAS", "ILLAS", "THIAS", "VAMAS", "WATAS"] {
            let frames = load_sheet_frames(game_dir, pstem, 40);
            if !frames.is_empty() {
                proj_sprites.insert(pstem.to_string(), frames);
            }
        }

        let mut sktiles = Vec::new();
        for i in 1..=5 {
            let name = format!("SKTILE0{i}.GIF");
            if let Ok(bytes) = std::fs::read(game_dir.join(&name)) {
                if let Ok(gif) = GifImage::parse(&bytes) {
                    sktiles.push(gif);
                }
            }
        }

        let mut barren_tiles = Vec::new();
        for i in 1..=4 {
            let name = format!("BARREN0{i}.GIF");
            if let Ok(bytes) = std::fs::read(game_dir.join(&name)) {
                if let Ok(gif) = GifImage::parse(&bytes) {
                    barren_tiles.push(gif);
                }
            }
        }
        let mut sky_gifs = Vec::new();
        for terrain_idx in [0u8, 4, 8, 12] {
            if let Ok(gif) = load_battle_sky_gif(game_dir, terrain_idx) {
                sky_gifs.push(gif);
            }
        }
        let actbot = std::fs::read(game_dir.join("ACTBOT.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let overturn_gif = std::fs::read(game_dir.join("OVERTURN.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let bkgrnd2_gif = std::fs::read(game_dir.join("BKGRND2.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let bckgrid2_gif = std::fs::read(game_dir.join("BCKGRID2.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let tilenum_gif = std::fs::read(game_dir.join("TILENUM.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let sup1_gif = std::fs::read(game_dir.join("SUP1.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let charbord_gif = std::fs::read(game_dir.join("CHARBORD.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let options_gif = std::fs::read(game_dir.join("OPTIONS.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let keys_gif = std::fs::read(game_dir.join("KEYS.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let traplock_gif = std::fs::read(game_dir.join("TRAPLOCK.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let trapsup_gif = std::fs::read(game_dir.join("TRAPSUP.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let con_spec_gif = std::fs::read(game_dir.join("CON_SPEC.GIF"))
            .ok()
            .and_then(|b| GifImage::parse(&b).ok());
        let unit_stills = (0..29)
            .map(|i| {
                std::fs::read(game_dir.join(format!("STILL{i:02}.GIF")))
                    .ok()
                    .and_then(|b| GifImage::parse(&b).ok())
            })
            .collect();
        let unit_stilz = (0..16)
            .map(|i| {
                std::fs::read(game_dir.join(format!("STILZ{i:02}.GIF")))
                    .ok()
                    .and_then(|b| GifImage::parse(&b).ok())
            })
            .collect();

        let overs_frames = load_bdm_frames(game_dir, "OVERS");
        let sbuts_frames = load_bdm_frames(game_dir, "SBUTS");
        let line_frames = load_bdm_frames(game_dir, "LINE");
        let sface_frames = load_bdm_frames(game_dir, "SFACE");
        let outln_sprites = load_outln_sprites(game_dir);

        Ok(Self {
            palette,
            battle_palette,
            figures: load_sheet(game_dir, "ALLFB")?,
            battle_sprites,
            battle_sprites_z,
            battle_frames,
            battle_frames_z,
            battle_portraits_left,
            battle_portraits_right,
            battle_portraits_right_z,
            battle_portraits_left_z,
            shot_blood: false,
            proj_sprites,
            blood: ["BLDG", "BLDR", "BLDU", "BLDW"]
                .into_iter()
                .map(|stem| (stem, load_blood(game_dir, stem)))
                .collect(),
            sktiles,
            barren_tiles,
            sky_gifs,
            actbot,
            overturn_gif,
            bkgrnd2_gif,
            bckgrid2_gif,
            tilenum_gif,
            sup1_gif,
            charbord_gif,
            options_gif,
            voidback_gif: std::fs::read(game_dir.join("VOIDBACK.GIF")).ok().and_then(|b| GifImage::parse(&b).ok()),
            keys_gif,
            traplock_gif,
            trapsup_gif,
            con_spec_gif,
            heads: load_sheet_frames(game_dir, "SP_HD", 16),
            unit_stills,
            unit_stilz,
            overs_frames,
            sbuts_frames,
            line_frames,
            sface_frames,
            outln_sprites,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_real_board_sprites_and_palette() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let atlas = SpriteAtlas::load_from_game_dir(&game_dir).expect("load SpriteAtlas");
        let orc = atlas.figures[6].as_ref().expect("an Orc");
        assert!(orc.width > 0 && orc.height > 0);
        assert!(orc.pixels.len() >= orc.width * orc.height);
        let battle_wiz = atlas.battle_sprites.get(&0).expect("WIZA loaded");
        assert!(battle_wiz.width > 0 && battle_wiz.height > 0);
        assert_eq!(atlas.sky_gifs.len(), 4);

        let (dac, dmc) = load_char_dac_dmc(&game_dir, "BERS").expect("BERS.DAC/.DMC");
        assert!(!dac.is_empty());
        assert!(!dmc.records.is_empty());

        let sky = load_battle_sky_gif(&game_dir, 4).expect("SKY1.GIF");
        assert!(sky.width > 0 && sky.height > 0);
        assert_eq!(sky_gif_index(0), 0);
        assert_eq!(sky_gif_index(8), 2);
        assert_eq!(sky_gif_index(12), 3);
        assert_eq!(atlas.outln_sprites.len(), 49);
        assert_eq!(atlas.battle_portraits_left.get(&3).map(|v| v.len()), Some(4));
        assert_eq!(atlas.battle_portraits_right.get(&0).map(|v| v.len()), Some(4));
        assert_eq!(atlas.proj_sprites.len(), 6);
        assert!(atlas.blood.len() == 4 && atlas.blood.values().all(|sheet| sheet.len() == 98));
        assert!(!atlas.sface_frames.is_empty());

        // Everybody can be seen from the front and the back, frozen too, and every rock.
        for i in (0..30).chain(60..90).chain(95..=100) {
            let figure = atlas.figures[i].as_ref().unwrap_or_else(|| panic!("figure {i}"));
            assert!(figure.pixels.iter().any(|&p| p != 0), "figure {i} is blank");
        }
        // A sheet of the other kind is one stream, not one per picture.
        for ct in [0u8, 3, 6, 8, 14] {
            let stem = board_sprite_stem(ct).unwrap();
            let burning = load_sheet(&game_dir, stem).unwrap();
            assert!(burning.len() > 4 && burning.iter().flatten().all(|sp| sp.pixels.len() == sp.width * sp.height), "{stem}");
        }
    }

    #[test]
    fn units_stand_as_what_they_are() {
        let unit = |shown: u8, frozen: u8, zombie: u8| {
            let mut unit = Unit { raw: [0; 43] };
            (unit.raw[0x00], unit.raw[0x11], unit.raw[0x14]) = (shown, frozen, zombie);
            unit
        };
        assert_eq!([0, 1].map(|owner| figure_of(&unit(3, 0, 0), owner)), [7, 6]);
        assert_eq!(figure_of(&unit(33, 2, 0), 1), 66);
        assert_eq!(figure_of(&unit(3, 0, 1), 1), 112);
        assert_eq!(figure_of(&unit(97, 0, 0), 0), 97);
    }
}
