//! What every key does, all of it changeable on the launcher's key screen.
//!
//! No screen looks at a key directly: it asks [`KeyMap::find`] which action the key stands for.

use std::collections::HashSet;
use winit::keyboard::KeyCode;

macro_rules! all_keys {
    ($($key:ident)*) => {
        /// Every key there is, with the name it is saved under.
        const ALL_KEYS: &[(KeyCode, &str)] = &[$((KeyCode::$key, stringify!($key))),*];
    };
}

#[rustfmt::skip]
all_keys! {
    Backquote Backslash BracketLeft BracketRight Comma Digit0 Digit1 Digit2 Digit3 Digit4 Digit5
    Digit6 Digit7 Digit8 Digit9 Equal IntlBackslash IntlRo IntlYen KeyA KeyB KeyC KeyD KeyE KeyF
    KeyG KeyH KeyI KeyJ KeyK KeyL KeyM KeyN KeyO KeyP KeyQ KeyR KeyS KeyT KeyU KeyV KeyW KeyX
    KeyY KeyZ Minus Period Quote Semicolon Slash AltLeft AltRight Backspace CapsLock ContextMenu
    ControlLeft ControlRight Enter SuperLeft SuperRight ShiftLeft ShiftRight Space Tab Convert
    KanaMode Lang1 Lang2 Lang3 Lang4 Lang5 NonConvert Delete End Help Home Insert PageDown
    PageUp ArrowDown ArrowLeft ArrowRight ArrowUp NumLock Numpad0 Numpad1 Numpad2 Numpad3
    Numpad4 Numpad5 Numpad6 Numpad7 Numpad8 Numpad9 NumpadAdd NumpadBackspace NumpadClear
    NumpadClearEntry NumpadComma NumpadDecimal NumpadDivide NumpadEnter NumpadEqual NumpadHash
    NumpadMemoryAdd NumpadMemoryClear NumpadMemoryRecall NumpadMemoryStore NumpadMemorySubtract
    NumpadMultiply NumpadParenLeft NumpadParenRight NumpadStar NumpadSubtract Escape Fn FnLock
    PrintScreen ScrollLock Pause BrowserBack BrowserFavorites BrowserForward BrowserHome
    BrowserRefresh BrowserSearch BrowserStop Eject LaunchApp1 LaunchApp2 LaunchMail
    MediaPlayPause MediaSelect MediaStop MediaTrackNext MediaTrackPrevious Power Sleep
    AudioVolumeDown AudioVolumeMute AudioVolumeUp WakeUp Meta Hyper Turbo Abort Resume Suspend
    Again Copy Cut Find Open Paste Props Select Undo Hiragana Katakana F1 F2 F3 F4 F5 F6 F7 F8
    F9 F10 F11 F12 F13 F14 F15 F16 F17 F18 F19 F20 F21 F22 F23 F24 F25 F26 F27 F28 F29 F30 F31
    F32 F33 F34 F35
}

macro_rules! actions {
    ($($group:ident $title:literal { $($action:ident $label:literal [$($key:ident)*],)* })*) => {
        /// Actions that can be asked for at the same time. A key does one thing per group.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Group { $($group),* }

        pub const GROUPS: &[(Group, &str)] = &[$((Group::$group, $title)),*];

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Action { $($($action),*),* }

        /// Every action in the order of [`Action`]: group, name on screen, name when saved, and
        /// default keys.
        const ACTIONS: &[(Action, Group, &str, &str, &[KeyCode])] = &[$($((
            Action::$action, Group::$group, $label, stringify!($action), &[$(KeyCode::$key),*],
        )),*),*];
    };
}

