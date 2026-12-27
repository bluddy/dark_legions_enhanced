//! The launcher's screen for listening to the game's music and sounds.

use std::io::Cursor;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::audio::AudioEngine;
use crate::config::MusicMode;
use crate::font::draw_text;
use crate::keys::Action;
use crate::viewport::Framebuffer;
use dl_assets::midi::HmpSong;
use rustysynth::MidiFile;

/// Every piece there is, and what the original does with it.
pub const PIECES: [(&str, &str); 7] = [
    ("AB", "BOARD: FIRST"),
    ("CD", "BOARD: SECOND AND THIRD"),
    ("G", "BOARD: FOURTH"),
    ("NO", "FIGHTS"),
    ("GO", "FIGHTS"),
    ("DA", "FIGHTS"),
    ("EF", "NEVER PLAYED"),
];

/// Each piece comes in two arrangements.
const VERSIONS: [(MusicMode, &str, &str); 2] =
    [(MusicMode::Opl, "F", "FM"), (MusicMode::GeneralMidi, "M", "GENERAL MIDI")];

const GOLD: u32 = 0x00FFD700;
const EDGE: u32 = 0x004B6690;
const DIM: u32 = 0x007E8FA6;

const LEFT: i32 = 80;
const TOP: i32 = 130;
const ROW_H: i32 = 48;
const NAME_W: i32 = 390;
const BUTTON_W: i32 = 226;
const BUTTON_H: i32 = 36;
const BACK_Y: i32 = 490;

const TABS: [&str; 2] = ["MUSIC", "SOUNDS"];
const TAB_X: i32 = 480;
const TAB_Y: i32 = 56;

/// The sounds are too many for buttons, so they are a table of names.
const CELL_W: i32 = 98;
const CELL_H: i32 = 17;
const CELLS_X: i32 = 40;
const CELLS_Y: i32 = 112;
const COLUMNS: usize = 9;

#[rustfmt::skip]
const NAMES: [&str; 15] = [
    "WIZARD", "ILLUSIONIST", "CONJURER", "ORC", "BERSERKER", "PHANTOM", "TROLL", "SEER", "TEMPLAR",
    "WATER ELEMENTAL", "FIRE ELEMENTAL", "THIEF", "VAMPIRE", "WRAITH", "DEMON",
];

