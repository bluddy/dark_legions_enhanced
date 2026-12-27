use crate::AssetError;

pub const MAP_FILE_SIZE: usize = 16_012;
pub const MAX_MAP_DIM: u32 = 100;
pub const TERRAIN_GRID_BYTES: usize = 10_000;
pub const MAX_MAP_OBJECTS: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapObject {
    pub obj_type: u16,
    pub x: i16,
    pub y: i16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrategicMap {
    pub width: u32,
    pub height: u32,
    pub terrain: Vec<u8>,
    pub objects: Vec<MapObject>,
}

impl StrategicMap {
    /// Parses a 16,012-byte `.MAP` file (`map_read_0` at `0x436F4`).
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() != MAP_FILE_SIZE {
            return Err(AssetError::InvalidSize {
                expected: MAP_FILE_SIZE,
                actual: bytes.len(),
            });
        }
        let width = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let height = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if width == 0 || height == 0 || width > MAX_MAP_DIM || height > MAX_MAP_DIM {
            return Err(AssetError::InvalidHeader(format!(
                "invalid map dimensions {width}x{height}"
            )));
        }
        let terrain = bytes[8..8 + TERRAIN_GRID_BYTES].to_vec();
        let num_objects = i32::from_le_bytes(
            bytes[8 + TERRAIN_GRID_BYTES..12 + TERRAIN_GRID_BYTES]
                .try_into()
                .unwrap(),
        );
        if num_objects < 0 || num_objects as usize > MAX_MAP_OBJECTS {
            return Err(AssetError::InvalidHeader(format!(
                "invalid map object count {num_objects}"
            )));
        }
        let obj_base = 12 + TERRAIN_GRID_BYTES;
        let mut objects = Vec::with_capacity(num_objects as usize);
        for i in 0..num_objects as usize {
            let off = obj_base + i * 6;
            let obj_type = u16::from_le_bytes(bytes[off..off + 2].try_into().unwrap());
            let x = i16::from_le_bytes(bytes[off + 2..off + 4].try_into().unwrap());
            let y = i16::from_le_bytes(bytes[off + 4..off + 6].try_into().unwrap());
            objects.push(MapObject { obj_type, x, y });
        }
        Ok(Self {
            width,
            height,
            terrain,
            objects,
        })
    }

    /// The map as a `.MAP` file has it. Objects past the thousand it has room for are left out.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(MAP_FILE_SIZE);
        bytes.extend(self.width.to_le_bytes());
        bytes.extend(self.height.to_le_bytes());
        bytes.extend(&self.terrain);
        bytes.resize(8 + TERRAIN_GRID_BYTES, 0);
        let objects = &self.objects[..self.objects.len().min(MAX_MAP_OBJECTS)];
        bytes.extend((objects.len() as i32).to_le_bytes());
        for object in objects {
            bytes.extend(object.obj_type.to_le_bytes());
            bytes.extend(object.x.to_le_bytes());
            bytes.extend(object.y.to_le_bytes());
        }
        bytes.resize(MAP_FILE_SIZE, 0);
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_all_real_maps() {
        let maps_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game/MAPS");
        if !maps_dir.exists() {
            return;
        }
        let mut count = 0;
        for entry in std::fs::read_dir(&maps_dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) == Some("MAP") {
                let bytes = std::fs::read(&path).unwrap();
                let map = StrategicMap::parse(&bytes).unwrap();
                assert_eq!(StrategicMap::parse(&map.to_bytes()).unwrap(), map, "{path:?}");
                assert!(map.width <= MAX_MAP_DIM && map.height <= MAX_MAP_DIM);
                assert_eq!(map.terrain.len(), TERRAIN_GRID_BYTES);
                count += 1;
            }
        }
        assert!(count > 0);
    }
}
