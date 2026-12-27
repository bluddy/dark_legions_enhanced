//! HMI `.HMP` (Human Machine Interfaces MIDI) parser and Standard MIDI File (`SMF`) converter.
//!
//! Verified against all 14 `game/*.HMP` files:
//! - `0x00..0x20`: `HMIMIDIP` magic (32-byte header string)
//! - `0x30`: `num_tracks: u32`
//! - `0x38`: ticks per second, always 120. No file changes its speed.
//! - `0x3C`: length in seconds. Right for G, NO, GO and DA, and off for the others.
//! - `0x308`: sequence of `num_tracks` chunks, each with a 12-byte header
//!   `(chunk_num: u32, chunk_len: u32, track_num: u32)` followed by `chunk_len - 12`
//!   bytes of HMI MIDI events using LSB-first 7-bit VLQ deltas (bit 7 `0x80` set on last byte).

use crate::AssetError;

pub const HMP_MAGIC: &[u8; 8] = b"HMIMIDIP";
pub const HMP_TRACKS_OFFSET: usize = 0x308;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HmpTrack {
    pub track_num: u32,
    pub raw_events: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HmpSong {
    pub num_tracks: u32,
    pub ticks_per_second: u16,
    pub tracks: Vec<HmpTrack>,
}

impl HmpSong {
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() < HMP_TRACKS_OFFSET {
            return Err(AssetError::TooShort {
                needed: HMP_TRACKS_OFFSET,
                actual: bytes.len(),
            });
        }
        if &bytes[0..8] != HMP_MAGIC {
            return Err(AssetError::InvalidHeader("expected HMIMIDIP magic".to_string()));
        }

        let num_tracks = u32::from_le_bytes(bytes[0x30..0x34].try_into().unwrap());
        let ticks_per_second = u32::from_le_bytes(bytes[0x38..0x3C].try_into().unwrap()) as u16;

        let mut pos = HMP_TRACKS_OFFSET;
        let mut tracks = Vec::with_capacity(num_tracks as usize);

        for _ in 0..num_tracks {
            if pos + 12 > bytes.len() {
                return Err(AssetError::TooShort {
                    needed: pos + 12,
                    actual: bytes.len(),
                });
            }
            let chunk_len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            let track_num = u32::from_le_bytes(bytes[pos + 8..pos + 12].try_into().unwrap());
            if chunk_len < 12 || pos + chunk_len > bytes.len() {
                return Err(AssetError::InvalidHeader(format!(
                    "invalid HMP chunk_len {chunk_len} at 0x{pos:X}"
                )));
            }
            let raw_events = bytes[pos + 12..pos + chunk_len].to_vec();
            tracks.push(HmpTrack {
                track_num,
                raw_events,
            });
            pos += chunk_len;
        }

        Ok(Self {
            num_tracks,
            ticks_per_second: ticks_per_second.max(2),
            tracks,
        })
    }

    /// Converts this `.HMP` song into a Standard MIDI File (`MThd` + `MTrk`) byte stream.
    pub fn to_smf(&self) -> Result<Vec<u8>, AssetError> {
        let mut out = Vec::new();
        out.extend_from_slice(b"MThd");
        out.extend_from_slice(&6u32.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes()); // format 1
        out.extend_from_slice(&(self.tracks.len() as u16).to_be_bytes());
        // A beat lasts half a second unless a file says otherwise, and none does.
        out.extend_from_slice(&(self.ticks_per_second / 2).to_be_bytes());

        for trk in &self.tracks {
            let smf_track = convert_hmp_track_to_smf(&trk.raw_events)?;
            out.extend_from_slice(b"MTrk");
            out.extend_from_slice(&(smf_track.len() as u32).to_be_bytes());
            out.extend_from_slice(&smf_track);
        }
        Ok(out)
    }
}

fn read_hmi_vlq(data: &[u8], pos: &mut usize) -> Result<u32, AssetError> {
    let mut val = 0u32;
    let mut shift = 0u32;
    loop {
        if *pos >= data.len() {
            return Err(AssetError::InvalidHeader("truncated HMI VLQ".to_string()));
        }
        let b = data[*pos];
        *pos += 1;
        val |= ((b & 0x7F) as u32) << shift;
        if (b & 0x80) != 0 {
            return Ok(val);
        }
        shift += 7;
        if shift >= 28 {
            return Err(AssetError::InvalidHeader("overflow HMI VLQ".to_string()));
        }
    }
}

