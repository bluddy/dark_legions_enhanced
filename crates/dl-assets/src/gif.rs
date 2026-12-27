//! Standard GIF87a/89a indexed image decoder (`gif_read` `0x102D8`).

use crate::AssetError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GifImage {
    pub width: u16,
    pub height: u16,
    pub palette: [[u8; 3]; 256],
    pub pixels: Vec<u8>,
}

impl GifImage {
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() < 13 {
            return Err(AssetError::TooShort {
                needed: 13,
                actual: bytes.len(),
            });
        }
        if &bytes[0..6] != b"GIF87a" && &bytes[0..6] != b"GIF89a" {
            return Err(AssetError::InvalidHeader("not a GIF87a/89a file".into()));
        }
        let lsd_w = u16::from_le_bytes([bytes[6], bytes[7]]);
        let lsd_h = u16::from_le_bytes([bytes[8], bytes[9]]);
        let packed = bytes[10];
        let mut pos = 13usize;

        let mut global_pal = [[0u8; 3]; 256];
        if (packed & 0x80) != 0 {
            let count = 1usize << ((packed & 0x07) + 1);
            if pos + count * 3 > bytes.len() {
                return Err(AssetError::TooShort {
                    needed: pos + count * 3,
                    actual: bytes.len(),
                });
            }
            for slot in global_pal.iter_mut().take(count) {
                *slot = [bytes[pos], bytes[pos + 1], bytes[pos + 2]];
                pos += 3;
            }
        }

        while pos < bytes.len() {
            match bytes[pos] {
                0x21 => {
                    // Extension block
                    pos += 2;
                    while pos < bytes.len() {
                        let sub_len = bytes[pos] as usize;
                        pos += 1;
                        if sub_len == 0 {
                            break;
                        }
                        pos = (pos + sub_len).min(bytes.len());
                    }
                }
                0x2C => {
                    // Image descriptor
                    if pos + 10 > bytes.len() {
                        return Err(AssetError::TooShort {
                            needed: pos + 10,
                            actual: bytes.len(),
                        });
                    }
                    let img_w = u16::from_le_bytes([bytes[pos + 5], bytes[pos + 6]]);
                    let img_h = u16::from_le_bytes([bytes[pos + 7], bytes[pos + 8]]);
                    let img_packed = bytes[pos + 9];
                    pos += 10;

                    let mut palette = global_pal;
                    if (img_packed & 0x80) != 0 {
                        let count = 1usize << ((img_packed & 0x07) + 1);
                        if pos + count * 3 > bytes.len() {
                            return Err(AssetError::TooShort {
                                needed: pos + count * 3,
                                actual: bytes.len(),
                            });
                        }
                        for slot in palette.iter_mut().take(count) {
                            *slot = [bytes[pos], bytes[pos + 1], bytes[pos + 2]];
                            pos += 3;
                        }
                    }

                    if pos >= bytes.len() {
                        return Err(AssetError::TooShort {
                            needed: pos + 1,
                            actual: bytes.len(),
                        });
                    }
                    let min_code_size = bytes[pos];
                    pos += 1;

                    let mut lzw_data = Vec::new();
                    while pos < bytes.len() {
                        let sub_len = bytes[pos] as usize;
                        pos += 1;
                        if sub_len == 0 {
                            break;
                        }
                        if pos + sub_len > bytes.len() {
                            return Err(AssetError::TooShort {
                                needed: pos + sub_len,
                                actual: bytes.len(),
                            });
                        }
                        lzw_data.extend_from_slice(&bytes[pos..pos + sub_len]);
                        pos += sub_len;
                    }

                    let w = if img_w > 0 { img_w } else { lsd_w };
                    let h = if img_h > 0 { img_h } else { lsd_h };
                    let raw = decode_lzw(min_code_size, &lzw_data, (w as usize) * (h as usize))?;
                    let pixels = if (img_packed & 0x40) != 0 {
                        deinterlace(&raw, w as usize, h as usize)
                    } else {
                        raw
                    };

                    return Ok(Self {
                        width: w,
                        height: h,
                        palette,
                        pixels,
                    });
                }
                0x3B => break,
                _ => pos += 1,
            }
        }

        Err(AssetError::InvalidHeader("no image descriptor in GIF".into()))
    }
}

