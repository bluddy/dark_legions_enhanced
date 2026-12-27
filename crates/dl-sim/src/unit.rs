use dl_assets::AssetError;

pub const UNIT_SIZE: usize = 43; // 0x2B
pub const MAX_UNITS_PER_PLAYER: usize = 100;
pub const PLAYER_UNITS_SIZE: usize = 0x1118; // 4,376 bytes
pub const PLAYER_UNITS_HEADER: usize = 8;

/// Types of a Troll turned to rock (`0x1CF88`).
pub const ROCKS: std::ops::RangeInclusive<u8> = 95..=100;

/// 43-byte (`0x2B`) strategic `Unit` record (`docs/architecture/board_and_units.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub raw: [u8; UNIT_SIZE],
}

impl Unit {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() != UNIT_SIZE {
            return Err(AssetError::InvalidSize {
                expected: UNIT_SIZE,
                actual: bytes.len(),
            });
        }
        Ok(Self {
            raw: bytes.try_into().unwrap(),
        })
    }

    /// What the unit is now: a Shape Shifter's form, 30 more while frozen, 95 and up as a rock.
    pub fn char_type(&self) -> u8 {
        self.raw[0x00]
    }
    /// What the unit was bought as, which decides its special power.
    pub fn true_type(&self) -> u8 {
        self.raw[0x01]
    }
    /// The character it looks and fights like, frozen, turned to rock or not.
    pub fn form(&self) -> u8 {
        let form = if self.is_frozen() { self.raw[0x00].saturating_sub(30) } else { self.raw[0x00] };
        if form > 15 { self.true_type() } else { form }
    }
    pub fn is_rock(&self) -> bool {
        ROCKS.contains(&self.raw[0x00])
    }
    /// An unused slot. A Wizard's types are both 0, so they do not tell.
    pub fn is_empty(&self) -> bool {
        self.max_hp() == 0
    }
    /// Sees traps, Phantoms and illusions: a Seer, not an imitation of one.
    pub fn is_true_seer(&self) -> bool {
        self.char_type() == 7 && !self.is_illusion() && !self.is_zombie() && self.state_flag_02() == 0
    }
    /// Whether it has moved this turn.
    pub fn has_moved(&self) -> bool {
        self.raw[0x13] != 0
    }
    pub fn set_moved(&mut self, moved: bool) {
        self.raw[0x13] = moved.into();
    }
    pub fn hp(&self) -> u8 {
        self.raw[0x05]
    }
    pub fn set_hp(&mut self, v: u8) {
        self.raw[0x05] = v;
    }
    pub fn max_hp(&self) -> u8 {
        self.raw[0x06]
    }
    pub fn set_max_hp(&mut self, max_hp: u8) {
        self.raw[0x06] = max_hp;
    }
    pub fn revitalization(&self) -> i8 {
        self.raw[0x07] as i8
    }
    pub fn set_revitalization(&mut self, regen: i8) {
        self.raw[0x07] = regen as u8;
    }
    pub fn stamina(&self) -> u8 {
        self.raw[0x08]
    }
    pub fn stamina_regen_delay(&self) -> u8 {
        self.raw[0x0A]
    }
    pub fn strength(&self) -> u8 {
        self.raw[0x0B]
    }
    pub fn set_char_type(&mut self, char_type: u8) {
        self.raw[0x00] = char_type;
    }
    pub fn upkeep_damage(&self) -> u8 {
        self.raw[0x0D]
    }
    pub fn is_insane(&self) -> bool {
        self.raw[0x0E] != 0
    }
    pub fn set_is_insane(&mut self, insane: bool) {
        self.raw[0x0E] = if insane { 1 } else { 0 };
    }
    pub fn move_points(&self) -> u8 {
        self.raw[0x10]
    }
    pub fn set_move_points(&mut self, moves: u8) {
        self.raw[0x10] = moves;
    }
    pub fn is_frozen(&self) -> bool {
        self.raw[0x11] != 0
    }
    pub fn frozen_turns(&self) -> u8 {
        self.raw[0x11]
    }
    pub fn set_frozen_turns(&mut self, turns: u8) {
        self.raw[0x11] = turns;
    }
    /// Set on a Shape Shifter: it has none of its form's powers on the board.
    pub fn state_flag_02(&self) -> u8 {
        self.raw[0x02]
    }
    pub fn is_zombie(&self) -> bool {
        self.raw[0x14] != 0
    }
    pub fn is_illusion(&self) -> bool {
        self.raw[0x15] == 1
    }
    pub fn state_flag_15(&self) -> u8 {
        self.raw[0x15]
    }
    pub fn set_state_flag_15(&mut self, flag: u8) {
        self.raw[0x15] = flag;
    }
    pub fn rings(&self) -> &[u8] {
        &self.raw[0x16..0x1C]
    }
    pub fn x(&self) -> i16 {
        i16::from_le_bytes(self.raw[0x1C..0x1E].try_into().unwrap())
    }
    pub fn set_x(&mut self, x: i16) {
        self.raw[0x1C..0x1E].copy_from_slice(&x.to_le_bytes());
    }
    pub fn y(&self) -> i16 {
        i16::from_le_bytes(self.raw[0x20..0x22].try_into().unwrap())
    }
    pub fn set_y(&mut self, y: i16) {
        self.raw[0x20..0x22].copy_from_slice(&y.to_le_bytes());
    }
    /// Zeroes all 43 bytes of this unit slot (`unit_remove_from_board` at `0x3C888`).
    pub fn clear(&mut self) {
        self.raw.fill(0);
    }
}