/// What a sound is for, or nothing if the original never plays it.
fn describe(sound: &str) -> Option<String> {
    let whose = |rest: &str| NAMES.get(rest.parse::<usize>().ok()?).copied();
    if let Some(name) = sound.strip_prefix("VOC").and_then(whose) {
        return Some(format!("{name}: BATTLE CRY"));
    }
    if sound == "DGRU10" {
        return Some("FIRE ELEMENTAL: DIES. ALSO ITS NOVA IN A FIGHT".to_string());
    }
    if let Some(name) = sound.strip_prefix("DGRU").and_then(whose) {
        return Some(format!("{name}: DIES"));
    }
    if let Some(name) = sound.strip_prefix("GRU").and_then(|rest| whose(rest.get(..rest.len() - 1)?)) {
        return Some(format!("{name}: HURT"));
    }
    let what = match sound {
        "ACT00" => "WIZARD: LIGHTNING IN A FIGHT",
        "ACT01" => "WIZARD: FREEZE SPELL IN A FIGHT",
        "ACT02" => "A SHOT HITS",
        "ACT03" => "A FREEZE SPELL OR A FIRE BALL HITS",
        "ACT10" => "ILLUSIONIST: SHOT",
        "ACT11" => "ILLUSIONIST: SHOT HITS",
        "ACT12" => "ILLUSIONIST: TELEPORTS IN A FIGHT",
        "BUTTON" => "A BUTTON",
        "CHOIR2" => "INTRO: THE TITLE. ALSO THE INSANITY TRAP",
        "CHR10" => "STEPS OF ILLUSIONIST AND CONJURER",
        "CHR60" => "STEPS OF ORC AND TROLL",
        "CHR110" => "STEPS OF WIZARD, BERSERKER, TEMPLAR AND THIEF",
        "CHR100" => "STEPS OF FIRE ELEMENTAL. ALSO A SHOT OF THE DEMON",
        "CHR120" => "VAMPIRE: WINGS",
        "CHR140" => "STEPS OF DEMON",
        "CHR50" | "CHR52" => "PHANTOM: COMES OUT",
        "CHR51" => "PHANTOM: DIGS IN",
        "CHR90" => "WATER ELEMENTAL: SINKS AWAY",
        "CHR91" => "WATER ELEMENTAL: RISES",
        "CHR130" => "WRAITH: GOES OR COMES",
        "CHR131" => "WRAITH: GONE. ALSO ITS TOUCH IN A FIGHT",
        "CHR132" => "WRAITH: ON ITS WAY",
        "DOORS" => "MENU: THE DOORS OPEN",
        "EDGE" => "WIND. ALSO IN THE INTRO",
        "FIRES" => "FIRE ELEMENTAL: FIRE BALL",
        "FIRET" => "FIRE TRAP. ALSO BURNING TREES",
        "ICE1" => "A FROZEN BODY CRACKS",
        "ICE2" => "A FROZEN BODY FALLS TO PIECES",
        "INS" => "INSANITY TRAP",
        "KNHIT" => "THIEF: KNIFE HITS",
        "LETTERS" => "INTRO: A LETTER OF THE TITLE",
        "MENUF" => "MENU: THE FIRE",
        "OCHAR" => "ORC: CHARGES",
        "POIS" => "POISON TRAP",
        "RIP1" | "RIP2" => "CLAWS OF PHANTOM AND DEMON",
        "SEERB" => "SEER: SPELL",
        "SK1" | "SK3" => "INTRO: FIRST FILM",
        "SLOWT" => "SLOW TRAP",
        "SPEC00" => "WIZARD: FREEZE SPELL ON THE BOARD",
        "SPEC01" => "WIZARD: BEGINS THE FREEZE SPELL",
        "SPEC02" => "SOMEBODY FREEZES. ALSO A DISARMED TRAP",
        "SPEC10" => "ILLUSIONIST: MAKES AN ILLUSION",
        "SPEC11" => "AN ILLUSION TAKES SHAPE OR FADES",
        "SPEC12" => "ILLUSIONIST: BEGINS AN ILLUSION",
        "SPEC20" => "THE CONJURER'S GATE. ALSO ITS SHOT IN A FIGHT",
        "SPEC21" => "SOMEBODY COMES THROUGH THE GATE. ALSO IN THE INTRO",
        "SPEC22" => "CONJURER: BEGINS TO CALL",
        "SPEC60" => "TROLL: TURNS TO ROCK AND BACK",
        "SPEC80" => "TEMPLAR: HEALS",
        "SPEC81" => "TEMPLAR: BEGINS TO HEAL",
        "SPEC100" => "FIRE ELEMENTAL: NOVA ON THE BOARD",
        "SPEC101" | "SPEC102" => "FIRE ELEMENTAL: BEGINS THE NOVA",
        "SPEC140" => "DEMON: SCREAM. ALSO IN THE INTRO",
        "SPEC141" => "DEMON: BEGINS TO SCREAM. ALSO A DEATH IN A FIGHT",
        "SPEC150" | "SPEC151" => "SHAPE SHIFTER: CHANGES",
        "SPELL0" | "SPELL1" | "SPELL2" | "SPELL3" | "SPELL4" | "SPELL5" => "A SYMBOL OF A TRAP'S LOCK",
        "SPELL7" => "THE WRONG SYMBOL OF A TRAP'S LOCK",
        "SQUISH" => "VOID TRAP: THE LANDING",
        "STAB" => "THIEF: STABS",
        "STONE1" => "STONE TRAP",
        "STONE2" => "A STONE BODY CRACKS",
        "SWMISS" => "A WEAPON MISSES",
        "SWORD1" | "SWORD2" | "SWORD3" => "SWORDS AND AXES",
        "TELE" => "TELEPORT TRAP",
        "THESP" => "THIEF: SWINGS",
        "THROW" => "THIEF: THROWS A KNIFE",
        "THUND0" | "THUND1" | "THUND2" | "THUND3" => "THUNDER",
        "TRLHIT1" | "TRLHIT2" => "FISTS OF TROLL AND SEER",
        "UNLOCK" => "MENU: THE DOOR IS UNLOCKED",
        "VAMR" => "VAMPIRE: TONGUE GOES BACK",
        "VAMS" => "VAMPIRE: TONGUE",
        "VOID1A" => "VOID TRAP",
        "VOLUME" => "OPTIONS: THE VOLUME SLIDER",
        "WALLS" => "INTRO: THE WALLS",
        "WATER" => "WATER ELEMENTAL: WAVE",
        "WATERL" => "WATER ON THE BOARD",
        "WATERRH" => "WATER ELEMENTAL: HITS, OR ITS WAVE BREAKS",
        "WATERS" => "WATER ELEMENTAL: HITS",
        "WATIM" => "WATER ELEMENTAL: SHOT HITS",
        "CHR53" => "NEVER PLAYED IN THE ORIGINAL. NOW A PHANTOM THAT ATTACKS",
        "INT" => "THE BOARD'S MENU OPENS OR CLOSES",
        _ => return None,
    };
    Some(what.to_string())
}

