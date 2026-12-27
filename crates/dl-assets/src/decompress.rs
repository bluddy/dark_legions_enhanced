use crate::AssetError;

/// Decodes Dark Legions zero-RLE stream (`ExpandData` at `0x12B4C`).
///
/// - `0x00 <count>` emits `count` zero bytes.
/// - Any non-zero byte emits itself literally.
pub fn expand_data(src: &[u8]) -> Result<Vec<u8>, AssetError> {
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let b = src[i];
        if b == 0 {
            if i + 1 >= src.len() {
                return Err(AssetError::InvalidHeader(
                    "truncated zero-RLE run in ExpandData".to_string(),
                ));
            }
            let count = src[i + 1] as usize;
            out.resize(out.len() + count, 0);
            i += 2;
        } else {
            out.push(b);
            i += 1;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::FrameTable;
    use std::path::Path;

    #[test]
    fn expand_known_vectors() {
        assert_eq!(expand_data(&[]).unwrap(), Vec::<u8>::new());
        assert_eq!(expand_data(&[1, 0, 4, 2, 0, 0]).unwrap(), vec![1, 0, 0, 0, 0, 2]);
        assert!(expand_data(&[1, 0]).is_err());
    }

    #[test]
    fn expand_real_dat_and_bdt() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        for (data_name, meta_name, is_bdm) in [
            ("BBER.DAT", "BBER.DMP", false),
            ("DRBUT.BDT", "DRBUT.BDM", true),
        ] {
            let data_path = game_dir.join(data_name);
            let meta_path = game_dir.join(meta_name);
            if !data_path.exists() || !meta_path.exists() {
                continue;
            }
            let raw = std::fs::read(&data_path).unwrap();
            let expanded = expand_data(&raw).unwrap();
            let meta_bytes = std::fs::read(&meta_path).unwrap();
            let table = if is_bdm {
                FrameTable::parse_bdm(&meta_bytes).unwrap()
            } else {
                FrameTable::parse(&meta_bytes).unwrap()
            };
            let max_off = table.records.iter().map(|r| r.data_offset as usize).max().unwrap_or(0);
            assert!(
                expanded.len() > max_off,
                "{data_name}: expanded {} <= max frame offset {max_off}",
                expanded.len()
            );
        }
    }
}
