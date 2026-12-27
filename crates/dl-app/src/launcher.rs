//! Cross-platform in-window Launcher / Main Menu screen (`dl-app`).

use crate::config::{LauncherConfig, Mode, MusicMode};
use crate::font::draw_text;
use crate::keys::Action;
use crate::viewport::Framebuffer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherAction {
    PickGameDir,
    PickSoundFont,
    LaunchGame,
    ToggleNoMusic,
    ToggleMusicMode,
    ToggleHitboxes,
    ToggleNewBalance,
    ToggleShotBlood,
    ToggleShadows,
    MapEditor,
    ToggleSharpFarView,
    ToggleWideBoard,
    ToggleStaminaColours,
    NextBoardSpeed,
    DebugFight,
    KeyBindings,
    Jukebox,
    OpenOptions,
    CloseOptions,
    Choose(Mode),
}

#[derive(Debug, Clone, Copy)]
pub struct ButtonRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub action: LauncherAction,
}

impl ButtonRect {
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// The buttons of the first screen, or of the options. `debug` adds what is for testing.
pub fn launcher_buttons(options: bool, debug: bool) -> Vec<ButtonRect> {
    use LauncherAction::*;
    let button = |x, y, w, h, action| ButtonRect { x, y, w, h, action };
    if !options {
        let mut out = vec![
            button(80, 160, 340, 56, LaunchGame),
            button(80, 232, 340, 40, OpenOptions),
            button(80, 284, 340, 40, MapEditor),
            button(80, 376, 200, 40, ToggleNoMusic),
            button(300, 376, 300, 40, ToggleMusicMode),
            button(620, 376, 260, 40, KeyBindings),
            button(80, 424, 220, 40, PickSoundFont),
            button(80, 472, 220, 40, PickGameDir),
        ];
        if debug {
            out.extend([button(580, 232, 300, 40, DebugFight), button(580, 284, 300, 40, Jukebox)]);
        }
        return out;
    }
    let mut out = vec![
        button(60, 64, 260, 44, Choose(Mode::Original)),
        button(350, 64, 260, 44, Choose(Mode::Custom)),
        button(640, 64, 260, 44, Choose(Mode::Enhanced)),
    ];
    // The differences, in two columns.
    let differences = [
        ToggleNewBalance,
        ToggleHitboxes,
        ToggleWideBoard,
        ToggleSharpFarView,
        ToggleStaminaColours,
        ToggleShotBlood,
        NextBoardSpeed,
        ToggleShadows,
    ];
    for (i, action) in differences.into_iter().enumerate() {
        let (column, row) = (i as i32 % 2, i as i32 / 2);
        out.push(button(60 + 430 * column, 140 + 48 * row, 410, 40, action));
    }
    out.push(button(640, 520, 260, 40, CloseOptions));
    out
}

pub fn hit_test_launcher(px: i32, py: i32, options: bool, debug: bool) -> Option<LauncherAction> {
    launcher_buttons(options, debug).into_iter().find(|b| b.contains(px, py)).map(|b| b.action)
}

pub fn render_launcher(fb: &mut Framebuffer, cfg: &LauncherConfig, status_msg: &str, options: bool, debug: bool) {
    fb.clear(0x00141822);

    if options {
        draw_text(fb, 60, 20, 3, 0x00FFD700, "OPTIONS");
        draw_text(fb, 60, 118, 2, 0x009BB0CC, "WHAT DIFFERS FROM THE ORIGINAL");
    } else {
        draw_text(fb, 80, 60, 4, 0x00FFD700, "DARK LEGIONS");
        draw_text(fb, 80, 106, 2, 0x009BB0CC, "CROSS-PLATFORM LAUNCHER");
        draw_text(fb, 80, 350, 2, 0x009BB0CC, "SOUND, FILES AND KEYS");
    }

    let game_str = cfg.game_dir.display().to_string();
    // The one that would be played: the chosen one, or else the one found.
    let sf_str = cfg
        .soundfont
        .clone()
        .filter(|p| p.exists())
        .or_else(|| crate::audio::find_soundfont(&cfg.game_dir))
        .map(|p| crate::audio::shown_soundfont(&p))
        .unwrap_or_else(|| "(NONE - SET .SF2 FOR MIDI MUSIC)".to_string());

    let launch_label = format!("LAUNCH GAME ({})", cfg.keys.name(Action::Confirm));

    let speed_label = match cfg.board_speed {
        100 => "BOARD SPEED: ORIGINAL".to_string(),
        speed => format!("BOARD SPEED: X {}", speed as f32 / 100.0),
    };

    let mode = cfg.mode();
    let mode_name = |mode| match mode {
        Mode::Original => "ORIGINAL",
        Mode::Custom => "CUSTOM",
        Mode::Enhanced => "ENHANCED",
    };

    for btn in launcher_buttons(options, debug) {
        let mode_label = match cfg.music_mode {
            MusicMode::GeneralMidi => "MUSIC: GENERAL MIDI",
            MusicMode::Opl => "MUSIC: OPL FM",
        };
        let no_music_label = if cfg.no_music {
            "[X] NO MUSIC"
        } else {
            "[ ] NO MUSIC"
        };
        let (bg, border, label, value) = match btn.action {
            LauncherAction::Choose(which) if which == mode => (0x002B5B3E, 0x00FFD700, mode_name(which), ""),
            LauncherAction::Choose(which) => (0x00242C3D, 0x004B6690, mode_name(which), ""),
            LauncherAction::OpenOptions => (0x00242C3D, 0x004B6690, "OPTIONS", mode_name(mode)),
            LauncherAction::CloseOptions => (0x00242C3D, 0x004B6690, "BACK", ""),
            LauncherAction::PickGameDir => (
                0x00242C3D,
                0x004B6690,
                "GAME DATA DIR",
                game_str.as_str(),
            ),
            LauncherAction::PickSoundFont => (
                0x00242C3D,
                0x004B6690,
                "SOUNDFONT .SF2",
                sf_str.as_str(),
            ),
            LauncherAction::LaunchGame => (
                0x002B5B3E,
                0x0063C77F,
                launch_label.as_str(),
                "",
            ),
            LauncherAction::ToggleNoMusic => (
                if cfg.no_music { 0x004A2A2A } else { 0x00242C3D },
                if cfg.no_music { 0x00D16666 } else { 0x004B6690 },
                no_music_label,
                "",
            ),
            LauncherAction::ToggleMusicMode => (
                0x00242C3D,
                if cfg.no_music { 0x00333B48 } else { 0x004B6690 },
                mode_label,
                "",
            ),
            LauncherAction::ToggleHitboxes => (
                0x00242C3D,
                0x004B6690,
                if cfg.drawn_hitboxes { "HITBOXES: AS DRAWN" } else { "HITBOXES: ORIGINAL" },
                "",
            ),
            LauncherAction::ToggleNewBalance => (
                0x00242C3D,
                0x004B6690,
                if cfg.new_balance { "BATTLE NEW BALANCE: ON" } else { "BATTLE NEW BALANCE: OFF" },
                "",
            ),
            LauncherAction::ToggleSharpFarView => (
                0x00242C3D,
                0x004B6690,
                if cfg.sharp_far_view { "FAR BATTLE VIEW: SHARP" } else { "FAR BATTLE VIEW: ORIGINAL" },
                "",
            ),
            LauncherAction::ToggleWideBoard => (
                0x00242C3D,
                0x004B6690,
                if cfg.wide_board { "BOARD VIEW: WIDE" } else { "BOARD VIEW: ORIGINAL" },
                "",
            ),
            LauncherAction::ToggleStaminaColours => (
                0x00242C3D,
                0x004B6690,
                if cfg.stamina_colours { "STAMINA COLOURS: ON" } else { "STAMINA COLOURS: OFF" },
                "",
            ),
            LauncherAction::ToggleShotBlood => (
                0x00242C3D,
                0x004B6690,
                if cfg.shot_blood { "HIT BLOOD: ON" } else { "HIT BLOOD: OFF" },
                "",
            ),
            LauncherAction::ToggleShadows => (
                0x00242C3D,
                0x004B6690,
                if cfg.shadows { "SHADOWS: ON" } else { "SHADOWS: OFF" },
                "",
            ),
            LauncherAction::NextBoardSpeed => (0x00242C3D, 0x004B6690, speed_label.as_str(), ""),
            LauncherAction::DebugFight => (0x00242C3D, 0x004B6690, "DEBUG FIGHT", ""),
            LauncherAction::KeyBindings => (0x00242C3D, 0x004B6690, "KEY BINDINGS", ""),
            LauncherAction::MapEditor => (0x00242C3D, 0x004B6690, "MAP EDITOR", ""),
            LauncherAction::Jukebox => (0x00242C3D, 0x004B6690, "JUKEBOX", ""),
        };
        fb.fill_rect(btn.x, btn.y, btn.w, btn.h, bg);
        fb.stroke_rect(btn.x, btn.y, btn.w, btn.h, border);
        draw_text(fb, btn.x + 14, btn.y + 15, 2, 0x00FFFFFF, label);
        if !value.is_empty() {
            let trimmed: String = value.chars().take(46).collect();
            draw_text(fb, btn.x + btn.w + 20, btn.y + 15, 2, 0x00D8E2EE, &trimmed);
        }
    }

    if !status_msg.is_empty() {
        draw_text(fb, 250, 578, 2, 0x00FF7777, status_msg);
    }
    let leave = if options { "BACK" } else { "QUIT" };
    draw_text(fb, 60, 578, 2, 0x007E8FA6, &format!("{}: {leave}", cfg.keys.name(Action::Back)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{ViewMode, DEFAULT_STRATEGIC_HEIGHT, DEFAULT_STRATEGIC_WIDTH};
    use std::path::PathBuf;

    #[test]
    fn launcher_hit_test_and_render_work() {
        assert_eq!(hit_test_launcher(100, 180, false, false), Some(LauncherAction::LaunchGame));
        assert_eq!(hit_test_launcher(100, 250, false, false), Some(LauncherAction::OpenOptions));
        assert_eq!(hit_test_launcher(700, 80, true, false), Some(LauncherAction::Choose(Mode::Enhanced)));
        assert_eq!(hit_test_launcher(10, 10, true, false), None);
        assert_eq!(hit_test_launcher(600, 250, false, false), None);
        assert_eq!(hit_test_launcher(600, 250, false, true), Some(LauncherAction::DebugFight));
        // No button lies on another.
        for options in [false, true] {
            let all = launcher_buttons(options, true);
            for (i, b) in all.iter().enumerate() {
                assert_eq!(hit_test_launcher(b.x + b.w / 2, b.y + b.h / 2, options, true), Some(b.action), "{i}");
            }
        }

        let cfg = LauncherConfig {
            game_dir: PathBuf::from("game"),
            soundfont: None,
            save_name: "SLOT0.QGM".to_string(),
            net_mode: crate::config::NetMode::Local,
            no_music: false,
            music_mode: MusicMode::Opl,
            drawn_hitboxes: false,
            new_balance: false,
            sharp_far_view: false,
            stamina_colours: true,
            wide_board: false,
            link_address: String::new(),
            link_port: 7777,
            shot_blood: false,
            shadows: false,
            board_speed: 150,
            keys: Default::default(),
            options: Default::default(),
            custom: None,
        };
        let mut fb = Framebuffer::new(ViewMode::Strategic {
            width: DEFAULT_STRATEGIC_WIDTH,
            height: DEFAULT_STRATEGIC_HEIGHT,
        });
        render_launcher(&mut fb, &cfg, "", true, false);
        render_launcher(&mut fb, &cfg, "", false, true);
        assert!(fb.pixels.iter().any(|&p| p == 0x00FFD700));
        if let Ok(to) = std::env::var("SHOW_DIR") {
            let mut out = format!("P6 {} {} 255\n", fb.width, fb.height).into_bytes();
            out.extend(fb.pixels.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
            std::fs::write(PathBuf::from(to).join("launcher.ppm"), out).unwrap();
        }
    }
}
