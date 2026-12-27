//! Autodesk Animator Pro `.FLC` flic animation decoder (`read_flic_file`).

use crate::AssetError;

pub const FLC_MAGIC: u16 = 0xAF12;
pub const FLI_MAGIC: u16 = 0xAF11;
const CHUNK_PREFIX: u16 = 0xF100;
const CHUNK_FRAME: u16 = 0xF1FA;

const SUBCHUNK_COLOR_256: u16 = 4;
const SUBCHUNK_DELTA_FLC: u16 = 7;
const SUBCHUNK_COLOR_64: u16 = 11;
const SUBCHUNK_DELTA_FLI: u16 = 12;
const SUBCHUNK_BLACK: u16 = 13;
const SUBCHUNK_BYTE_RUN: u16 = 15;
const SUBCHUNK_LITERAL: u16 = 16;
const SUBCHUNK_PSTAMP: u16 = 18;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlcHeader {
    pub file_size: u32,
    pub magic: u16,
    pub frames: u16,
    pub width: u16,
    pub height: u16,
    pub depth: u16,
    pub flags: u16,
    pub speed_ms: u32,
    pub oframe1: u32,
    pub oframe2: u32,
}

impl FlcHeader {
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() < 128 {
            return Err(AssetError::TooShort {
                needed: 128,
                actual: bytes.len(),
            });
        }
        let file_size = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let magic = u16::from_le_bytes(bytes[4..6].try_into().unwrap());
        if magic != FLC_MAGIC && magic != FLI_MAGIC {
            return Err(AssetError::InvalidHeader(format!(
                "unexpected FLC magic: 0x{magic:04X}"
            )));
        }
        let frames = u16::from_le_bytes(bytes[6..8].try_into().unwrap());
        let width = u16::from_le_bytes(bytes[8..10].try_into().unwrap());
        let height = u16::from_le_bytes(bytes[10..12].try_into().unwrap());
        let depth = u16::from_le_bytes(bytes[12..14].try_into().unwrap());
        let flags = u16::from_le_bytes(bytes[14..16].try_into().unwrap());
        let raw_speed = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
        let speed_ms = if magic == FLI_MAGIC {
            raw_speed.max(1) * 14
        } else {
            raw_speed.max(1)
        };
        let oframe1 = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
        let oframe2 = u32::from_le_bytes(bytes[84..88].try_into().unwrap());

        if width == 0 || height == 0 {
            return Err(AssetError::InvalidHeader(format!(
                "invalid FLC dimensions: {width}x{height}"
            )));
        }

        Ok(Self {
            file_size,
            magic,
            frames,
            width,
            height,
            depth,
            flags,
            speed_ms,
            oframe1,
            oframe2,
        })
    }
}

/// Stateful `.FLC` decoder yielding 8-bit indexed frames + RGB8 palette.
#[derive(Debug, Clone)]
pub struct FlcDecoder<'a> {
    data: &'a [u8],
    pub header: FlcHeader,
    pos: usize,
    frame_index: u16,
    pub pixels: Vec<u8>,
    pub palette: [[u8; 3]; 256],
}

impl<'a> FlcDecoder<'a> {
    pub fn new(data: &'a [u8]) -> Result<Self, AssetError> {
        let header = FlcHeader::parse(data)?;
        let start_pos = if header.magic == FLC_MAGIC && header.oframe1 >= 128 {
            header.oframe1 as usize
        } else {
            128
        };
        if start_pos > data.len() {
            return Err(AssetError::TooShort {
                needed: start_pos,
                actual: data.len(),
            });
        }
        let len = (header.width as usize) * (header.height as usize);
        Ok(Self {
            data,
            header,
            pos: start_pos,
            frame_index: 0,
            pixels: vec![0u8; len],
            palette: [[0u8; 3]; 256],
        })
    }

    pub fn from_state(
        data: &'a [u8],
        pos: usize,
        frame_index: u16,
        pixels: Vec<u8>,
        palette: [[u8; 3]; 256],
    ) -> Result<Self, AssetError> {
        let header = FlcHeader::parse(data)?;
        Ok(Self {
            data,
            header,
            pos,
            frame_index,
            pixels,
            palette,
        })
    }

    pub fn current_pos(&self) -> usize {
        self.pos
    }

    pub fn current_frame_index(&self) -> u16 {
        self.frame_index
    }

    /// Resets playback to frame 0 (or `oframe2` if looping when available).
    pub fn reset(&mut self) {
        self.pos = if self.header.magic == FLC_MAGIC && self.header.oframe1 >= 128 {
            self.header.oframe1 as usize
        } else {
            128
        };
        self.frame_index = 0;
        self.pixels.fill(0);
    }