actions! {
    Battle "BATTLE" {
        P1Up "P1 UP" [ArrowUp KeyW],
        P1Down "P1 DOWN" [ArrowDown KeyS],
        P1Left "P1 LEFT" [ArrowLeft KeyA],
        P1Right "P1 RIGHT" [ArrowRight KeyD],
        P1Attack1 "P1 ATTACK 1" [KeyZ],
        P1Attack2 "P1 ATTACK 2" [KeyX],
        P1Attack3 "P1 ATTACK 3" [KeyC],
        P1Attack4 "P1 ATTACK 4" [KeyV],
        P1Attack5 "P1 ATTACK 5" [KeyB],
        Pause "PAUSE" [Escape],
        P2Up "P2 UP" [KeyI],
        P2Down "P2 DOWN" [KeyN],
        P2Left "P2 LEFT" [KeyU],
        P2Right "P2 RIGHT" [KeyO],
        P2Attack1 "P2 ATTACK 1" [KeyP],
        P2Attack2 "P2 ATTACK 2" [BracketLeft],
        P2Attack3 "P2 ATTACK 3" [BracketRight],
        P2Attack4 "P2 ATTACK 4" [Backslash],
    }
    Board "BOARD" {
        PanUp "LOOK UP" [ArrowUp KeyW],
        PanDown "LOOK DOWN" [ArrowDown KeyS],
        PanLeft "LOOK LEFT" [ArrowLeft KeyA],
        PanRight "LOOK RIGHT" [ArrowRight KeyD],
        NextUnit "NEXT UNIT" [Tab],
        EndTurn "END TURN" [Space],
        CastSpecial "CAST SPECIAL" [KeyC],
        DisarmTrap "DISARM TRAP" [KeyT],
        OrderFollow "FOLLOW LORD" [KeyG],
        OrderChase "CHASE TEMPLAR" [KeyH],
        OrderEscort "ESCORT UNIT" [KeyJ],
        OrderMove "MOVE TO TILE" [KeyM],
        OrderCancel "CANCEL ORDER" [KeyX],
        OpenChat "CHAT" [Enter],
        GameMenu "GAME MENU" [Escape],
        BoardOverhead "OVERHEAD VIEW" [F1],
        BoardZoom "ORIGINAL VIEW" [F2],
        Credits "CREDITS" [F3],
        ShowKeys "SHOW KEYS" [F4],
        SaveGame "SAVE GAME" [F5],
        Grid "GRID" [F6],
        EnemyAlert "ENEMY ALERT" [F7],
        MusicDown "MUSIC DOWN" [Minus],
        MusicUp "MUSIC UP" [Equal],
    }
    Menu "MENUS" {
        MenuUp "UP" [ArrowUp],
        MenuDown "DOWN" [ArrowDown],
        MenuLeft "LEFT" [ArrowLeft],
        MenuRight "RIGHT" [ArrowRight],
        Confirm "CONFIRM" [Enter Space],
        Back "BACK" [Escape],
        Yes "YES" [KeyY],
        No "NO" [KeyN],
        Retire "RETIRE" [KeyR],
    }
    MainMenu "MAIN MENU" {
        OpenLauncher "LAUNCHER" [F1],
        QuickStart "QUICK START" [KeyQ],
        HostGame "HOST A GAME" [KeyH],
        JoinGame "JOIN A GAME" [KeyJ],
    }
    Army "ARMY SETUP" {
        MapList "LIST OF MAPS" [KeyM],
        Buy1 "BUY FIRST" [Digit1],
        Buy2 "BUY SECOND" [Digit2],
        Buy3 "BUY THIRD" [Digit3],
        ViewArmy "VIEW ARMY" [KeyV],
        SaveArmy "SAVE ARMY" [KeyS],
        LoadArmy "LOAD ARMY" [KeyL],
        PlacementOverhead "OVERHEAD VIEW" [F1],
        PlacementGrid "GRID" [F6],
        ResetPlacement "RESET PLACES" [KeyR],
    }
    TrapLock "TRAP LOCK" {
        Rune1 "RUNE 1" [Digit1],
        Rune2 "RUNE 2" [Digit2],
        Rune3 "RUNE 3" [Digit3],
        Rune4 "RUNE 4" [Digit4],
        Rune5 "RUNE 5" [Digit5],
        Rune6 "RUNE 6" [Digit6],
        AutoDisarm "AUTO" [KeyA],
    }
    Chat "CHAT" {
        ChatSend "SEND" [Enter],
        ChatCancel "CANCEL" [Escape],
        ChatErase "ERASE" [Backspace],
    }
    KeyScreen "SHOW KEYS" {
        ShowP1 "PLAYER 1" [F1 F2],
        ShowP2 "PLAYER 2" [F3 F4],
        ResetBattleKeys "BATTLE DEFAULTS" [F5],
        CloseKeyScreen "CLOSE" [F10],
    }
}

/// Keys an action can have.
pub const SLOTS: usize = 2;

const MOVES: [[Action; 4]; 2] = [
    [Action::P1Up, Action::P1Down, Action::P1Left, Action::P1Right],
    [Action::P2Up, Action::P2Down, Action::P2Left, Action::P2Right],
];
pub const MAX_ATTACKS: usize = 5;
/// Attack 5 is for looking at cut content, so only player 1 has it.
const ATTACKS: [&[Action]; 2] = [
    &[
        Action::P1Attack1,
        Action::P1Attack2,
        Action::P1Attack3,
        Action::P1Attack4,
        Action::P1Attack5,
    ],
    &[Action::P2Attack1, Action::P2Attack2, Action::P2Attack3, Action::P2Attack4],
];

impl Action {
    pub fn group(self) -> Group {
        ACTIONS[self as usize].1
    }

