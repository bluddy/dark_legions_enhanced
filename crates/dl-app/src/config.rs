//! Launcher configuration (`--game-dir`, `--sf2`, `--save`) with `dl_launcher.cfg` persistence.

use crate::keys::KeyMap;
use std::path::{Path, PathBuf};

pub const DEFAULT_LAUNCHER_CFG: &str = "dl_launcher.cfg";
pub const DEFAULT_SAVE_NAME: &str = "SLOT0.QGM";

/// The program's own folder, if it is a packaged game: one that has its soundfont beside it.
/// Such a game may be started from anywhere, so what it reads and writes goes by this.
pub fn packaged_dir() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    dir.join("soundfont").is_dir().then_some(dir)
}

/// Where the launcher keeps its settings.
pub fn launcher_cfg() -> PathBuf {
    packaged_dir().unwrap_or_default().join(DEFAULT_LAUNCHER_CFG)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MusicMode {
    GeneralMidi,
    Opl,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetMode {
    Local,
    Host(String),
    Join(String),
}

/// How fast the board may be shown, in percent of the original's speed.
pub const BOARD_SPEEDS: [u32; 4] = [100, 150, 200, 300];

/// What the in-game settings page sets (`PREFS.SK` in the original).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardOptions {
    pub animation: bool,
    pub grid: bool,
    pub squares: bool,
    pub alert: bool,
    /// Volumes, `0..=100`.
    pub music: u8,
    pub sound: u8,
}

impl Default for BoardOptions {
    fn default() -> Self {
        Self { animation: true, grid: false, squares: true, alert: true, music: 60, sound: 100 }
    }
}

impl BoardOptions {
    fn read_line(&mut self, name: &str, value: &str) {
        let switch = match name {
            "animation" => &mut self.animation,
            "grid" => &mut self.grid,
            "squares" => &mut self.squares,
            "alert" => &mut self.alert,
            "music" | "sound" => {
                let volume = if name == "music" { &mut self.music } else { &mut self.sound };
                *volume = value.parse().map_or(*volume, |v: u8| v.min(100));
                return;
            }
            _ => return,
        };
        *switch = value.eq_ignore_ascii_case("true") || value == "1";
    }

    fn to_lines(self) -> String {
        format!(
            "option.animation={}\noption.grid={}\noption.squares={}\noption.alert={}\noption.music={}\noption.sound={}\n",
            self.animation, self.grid, self.squares, self.alert, self.music, self.sound
        )
    }
}

/// Everything in which the game can differ from the original, by choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edition {
    pub new_balance: bool,
    pub drawn_hitboxes: bool,
    pub wide_board: bool,
    pub sharp_far_view: bool,
    pub stamina_colours: bool,
    pub shot_blood: bool,
    pub board_speed: u32,
    pub shadows: bool,
}

impl Edition {
    pub const ORIGINAL: Self = Self {
        new_balance: false,
        drawn_hitboxes: false,
        wide_board: false,
        sharp_far_view: false,
        stamina_colours: false,
        shot_blood: false,
        board_speed: BOARD_SPEEDS[0],
        shadows: false,
    };
    /// The drawn hitboxes are left out until they have been adjusted.
    pub const ENHANCED: Self = Self {
        new_balance: true,
        drawn_hitboxes: false,
        wide_board: true,
        sharp_far_view: true,
        stamina_colours: true,
        shot_blood: true,
        board_speed: BOARD_SPEEDS[3],
        shadows: true,
    };

    fn to_line(self) -> String {
        let flags = [
            self.new_balance,
            self.drawn_hitboxes,
            self.wide_board,
            self.sharp_far_view,
            self.stamina_colours,
            self.shot_blood,
        ]
        .map(|on| u8::from(on).to_string());
        format!("{},{},{}", flags.join(","), self.board_speed, u8::from(self.shadows))
    }