/// 4,376-byte (`0x1118`) `PlayerUnits` block: 8B header + 100 x 43B `Unit` + 68B tail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerUnits {
    pub remaining_credits: i32,
    pub num_units: i32,
    pub units: Vec<Unit>,
    pub tail: Vec<u8>,
}

impl PlayerUnits {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() != PLAYER_UNITS_SIZE {
            return Err(AssetError::InvalidSize {
                expected: PLAYER_UNITS_SIZE,
                actual: bytes.len(),
            });
        }
        let remaining_credits = i32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let num_units = i32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let mut units = Vec::with_capacity(MAX_UNITS_PER_PLAYER);
        for i in 0..MAX_UNITS_PER_PLAYER {
            let off = PLAYER_UNITS_HEADER + i * UNIT_SIZE;
            units.push(Unit::from_bytes(&bytes[off..off + UNIT_SIZE])?);
        }
        let tail_start = PLAYER_UNITS_HEADER + MAX_UNITS_PER_PLAYER * UNIT_SIZE;
        let tail = bytes[tail_start..].to_vec();
        Ok(Self {
            remaining_credits,
            num_units,
            units,
            tail,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(PLAYER_UNITS_SIZE);
        out.extend_from_slice(&self.remaining_credits.to_le_bytes());
        out.extend_from_slice(&self.num_units.to_le_bytes());
        for u in &self.units {
            out.extend_from_slice(&u.raw);
        }
        out.extend_from_slice(&self.tail);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dl_assets::save::SavedArmy;
    use std::path::Path;

    #[test]
    fn roundtrip_player_units_from_real_armies() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        if !game_dir.exists() {
            return;
        }
        for i in 0..9 {
            let p = game_dir.join(format!("SLOT{i}.ARM"));
            if !p.exists() {
                continue;
            }
            let arm = SavedArmy::parse(&std::fs::read(&p).unwrap()).unwrap();
            let pu = PlayerUnits::from_bytes(&arm.player_units_raw).unwrap();
            assert_eq!(pu.units.len(), MAX_UNITS_PER_PLAYER);
            assert_eq!(pu.to_bytes(), arm.player_units_raw);
        }
    }
}