    pub fn label(self) -> &'static str {
        ACTIONS[self as usize].2
    }

    pub fn in_group(group: Group) -> impl Iterator<Item = Self> {
        ACTIONS.iter().filter(move |a| a.1 == group).map(|a| a.0)
    }

    /// The player and the attack this is, both from 0.
    pub fn attack(self) -> Option<(usize, usize)> {
        (0..2).find_map(|p| Some((p, ATTACKS[p].iter().position(|&a| a == self)?)))
    }
}

/// The keys of every action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyMap([[Option<KeyCode>; SLOTS]; ACTIONS.len()]);

impl Default for KeyMap {
    fn default() -> Self {
        Self(std::array::from_fn(|a| std::array::from_fn(|s| ACTIONS[a].4.get(s).copied())))
    }
}

impl KeyMap {
    /// What a key does in the first of these groups that uses it.
    pub fn find(&self, groups: &[Group], code: KeyCode) -> Option<Action> {
        groups.iter().find_map(|&g| Action::in_group(g).find(|&a| self.has(a, code)))
    }

    fn has(&self, action: Action, code: KeyCode) -> bool {
        self.0[action as usize].contains(&Some(code))
    }

    pub fn key(&self, action: Action, slot: usize) -> Option<KeyCode> {
        self.0[action as usize][slot]
    }

    /// Gives an action a key. If the key already did something else in the same group, that
    /// takes over the key this one had. Returns `false` for a key without a name.
    pub fn bind(&mut self, action: Action, slot: usize, code: KeyCode) -> bool {
        if !ALL_KEYS.iter().any(|&(k, _)| k == code) {
            return false;
        }
        let old = self.0[action as usize][slot];
        for a in Action::in_group(action.group()) {
            for key in &mut self.0[a as usize] {
                if *key == Some(code) {
                    *key = old;
                }
            }
        }
        self.0[action as usize][slot] = Some(code);
        true
    }

    pub fn clear(&mut self, action: Action, slot: usize) {
        self.0[action as usize][slot] = None;
    }

    pub fn reset(&mut self, group: Group) {
        for a in Action::in_group(group) {
            self.0[a as usize] = Self::default().0[a as usize];
        }
    }

    /// The name of an action's main key, for hints on screen.
    pub fn name(&self, action: Action) -> String {
        self.0[action as usize].iter().flatten().next().map_or("NO KEY".to_string(), |&k| key_name(k))
    }

    /// Which way a player's held keys point: `(-1..=1, -1..=1)`, down and right positive.
    pub fn direction(&self, player: usize, held: &HashSet<KeyCode>) -> (i32, i32) {
        let [up, down, left, right] =
            MOVES[player].map(|a| self.0[a as usize].iter().flatten().any(|k| held.contains(k)) as i32);
        (right - left, down - up)
    }

    /// Lines for the config file: the actions whose keys are not the defaults.
    pub fn to_lines(&self) -> String {
        let default = Self::default();
        let mut out = String::new();
        for (a, (_, _, _, name, _)) in ACTIONS.iter().enumerate() {
            if self.0[a] != default.0[a] {
                let keys = self.0[a].map(|k| {
                    ALL_KEYS.iter().find(|&&(code, _)| Some(code) == k).map_or("none", |&(_, n)| n)
                });
                out += &format!("key.{name}={}\n", keys.join(","));
            }
        }
        out
    }

    /// Reads one of those lines, given the part between `key.` and `=`. Ignores what it does
    /// not know.
    pub fn read_line(&mut self, name: &str, value: &str) {
        let Some(a) = ACTIONS.iter().position(|a| a.3 == name) else {
            return;
        };
        let mut keys = value.split(',').map(|v| ALL_KEYS.iter().find(|k| k.1 == v.trim()).map(|k| k.0));
        self.0[a] = std::array::from_fn(|_| keys.next().flatten());
    }
}

/// A key's name on screen.
pub fn key_name(code: KeyCode) -> String {
    let name = ALL_KEYS.iter().find(|k| k.0 == code).map_or("?", |k| k.1);
    let special = match name {
        "Escape" => "ESC",
        "BracketLeft" => "L BRACKET",
        "BracketRight" => "R BRACKET",
        "ControlLeft" => "L CTRL",
        "ControlRight" => "R CTRL",
        "ShiftLeft" => "L SHIFT",
        "ShiftRight" => "R SHIFT",
        "AltLeft" => "L ALT",
        "AltRight" => "R ALT",
        "SuperLeft" => "L SUPER",
        "SuperRight" => "R SUPER",
        _ => "",
    };
    if !special.is_empty() {
        return special.to_string();
    }
    if let Some(rest) = name.strip_prefix("Numpad") {
        return format!("NUM {}", rest.to_uppercase());
    }
    ["Key", "Digit", "Arrow"]
        .iter()
        .find_map(|p| name.strip_prefix(p))
        .unwrap_or(name)
        .to_uppercase()
}