/// Whether the original has a sound without ever playing it.
fn is_unused(sound: &str) -> bool {
    sound == "CHR53" || describe(sound).is_none()
}

/// The sounds in the game's folder: by letters, and then by number.
fn find_sounds(game_dir: &Path) -> Vec<String> {
    let files = std::fs::read_dir(game_dir).into_iter().flatten().flatten();
    let names = files.filter_map(|file| {
        let name = file.file_name().to_str()?.to_ascii_uppercase();
        Some(name.strip_suffix(".RAW")?.to_string())
    });
    let mut names: Vec<String> = names.collect();
    names.sort_by_cached_key(|name| {
        let word = name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        (name[..word].to_string(), name[word..].parse::<u32>().unwrap_or(0), name.clone())
    });
    names
}

fn cell(i: usize) -> (i32, i32) {
    (CELLS_X + CELL_W * (i % COLUMNS) as i32, CELLS_Y + CELL_H * (i / COLUMNS) as i32)
}

pub struct Jukebox {
    /// Which of [`TABS`] is shown.
    tab: usize,
    sounds: Vec<String>,
    /// The sound the keys are at.
    sound: usize,
    /// How long each piece is in each version, in seconds.
    lengths: [[u32; 2]; 7],
    /// The piece and version the keys are at.
    at: (usize, usize),
    playing: Option<(usize, usize, Instant)>,
}

fn button(piece: usize, version: usize) -> (i32, i32) {
    (LEFT + NAME_W + (BUTTON_W + 12) * version as i32, TOP + ROW_H * piece as i32)
}

fn inside(x: i32, y: i32, (left, top): (i32, i32)) -> bool {
    (left..left + BUTTON_W).contains(&x) && (top..top + BUTTON_H).contains(&y)
}

