//! Ctrl+S saves what the window shows as a PNG, in a `screenshots` folder.

use std::path::{Path, PathBuf};

use winit::keyboard::{KeyCode, ModifiersState};

/// Not one of the changeable keys: it works on every screen, and takes Ctrl.
pub fn is_shortcut(code: KeyCode, modifiers: ModifiersState) -> bool {
    code == KeyCode::KeyS && modifiers.control_key()
}

/// Writes `pixels`, each `0x00RRGGBB`, to the first unused name in `dir`.
pub fn save(dir: &Path, pixels: &[u32], width: u32, height: u32) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (path, file) = (1..10_000)
        .find_map(|n| {
            let path = dir.join(format!("shot{n:03}.png"));
            std::fs::File::create_new(&path).ok().map(|file| (path, file))
        })
        .ok_or("no free name for a screenshot")?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| p.to_be_bytes().into_iter().skip(1)).collect();
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&bytes).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshots_keep_their_colours_and_each_other() {
        let dir = std::env::temp_dir().join(format!("dl_shots_{}", std::process::id()));
        let first = save(&dir, &[0x0012_3456, 0x00AB_CDEF], 2, 1).unwrap();
        let second = save(&dir, &[0, 0], 2, 1).unwrap();
        assert_ne!(first, second);
        let decoder = png::Decoder::new(std::fs::File::open(&first).unwrap());
        let mut reader = decoder.read_info().unwrap();
        let mut bytes = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut bytes).unwrap();
        assert_eq!(bytes, [0x12, 0x34, 0x56, 0xAB, 0xCD, 0xEF]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