    /// Advances by one frame. Returns `Ok(true)` if a frame was decoded, `Ok(false)` at EOF.
    pub fn next_frame(&mut self) -> Result<bool, AssetError> {
        while self.pos + 16 <= self.data.len() {
            if self.frame_index >= self.header.frames {
                return Ok(false);
            }
            let csize = u32::from_le_bytes(self.data[self.pos..self.pos + 4].try_into().unwrap())
                as usize;
            let ctype = u16::from_le_bytes(self.data[self.pos + 4..self.pos + 6].try_into().unwrap());
            if csize < 6 || self.pos + csize > self.data.len() {
                return Err(AssetError::InvalidHeader(format!(
                    "bad FLC chunk size {csize} at 0x{:X}",
                    self.pos
                )));
            }
            let chunk = &self.data[self.pos..self.pos + csize];
            self.pos += csize;

            if ctype == CHUNK_PREFIX {
                continue;
            }
            if ctype != CHUNK_FRAME {
                continue;
            }

            let subchunks = u16::from_le_bytes(chunk[6..8].try_into().unwrap());
            let mut spos = 16usize;
            for _ in 0..subchunks {
                if spos + 6 > chunk.len() {
                    return Err(AssetError::InvalidHeader("truncated FLC subchunk header".into()));
                }
                let ssize =
                    u32::from_le_bytes(chunk[spos..spos + 4].try_into().unwrap()) as usize;
                let stype = u16::from_le_bytes(chunk[spos + 4..spos + 6].try_into().unwrap());
                if ssize < 6 || spos + ssize > chunk.len() {
                    return Err(AssetError::InvalidHeader(format!(
                        "bad FLC subchunk size {ssize} (type {stype})"
                    )));
                }
                let payload = &chunk[spos + 6..spos + ssize];
                spos += ssize;
                self.apply_subchunk(stype, payload)?;
            }
            self.frame_index += 1;
            return Ok(true);
        }
        Ok(false)
    }

    fn apply_subchunk(&mut self, stype: u16, payload: &[u8]) -> Result<(), AssetError> {
        let w = self.header.width as usize;
        let h = self.header.height as usize;
        match stype {
            SUBCHUNK_COLOR_256 => self.decode_palette(payload, false),
            SUBCHUNK_COLOR_64 => self.decode_palette(payload, true),
            SUBCHUNK_BLACK => {
                self.pixels.fill(0);
                Ok(())
            }
            SUBCHUNK_LITERAL => {
                let n = (w * h).min(payload.len());
                self.pixels[..n].copy_from_slice(&payload[..n]);
                Ok(())
            }
            SUBCHUNK_BYTE_RUN => self.decode_byte_run(payload, w, h),
            SUBCHUNK_DELTA_FLC => self.decode_delta_flc(payload, w, h),
            SUBCHUNK_DELTA_FLI => self.decode_delta_fli(payload, w, h),
            SUBCHUNK_PSTAMP => Ok(()),
            _ => Ok(()),
        }
    }

    fn decode_palette(&mut self, payload: &[u8], shift6: bool) -> Result<(), AssetError> {
        if payload.len() < 2 {
            return Err(AssetError::InvalidHeader("short FLC palette chunk".into()));
        }
        let packets = u16::from_le_bytes(payload[0..2].try_into().unwrap());
        let mut p = 2usize;
        let mut color_idx = 0usize;
        for _ in 0..packets {
            if p + 2 > payload.len() {
                break;
            }
            let skip = payload[p] as usize;
            let raw_count = payload[p + 1] as usize;
            p += 2;
            color_idx = (color_idx + skip) & 0xFF;
            let count = if raw_count == 0 { 256 } else { raw_count };
            for _ in 0..count {
                if p + 3 > payload.len() {
                    break;
                }
                let mut r = payload[p];
                let mut g = payload[p + 1];
                let mut b = payload[p + 2];
                if shift6 {
                    r = (r & 0x3F) << 2;
                    g = (g & 0x3F) << 2;
                    b = (b & 0x3F) << 2;
                }
                self.palette[color_idx] = [r, g, b];
                color_idx = (color_idx + 1) & 0xFF;
                p += 3;
            }
        }
        Ok(())
    }

    fn decode_byte_run(&mut self, payload: &[u8], w: usize, h: usize) -> Result<(), AssetError> {
        let mut p = 0usize;
        for y in 0..h {
            if p >= payload.len() {
                break;
            }
            let _packet_count = payload[p];
            p += 1;
            let row_start = y * w;
            let mut x = 0usize;
            while x < w && p < payload.len() {
                let count = payload[p] as i8;
                p += 1;
                if count < 0 {
                    let n = ((-count) as usize).min(w - x).min(payload.len() - p);
                    self.pixels[row_start + x..row_start + x + n]
                        .copy_from_slice(&payload[p..p + n]);
                    p += (-count) as usize;
                    x += (-count) as usize;
                } else {
                    if p >= payload.len() {
                        break;
                    }
                    let val = payload[p];
                    p += 1;
                    let n = (count as usize).min(w - x);
                    self.pixels[row_start + x..row_start + x + n].fill(val);
                    x += count as usize;
                }
            }
        }
        Ok(())
    }