fn time(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

impl Jukebox {
    pub fn new(game_dir: &Path) -> Self {
        let length = |piece: usize, version: usize| {
            let file = std::fs::read(game_dir.join(format!("{}{}.HMP", PIECES[piece].0, VERSIONS[version].1)));
            let midi = HmpSong::parse(&file.ok()?).ok()?.to_smf().ok()?;
            Some(MidiFile::new(&mut Cursor::new(midi)).ok()?.get_length() as u32)
        };
        let lengths = std::array::from_fn(|p| std::array::from_fn(|v| length(p, v).unwrap_or(0)));
        Self { tab: 0, sounds: find_sounds(game_dir), sound: 0, lengths, at: (0, 0), playing: None }
    }

    /// Plays what the keys are at, or stops it if it is playing.
    fn toggle(&mut self, audio: &mut Option<AudioEngine>, game_dir: &Path) {
        let (piece, version) = self.at;
        let was = self.playing.take();
        let Some(audio) = audio else { return };
        audio.stop_music();
        if was.is_none_or(|(p, v, _)| (p, v) != self.at) {
            audio.play_piece(game_dir, PIECES[piece].0, VERSIONS[version].0);
            self.playing = Some((piece, version, Instant::now()));
        }
    }

    fn show_tab(&mut self, tab: usize, audio: &mut Option<AudioEngine>) {
        if tab != self.tab {
            self.tab = tab;
            self.playing = None;
            audio.iter_mut().for_each(AudioEngine::stop_music);
        }
    }

    fn play_sound(&self, audio: &mut Option<AudioEngine>) {
        if let (Some(audio), Some(sound)) = (audio, self.sounds.get(self.sound)) {
            audio.play_alone(&format!("{sound}.RAW"));
        }
    }

    /// Returns whether to leave.
    pub fn click(&mut self, x: i32, y: i32, audio: &mut Option<AudioEngine>, game_dir: &Path) -> bool {
        for tab in 0..TABS.len() {
            if inside(x, y, (TAB_X + (BUTTON_W + 12) * tab as i32, TAB_Y)) {
                self.show_tab(tab, audio);
                return false;
            }
        }
        if self.tab == 1 {
            let hit = (0..self.sounds.len()).find(|&i| {
                let (left, top) = cell(i);
                (left..left + CELL_W).contains(&x) && (top..top + CELL_H).contains(&y)
            });
            if let Some(i) = hit {
                self.sound = i;
                self.play_sound(audio);
            }
            return inside(x, y, (LEFT, BACK_Y));
        }
        let hit = (0..PIECES.len()).flat_map(|p| [(p, 0), (p, 1)]).find(|&(p, v)| inside(x, y, button(p, v)));
        if let Some(at) = hit {
            self.at = at;
            self.toggle(audio, game_dir);
        }
        inside(x, y, (LEFT, BACK_Y))
    }

    /// Returns whether to leave.
    pub fn press(&mut self, action: Option<Action>, audio: &mut Option<AudioEngine>, game_dir: &Path) -> bool {
        if self.tab == 1 {
            let last = self.sounds.len().saturating_sub(1);
            match action {
                Some(Action::MenuUp) => self.sound = self.sound.checked_sub(COLUMNS).unwrap_or(self.sound),
                Some(Action::MenuDown) if self.sound + COLUMNS <= last => self.sound += COLUMNS,
                Some(Action::MenuLeft) => self.sound = self.sound.saturating_sub(1),
                Some(Action::MenuRight) => self.sound = (self.sound + 1).min(last),
                Some(Action::Confirm) => self.play_sound(audio),
                Some(Action::Back) => return true,
                _ => {}
            }
            return false;
        }
        match action {
            Some(Action::MenuUp) => self.at.0 = self.at.0.saturating_sub(1),
            Some(Action::MenuDown) => self.at.0 = (self.at.0 + 1).min(PIECES.len() - 1),
            Some(Action::MenuLeft) => self.at.1 = 0,
            Some(Action::MenuRight) => self.at.1 = 1,
            Some(Action::Confirm) => self.toggle(audio, game_dir),
            Some(Action::Back) => return true,
            _ => {}
        }
        false
    }

    /// Stops a piece that is over, as the General MIDI ones would start again. Returns how long until the screen changes, while one plays.
    pub fn tick(&mut self, audio: &mut Option<AudioEngine>) -> Option<Duration> {
        let (piece, version, since) = self.playing?;
        if since.elapsed().as_secs() > self.lengths[piece][version].into() {
            self.playing = None;
            audio.iter_mut().for_each(AudioEngine::stop_music);
        }
        Some(Duration::from_millis(250))
    }

    pub fn render(&self, fb: &mut Framebuffer, audio: Option<&AudioEngine>) {
        fb.clear(0x00141822);
        draw_text(fb, LEFT, 60, 4, GOLD, "JUKEBOX");
        for (tab, title) in TABS.iter().enumerate() {
            let x = TAB_X + (BUTTON_W + 12) * tab as i32;
            fb.fill_rect(x, TAB_Y, BUTTON_W, BUTTON_H, 0x00242C3D);
            fb.stroke_rect(x, TAB_Y, BUTTON_W, BUTTON_H, if self.tab == tab { GOLD } else { EDGE });
            draw_text(fb, x + 12, TAB_Y + 11, 2, 0x00FFFFFF, title);
        }
        if self.tab == 0 {
            self.render_music(fb);
        } else {
            self.render_sounds(fb);
        }
        fb.fill_rect(LEFT, BACK_Y, BUTTON_W, BUTTON_H, 0x00242C3D);
        fb.stroke_rect(LEFT, BACK_Y, BUTTON_W, BUTTON_H, EDGE);
        draw_text(fb, LEFT + 12, BACK_Y + 11, 2, 0x00FFFFFF, "BACK");
        let note = match audio {
            None => "NO SOUND DEVICE WAS FOUND.",
            Some(_) if self.tab == 1 => "CLICK A SOUND TO HEAR IT. THE ORIGINAL NEVER PLAYS THE YELLOW ONES.",
            Some(audio) if !audio.has_soundfont() => "NO SOUNDFONT: GENERAL MIDI WILL PLAY AS FM. SET A .SF2 IN THE LAUNCHER.",
            Some(_) => "CLICK A PIECE TO HEAR IT. CLICK AGAIN TO STOP IT.",
        };
        draw_text(fb, LEFT, BACK_Y + 52, 1, DIM, note);
    }

    fn render_music(&self, fb: &mut Framebuffer) {
        for (p, (name, role)) in PIECES.iter().enumerate() {
            let (_, y) = button(p, 0);
            draw_text(fb, LEFT, y + 11, 2, 0x00FFFFFF, name);
            draw_text(fb, LEFT + 50, y + 11, 2, if *name == "EF" { GOLD } else { 0x00D8E2EE }, role);
            for (v, (_, _, version)) in VERSIONS.iter().enumerate() {
                let (x, y) = button(p, v);
                let since = self.playing.filter(|&(pp, vv, _)| (pp, vv) == (p, v)).map(|(.., since)| since);
                fb.fill_rect(x, y, BUTTON_W, BUTTON_H, if since.is_some() { 0x002B5B3E } else { 0x00242C3D });
                fb.stroke_rect(x, y, BUTTON_W, BUTTON_H, if self.at == (p, v) { GOLD } else { EDGE });
                let length = time(self.lengths[p][v]);
                let label = match since {
                    Some(since) => format!("{} / {length}", time(since.elapsed().as_secs() as u32)),
                    None => format!("{version} {length}"),
                };
                draw_text(fb, x + 8, y + 11, 2, 0x00FFFFFF, &label);
            }
        }
    }

    fn render_sounds(&self, fb: &mut Framebuffer) {
        for (i, sound) in self.sounds.iter().enumerate() {
            let (x, y) = cell(i);
            if i == self.sound {
                fb.fill_rect(x - 2, y - 2, CELL_W - 2, CELL_H, 0x002B5B3E);
            }
            draw_text(fb, x, y, 2, if is_unused(sound) { GOLD } else { 0x00D8E2EE }, sound);
        }
        if let Some(sound) = self.sounds.get(self.sound) {
            let what = describe(sound).unwrap_or_else(|| "NEVER PLAYED".to_string());
            draw_text(fb, LEFT + BUTTON_W + 20, BACK_Y + 3, 2, if is_unused(sound) { GOLD } else { 0x00FFFFFF }, sound);
            // As much as fits on a line.
            let scale = if what.len() <= 50 { 2 } else { 1 };
            draw_text(fb, LEFT + BUTTON_W + 20, BACK_Y + 22, scale, 0x00D8E2EE, &what);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::ViewMode;

    #[rustfmt::skip]
    const UNUSED: [&str; 12] = [
        "CHOIR", "CHR53", "CHR101", "CHR141", "DGRUNT", "DRMIX", "FGRUNT", "HELMET", "ICE3", "MGRUNT", "SPEC15",
        "VGRUNT",
    ];

    fn save(fb: &Framebuffer, name: &str) {
        if let Ok(to) = std::env::var("SHOW_DIR") {
            let rgb: Vec<u8> = fb.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            let head = format!("P6 {} {} 255\n", fb.width, fb.height);
            std::fs::write(Path::new(&to).join(format!("{name}.ppm")), [head.as_bytes(), &rgb].concat()).unwrap();
        }
    }

    #[test]
    fn every_piece_is_there_and_can_be_picked() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let mut jukebox = Jukebox::new(&dir);
        for p in 0..PIECES.len() {
            for v in 0..2 {
                let (x, y) = button(p, v);
                assert!(!jukebox.click(x + 3, y + 3, &mut None, &dir));
                assert_eq!(jukebox.at, (p, v));
                assert!(x + BUTTON_W <= 960 && y + BUTTON_H < BACK_Y);

                // These files are as long as they say. The others are not, whatever the speed.
                if ["G", "NO", "GO", "DA"].contains(&PIECES[p].0) {
                    let file = std::fs::read(dir.join(format!("{}{}.HMP", PIECES[p].0, VERSIONS[v].1))).unwrap();
                    let says = u32::from_le_bytes(file[0x3C..0x40].try_into().unwrap());
                    assert!(jukebox.lengths[p][v].abs_diff(says) <= 1, "{}", PIECES[p].0);
                }
                assert!(jukebox.lengths[p][v] > 60);
            }
        }
        println!("{:?}", jukebox.lengths);
        let mut fb = Framebuffer::new(ViewMode::Strategic { width: 960, height: 600 });
        jukebox.playing = Some((1, 0, Instant::now()));
        jukebox.render(&mut fb, None);
        save(&fb, "jukebox");

        jukebox.show_tab(1, &mut None);
        assert_eq!(jukebox.sounds.len(), 183);
        for i in 0..jukebox.sounds.len() {
            let (x, y) = cell(i);
            assert!(x + CELL_W <= 960 && y + CELL_H <= BACK_Y);
            assert!(!jukebox.click(x + 3, y + 3, &mut None, &dir));
            assert_eq!(jukebox.sound, i);
        }
        let unused: Vec<&str> = jukebox.sounds.iter().map(String::as_str).filter(|s| is_unused(s)).collect();
        assert_eq!(unused, UNUSED);
        jukebox.sound = jukebox.sounds.iter().position(|sound| sound == "CHR53").unwrap();
        jukebox.render(&mut fb, None);
        save(&fb, "sounds");
        assert!(jukebox.click(LEFT + 3, BACK_Y + 3, &mut None, &dir));
        assert!(jukebox.press(Some(Action::Back), &mut None, &dir));
    }
}