fn write_smf_vlq(out: &mut Vec<u8>, mut val: u32) {
    let mut buf = [0u8; 5];
    let mut idx = 0;
    buf[idx] = (val & 0x7F) as u8;
    idx += 1;
    val >>= 7;
    while val > 0 {
        buf[idx] = ((val & 0x7F) as u8) | 0x80;
        idx += 1;
        val >>= 7;
    }
    for i in (0..idx).rev() {
        out.push(buf[i]);
    }
}

fn read_smf_vlq(data: &[u8], pos: &mut usize) -> Result<u32, AssetError> {
    let mut val = 0u32;
    for _ in 0..4 {
        if *pos >= data.len() {
            return Err(AssetError::InvalidHeader("truncated meta length".to_string()));
        }
        let b = data[*pos];
        *pos += 1;
        val = (val << 7) | ((b & 0x7F) as u32);
        if (b & 0x80) == 0 {
            return Ok(val);
        }
    }
    Err(AssetError::InvalidHeader("overflow meta length".to_string()))
}

fn convert_hmp_track_to_smf(src: &[u8]) -> Result<Vec<u8>, AssetError> {
    let mut out = Vec::with_capacity(src.len());
    let mut pos = 0usize;
    let mut running_status: u8 = 0;

    while pos < src.len() {
        let delta = read_hmi_vlq(src, &mut pos)?;
        write_smf_vlq(&mut out, delta);

        if pos >= src.len() {
            break;
        }
        let mut status = src[pos];
        if status < 0x80 {
            if running_status == 0 {
                return Err(AssetError::InvalidHeader("missing running status".to_string()));
            }
            status = running_status;
        } else {
            pos += 1;
            if status < 0xF0 {
                running_status = status;
            }
            out.push(status);
        }

        if status == 0xFF {
            if pos >= src.len() {
                return Err(AssetError::InvalidHeader("truncated meta event".to_string()));
            }
            let meta_type = src[pos];
            pos += 1;
            out.push(meta_type);
            let len = read_smf_vlq(src, &mut pos)? as usize;
            write_smf_vlq(&mut out, len as u32);
            if pos + len > src.len() {
                return Err(AssetError::InvalidHeader("truncated meta payload".to_string()));
            }
            out.extend_from_slice(&src[pos..pos + len]);
            pos += len;
            if meta_type == 0x2F {
                break;
            }
        } else if status == 0xF0 || status == 0xF7 {
            let len = read_smf_vlq(src, &mut pos)? as usize;
            write_smf_vlq(&mut out, len as u32);
            if pos + len > src.len() {
                return Err(AssetError::InvalidHeader("truncated sysex payload".to_string()));
            }
            out.extend_from_slice(&src[pos..pos + len]);
            pos += len;
        } else {
            let data_bytes = match status & 0xF0 {
                0xC0 | 0xD0 => 1,
                _ => 2,
            };
            if pos + data_bytes > src.len() {
                return Err(AssetError::InvalidHeader("truncated MIDI channel event".to_string()));
            }
            out.extend_from_slice(&src[pos..pos + data_bytes]);
            pos += data_bytes;
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_and_convert_all_real_hmp_files() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let mut count = 0;
        for entry in std::fs::read_dir(&game_dir).expect("read game dir") {
            let path = entry.unwrap().path();
            if path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("HMP"))
                .unwrap_or(false)
            {
                let bytes = std::fs::read(&path).unwrap();
                let song = HmpSong::parse(&bytes).unwrap_or_else(|e| {
                    panic!("failed to parse {:?}: {e}", path.file_name())
                });
                assert!(!song.tracks.is_empty());
                let smf = song.to_smf().unwrap_or_else(|e| {
                    panic!("failed to convert {:?} to SMF: {e}", path.file_name())
                });
                assert_eq!(&smf[0..4], b"MThd");
                count += 1;
            }
        }
        assert_eq!(count, 14);
    }
}