    fn decode_delta_flc(&mut self, payload: &[u8], w: usize, h: usize) -> Result<(), AssetError> {
        if payload.len() < 2 {
            return Err(AssetError::InvalidHeader("short DELTA_FLC chunk".into()));
        }
        let num_lines = u16::from_le_bytes(payload[0..2].try_into().unwrap());
        let mut p = 2usize;
        let mut y = 0usize;
        let mut lines_done = 0u16;

        while lines_done < num_lines && y < h && p + 2 <= payload.len() {
            let word = u16::from_le_bytes(payload[p..p + 2].try_into().unwrap());
            p += 2;
            match word & 0xC000 {
                0xC000 => {
                    let skip = (-(word as i16)) as usize;
                    y += skip;
                    continue;
                }
                0x4000 => {
                    // Low byte is last pixel of current line (for odd-width frames).
                    let row_start = y * w;
                    if w > 0 {
                        self.pixels[row_start + w - 1] = (word & 0xFF) as u8;
                    }
                    continue;
                }
                0x8000 => {
                    // Undefined opcode in spec; treat as packet count 0.
                    y += 1;
                    lines_done += 1;
                    continue;
                }
                _ => {}
            }

            let packets = word;
            let row_start = y * w;
            let mut x = 0usize;
            for _ in 0..packets {
                if p + 2 > payload.len() {
                    break;
                }
                x += payload[p] as usize;
                let count = payload[p + 1] as i8;
                p += 2;
                if count >= 0 {
                    let words = count as usize;
                    for _ in 0..words {
                        if p + 2 > payload.len() {
                            break;
                        }
                        if x + 1 < w {
                            self.pixels[row_start + x] = payload[p];
                            self.pixels[row_start + x + 1] = payload[p + 1];
                        } else if x < w {
                            self.pixels[row_start + x] = payload[p];
                        }
                        x += 2;
                        p += 2;
                    }
                } else {
                    let words = (-count) as usize;
                    if p + 2 > payload.len() {
                        break;
                    }
                    let lo = payload[p];
                    let hi = payload[p + 1];
                    p += 2;
                    for _ in 0..words {
                        if x + 1 < w {
                            self.pixels[row_start + x] = lo;
                            self.pixels[row_start + x + 1] = hi;
                        } else if x < w {
                            self.pixels[row_start + x] = lo;
                        }
                        x += 2;
                    }
                }
            }
            y += 1;
            lines_done += 1;
        }
        Ok(())
    }

    fn decode_delta_fli(&mut self, payload: &[u8], w: usize, h: usize) -> Result<(), AssetError> {
        if payload.len() < 4 {
            return Err(AssetError::InvalidHeader("short DELTA_FLI chunk".into()));
        }
        let start_y = u16::from_le_bytes(payload[0..2].try_into().unwrap()) as usize;
        let num_lines = u16::from_le_bytes(payload[2..4].try_into().unwrap()) as usize;
        let mut p = 4usize;
        for line in 0..num_lines {
            let y = start_y + line;
            if y >= h || p >= payload.len() {
                break;
            }
            let packets = payload[p] as usize;
            p += 1;
            let row_start = y * w;
            let mut x = 0usize;
            for _ in 0..packets {
                if p + 2 > payload.len() {
                    break;
                }
                x += payload[p] as usize;
                let count = payload[p + 1] as i8;
                p += 2;
                if count >= 0 {
                    let n = (count as usize).min(w.saturating_sub(x)).min(payload.len() - p);
                    self.pixels[row_start + x..row_start + x + n]
                        .copy_from_slice(&payload[p..p + n]);
                    p += count as usize;
                    x += count as usize;
                } else {
                    if p >= payload.len() {
                        break;
                    }
                    let val = payload[p];
                    p += 1;
                    let n = ((-count) as usize).min(w.saturating_sub(x));
                    self.pixels[row_start + x..row_start + x + n].fill(val);
                    x += (-count) as usize;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn decode_all_real_flc_files() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        for (name, expected_frames) in [
            ("DOORS03.FLC", 18u16),
            ("DL_INTRO.FLC", 624u16),
            ("INTFINC.FLC", 450u16),
        ] {
            let path = game_dir.join(name);
            if !path.exists() {
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            let mut dec = FlcDecoder::new(&bytes).unwrap();
            assert_eq!(dec.header.width, 320);
            assert_eq!(dec.header.height, 200);
            assert_eq!(dec.header.frames, expected_frames);

            let mut decoded = 0u16;
            while dec.next_frame().unwrap() {
                decoded += 1;
            }
            assert_eq!(decoded, expected_frames, "{name} frame count mismatch");
            assert!(
                dec.palette.iter().any(|rgb| *rgb != [0, 0, 0]),
                "{name} palette should be non-black"
            );
            assert!(
                dec.pixels.iter().any(|&px| px != 0),
                "{name} pixels should be non-zero"
            );
        }
    }
}
