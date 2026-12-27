//! Base character templates (`unk_97D3C`, 16 x 22 bytes in `DL.EXE`).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CharType {
    Wizard = 0,
    Illusionist = 1,
    Conjurer = 2,
    Orc = 3,
    Berserker = 4,
    Phantom = 5,
    Troll = 6,
    Seer = 7,
    Templar = 8,
    WaterElemental = 9,
    FireElemental = 10,
    Thief = 11,
    Vampire = 12,
    Wraith = 13,
    Demon = 14,
    ShapeShifter = 15,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharTemplate {
    pub char_type: CharType,
    pub max_life_force: u8,
    pub revitalization: i8,
    pub stamina: u8,
    pub stamina_regen_delay: u8,
    pub strength: u8,
    pub agility: u8,
    pub move_points: u8,
}

impl CharTemplate {
    pub const fn stamina_regen(&self) -> u8 {
        100 - self.stamina_regen_delay
    }
}

/// Exact values from `unk_97D3C` (`0x97D3C..0x97E9B`).
pub const CHAR_TEMPLATES: [CharTemplate; 16] = [
    CharTemplate { char_type: CharType::Wizard,         max_life_force: 30,  revitalization: 2,  stamina: 30, stamina_regen_delay: 20, strength: 3,  agility: 4, move_points: 3 },
    CharTemplate { char_type: CharType::Illusionist,    max_life_force: 40,  revitalization: 2,  stamina: 30, stamina_regen_delay: 20, strength: 2,  agility: 4, move_points: 3 },
    CharTemplate { char_type: CharType::Conjurer,       max_life_force: 30,  revitalization: 1,  stamina: 30, stamina_regen_delay: 20, strength: 2,  agility: 4, move_points: 3 },
    CharTemplate { char_type: CharType::Orc,            max_life_force: 50,  revitalization: 2,  stamina: 30, stamina_regen_delay: 20, strength: 3,  agility: 4, move_points: 4 },
    CharTemplate { char_type: CharType::Berserker,      max_life_force: 50,  revitalization: 2,  stamina: 30, stamina_regen_delay: 20, strength: 3,  agility: 5, move_points: 4 },
    CharTemplate { char_type: CharType::Phantom,        max_life_force: 70,  revitalization: 2,  stamina: 15, stamina_regen_delay: 30, strength: 3,  agility: 4, move_points: 3 },
    CharTemplate { char_type: CharType::Troll,          max_life_force: 90,  revitalization: 10, stamina: 20, stamina_regen_delay: 5,  strength: 6,  agility: 4, move_points: 2 },
    CharTemplate { char_type: CharType::Seer,           max_life_force: 20,  revitalization: 2,  stamina: 30, stamina_regen_delay: 30, strength: 1,  agility: 4, move_points: 4 },
    CharTemplate { char_type: CharType::Templar,        max_life_force: 25,  revitalization: 2,  stamina: 30, stamina_regen_delay: 20, strength: 2,  agility: 5, move_points: 4 },
    CharTemplate { char_type: CharType::WaterElemental, max_life_force: 65,  revitalization: 6,  stamina: 30, stamina_regen_delay: 20, strength: 6,  agility: 6, move_points: 4 },
    CharTemplate { char_type: CharType::FireElemental,  max_life_force: 60,  revitalization: 8,  stamina: 20, stamina_regen_delay: 20, strength: 5,  agility: 6, move_points: 5 },
    CharTemplate { char_type: CharType::Thief,          max_life_force: 25,  revitalization: 2,  stamina: 30, stamina_regen_delay: 20, strength: 2,  agility: 7, move_points: 4 },
    CharTemplate { char_type: CharType::Vampire,        max_life_force: 150, revitalization: -5, stamina: 30, stamina_regen_delay: 20, strength: 5,  agility: 5, move_points: 5 },
    CharTemplate { char_type: CharType::Wraith,         max_life_force: 100, revitalization: 0,  stamina: 30, stamina_regen_delay: 20, strength: 5,  agility: 7, move_points: 4 },
    CharTemplate { char_type: CharType::Demon,          max_life_force: 100, revitalization: 6,  stamina: 30, stamina_regen_delay: 10, strength: 10, agility: 7, move_points: 4 },
    CharTemplate { char_type: CharType::ShapeShifter,   max_life_force: 50,  revitalization: 2,  stamina: 30, stamina_regen_delay: 20, strength: 3,  agility: 5, move_points: 4 },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_indices_and_stats_match_og() {
        for (i, t) in CHAR_TEMPLATES.iter().enumerate() {
            assert_eq!(t.char_type as usize, i);
        }
        assert_eq!(CHAR_TEMPLATES[CharType::Troll as usize].stamina_regen(), 95);
        assert_eq!(CHAR_TEMPLATES[CharType::Vampire as usize].revitalization, -5);
        assert_eq!(CHAR_TEMPLATES[CharType::Demon as usize].strength, 10);
    }
}