/// The original's two buttons and the two added ones, as `[first, second, third, fourth]`, for
/// the attacks pressed since the last tick. Attack 3 is the original's both buttons at once.
/// Attacks 4 and 5 are the added buttons, for attacks the original never hooked up. One attack
/// happens at a time, so 1 and 2 together do not add up to 3.
pub fn buttons(pressed: [bool; MAX_ATTACKS]) -> [bool; 4] {
    match pressed {
        [_, _, true, ..] => [true, true, false, false],
        [true, ..] => [true, false, false, false],
        [_, true, ..] => [false, true, false, false],
        [_, _, _, true, _] => [false, false, true, false],
        [.., fifth] => [false, false, false, fifth],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_do_not_clash() {
        let keys = KeyMap::default();
        for (i, a) in ACTIONS.iter().enumerate() {
            assert_eq!(a.0 as usize, i);
            assert!(!a.4.is_empty() && a.4.len() <= SLOTS, "{:?}", a.0);
            for &code in a.4 {
                assert_eq!(keys.find(&[a.1], code), Some(a.0));
            }
        }
    }

    /// Screens must go through the key map, so that no key is fixed.
    #[test]
    fn no_screen_names_a_key() {
        for (file, text) in [
            ("main.rs", include_str!("main.rs")),
            ("menu.rs", include_str!("menu.rs")),
            ("setup.rs", include_str!("setup.rs")),
            ("key_editor.rs", include_str!("key_editor.rs")),
        ] {
            let code = text.split("#[cfg(test)]").next().unwrap();
            assert!(!code.contains("KeyCode::"), "{file} looks at a key directly");
        }
    }

    #[test]
    fn binding_swaps_within_a_group_only() {
        let mut keys = KeyMap::default();
        assert!(keys.bind(Action::P1Attack1, 0, KeyCode::Escape));
        assert_eq!(keys.find(&[Group::Battle], KeyCode::Escape), Some(Action::P1Attack1));
        assert_eq!(keys.find(&[Group::Battle], KeyCode::KeyZ), Some(Action::Pause));
        assert_eq!(keys.find(&[Group::Board], KeyCode::Escape), Some(Action::GameMenu));
        // Into an empty slot: the other action just loses the key.
        assert!(keys.bind(Action::P1Attack5, 1, KeyCode::KeyX));
        assert_eq!(keys.key(Action::P1Attack2, 0), None);
        assert_eq!(keys.name(Action::P1Attack2), "NO KEY");
        // Its own other key.
        assert!(keys.bind(Action::P1Up, 0, KeyCode::KeyW));
        assert_eq!(keys.key(Action::P1Up, 1), Some(KeyCode::ArrowUp));
        keys.reset(Group::Battle);
        assert_eq!(keys, KeyMap::default());
    }

    #[test]
    fn changed_keys_survive_saving() {
        let mut keys = KeyMap::default();
        assert_eq!(keys.to_lines(), "");
        keys.bind(Action::EndTurn, 1, KeyCode::Comma);
        keys.clear(Action::Pause, 0);
        let mut read = KeyMap::default();
        for line in keys.to_lines().lines() {
            let (name, value) = line.strip_prefix("key.").unwrap().split_once('=').unwrap();
            read.read_line(name, value);
        }
        assert_eq!(read, keys);
        read.read_line("NoSuchAction", "KeyA,none");
        assert_eq!(read, keys);
    }

    #[test]
    fn held_keys_give_a_direction() {
        let held = HashSet::from([KeyCode::KeyW, KeyCode::ArrowRight, KeyCode::KeyN]);
        assert_eq!(KeyMap::default().direction(0, &held), (1, -1));
        assert_eq!(KeyMap::default().direction(1, &held), (0, 1));
    }

    #[test]
    fn attack_three_is_both_buttons() {
        let press = |attacks: &[usize]| {
            buttons(std::array::from_fn(|i| attacks.contains(&(i + 1))))
        };
        assert_eq!(press(&[1]), [true, false, false, false]);
        assert_eq!(press(&[2]), [false, true, false, false]);
        assert_eq!(press(&[3]), [true, true, false, false]);
        assert_eq!(press(&[4]), [false, false, true, false]);
        assert_eq!(press(&[5]), [false, false, false, true]);
        assert_eq!(press(&[1, 2]), press(&[1]));
        assert_eq!(press(&[]), [false; 4]);
    }
}