fn deinterlace(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h];
    let mut src_y = 0usize;
    for &(start, step) in &[(0usize, 8usize), (4, 8), (2, 4), (1, 2)] {
        let mut y = start;
        while y < h && src_y < h {
            out[y * w..(y + 1) * w].copy_from_slice(&src[src_y * w..(src_y + 1) * w]);
            src_y += 1;
            y += step;
        }
    }
    out
}

fn decode_lzw(min_code_size: u8, data: &[u8], expected_len: usize) -> Result<Vec<u8>, AssetError> {
    if !(2..=8).contains(&min_code_size) {
        return Err(AssetError::InvalidHeader(format!(
            "invalid GIF LZW min_code_size: {min_code_size}"
        )));
    }
    let clear_code = 1usize << min_code_size;
    let eoi_code = clear_code + 1;

    let mut out = Vec::with_capacity(expected_len);
    let mut dict: Vec<(Option<usize>, u8)> = Vec::with_capacity(4096);

    let reset_dict = |dict: &mut Vec<(Option<usize>, u8)>| {
        dict.clear();
        for i in 0..clear_code {
            dict.push((None, i as u8));
        }
        dict.push((None, 0)); // clear
        dict.push((None, 0)); // eoi
    };

    reset_dict(&mut dict);
    let mut code_size = (min_code_size as usize) + 1;
    let mut next_code = eoi_code + 1;

    let mut bit_buf: u32 = 0;
    let mut bit_cnt: usize = 0;
    let mut byte_pos: usize = 0;
    let mut prev_code: Option<usize> = None;
    let mut stack: Vec<u8> = Vec::with_capacity(256);

    let read_code = |bit_buf: &mut u32,
                     bit_cnt: &mut usize,
                     byte_pos: &mut usize,
                     width: usize|
     -> Option<usize> {
        while *bit_cnt < width {
            if *byte_pos >= data.len() {
                return None;
            }
            *bit_buf |= (data[*byte_pos] as u32) << *bit_cnt;
            *bit_cnt += 8;
            *byte_pos += 1;
        }
        let code = (*bit_buf as usize) & ((1usize << width) - 1);
        *bit_buf >>= width;
        *bit_cnt -= width;
        Some(code)
    };

    let emit = |mut code: usize, dict: &[(Option<usize>, u8)], stack: &mut Vec<u8>, out: &mut Vec<u8>| -> u8 {
        stack.clear();
        loop {
            let (parent, ch) = dict[code];
            stack.push(ch);
            match parent {
                Some(p) => code = p,
                None => break,
            }
        }
        let first = *stack.last().unwrap();
        for &b in stack.iter().rev() {
            if out.len() < expected_len {
                out.push(b);
            }
        }
        first
    };

    while out.len() < expected_len {
        let Some(code) = read_code(&mut bit_buf, &mut bit_cnt, &mut byte_pos, code_size) else {
            break;
        };
        if code == clear_code {
            reset_dict(&mut dict);
            code_size = (min_code_size as usize) + 1;
            next_code = eoi_code + 1;
            prev_code = None;
            continue;
        }
        if code == eoi_code {
            break;
        }

        let first_char = if code < dict.len() {
            emit(code, &dict, &mut stack, &mut out)
        } else if code == next_code {
            let Some(pc) = prev_code else {
                break;
            };
            let first = emit(pc, &dict, &mut stack, &mut out);
            if out.len() < expected_len {
                out.push(first);
            }
            first
        } else {
            return Err(AssetError::InvalidHeader(format!(
                "corrupt GIF LZW code {code} (next {next_code})"
            )));
        };

        if let Some(pc) = prev_code {
            if next_code < 4096 {
                dict.push((Some(pc), first_char));
                next_code += 1;
                if next_code == (1usize << code_size) && code_size < 12 {
                    code_size += 1;
                }
            }
        }
        prev_code = Some(code);
    }

    if out.len() < expected_len {
        out.resize(expected_len, 0);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_real_menu_gifs() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        for name in ["SSI.GIF", "MAINSCR.GIF", "OPENDOOR.GIF", "LINKSUP.GIF"] {
            let path = game_dir.join(name);
            if !path.exists() {
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            let img = GifImage::parse(&bytes).unwrap();
            assert_eq!(img.width, 320, "{name}");
            assert_eq!(img.height, 200, "{name}");
            assert_eq!(img.pixels.len(), 320 * 200);
            assert!(img.pixels.iter().any(|&p| p != 0));
        }
    }
}