    fn from_line(line: &str) -> Option<Self> {
        let mut numbers: Vec<u32> = line.split(',').map_while(|n| n.trim().parse().ok()).collect();
        // Once the buying screen was among them, in fifth place, and the speed last.
        if numbers.len() == 8 && numbers[7] >= BOARD_SPEEDS[0] {
            numbers.remove(4);
        }
        // Lines from before there were shadows end with the speed.
        if numbers.len() == 7 {
            numbers.push(0);
        }
        let &[balance, hitboxes, wide, far, stamina, blood, speed, shadows] = &numbers[..] else { return None };
        Some(Self {
            new_balance: balance != 0,
            drawn_hitboxes: hitboxes != 0,
            wide_board: wide != 0,
            sharp_far_view: far != 0,
            stamina_colours: stamina != 0,
            shot_blood: blood != 0,
            board_speed: BOARD_SPEEDS.into_iter().find(|&s| s == speed)?,
            shadows: shadows != 0,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Original,
    Custom,
    Enhanced,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherConfig {
    pub game_dir: PathBuf,
    pub soundfont: Option<PathBuf>,
    pub save_name: String,
    pub net_mode: NetMode,
    pub no_music: bool,
    pub music_mode: MusicMode,
    /// Judge hits in battle by the drawn frames instead of the original's boxes (DD-5).
    pub drawn_hitboxes: bool,
    /// Show twice as many tiles of the 3D board each way, at twice the resolution.
    pub wide_board: bool,
    /// The address and port last used on the link screen.
    pub link_address: String,
    pub link_port: u16,
    /// The battle's stamina bar is coloured by what can be fired (DD-12).
    pub stamina_colours: bool,
    /// Show the far view of a fight at twice the original's resolution.
    pub sharp_far_view: bool,
    /// The remake's own battle balance. The host's counts in a network game.
    pub new_balance: bool,
    /// Draw blood where a shot lands, not only the Thief's knife.
    pub shot_blood: bool,
    /// Figures and trees on the board cast shadows.
    pub shadows: bool,
    /// One of [`BOARD_SPEEDS`]. Fights always go at the original's speed.
    pub board_speed: u32,
    pub keys: KeyMap,
    pub options: BoardOptions,
    /// One's own mix of the differences, kept while one of the two set mixes is in use.
    pub custom: Option<Edition>,
}

impl LauncherConfig {
    /// Resolves configuration in priority order:
    /// 1. CLI args (`--game-dir <path>`, `--sf2 <path>`, `--save <file>`)
    /// 2. Persisted `dl_launcher.cfg` (if present)
    /// 3. Env vars (`DL_GAME_DIR`, `DL_SOUNDFONT`)
    /// 4. Auto-detected `game/` or `../../../game/`
    pub fn load(args: &[String], cfg_path: &Path) -> Result<Self, String> {
        let mut game_dir: Option<PathBuf> = std::env::var("DL_GAME_DIR").ok().map(PathBuf::from);
        let mut soundfont: Option<PathBuf> = std::env::var("DL_SOUNDFONT").ok().map(PathBuf::from);
        let mut save_name = DEFAULT_SAVE_NAME.to_string();
        let mut net_mode = NetMode::Local;
        let mut no_music = false;
        let mut music_mode = MusicMode::GeneralMidi;
        let mut drawn_hitboxes = false;
        let mut new_balance = false;
        let mut sharp_far_view = false;
        let mut stamina_colours = false;
        let mut custom = None;
        let mut wide_board = false;
        let mut link_address = "127.0.0.1".to_string();
        let mut link_port = 7777;
        let mut shot_blood = false;
        let mut shadows = false;
        let mut board_speed = BOARD_SPEEDS[0];
        let mut keys = KeyMap::default();
        let mut options = BoardOptions::default();

        if let Ok(text) = std::fs::read_to_string(cfg_path) {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    let v = v.trim();
                    if v.is_empty() {
                        continue;
                    }
                    match k.trim() {
                        "game_dir" => game_dir = Some(PathBuf::from(v)),
                        "soundfont" => soundfont = Some(PathBuf::from(v)),
                        "no_music" => no_music = v.eq_ignore_ascii_case("true") || v == "1",
                        "drawn_hitboxes" => drawn_hitboxes = v.eq_ignore_ascii_case("true") || v == "1",
                        "link_address" if !v.is_empty() => link_address = v.to_string(),
                        "link_port" => link_port = v.parse().unwrap_or(link_port),
                        "custom" => custom = Edition::from_line(v),
                        "wide_board" => wide_board = v.eq_ignore_ascii_case("true") || v == "1",
                        "stamina_colours" => stamina_colours = v.eq_ignore_ascii_case("true") || v == "1",
                        "sharp_far_view" => sharp_far_view = v.eq_ignore_ascii_case("true") || v == "1",
                        "new_balance" => new_balance = v.eq_ignore_ascii_case("true") || v == "1",
                        "shot_blood" => shot_blood = v.eq_ignore_ascii_case("true") || v == "1",
                        "shadows" => shadows = v.eq_ignore_ascii_case("true") || v == "1",
                        "board_speed" => {
                            let known = v.parse().ok().filter(|speed| BOARD_SPEEDS.contains(speed));
                            board_speed = known.unwrap_or(board_speed);
                        }
                        "music_mode" => {
                            music_mode = if v.eq_ignore_ascii_case("opl") {
                                MusicMode::Opl
                            } else {
                                MusicMode::GeneralMidi
                            };
                        }
                        k => {
                            if let Some(action) = k.strip_prefix("key.") {
                                keys.read_line(action, v);
                            } else if let Some(name) = k.strip_prefix("option.") {
                                options.read_line(name, v);
                            }
                        }
                    }
                }
            }
        }

        let mut i = 1;
        let mut save_cfg = false;
        while i < args.len() {
            match args[i].as_str() {
                "-h" | "--help" => {
                    return Err(Self::usage());
                }
                "--game-dir" => {
                    i += 1;
                    let val = args.get(i).ok_or("--game-dir requires a path")?;
                    game_dir = Some(PathBuf::from(val));
                    save_cfg = true;
                }
                "--sf2" => {
                    i += 1;
                    let val = args.get(i).ok_or("--sf2 requires a path")?;
                    soundfont = Some(PathBuf::from(val));
                    save_cfg = true;
                }
                "--save" => {
                    i += 1;
                    let val = args.get(i).ok_or("--save requires a filename")?;
                    save_name = val.clone();
                }
                "--host" => {
                    i += 1;
                    let val = args.get(i).ok_or("--host requires <ip:port>")?;
                    net_mode = NetMode::Host(val.clone());
                }
                "--join" => {
                    i += 1;
                    let val = args.get(i).ok_or("--join requires <ip:port>")?;
                    net_mode = NetMode::Join(val.clone());
                }
                "--no-music" => {
                    no_music = true;
                    save_cfg = true;
                }
                "--music-gm" => {
                    music_mode = MusicMode::GeneralMidi;
                    no_music = false;
                    save_cfg = true;
                }
                "--music-opl" => {
                    music_mode = MusicMode::Opl;
                    no_music = false;
                    save_cfg = true;
                }
                other => {
                    return Err(format!("unknown argument: {other}\n{}", Self::usage()));
                }
            }
            i += 1;
        }

        let resolved_game_dir = game_dir.unwrap_or_else(Self::default_game_dir);
        let cfg = Self {
            game_dir: resolved_game_dir,
            soundfont,
            save_name,
            net_mode,
            no_music,
            music_mode,
            drawn_hitboxes,
            new_balance,
            sharp_far_view,
            stamina_colours,
            wide_board,
            link_address,
            link_port,
            shot_blood,
            shadows,
            board_speed,
            keys,
            options,
            custom,
        };
        if save_cfg {
            let _ = cfg.save_to_file(cfg_path);
        }
        Ok(cfg)
    }

    pub fn edition(&self) -> Edition {
        Edition {
            new_balance: self.new_balance,
            drawn_hitboxes: self.drawn_hitboxes,
            wide_board: self.wide_board,
            sharp_far_view: self.sharp_far_view,
            stamina_colours: self.stamina_colours,
            shot_blood: self.shot_blood,
            board_speed: self.board_speed,
            shadows: self.shadows,
        }
    }

    pub fn mode(&self) -> Mode {
        match self.edition() {
            Edition::ORIGINAL => Mode::Original,
            Edition::ENHANCED => Mode::Enhanced,
            _ => Mode::Custom,
        }
    }

    /// Takes up one of the three. Custom is one's own mix, if there has been one.
    pub fn choose(&mut self, mode: Mode) {
        if self.mode() == Mode::Custom {
            self.custom = Some(self.edition());
        }
        let edition = match mode {
            Mode::Original => Edition::ORIGINAL,
            Mode::Enhanced => Edition::ENHANCED,
            Mode::Custom => self.custom.unwrap_or_else(|| self.edition()),
        };
        Edition {
            new_balance: self.new_balance,
            drawn_hitboxes: self.drawn_hitboxes,
            wide_board: self.wide_board,
            sharp_far_view: self.sharp_far_view,
            stamina_colours: self.stamina_colours,
            shot_blood: self.shot_blood,
            board_speed: self.board_speed,
            shadows: self.shadows,
        } = edition;
    }

    /// Picks the next speed for the board.
    pub fn next_board_speed(&mut self) {
        let at = BOARD_SPEEDS.iter().position(|&speed| speed == self.board_speed);
        self.board_speed = BOARD_SPEEDS[at.map_or(0, |at| (at + 1) % BOARD_SPEEDS.len())];
    }

    /// Empty if a packaged game has no game folder beside it: the player is to choose one.
    pub fn default_game_dir() -> PathBuf {
        let local = PathBuf::from("game");
        // A packaged game looks beside itself, and knows nothing of the machine it was built on.
        if let Some(beside) = packaged_dir().map(|dir| dir.join("game")) {
            return [beside, local].into_iter().find(|dir| dir.exists()).unwrap_or_default();
        }
        if local.exists() {
            return local;
        }
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../game")
    }

    /// Goes back to the usual folder if the game's is not there, as when the settings came
    /// from another computer. Returns what to tell the player about it.
    pub fn find_game_dir(&mut self, usual: PathBuf) -> Option<String> {
        if self.game_dir.is_dir() {
            return None;
        }
        if !usual.is_dir() {
            let what = if self.game_dir.as_os_str().is_empty() { "CHOOSE YOUR" } else { "NOT FOUND:" };
            return Some(format!("{what} GAME DATA DIR WITH THE BUTTON ABOVE."));
        }
        let missing = std::mem::replace(&mut self.game_dir, usual);
        println!("No game data in {}; using {}", missing.display(), self.game_dir.display());
        None
    }

    pub fn save_to_file(&self, path: &Path) -> std::io::Result<()> {
        let sf = self
            .soundfont
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mode_str = match self.music_mode {
            MusicMode::GeneralMidi => "gm",
            MusicMode::Opl => "opl",
        };
        let content = format!(
            "game_dir={}\nsoundfont={}\nno_music={}\nmusic_mode={}\ndrawn_hitboxes={}\nnew_balance={}\nsharp_far_view={}\nstamina_colours={}\nwide_board={}\nboard_speed={}\nshot_blood={}\nshadows={}\nlink_address={}\nlink_port={}\n{}{}{}",
            self.game_dir.display(),
            sf,
            self.no_music,
            mode_str,
            self.drawn_hitboxes,
            self.new_balance,
            self.sharp_far_view,
            self.stamina_colours,
            self.wide_board,
            self.board_speed,
            self.shot_blood,
            self.shadows,
            self.link_address,
            self.link_port,
            self.custom.map_or(String::new(), |e| format!("custom={}\n", e.to_line())),
            self.keys.to_lines(),
            self.options.to_lines()
        );
        std::fs::write(path, content)
    }

    pub fn usage() -> String {
        "Usage: dark-legions [--game-dir <PATH>] [--sf2 <PATH_TO_SF2>] [--save <SLOT0.QGM>] [--no-music | --music-gm | --music-opl] [--host <IP:PORT> | --join <IP:PORT>] [--play] [--debug] [--debug-fight]".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_mix_from_before_shadows_is_still_read() {
        let read = |line| Edition::from_line(line).expect("a mix");
        // With the buying screen, without it, and with shadows.
        assert_eq!(read("1,0,1,0,1,1,0,300"), read("1,0,1,0,1,0,300"));
        assert!(!read("1,0,1,0,1,0,300").shadows);
        assert!(read("1,0,1,0,1,0,300,1").shadows);
        assert_eq!(Edition::from_line(&Edition::ENHANCED.to_line()), Some(Edition::ENHANCED));
    }

    #[test]
    fn a_mix_saved_with_the_buying_screen_still_reads() {
        let mix = Edition::from_line("1,0,1,1,0,1,0,300").unwrap();
        assert_eq!(Some(mix), Edition::from_line(&mix.to_line()));
        assert!(mix.stamina_colours && !mix.shot_blood && mix.board_speed == 300);
    }

    #[test]
    fn ones_own_mix_is_kept_while_a_set_one_is_in_use() {
        let mut cfg = LauncherConfig::load(&["dl-app".to_string()], Path::new("no such file")).unwrap();
        assert_eq!(cfg.mode(), Mode::Original);
        cfg.wide_board = true;
        assert_eq!(cfg.mode(), Mode::Custom);
        let mine = cfg.edition();
        cfg.choose(Mode::Enhanced);
        assert_eq!((cfg.mode(), cfg.edition()), (Mode::Enhanced, Edition::ENHANCED));
        cfg.choose(Mode::Original);
        assert_eq!(cfg.mode(), Mode::Original);
        let kept = std::env::temp_dir().join("dl-app-edition.cfg");
        cfg.save_to_file(&kept).unwrap();
        let mut again = LauncherConfig::load(&["dl-app".to_string()], &kept).unwrap();
        let _ = std::fs::remove_file(kept);
        again.choose(Mode::Custom);
        assert_eq!(again.edition(), mine);
    }

    #[test]
    fn a_missing_game_folder_gives_way_to_the_usual_one() {
        let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut cfg = LauncherConfig::load(&["dl-app".to_string()], Path::new("no such file")).unwrap();
        cfg.game_dir = here.join("no such folder");
        assert!(cfg.find_game_dir(here.join("nor this one")).is_some());
        assert_eq!(cfg.game_dir, here.join("no such folder"));
        assert_eq!(cfg.find_game_dir(here.clone()), None);
        assert_eq!(cfg.game_dir, here);
        assert_eq!(cfg.find_game_dir(here.join("src")), None);
        assert_eq!(cfg.game_dir, here);
    }

    #[test]
    fn cli_args_override_and_persist_config() {
        let tmp = std::env::temp_dir().join("dl_launcher_test.cfg");
        let _ = std::fs::remove_file(&tmp);

        let args = vec![
            "dl-app".to_string(),
            "--game-dir".to_string(),
            "C:\\og_dl\\game".to_string(),
            "--sf2".to_string(),
            "C:\\sf2\\gm.sf2".to_string(),
            "--save".to_string(),
            "SLOT1.QGM".to_string(),
        ];
        let cfg = LauncherConfig::load(&args, &tmp).expect("load cli");
        assert_eq!(cfg.game_dir, PathBuf::from("C:\\og_dl\\game"));
        assert_eq!(cfg.soundfont, Some(PathBuf::from("C:\\sf2\\gm.sf2")));
        assert_eq!(cfg.save_name, "SLOT1.QGM");

        // Reload without CLI args => reads persisted file
        let mut reloaded = LauncherConfig::load(&["dl-app".to_string()], &tmp).expect("reload");
        // The saved game is named for one run only.
        assert_eq!(reloaded, LauncherConfig { save_name: DEFAULT_SAVE_NAME.to_string(), ..cfg });

        reloaded.keys.bind(crate::keys::Action::P1Attack4, 0, winit::keyboard::KeyCode::Space);
        reloaded.drawn_hitboxes = true;
        reloaded.new_balance = true;
        reloaded.sharp_far_view = true;
        assert!(!reloaded.stamina_colours);
        reloaded.stamina_colours = true;
        reloaded.wide_board = true;
        reloaded.options.grid = true;
        reloaded.shot_blood = true;
        reloaded.options.music = 0;
        assert_eq!(reloaded.board_speed, 100);
        reloaded.next_board_speed();
        assert_eq!(reloaded.board_speed, 150);
        reloaded.save_to_file(&tmp).expect("save keys");
        let again = LauncherConfig::load(&["dl-app".to_string()], &tmp).expect("reload keys");
        assert_eq!(again, reloaded);

        let _ = std::fs::remove_file(&tmp);
    }
}
