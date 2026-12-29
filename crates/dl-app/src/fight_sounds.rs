//! Which of its samples a fighter's cry or blow plays (`0x55E08`, `0x55F00`, tables at `0x9C246`
//! and `0x9C275`): each fighter goes through its own in order, and waits for one still going.

/// The samples of a blow that strikes. An empty name stands for a slot nothing is loaded into.
const STRIKES: [[&str; 3]; 15] = [
    ["GRU00"; 3],
    ["GRU10", "GRU11", "GRU12"],
    // The Conjurer strikes in silence.
    [""; 3],
    SWORDS,
    SWORDS,
    CLAWS,
    FISTS,
    FISTS,
    SWORDS,
    ["", "WATERS", "WATERRH"],
    ["GRU100"; 3],
    [""; 3],
    ["VAMS"; 3],
    ["CHR131"; 3],
    CLAWS,
];
const SWORDS: [&str; 3] = ["SWORD3", "SWORD2", "SWORD1"];
const CLAWS: [&str; 3] = ["RIP2", "RIP1", "RIP2"];
const FISTS: [&str; 3] = ["TRLHIT2", "TRLHIT1", "TRLHIT2"];

/// How far both fighters are, kept from fight to fight.
#[derive(Default)]
pub struct Turns {
    cries: [u8; 2],
    blows: [u8; 2],
}

impl Turns {
    /// `play` says whether it could start the sound.
    pub fn cry(&mut self, side: usize, kind: u16, play: impl Fn(&str) -> bool) {
        // The counter runs one too far, so the first cry comes twice in a row.
        let turn = &mut self.cries[side];
        if play(&format!("GRU{kind}{}.RAW", *turn % 3)) {
            *turn = (*turn + 1) % 4;
        }
    }

    pub fn blow(&mut self, side: usize, kind: u16, play: impl Fn(&str) -> bool) {
        let turn = &mut self.blows[side];
        let Some(name) = STRIKES.get(kind as usize).map(|row| row[*turn as usize]) else { return };
        if name.is_empty() || play(&format!("{name}.RAW")) {
            *turn = (*turn + 1) % 3;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn samples_come_in_the_originals_order() {
        let heard = RefCell::new(Vec::new());
        let play = |name: &str| {
            heard.borrow_mut().push(name.trim_end_matches(".RAW").to_string());
            true
        };
        let mut turns = Turns::default();
        (0..6).for_each(|_| turns.cry(0, 3, play));
        // The other fighter has its own turn.
        turns.cry(1, 14, play);
        assert_eq!(heard.take(), ["GRU30", "GRU31", "GRU32", "GRU30", "GRU30", "GRU31", "GRU140"]);
        (0..4).for_each(|_| turns.blow(0, 4, play));
        (0..3).for_each(|_| turns.blow(1, 9, play));
        assert_eq!(heard.take(), ["SWORD3", "SWORD2", "SWORD1", "SWORD3", "WATERS", "WATERRH"]);
        // One still going is waited for.
        turns.blow(0, 4, |_| false);
        turns.blow(0, 4, play);
        assert_eq!(heard.take(), ["SWORD2"]);
    }

    #[test]
    fn all_of_them_exist() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let cries = (0..15).flat_map(|kind| (0..3).map(move |n| format!("GRU{kind}{n}")));
        let blows = STRIKES.iter().flatten().filter(|name| !name.is_empty()).map(ToString::to_string);
        for name in cries.chain(blows) {
            assert!(dir.join(format!("{name}.RAW")).exists(), "{name}");
        }
    }
}
