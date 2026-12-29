// A released game is a window and nothing else.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

pub mod audio;
pub mod board_fx;
mod board_reels;
mod board_show;
pub mod config;
mod battle_camera;
mod board_geometry;
mod credits;
mod debug_fight;
mod debug_link;
mod editor;
pub mod fm;
mod fight_sounds;
mod files;
mod font;
pub mod jukebox;
mod key_editor;
mod keys;
mod options;
mod pad;
mod game_over;
mod launcher;
mod lobby;
pub mod menu;
pub mod og_ui;
pub mod pal_cycle;
pub mod lore;
mod map_list;
mod picker;
mod placing;
mod renderer;
mod roster;
mod screenshot;
pub mod session;
pub mod setup;
mod shop;
pub mod sprites;
pub mod viewport;

use std::num::NonZeroU32;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use battle_camera::BattleCamera;
use board_geometry::Geometry;
use audio::{loudness, AudioEngine, Lasting};
use board_show::{Sheets, Show, Shot};
use config::{LauncherConfig, MusicMode, NetMode, launcher_cfg, BoardOptions};
use credits::Credits;
use debug_fight::DebugFight;
use debug_link::{DebugLink, Start};
use key_editor::{KeyEditor, Outcome};
use keys::{Action, Group};
use dl_assets::amp::ArenaObstacleMap;
use dl_assets::save::SavedGame;
use dl_sim::art::HitArt;
use dl_sim::fighter;
use dl_sim::board::StrategicBoard;
use dl_sim::board_ext::check_aura_or_terrain;
use dl_net::protocol::{GameAction, NetMessage};
use dl_net::rollback::Rollback;
use dl_net::transport::{NetTransport, TcpTransport};
use lobby::{Arrived, Building, Lobby, Offer, Peer, Terms};
use dl_sim::phantom::unseen;
use dl_sim::battle::{
    battle_input, BattleState, BATTLE_START, INPUT_HELD_MASK,
};
use dl_sim::combat::{
    arena_assets_for_terrain, arena_variant, combat_sync_to_unit,
    resolve_combat_outcome, ArenaWalkability, CombatOutcome, Combatant,
};
use dl_sim::movement::{reachable_tiles, remove_unit, MoveOutcome};
use dl_sim::orders::{OrderQueue, OrderType};
use dl_sim::specials::{
    check_special_preconditions,
    find_adjacent_target_tiles_3x3, teleport_targets,
    find_ranged_targets_ring_3_to_6, thief_targets, SpecialCheck,
};
use dl_sim::traps::{TrapDecryptPuzzle, TrapType};
use font::draw_text;
use jukebox::Jukebox;
use picker::{Picker, PickerButton};
use placing::PlacementState;
use shop::Next;
use launcher::{hit_test_launcher, render_launcher, LauncherAction};
use menu::{
    hit_test_closed_door, hit_test_link_screen, hit_test_og_menu, hit_test_quick_start,
    window_to_og_coords, DoorState, IntroPlayer, LinkAction, OgMainMenu, OgMenuAction, Pressed, QuickStartAction,
};
use files::{Files, Kind, Picked};
use game_over::GameOverState;
use og_ui::{
    apply_text_input_char, decode_toolbar_button, hit_test_polygon_buttons,
    ToolbarAction,
};
use renderer::{
    og_3d_tile_at_with_mask, render_battle_arena,
    render_strategic_board, render_strategic_hud, render_strategic_og_7x7, render_unit_stats_card,
    STRAT_TILE_PX,
};
use session::{ActionOutcome, GameSession};
use og_ui::LockInput;
use setup::{
    ArmyPurchaseState, SetupState,
};
use sprites::SpriteAtlas;
use viewport::{
    Framebuffer, ViewMode, BATTLE_HEIGHT, BATTLE_WIDTH, DEFAULT_STRATEGIC_HEIGHT, DEFAULT_STRATEGIC_WIDTH,
};
use winit::dpi::LogicalSize;
use winit::event::{ElementState, Event, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::WindowBuilder;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingSpecialKind {
    WizardFreeze,
    TemplarHeal,
    IllusionSpawn,
    ConjureSpawn,
    ThiefDisarm,
    WaterTeleport,
    FlyTeleport,
}

/// The order that the pointer gives to the unit it is clicked on.
fn order_of_cursor(cursor: u8) -> Option<OrderType> {
    match cursor {
        // The orb, the hand, the two arrows and the one.
        4 => Some(OrderType::FollowLord),
        5 => Some(OrderType::ChaseTemplar),
        6 => Some(OrderType::EscortUnit),
        7 => Some(OrderType::MoveToTile),
        _ => None,
    }
}

/// What the board's button with this number does (`0x4A7DC`), said under the mouse.
fn button_hint(button: i32) -> Option<&'static str> {
    Some(match button {
        4 => "RETURN TO THE MAIN MENU",
        5 => "SEND A MESSAGE",
        6 => "VIEW YOUR ARMY",
        7 => "OPTIONS",
        8 => "OVERHEAD VIEW",
        9 => "PERSPECTIVE VIEW",
        10 => "LOOK AT A CHARACTER",
        11 => "CANCEL A CHARACTER'S ORDERS",
        12 => "USE A SPECIAL POWER",
        13 => "ORDER: GO TO YOUR ORB HOLDER",
        14 => "ORDER: GO TO A TEMPLAR TO BE HEALED",
        15 => "ORDER: ESCORT A CHARACTER",
        16 => "ORDER: MOVE TO A PLACE",
        _ => return None,
    })
}

/// Whether the mouse is on one of the two gargoyles that open the menu.
fn on_statue(x: i32, y: i32) -> bool {
    ((0..=37).contains(&x) && (64..=140).contains(&y)) || ((283..=319).contains(&x) && (62..=140).contains(&y))
}

/// Which tile a click on the 3D board means: that of the figure it is on, or else that of the
/// ground. Ground that is a target comes before a figure standing in front of it that is not.
fn clicked_tile(figure: Option<(i32, i32)>, ground: Option<(i32, i32)>, targets: &[(i16, i16)]) -> (i32, i32) {
    let aimed = |(x, y): (i32, i32)| targets.contains(&(x as i16, y as i16));
    let past_figure = ground.filter(|&tile| aimed(tile) && !figure.is_some_and(aimed));
    past_figure.or(figure).or(ground).unwrap_or((-1, -1))
}

/// Whether the mouse is on an end of turn button: the arrows under the board in perspective, and
/// the round buttons beside the bar overhead (`0x3540C`).
fn on_end_turn(overhead: bool, x: i32, y: i32) -> bool {
    if overhead {
        ((14..=34).contains(&x) || (287..=307).contains(&x)) && (16..=34).contains(&y)
    } else {
        (149..=174).contains(&x) && (190..=199).contains(&y)
    }
}

/// Any number at all, for luck that only this side of a network game needs to know about.
fn dice() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() ^ d.as_secs() as u32)
}

/// Where the box that asks about new orders says yes.

/// Time between battle frames: 6 ticks of the original's 100 Hz timer.
const BATTLE_FRAME: std::time::Duration = std::time::Duration::from_millis(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingSpecial {
    kind: PendingSpecialKind,
    caster_slot: usize,
}

/// The box in which one picks a creature, while it is up.
struct SpellPickerState {
    caster_type: u8,
    caster_slot: usize,
    /// Where the creature shall appear. A Shape Shifter becomes it itself.
    at: Option<(i16, i16)>,
    picker: Picker,
}

struct PlayingState {
    arena: ArenaObstacleMap,
    atlas: Option<SpriteAtlas>,
    audio: Option<AudioEngine>,
    walk: ArenaWalkability,
    session: GameSession,
    net_tx: Option<TcpTransport>,
    /// The other side of a network game has gone.
    peer_gone: bool,
    active_player: usize,
    player_human: [bool; 2],
    in_battle: bool,
    /// Set for a fight from the debug screen, which returns there when it ends.
    debug: Option<DebugFight>,
    /// The other side has ended this debug fight.
    debug_stopped: bool,
    /// When a debug fight was decided.
    debug_over: Option<std::time::Instant>,
    og_strategic_res: bool,
    overhead_view: bool,
    cam_x: i32,
    cam_y: i32,
    /// Where each player here was looking when their last turn ended.
    views: [Option<(i32, i32)>; 2],
    /// How much of the board the 3D view shows.
    geo: Geometry,
    /// Whether the mouse wheel changes that: the launcher's wide view.
    zoomable: bool,
    selected_slot: Option<usize>,
    reachable: Vec<(i16, i16)>,
    pending_special: Option<PendingSpecial>,
    /// The order whose tile or unit is being picked, for the selected unit.
    pending_order: Option<OrderType>,
    /// The order that would replace the one the selected unit has, if the player says yes.
    confirm_order: Option<OrderType>,
    active_cursor: u8,
    battle: BattleState,
    /// Set for a network fight; `battle` then holds its predicted state.
    /// The drawn frames, if they decide hits instead of the original's boxes.
    hit_art: Option<Arc<HitArt>>,
    new_balance: bool,
    rollback: Option<Rollback<BattleState>>,
    /// Fights started this session, matching network input to its fight.
    battle_seq: u32,
    /// Attacks of each player pressed and not yet consumed by a tick.
    battle_presses: [[bool; keys::MAX_ATTACKS]; 2],
    /// Which of its sounds each fighter makes next.
    sound_turns: fight_sounds::Turns,
    /// The army this machine plays in a network game.
    local_player: Option<usize>,
    battle_computer: [bool; 2],
    battle_attacker_id: u16,
    battle_defender_id: u16,
    battle_tile: (i16, i16),
    battle_barren_num: usize,
    battle_last_tick: std::time::Instant,
    battle_camera: BattleCamera,
    show_credits: Option<Credits>,
    show_keys_of: Option<usize>,
    show_options: bool,
    /// The volume slider held by the mouse.
    dragged_slider: Option<options::Control>,
    anim_enabled: bool,
    /// See [`LauncherConfig::board_speed`].
    board_speed: u32,
    squares_enabled: bool,
    /// `(thief_slot, x, y, puzzle)`
    trap_puzzle: Option<(usize, usize, usize, TrapDecryptPuzzle)>,
    /// The button of its screen that the mouse holds down. It works when let go.
    lock_held: Option<LockInput>,
    /// The last notes of a lock just opened, to be heard again.
    lock_notes: Vec<u8>,
    spell_picker: Option<SpellPickerState>,
    chat_active: bool,
    chat_buf: String,
    status_msg: String,
    battle_paused: bool,
    confirm_menu: bool,
    /// The army's roster, while it is up.
    roster: Option<roster::Roster>,
    /// A button shown pressed in before it takes effect, and since when.
    pressed: Option<(Button, std::time::Instant)>,
    /// The toolbar's button that is in for as long as what it opened is there.
    tool_in: Option<(usize, std::time::Instant)>,
    /// Something to know, in a box until it is answered.
    notice: Option<String>,
    /// More to say in a box, once there is nothing else going on.
    to_tell: std::collections::VecDeque<String>,
    /// The box says whose turn it is, on a black screen, and nothing goes on before it is seen.
    turn_box: bool,
    /// Who has been told that their Orb Holder's life force is going.
    told_of_holder: [bool; 2],
    /// The last `status_msg` seen, and when it came.
    said: (String, std::time::Instant),
    /// Asking whether to end the turn.
    confirm_end: bool,
    /// Asking whether the selected Fire Elemental is to go up (`0x4F734`).
    confirm_nova: bool,
    /// Asking whether to go back to the main menu.
    confirm_leave: bool,
    /// The camera before going overhead, and where going there moved it to.
    before_overhead: Option<((i32, i32), (i32, i32))>,
    show_grid: bool,
    alert_enabled: bool,
    show_toolbar: bool,
    sface_anim: Option<(usize, bool, std::time::Instant)>,
    /// What has just happened on the board, being shown.
    show: Option<Show>,
    sheets: Sheets,
    /// A fight to begin once all has been shown: attacker, defender and tile.
    next_fight: Option<(u16, u16, i16, i16)>,
    inspect_unit_id: Option<u16>,
    storm: Storm,
}

/// Thunder over the board (`0x519B8`).
struct Storm {
    due: std::time::Instant,
    /// Which thunder it is. That changes with each turn and fight.
    kind: u32,
    since: (usize, u32),
    flash: Option<std::time::Instant>,
}

impl Storm {
    fn new() -> Self {
        Self { due: std::time::Instant::now(), kind: 0, since: (2, 0), flash: None }
    }

    /// How long until the next thunder, in milliseconds, given how near an enemy is to an Orb.
    fn wait(nearness: u8, dice: u32) -> u64 {
        let (least, most) = match nearness {
            0 => (10_000, 50_000),
            1 => (40_000, 90_000),
            _ => (80_000, 120_000),
        };
        least + u64::from(dice) % (most - least + 1)
    }

    /// Whether the sky is lit up now: 11 flashes of 30 ms, 80 ms apart (`0x5305C`).
    fn is_lit(&self, now: std::time::Instant) -> bool {
        self.flash.is_some_and(|start| {
            let ms = now.duration_since(start).as_millis();
            ms < 880 && (40..70).contains(&(ms % 80))
        })
    }
}


fn unit_by_id(board: &StrategicBoard, uid: u16) -> Option<&dl_sim::unit::Unit> {
    if uid == 0 || uid > 200 {
        return None;
    }
    let (owner, slot) = if uid <= 100 {
        (0usize, (uid - 1) as usize)
    } else {
        (1usize, (uid - 101) as usize)
    };
    board.players.get(owner)?.units.get(slot)
}

fn unit_by_id_mut(board: &mut StrategicBoard, uid: u16) -> Option<&mut dl_sim::unit::Unit> {
    if uid == 0 || uid > 200 {
        return None;
    }
    let (owner, slot) = if uid <= 100 {
        (0usize, (uid - 1) as usize)
    } else {
        (1usize, (uid - 101) as usize)
    };
    board.players.get_mut(owner)?.units.get_mut(slot)
}

/// On the status line, where the original opens a box (DD-15).
const ENEMY_SEEN: &str = "AN ENEMY COMES INTO SIGHT!";

/// (`0x35B30`)
const NO_MOVES: &str = "YOU HAVE EXHAUSTED ALL YOUR MOVES FOR THIS TURN.";

/// Between the steps of a view scrolled by the pointer at its edge.
const EDGE_SCROLL: std::time::Duration = std::time::Duration::from_millis(140);

/// The buttons of boxes and screens that close what they are on.
#[derive(Debug, Clone, Copy)]
enum Button {
    /// The check of a box with nothing to choose.
    Seen,
    Yes,
    No,
    LeaveSettings,
    LeaveRoster,
    /// One on the settings page, which draws it itself.
    Setting(options::Control),
}

impl Button {
    /// How long it stays in.
    const HELD: std::time::Duration = std::time::Duration::from_millis(150);

    /// Where its pressed picture is on `SUP1.GIF`, and where that goes (`0x471E4`).
    fn pressed_picture(self) -> Option<([i32; 4], (i32, i32))> {
        let (left, at) = match self {
            Self::Seen => (135, (150, 123)),
            Self::Yes => (135, (129, 123)),
            Self::No => (157, (170, 123)),
            Self::LeaveSettings => (135, (150, 178)),
            Self::LeaveRoster => (135, (160, 178)),
            Self::Setting(_) => return None,
        };
        Some(([left, 28, 21, 19], at))
    }
}

impl PlayingState {
    fn press_button(&mut self, button: Button) {
        self.pressed = Some((button, std::time::Instant::now()));
        if let Some(a) = &self.audio {
            a.play("BUTTON.RAW");
        }
    }

    /// Whether something that a button of the toolbar opened is still there.
    fn tool_is_used(&self) -> bool {
        self.confirm_leave || self.notice.is_some() || self.roster.is_some() || self.show_options || self.chat_active
    }

    /// Lets the toolbar's button out again. Returns whether it did.
    fn let_tool_out(&mut self, now: std::time::Instant) -> bool {
        !self.tool_is_used() && self.tool_in.take_if(|(_, at)| now >= *at + Button::HELD).is_some()
    }

    /// Whether the toolbar's `i`th picture is of a button that is in: one just used, or the one
    /// whose pointer is out (`0x4A7DC`).
    fn tool_looks_pressed(&self, i: usize) -> bool {
        self.tool_in.is_some_and(|(tool, _)| tool == i)
            || (self.active_cursor != 0 && i + 4 == usize::from(self.active_cursor) + 9)
    }

    /// Does what a button of the settings page is for, other than what leads to another screen.
    fn change_setting(&mut self, control: options::Control, cfg: &mut LauncherConfig) {
        match control {
            options::Control::Animation => {
                (self.anim_enabled, self.board_speed) = options::next_animation(self.anim_enabled, self.board_speed);
                cfg.board_speed = self.board_speed;
            }
            options::Control::Grid => self.show_grid = !self.show_grid,
            options::Control::Squares => self.squares_enabled = !self.squares_enabled,
            options::Control::Alert => self.alert_enabled = !self.alert_enabled,
            options::Control::Keys => (self.show_options, self.show_keys_of) = (false, Some(self.active_player)),
            // Nothing to set up or switch to without a joystick.
            _ => {}
        }
        cfg.options = self.options(cfg.options);
    }

    /// When something held or pressed next needs doing.
    fn button_due(&self) -> Option<std::time::Instant> {
        let pressed = self.pressed.map(|(_, at)| at + Button::HELD);
        // Under a notice the box waits.
        let open = self.spell_picker.as_ref().filter(|_| self.notice.is_none());
        let picker = open.and_then(|open| open.picker.due(std::time::Instant::now()));
        let tool = self.tool_in.filter(|_| !self.tool_is_used()).map(|(_, at)| at + Button::HELD);
        pressed.or(tool).or(picker).or_else(|| self.roster.as_ref().and_then(roster::Roster::due))
    }

    fn load(cfg: &LauncherConfig, audio: Option<AudioEngine>) -> Result<Self, String> {
        let qgm_path = cfg.game_dir.join(&cfg.save_name);
        let qgm_bytes = std::fs::read(&qgm_path)
            .map_err(|e| format!("READ {}: {e}", qgm_path.display()))?;
        let saved = SavedGame::parse(&qgm_bytes).map_err(|e| format!("SAVE ERROR: {e}"))?;
        let mut ph = [saved.player_is_human[0] != 0, saved.player_is_human[1] != 0];
        if !ph[0] && !ph[1] {
            ph = [true, false];
        }
        let session = GameSession::from_saved_game(&saved).map_err(|e| format!("{e}"))?;
        Self::from_session(cfg, session, ph, audio, true, None)
    }

    /// The settings as they are now. `kept` has the volumes if there is no sound.
    fn options(&self, kept: BoardOptions) -> BoardOptions {
        let volume = |v: f32| (v * 100.0).round() as u8;
        let (music, sound) = self
            .audio
            .as_ref()
            .map_or((kept.music, kept.sound), |a| (volume(a.music_volume), volume(a.sfx_volume)));
        BoardOptions {
            animation: self.anim_enabled,
            grid: self.show_grid,
            squares: self.squares_enabled,
            alert: self.alert_enabled,
            music,
            sound,
        }
    }

    /// Opens the box for a message to the other player.
    fn open_chat(&mut self) {
        if self.net_tx.is_none() {
            self.notice = Some("CHAT MODE IS ONLY AVAILABLE IN A MODEM GAME.".to_string());
        } else {
            self.chat_active = true;
            self.chat_buf.clear();
        }
    }

    /// The other player says something. What is too long for the status line comes in a box.
    fn hear(&mut self, text: String) {
        self.status_msg = short_message("PEER", &text);
        if text.len() > SHORT_MESSAGE {
            self.to_tell.push_back(text);
        }
    }

    /// Moves the held volume slider to the pointer.
    fn drag_slider(&mut self, x: i32, kept: &mut BoardOptions) {
        let Some(slider) = self.dragged_slider else { return };
        let volume = options::volume_at(slider, x);
        if slider == options::Control::Music {
            kept.music = volume;
        } else {
            kept.sound = volume;
        }
        if let Some(a) = &mut self.audio {
            if slider == options::Control::Music {
                let have = a.music_volume;
                a.adjust_music_volume(f32::from(volume) / 100.0 - have);
            } else {
                a.set_sfx_volume(f32::from(volume) / 100.0);
            }
        }
    }

    /// Goes straight into the fight the debug screen describes.
    fn debug_fight(
        cfg: &LauncherConfig,
        setup: &DebugFight,
        audio: Option<AudioEngine>,
        link: Option<(Peer, u32)>,
    ) -> Result<Self, String> {
        let mut local = LauncherConfig {
            net_mode: NetMode::Local,
            ..cfg.clone()
        };
        // With another machine, by the host's rules.
        if let Some((peer, _)) = &link {
            (local.drawn_hitboxes, local.new_balance) = (peer.drawn_hitboxes, peer.new_balance);
        }
        let session = GameSession::from_board(setup.board());
        let human = setup.sides.map(|s| !s.computer);
        let mut p = Self::from_session(&local, session, human, audio, false, None)?;
        // Loading may have handed the turn over; the sides are as chosen regardless.
        p.player_human = human;
        p.debug = Some(setup.clone());
        if let Some((peer, fight)) = link {
            p.local_player = Some(peer.player);
            p.net_tx = Some(peer.net);
            p.player_human = [true, true];
            // Starting counts it up, and both sides must come to the same number.
            p.battle_seq = fight - 1;
        }
        p.see_notice();
        p.start_battle(&local, 1, 101, debug_fight::TILE.0, debug_fight::TILE.1);
        p.battle.c0.tune = setup.tune_of(0);
        p.battle.c1.tune = setup.tune_of(1);
        p.battle.c0.walk_start = setup.walk_of(0);
        p.battle.c1.walk_start = setup.walk_of(1);
        Ok(p)
    }

    fn from_placement(
        cfg: &LauncherConfig,
        placed: &PlacementState,
        audio: Option<AudioEngine>,
    ) -> Result<Self, String> {
        Self::from_session(cfg, placed_session(placed), placed.player_human, audio, false, None)
    }

    /// `resumed` carries on with a turn that had begun when the game was saved.
    fn from_session(
        cfg: &LauncherConfig,
        mut session: GameSession,
        player_human: [bool; 2],
        mut audio: Option<AudioEngine>,
        resumed: bool,
        peer: Option<Peer>,
    ) -> Result<Self, String> {
        let amp_path = cfg.game_dir.join("BUR00.AMP");
        let amp_bytes = std::fs::read(&amp_path)
            .map_err(|e| format!("READ {}: {e}", amp_path.display()))?;
        let arena = ArenaObstacleMap::parse(&amp_bytes).map_err(|e| format!("AMP ERROR: {e}"))?;
        let mut atlas = SpriteAtlas::load_from_game_dir(&cfg.game_dir).ok();
        if let Some(a) = &mut atlas {
            a.shot_blood = cfg.shot_blood;
        }
        if audio.is_none() {
            audio = AudioEngine::try_new(
                &cfg.game_dir,
                cfg.soundfont.as_deref(),
                cfg.no_music,
                cfg.music_mode,
            );
        }
        if let Some(a) = &mut audio {
            let have = a.music_volume;
            a.adjust_music_volume(f32::from(cfg.options.music) / 100.0 - have);
            a.set_sfx_volume(f32::from(cfg.options.sound) / 100.0);
            // `sfx_play_random_cycle_4 @ 0x53388` (0x52DF0): ['AB', 'CD', 'CD', 'G']
            a.next_song(&cfg.game_dir, false);
        }
        // `BUR00.AMP`: burnt terrain uses remap table 3.
        let walk = ArenaWalkability::from_tiles(&arena, 3);
        let [(sx0, sy0), (sx1, sy1)] = BATTLE_START;
        // A network game is played by the host's rules.
        let (drawn_hitboxes, new_balance) = peer
            .as_ref()
            .map_or((cfg.drawn_hitboxes, cfg.new_balance), |p| (p.drawn_hitboxes, p.new_balance));
        let local_player = peer.as_ref().map(|p| p.player);
        let mut net_tx = peer.map(|p| p.net);

        let hit_art = if drawn_hitboxes {
            let art = HitArt::load(&cfg.game_dir).map_err(|e| format!("BATTLE SPRITES: {e}"))?;
            Some(Arc::new(art))
        } else {
            None
        };

        let player_human = if net_tx.is_some() { [true, true] } else { player_human };
        let mut active_player = session.board.active_player as usize;
        if active_player >= 2 {
            active_player = 0;
        }
        session.events = Some(Vec::new());
        // A joining peer receives a game whose turn has already begun.
        if !resumed && local_player != Some(1) {
            session.begin_player_turn(active_player);
        }
        if let (Some(0), Some(t)) = (local_player, net_tx.as_mut()) {
            let game = session.to_saved_game(active_player, player_human);
            t.send(&NetMessage::StateSnapshot(game.to_bytes()))
                .map_err(|e| format!("SEND GAME: {e}"))?;
        }

        // Never show a person where the computer's Orb Holder is.
        let viewer = local_player
            .unwrap_or(if player_human[active_player] { active_player } else { 1 - active_player });
        let tiles = if cfg.wide_board { Geometry::WIDE.tiles } else { Geometry::ORIGINAL.tiles };
        let (init_cam_x, init_cam_y) = home_view(&session.board, viewer, tiles);

        let mut st = Self {
            arena,
            atlas,
            audio,
            walk,
            session,
            net_tx,
            peer_gone: false,
            active_player,
            player_human,
            in_battle: false,
            debug: None,
            debug_stopped: false,
            debug_over: None,
            og_strategic_res: true,
            overhead_view: false,
            cam_x: init_cam_x,
            cam_y: init_cam_y,
            views: [None; 2],
            geo: if cfg.wide_board { Geometry::WIDE } else { Geometry::ORIGINAL },
            zoomable: cfg.wide_board,
            selected_slot: None,
            reachable: Vec::new(),
            pending_special: None,
            pending_order: None,
            confirm_order: None,
            active_cursor: 0,
            battle: BattleState::new(
                Combatant {
                    new_balance: false,
                    tune: [None; 3],
                    walk_start: None,
                    loosed: Default::default(),
                char_type: 3,
                x: sx0,
                y: sy0,
                center_off_x: 12,
                center_off_y: 12,
                hp: 30,
                max_hp: 30,
                stamina: 20,
                max_stamina: 20,
                stamina_regen_delay: 2,
                strength: 5,
                speed: 4,
                facing: 3,
                is_illusion: false,
                zombie: false,
                act: Default::default(),
            },
                Combatant {
                    new_balance: false,
                    tune: [None; 3],
                    walk_start: None,
                    loosed: Default::default(),
                char_type: 0,
                x: sx1,
                y: sy1,
                center_off_x: 12,
                center_off_y: 12,
                hp: 25,
                max_hp: 25,
                stamina: 20,
                max_stamina: 20,
                stamina_regen_delay: 2,
                strength: 4,
                speed: 4,
                facing: 7,
                is_illusion: false,
                zombie: false,
                act: Default::default(),
            },
            ),
            hit_art,
            new_balance,
            rollback: None,
            battle_seq: 0,
            battle_presses: Default::default(),
            sound_turns: Default::default(),
            local_player,
            battle_computer: [false; 2],
            battle_attacker_id: 0,
            battle_defender_id: 0,
            battle_tile: (0, 0),
            battle_barren_num: 4,
            battle_last_tick: std::time::Instant::now(),
            battle_camera: BattleCamera::default(),
            show_credits: None,
            show_keys_of: None,
            show_options: false,
            dragged_slider: None,
            anim_enabled: cfg.options.animation,
            board_speed: cfg.board_speed,
            squares_enabled: cfg.options.squares,
            trap_puzzle: None,
            lock_held: None,
            spell_picker: None,
            chat_active: false,
            chat_buf: String::new(),
            status_msg: String::new(),
            battle_paused: false,
            confirm_menu: false,
            roster: None,
            notice: None,
            to_tell: Default::default(),
            turn_box: false,
            told_of_holder: [false; 2],
            pressed: None,
            tool_in: None,
            said: (String::new(), std::time::Instant::now()),
            confirm_end: false,
            confirm_nova: false,
            confirm_leave: false,
            before_overhead: None,
            show_grid: cfg.options.grid,
            alert_enabled: cfg.options.alert,
            show_toolbar: false,
            sface_anim: None,
            show: None,
            sheets: Sheets::new(cfg.game_dir.clone()),
            storm: Storm::new(),
            lock_notes: Vec::new(),
            next_fight: None,
            inspect_unit_id: None,
        };
        st.show_whose_turn();
        Ok(st)
    }

    /// In a network game each side may only command its own army.
    fn is_my_turn(&self) -> bool {
        self.local_player.map_or(true, |l| l == self.active_player)
    }

    /// Whether a computer has the turn when a game starts or is loaded, and has yet to play it.
    fn computer_to_play(&self) -> bool {
        !self.player_human[self.active_player] && !self.in_battle && self.debug.is_none() && self.net_tx.is_none()
    }

    /// Who the board is shown to. Two people at one machine take turns.
    fn viewer(&self) -> Option<usize> {
        match (self.local_player, self.player_human) {
            (Some(player), _) => Some(player),
            (None, [true, false]) => Some(0),
            (None, [false, true]) => Some(1),
            _ => None,
        }
    }

    /// Whether something has happened that is still to be shown, or to have its consequences.
    fn unsettled(&self) -> bool {
        let happened = self.session.events.as_ref().is_some_and(|events| !events.is_empty());
        !self.in_battle && !self.turn_box && self.debug.is_none() && (happened || self.show.is_some() || self.next_fight.is_some())
    }

    fn shot(&self) -> Option<&Shot> {
        self.show.as_ref().filter(|_| !self.in_battle)?.shot()
    }

    /// Goes on with what is being shown, and returns when the next picture is due, or nothing once
    /// all has been seen. `changed` is set if there is something new to draw.
    fn play_show(&mut self, now: std::time::Instant, changed: &mut bool) -> Option<std::time::Instant> {
        if self.turn_box {
            return None;
        }
        let events = self.session.events.as_mut().map(std::mem::take).unwrap_or_default();
        if !events.is_empty() {
            *changed = true;
            let mut show = Show::stage(events, self.viewer(), (self.cam_x, self.cam_y), self.geo, &mut self.sheets);
            let notes = std::mem::take(&mut self.lock_notes);
            if let Some(show) = &mut show {
                show.ring(&notes);
                show.speed = self.board_speed;
            }
            if self.anim_enabled && self.og_strategic_res && !self.overhead_view {
                self.show = show;
            } else if let (Some(show), Some(audio)) = (show, &self.audio) {
                show.last_sounds().iter().for_each(|sound| audio.play(sound));
            }
        }
        let show = self.show.as_mut()?;
        *changed |= show.advance(now);
        if let Some(shot) = show.shot() {
            if shot.own {
                (self.cam_x, self.cam_y) = shot.cam;
            }
            let due = show.due();
            for sound in show.sounds() {
                if let Some(audio) = &self.audio {
                    audio.play(&sound);
                }
            }
            return Some(due);
        }
        self.show = None;
        *changed = true;
        None
    }

    /// Sees to the music, water, wind and thunder of the board.
    fn tend_sounds(&mut self, game_dir: &Path) {
        let Some(audio) = &mut self.audio else { return };
        audio.set_loop(Lasting::Fire, 0);
        audio.keep_music_going(game_dir);
        let board = &self.session.board;
        let n = self.geo.tiles;
        let view = (0..n * n).map(|i| (self.cam_x + i % n, self.cam_y + i / n));
        let classes = view.filter(|&(x, y)| x >= 0 && y >= 0 && x < board.width as i32 && y < board.height as i32);
        let classes: Vec<u8> = classes
            .filter_map(|(x, y)| board.terrain_at(x as usize, y as usize))
            .map(dl_sim::movement::terrain_class)
            .collect();
        let count = |class| classes.iter().filter(|&&c| c == class).count();
        // As if the view were of the original's 49 tiles.
        let part = |class| count(class) * 49 / (n * n) as usize;
        let (water, wind) = loudness(part(3), part(6));
        audio.set_loop(Lasting::Water, water);
        audio.set_loop(Lasting::Wind, wind);

        // It only thunders while a person is to move.
        let now = std::time::Instant::now();
        if !self.player_human[self.active_player] || self.show.is_some() {
            return;
        }
        let since = (self.active_player, self.battle_seq);
        if self.storm.since != since {
            self.storm.since = since;
            self.storm.kind = dice() % 4;
        }
        if now >= self.storm.due {
            audio.play(&format!("THUND{}.RAW", self.storm.kind));
            self.storm.flash = Some(now);
            let nearness = dl_sim::board_ext::orb_keepers_enemy_proximity(board);
            self.storm.due = now + std::time::Duration::from_millis(Storm::wait(nearness, dice() / 1000));
        }
    }

    /// Applies an action for the active player and sends it to the peer.
    fn perform(&mut self, action: GameAction) -> ActionOutcome {
        let net = self.net_tx.as_mut().map(|t| t as &mut dyn NetTransport);
        self.session.perform(self.active_player, action, net)
    }

    /// Whether the one whose turn it is sits here.
    fn plays_here(&self) -> bool {
        self.player_human[self.active_player] && self.viewer().is_none_or(|v| v == self.active_player)
    }

    /// Notes where the player whose turn ends was looking (`0x3540C`).
    fn leave_view(&mut self) {
        if self.plays_here() {
            self.views[self.active_player] = Some((self.cam_x, self.cam_y));
        }
    }

    /// Shows the player whose turn begins what they were looking at when they ended their last
    /// (`0x36360`).
    fn return_view(&mut self) {
        let player = self.active_player;
        (self.cam_x, self.cam_y) =
            self.views[player].unwrap_or_else(|| home_view(&self.session.board, player, self.geo.tiles));
        self.before_overhead = None;
    }

    /// Says whose turn it is, if two people play, before anything of theirs is shown (`0x353D0`).
    fn show_whose_turn(&mut self) {
        if self.player_human == [true, true] && self.plays_here() {
            self.notice = Some(format!("PLAYER {} ...", self.active_player + 1));
            self.turn_box = true;
        }
    }

    /// Whose turn it is, and what came of the orders they gave.
    fn announce_turn(&mut self) {
        self.status_msg = format!("PLAYER {} TURN", self.active_player + 1);
        let told = std::mem::take(&mut self.session.notices);
        if !self.plays_here() {
            return;
        }
        self.return_view();
        self.show_whose_turn();
        // Routine news goes on the status line, each kind once, and losses in a box (DD-15).
        let (mut routine, losses): (Vec<_>, Vec<_>) =
            told.into_iter().partition(|text| matches!(*text, "ORDER COMPLETED!" | "SANITY IS REGAINED!"));
        routine.sort_unstable();
        routine.dedup();
        if !routine.is_empty() {
            self.status_msg = routine.join(" ");
        }
        losses.into_iter().for_each(|text| self.tell(text));
        // Once a game (`0x3BDB4`, `0x3540C`).
        let player = self.active_player;
        let holder = unit_by_id(&self.session.board, self.session.board.orb_alive[player]);
        if holder.is_some_and(|unit| unit.revitalization() < 0) && !self.told_of_holder[player] {
            self.told_of_holder[player] = true;
            self.tell("YOUR ORBKEEPER'S LIFEFORCE REGENERATION HAS BECOME NEGATIVE.");
        }
    }

    /// Says something in a box, after all that is still to be shown.
    fn tell(&mut self, text: &str) {
        self.to_tell.push_back(text.to_string());
    }

    /// Opens the box with the next thing to say. Returns whether there was one.
    fn tell_next(&mut self) -> bool {
        if self.in_battle || self.unsettled() || self.covered() {
            return false;
        }
        self.notice = self.to_tell.pop_front();
        self.notice.is_some()
    }

    fn see_notice(&mut self) {
        (self.notice, self.turn_box) = (None, false);
    }

    fn open_picker(&mut self, caster_slot: usize, at: Option<(i16, i16)>) {
        let units = &self.session.board.players[self.active_player].units;
        let Some(unit) = units.get(caster_slot) else { return };
        let caster_type = unit.true_type();
        let picker = Picker::open(caster_type, unit.hp(), unit.max_hp(), std::time::Instant::now());
        self.spell_picker = picker.map(|picker| SpellPickerState { caster_type, caster_slot, at, picker });
    }

    /// Goes on with the box in which one picks a creature. Says whether the screen changed.
    fn tick_picker(&mut self, now: std::time::Instant) -> bool {
        if self.notice.is_some() {
            return false;
        }
        let Some(open) = &mut self.spell_picker else { return false };
        match open.picker.tick(now) {
            picker::Event::Nothing => return false,
            picker::Event::Changed => {}
            picker::Event::TooDear => self.notice = Some(og_ui::too_dear_message(open.caster_type).to_string()),
            picker::Event::Closed(taken) => {
                let open = self.spell_picker.take();
                if let (Some(open), Some(taken)) = (open, taken) {
                    self.call_creature(&open, taken);
                }
            }
        }
        true
    }

    /// Makes what was picked: another form, an illusion or a conjured creature (`0x4FC74`, `0x4FFC4`).
    fn call_creature(&mut self, open: &SpellPickerState, picker::Taken { who, cost }: picker::Taken) {
        let slot = open.caster_slot as u8;
        let Some((x, y)) = open.at else {
            self.perform(GameAction::Morph { slot, form: who });
            self.status_msg.clear();
            return;
        };
        let ground = self.session.board.terrain_at(x as usize, y as usize).unwrap_or(0);
        if dl_sim::movement::terrain_class(ground) == 3 && who != 9 {
            self.notice = Some("ONLY WATER ELEMENTALS CAN APPEAR ON WATER!".to_string());
            return;
        }
        let conjure = open.caster_type == 2;
        let action = GameAction::Summon { slot, form: who, x: x as u8, y: y as u8, cost, conjure };
        self.status_msg = match self.perform(action) {
            ActionOutcome::Summoned { trap: Some(trap), .. } => {
                TrapType::from_trap_byte(trap).map_or("TRAP!".to_string(), |trap| format!("{trap:?} TRAP!"))
            }
            _ => String::new(),
        };
    }

    fn selected_id(&self) -> Option<u16> {
        self.selected_slot.map(|slot| (self.active_player * 100 + slot + 1) as u16)
    }

    /// Gives the selected unit an order, asking first if it has one (`0x151C8`).
    fn issue_order_for_selected(&mut self, order_type: OrderType) {
        self.drop_order();
        let Some(id) = self.selected_id() else {
            self.status_msg = "CLICK A UNIT TO GIVE THE ORDER TO".to_string();
            return;
        };
        match self.session.orders.find_by_unit(id) {
            Some(order) if order.is_insanity => self.status_msg = "THIS CREATURE IS INSANE!".to_string(),
            Some(_) => self.confirm_order = Some(order_type),
            None => self.pick_order_target(order_type),
        }
    }

    /// Goes overhead or back. The overhead view cannot go as near the board's edges, so the camera
    /// is given back afterwards, unless it was moved up there.
    fn set_overhead(&mut self, overhead: bool) {
        if overhead == self.overhead_view {
            return;
        }
        self.overhead_view = overhead;
        if overhead {
            let board = &self.session.board;
            let mut view = dl_sim::board_ext::BoardViewport::new(board.width as i32, board.height as i32);
            (view.cam_x, view.cam_y, view.is_2d_mode) = (self.cam_x, self.cam_y, true);
            view.clamp();
            self.before_overhead = Some(((self.cam_x, self.cam_y), (view.cam_x, view.cam_y)));
            (self.cam_x, self.cam_y) = (view.cam_x, view.cam_y);
        } else if let Some((before, there)) = self.before_overhead.take() {
            if (self.cam_x, self.cam_y) == there {
                (self.cam_x, self.cam_y) = before;
            }
        }
    }

    /// The button of the board's menu under the mouse, by the original's number.
    fn button_at(&self, x: i32, y: i32) -> Option<i32> {
        if self.og_strategic_res && !self.overhead_view {
            let open = self.show_toolbar && self.sface_anim.is_none();
            open.then(|| hit_test_polygon_buttons(x, y, 1)).flatten().map(|i| i as i32)
        } else if y < 53 {
            hit_test_polygon_buttons(x, y, 2).map(|i| i as i32 - 13)
        } else {
            None
        }
    }

    /// What to mark under each unit of the side to play (`0x1F4D0`): a fill for its state,
    /// and a different edge while it can still move.
    fn squares(&self) -> Vec<(u16, u8, u8)> {
        if !self.squares_enabled {
            return Vec::new();
        }
        let side = self.local_player.unwrap_or(self.active_player);
        let units = &self.session.board.players[side].units;
        let number = |slot: usize| (100 * side + slot + 1) as u16;
        units
            .iter()
            .enumerate()
            .filter(|(_, unit)| !unit.is_empty() && unit.hp() > 0)
            .map(|(slot, unit)| {
                let fill = og_ui::unit_status_badge_color(
                    unit.raw[0x15],
                    unit.hp(),
                    unit.max_hp(),
                    unit.raw[0x0D] != 0,
                    self.session.board.orb_alive[side] == number(slot),
                );
                let moves = self.session.turn_moves[side].get(slot).copied().unwrap_or(0);
                let ready = side == self.active_player && moves > 0;
                (number(slot), fill, if ready || unit.raw[0x00] > 0x5A { 4 } else { 0 })
            })
            .collect()
    }

    /// Notes a new message and, in the 3D view, which has no place of its own for one,
    /// takes it down after a while. Says whether the screen changed.
    fn age_message(&mut self, now: std::time::Instant) -> bool {
        if self.status_msg != self.said.0 {
            self.said = (self.status_msg.clone(), now);
        } else if self.notice.is_some() {
            // It is still there to read once the box is gone.
            self.said.1 = now;
            return false;
        } else if !self.overhead_view
            && !self.status_msg.is_empty()
            && now.duration_since(self.said.1) >= std::time::Duration::from_secs(4)
        {
            self.status_msg.clear();
            self.said.0.clear();
        } else {
            return false;
        }
        true
    }

    /// The message to write at the foot of the 3D view.
    fn message(&self) -> Option<&str> {
        let shown = self.og_strategic_res && !self.overhead_view && !self.in_battle && !self.covered();
        (shown && !self.status_msg.is_empty()).then_some(self.status_msg.as_str())
    }

    /// The tile of the 3D view that was clicked, or whose figure was, else `(-1, -1)`. The click
    /// is given both on the original's screen and in the window. `targets` are the tiles a click
    /// is now meant to reach, which a figure in front must not get in the way of.
    fn board_tile(
        &self,
        x: i32,
        y: i32,
        cursor: (f64, f64),
        window: winit::dpi::PhysicalSize<u32>,
        targets: &[(i16, i16)],
    ) -> (i32, i32) {
        let geo = self.geo;
        // A zoomed out view has a frame of its own size.
        let (x, y) = if geo == Geometry::ORIGINAL {
            (x, y)
        } else {
            let at = |p: f64, size: u32, screen: usize| (p as i64 * screen as i64 / i64::from(size.max(1))) as i32;
            let (width, height) = geo.frame();
            (at(cursor.0, window.width, width), at(cursor.1, window.height, height))
        };
        let board = &self.session.board;
        let figure =
            renderer::og_3d_pick_unit_tile(geo, x, y, board, self.atlas.as_ref(), self.cam_x, self.cam_y);
        let ground = if geo == Geometry::ORIGINAL {
            og_3d_tile_at_with_mask(x, y, self.atlas.as_ref().and_then(|a| a.tilenum_gif.as_ref()))
        } else {
            geo.tile_at(x, y)
        };
        let ground = ground.map(|(dx, dy)| (self.cam_x + dx, self.cam_y + dy));
        clicked_tile(figure, ground, targets)
    }

    /// Whether the board is now drawn on a frame larger than the original's screen.
    fn wide(&self) -> bool {
        self.geo != Geometry::ORIGINAL && !self.in_battle && self.og_strategic_res && !self.overhead_view
    }

    /// Brings the wide view this many notches closer, keeping what is in the middle there.
    fn zoom(&mut self, closer: i32) {
        let (old, new) = (self.geo, self.geo.zoomed(closer));
        let board = &self.session.board;
        let mut view = dl_sim::board_ext::BoardViewport::new(board.width as i32, board.height as i32);
        view.span = new.tiles;
        view.cam_x = self.cam_x + old.tiles / 2 - new.tiles / 2;
        view.cam_y = self.cam_y + old.tiles / 2 - new.tiles / 2;
        view.clamp();
        (self.geo, self.cam_x, self.cam_y) = (new, view.cam_x, view.cam_y);
    }

    /// Whether something lies over the board.
    fn covered(&self) -> bool {
        self.show_options
            || self.confirm_menu
            || self.roster.is_some()
            || self.notice.is_some()
            || self.confirm_end
            || self.confirm_nova
            || self.confirm_leave
            || self.confirm_order.is_some()
            || self.spell_picker.is_some()
            || self.inspect_unit_id.is_some()
            || self.show_credits.is_some()
            || self.show_keys_of.is_some()
            || self.trap_puzzle.is_some()
    }

    /// What to say about the thing under the mouse.
    fn hint_at(&self, x: i32, y: i32) -> Option<&'static str> {
        if self.covered() || self.in_battle || !(self.og_strategic_res || self.overhead_view) {
            None
        } else if on_end_turn(self.overhead_view, x, y) {
            Some("END YOUR TURN")
        } else if let Some(button) = self.button_at(x, y) {
            button_hint(button)
        } else {
            (!self.overhead_view && !self.show_toolbar && on_statue(x, y)).then_some("OPEN THE MENU")
        }
    }

    /// Forgets an order that has not been given yet.
    fn drop_order(&mut self) {
        self.confirm_order = None;
        if self.pending_order.take().is_some() {
            self.reachable.clear();
        }
    }

    /// Lets the player pick whom or where the order is about (`0x155F0`, `0x158B8`).
    fn pick_order_target(&mut self, order_type: OrderType) {
        let (Some(slot), Some(id)) = (self.selected_slot, self.selected_id()) else {
            return;
        };
        self.confirm_order = None;
        let (board, player) = (&self.session.board, self.active_player);
        let friends = |templars| OrderQueue::eligible_friendly_order_targets(board, player, id, templars);
        let (tiles, ask, none) = match order_type {
            OrderType::FollowLord => return self.give_order(order_type, (0, 0), id),
            OrderType::ChaseTemplar => (friends(true), "PICK A TEMPLAR TO GO TO", "NO TEMPLARS AVAILABLE"),
            OrderType::EscortUnit => (friends(false), "PICK WHOM TO ESCORT", "NO CHARACTERS TO ESCORT!"),
            OrderType::MoveToTile => {
                let kind = board.players[player].units[slot].char_type();
                (OrderQueue::valid_order_destinations(board, kind), "PICK WHERE TO GO", "CANCELLED!")
            }
        };
        if tiles.is_empty() {
            self.active_cursor = 0;
            self.status_msg = none.to_string();
            return;
        }
        self.reachable = tiles;
        self.pending_order = Some(order_type);
        self.status_msg = ask.to_string();
    }

    /// The player picked this for the order at hand.
    fn order_target_picked(&mut self, order_type: OrderType, tile: (i16, i16)) {
        let picked = self.reachable.contains(&tile);
        self.drop_order();
        self.active_cursor = 0;
        if picked {
            let there = self.session.board.occupancy_at(tile.0 as usize, tile.1 as usize).unwrap_or(0);
            self.give_order(order_type, tile, there);
        } else {
            self.status_msg = "CANCELLED!".to_string();
        }
    }

    fn give_order(&mut self, order_type: OrderType, (x, y): (i16, i16), target_unit_id: u16) {
        let Some(unit_id) = self.selected_id() else {
            return;
        };
        self.active_cursor = 0;
        self.session.alert = self.alert_enabled && self.net_tx.is_none();
        let action =
            GameAction::IssueOrder { unit_id, order_type: order_type as u8, x: x as u8, y: y as u8, target_unit_id };
        let outcome = self.perform(action);
        self.status_msg = match outcome {
            ActionOutcome::Rejected(why) => why,
            _ => "ORDER CONFIRMED",
        }
        .to_string();
        match outcome {
            ActionOutcome::Ordered { spotted: true, .. } => self.status_msg = ENEMY_SEEN.to_string(),
            ActionOutcome::Ordered { outcome: MoveOutcome::TriggeredTrap { trap_byte }, .. } => {
                self.status_msg =
                    TrapType::from_trap_byte(trap_byte).map_or("TRAP!".to_string(), |trap| format!("{trap:?} TRAP!"));
            }
            ActionOutcome::Ordered { outcome: MoveOutcome::EnteredCombat { defender_unit_id: foe }, .. } => {
                let at = unit_by_id(&self.session.board, foe).map(|u| (u.x(), u.y()));
                self.next_fight = at.map(|(x, y)| (unit_id, foe, x, y));
            }
            _ => {}
        }
        self.selected_slot = None;
        self.reachable.clear();
    }

    /// Takes back a unit's order (`0x14FF4`).
    fn cancel_order(&mut self, unit_id: u16) {
        match self.perform(GameAction::CancelOrder { unit_id }) {
            ActionOutcome::OrderCancelled(Some(_)) => self.status_msg = "ORDER CANCELLED!".to_string(),
            ActionOutcome::Rejected(why) => self.status_msg = why.to_string(),
            // It had none.
            _ => {}
        }
    }

    fn cast_selected_special(&mut self) {
        let Some(slot) = self.selected_slot else {
            self.status_msg = "SELECT A UNIT FIRST".to_string();
            return;
        };
        let Some(u) = self
            .session
            .board
            .players
            .get(self.active_player)
            .and_then(|p| p.units.get(slot))
            .cloned()
        else {
            return;
        };
        let ct = u.true_type();
        let chk = check_special_preconditions(&self.session.board, self.active_player, slot);
        if chk != SpecialCheck::Ready {
            self.notice = og_ui::special_refusal(chk, ct, u.hp());
            return;
        }
        let (ux, uy) = (u.x() as usize, u.y() as usize);
        match ct {
            15 => self.open_picker(slot, None),
            1 | 2 => {
                // First where, then what (`0x4FFC4`).
                let targets =
                    find_adjacent_target_tiles_3x3(&self.session.board, ux as i32, uy as i32, self.active_player, true);
                if targets.is_empty() {
                    self.status_msg = "NO FREE ADJACENT TILE".to_string();
                } else {
                    self.reachable = targets;
                    let kind = if ct == 2 { PendingSpecialKind::ConjureSpawn } else { PendingSpecialKind::IllusionSpawn };
                    self.pending_special = Some(PendingSpecial { kind, caster_slot: slot });
                    self.status_msg.clear();
                }
            }
            8 => {
                // `special_templar_cast @ 0x4F4B8`: highlight adjacent 3x3 friendly units.
                let targets = find_adjacent_target_tiles_3x3(
                    &self.session.board,
                    ux as i32,
                    uy as i32,
                    self.active_player,
                    false,
                );
                if targets.is_empty() {
                    self.status_msg = "NO ADJACENT ALLY".to_string();
                } else {
                    self.reachable = targets;
                    self.pending_special = Some(PendingSpecial {
                        kind: PendingSpecialKind::TemplarHeal,
                        caster_slot: slot,
                    });
                    self.status_msg.clear();
                }
            }
            10 => self.confirm_nova = true,
            11 => {
                let targets = thief_targets(&self.session.board, (ux as i16, uy as i16));
                if targets.is_empty() {
                    self.status_msg = "NO ADJACENT EMPTY TILE".to_string();
                } else {
                    self.reachable = targets;
                    self.pending_special = Some(PendingSpecial {
                        kind: PendingSpecialKind::ThiefDisarm,
                        caster_slot: slot,
                    });
                    self.status_msg.clear();
                }
            }
            0 => {
                // `special_wizard_cast @ 0x4F2F4` -> `board_cast_attack_spell @ 0x1B450`:
                // highlight enemy targets in [-6..+6] ring outside inner 5x5.
                let targets = find_ranged_targets_ring_3_to_6(
                    &self.session.board,
                    ux as i32,
                    uy as i32,
                    self.active_player,
                );
                if targets.is_empty() {
                    self.status_msg = "NO TARGET IN RING 3..6".to_string();
                } else {
                    self.reachable = targets;
                    self.pending_special = Some(PendingSpecial {
                        kind: PendingSpecialKind::WizardFreeze,
                        caster_slot: slot,
                    });
                    self.status_msg.clear();
                }
            }
            14 => {
                self.perform(GameAction::DemonScream { slot: slot as u8 });
                self.status_msg.clear();
            }
            6 => {
                self.perform(GameAction::TrollToggle { slot: slot as u8 });
                self.status_msg.clear();
            }
            // A Teleport is a move (BF-50).
            9 | 12 | 13 if self.session.out_of_moves() => self.status_msg = NO_MOVES.to_string(),
            9 => {
                // `char_use_special @ 0x4FE08`: Water Elemental water-teleport (hp > 20, moves_left >= 4).
                let moves_left = self
                    .session
                    .turn_moves
                    .get(self.active_player)
                    .and_then(|v| v.get(slot))
                    .copied()
                    .unwrap_or(0);
                if !dl_sim::specials::check_water_teleport_moves(moves_left) {
                    self.notice = Some("YOU HAVE ALREADY MOVED THIS CHARACTER.".to_string());
                } else {
                    let targets = teleport_targets(&self.session.board, self.active_player, slot);
                    if targets.is_empty() {
                        self.status_msg = "NO OPEN WATER TILE".to_string();
                    } else {
                        self.reachable = targets;
                        self.pending_special = Some(PendingSpecial {
                            kind: PendingSpecialKind::WaterTeleport,
                            caster_slot: slot,
                        });
                        self.status_msg.clear();
                    }
                }
            }
            12 | 13 => {
                // `special_teleport_fly @ 0x4FEE4`: choose destination tile to fly to.
                let targets = teleport_targets(&self.session.board, self.active_player, slot);
                if targets.is_empty() {
                    self.status_msg = "NO FLY TARGET".to_string();
                } else {
                    self.reachable = targets;
                    self.pending_special = Some(PendingSpecial {
                        kind: PendingSpecialKind::FlyTeleport,
                        caster_slot: slot,
                    });
                    self.status_msg.clear();
                }
            }
            _ => {
                self.status_msg = format!("SPECIAL READY (TYPE {ct})");
            }
        }
    }

    /// The selected Fire Elemental goes up, once its owner has said yes.
    fn go_nova(&mut self) {
        self.confirm_nova = false;
        if let Some(slot) = self.selected_slot.take() {
            self.perform(GameAction::FireNova { slot: slot as u8 });
        }
        self.reachable.clear();
        self.pending_special = None;
        self.status_msg.clear();
    }

    /// Has the selected Thief look for a trap: a click then says where.
    fn look_for_trap(&mut self) {
        let units = &self.session.board.players[self.active_player].units;
        let Some(unit) = self.selected_slot.and_then(|slot| units.get(slot)) else {
            return;
        };
        if unit.true_type() == 11 {
            self.cast_selected_special();
        } else {
            self.status_msg = "ONLY THIEF DISARMS".to_string();
        }
    }

    /// One guess at the lock of a trap. Once begun, there is no way back (`0x4F854`).
    fn work_on_lock(&mut self, input: LockInput) {
        let Some((thief, x, y, puzzle)) = &mut self.trap_puzzle else {
            return;
        };
        match input {
            LockInput::Symbol(symbol) => {
                let sound = if puzzle.guess(symbol) { symbol } else { 7 };
                if let Some(a) = &self.audio {
                    a.play(&format!("SPELL{sound}.RAW"));
                }
            }
            LockInput::Auto => {
                puzzle.auto_disarm((dice() % 100) as u8 + 1);
                if let Some(a) = &self.audio {
                    a.play("BUTTON.RAW");
                }
            }
        }
        let success = puzzle.is_solved();
        if !success && !puzzle.is_failed() {
            return;
        }
        if success {
            self.lock_notes = puzzle.sequence[6..].to_vec();
        }
        let result = GameAction::DisarmResult { slot: *thief as u8, x: *x as u8, y: *y as u8, success };
        self.trap_puzzle = None;
        let outcome = self.perform(result);
        self.status_msg = if success {
            "TRAP DISARMED!"
        } else {
            // It may be dead, or somewhere else.
            self.selected_slot = None;
            self.reachable.clear();
            if outcome == (ActionOutcome::DisarmFailed { thief_died: true }) {
                "DISARM FAILED — THIEF KILLED!"
            } else {
                "DISARM FAILED — TRAP TRIGGERED!"
            }
        }
        .to_string();
    }

    fn start_battle(
        &mut self,
        cfg: &LauncherConfig,
        attacker_id: u16,
        defender_id: u16,
        tile_x: i16,
        tile_y: i16,
    ) {
        let (terrain_idx, variant) = match &self.debug {
            Some(d) => (d.terrain, d.variant),
            None => (
                check_aura_or_terrain(&self.session.board, tile_x, tile_y),
                arena_variant(tile_x, tile_y),
            ),
        };
        let (amp_name, barren_num, remap_kind) = arena_assets_for_terrain(terrain_idx, variant);
        let amp_bytes = std::fs::read(cfg.game_dir.join(&amp_name))
            .map(|b| (b, remap_kind))
            .or_else(|_| std::fs::read(cfg.game_dir.join("BUR00.AMP")).map(|b| (b, 3)));
        if let Ok((bytes, remap_kind)) = amp_bytes {
            if let Ok(arena) = ArenaObstacleMap::parse(&bytes) {
                self.walk = ArenaWalkability::from_tiles(&arena, remap_kind);
                self.arena = arena;
            }
        }
        let tod = self.session.board.day_phase();
        // Which fighters the computer drives; index 0 is the attacker.
        let computer = [attacker_id, defender_id]
            .map(|id| self.local_player.is_none() && !self.player_human[usize::from(id > 100)]);
        self.battle_computer = computer;
        if let (Some(att), Some(def)) = (
            unit_by_id(&self.session.board, attacker_id),
            unit_by_id(&self.session.board, defender_id),
        ) {
            let level = self.session.board.computer_level;
            [self.battle.c0, self.battle.c1] =
                Combatant::pair([att, def], BATTLE_START, tod, computer, level);
        }
        self.walk.place_fighter(&mut self.battle.c0);
        self.walk.place_fighter(&mut self.battle.c1);
        let f0 = dl_sim::combat::calc_fighter_facing(self.battle.c1.x - self.battle.c0.x, self.battle.c1.y - self.battle.c0.y);
        if (1..=8).contains(&f0) {
            self.battle.c0.facing = f0;
        }
        let f1 = dl_sim::combat::calc_fighter_facing(self.battle.c0.x - self.battle.c1.x, self.battle.c0.y - self.battle.c1.y);
        if (1..=8).contains(&f1) {
            self.battle.c1.facing = f1;
        }
        if let Some(att) = unit_by_id(&self.session.board, attacker_id) {
            let mut vp = dl_sim::board_ext::BoardViewport::new(
                self.session.board.width as i32,
                self.session.board.height as i32,
            );
            vp.span = self.geo.tiles;
            vp.is_2d_mode = self.overhead_view;
            vp.cam_x = self.cam_x;
            vp.cam_y = self.cam_y;
            if vp.center_on_pair(att.x() as i32, att.y() as i32, tile_x as i32, tile_y as i32) {
                self.cam_x = vp.cam_x;
                self.cam_y = vp.cam_y;
            }
        }
        self.battle_attacker_id = attacker_id;
        self.battle_defender_id = defender_id;
        self.battle_tile = (tile_x, tile_y);
        self.battle_barren_num = barren_num;
        self.battle_last_tick = std::time::Instant::now();
        self.battle_camera = BattleCamera::default();
        // A fresh fight: the two fighters were placed above.
        self.battle = BattleState::new(self.battle.c0.clone(), self.battle.c1.clone())
            .with_art(self.hit_art.clone())
            .with_new_balance(self.new_balance);
        self.battle_seq += 1;
        self.battle_presses = Default::default();
        self.battle_paused = false;
        self.rollback = self.local_player.map(|local| {
            let attacker_owner = usize::from(attacker_id > 100);
            let side = usize::from(local != attacker_owner);
            Rollback::new(self.battle.clone(), side, INPUT_HELD_MASK)
        });
        self.in_battle = true;
        if let Some(a) = &mut self.audio {
            a.hush();
            a.next_song(&cfg.game_dir, true);
        }
    }

    /// The computer's turn within a battle tick (`battle_ai_*`) for fighter `side`.
    fn act_computer_fighter(&mut self, side: usize) {
        let b = &mut self.battle;
        let (me, foe) = if side == 0 { (&mut b.c0, &b.c1) } else { (&mut b.c1, &b.c0) };
        let input = fighter::computer_controls(&self.walk, me, foe);
        b.control(&self.walk, side, input);
    }

    /// Which fighters this screen does not show: a Phantom is kept from a human opponent, though
    /// not from its own player on a separate machine.
    fn hidden_fighters(&self) -> [bool; 2] {
        let (c0, c1) = (&self.battle.c0, &self.battle.c1);
        let own = self.rollback.as_ref().map(Rollback::local_side);
        let watched = |i: usize| !self.battle_computer[1 - i] && own != Some(i);
        [watched(0) && unseen(c0, c1), watched(1) && unseen(c1, c0)]
    }

    /// Whether both players sit here, each with their own keys or pad.
    fn two_at_this_machine(&self) -> bool {
        self.rollback.is_none() && self.player_human == [true, true]
    }

    /// What a Seer's spell does to this screen: it goes dark for a person blinded at it.
    fn blindness(&self) -> Option<renderer::Blindness> {
        let own = self.rollback.as_ref().map(Rollback::local_side);
        let fighters = [&self.battle.c0, &self.battle.c1];
        let at_screen = |i: usize| !self.battle_computer[i] && own.is_none_or(|own| own == i);
        let victim = (0..2).find(|&i| at_screen(i) && dl_sim::seer::darkness(fighters[i]) > 0)?;
        // Two people at one screen: the Seer still sees round itself.
        let seer = fighters[1 - victim];
        let light = at_screen(1 - victim).then(|| (seer.center_x(), seer.center_y()));
        Some(renderer::Blindness { dark: dl_sim::seer::darkness(fighters[victim]), light })
    }

    /// Plays the sounds the fighters' handlers asked for this frame.
    fn play_battle_cues(&mut self) {
        use dl_sim::fighter::cue;
        use dl_sim::demon::DEMON;
        use dl_sim::fire::FIRE;
        use dl_sim::thief::THIEF;
        use dl_sim::vampire::VAMPIRE;
        use dl_sim::water::WATER;
        let Some(audio) = &self.audio else {
            return;
        };
        for (side, c) in [&self.battle.c0, &self.battle.c1].into_iter().enumerate() {
            let ct = c.char_type;
            for (bit, name) in [
                (
                    cue::CAST_BOLT,
                    match ct {
                        2 => "SPEC20.RAW".to_string(),
                        WATER => "WATERS.RAW".to_string(),
                        FIRE => "FIRES.RAW".to_string(),
                        THIEF => "THROW.RAW".to_string(),
                        VAMPIRE => "ACT10.RAW".to_string(),
                        DEMON => "CHR100.RAW".to_string(),
                        _ => format!("ACT{ct}0.RAW"),
                    },
                ),
                (cue::CAST_FREEZE, "ACT01.RAW".to_string()),
                (
                    cue::BURST_BOLT,
                    match ct {
                        1 => "ACT11.RAW",
                        WATER => "WATIM.RAW",
                        FIRE => "ACT03.RAW",
                        THIEF => "KNHIT.RAW",
                        _ => "ACT02.RAW",
                    }
                    .to_string(),
                ),
                (cue::WARP, "ACT12.RAW".to_string()),
                (cue::BURST_FREEZE, "ACT03.RAW".to_string()),
                (cue::CHARGE, if ct == WATER { "WATER.RAW" } else { "OCHAR.RAW" }.to_string()),
                (cue::SWISH, if ct == THIEF { "THESP.RAW" } else { "SWMISS.RAW" }.to_string()),
                (cue::SLAM, "TRLHIT1.RAW".to_string()),
                (cue::SPELL, "SEERB.RAW".to_string()),
                // Its own dying cry, in the original too.
                (cue::NOVA, "DGRU10.RAW".to_string()),
                (cue::FLAP, "CHR120.RAW".to_string()),
                (cue::RETRACT, "VAMR.RAW".to_string()),
                (cue::DRINK, "CHR131.RAW".to_string()),
                (cue::STAB, "STAB.RAW".to_string()),
                (cue::CRASH, "WATERRH.RAW".to_string()),
                (cue::PARRY, format!("SWORD{}.RAW", 3 - self.battle.tick % 3)),
                (cue::DEATH, "SPEC141.RAW".to_string()),
                (cue::DEATH, format!("DGRU{ct}.RAW")),
            ] {
                if c.act.cues & bit != 0 {
                    audio.play(&name);
                }
            }
            if c.act.cues & cue::STRIKE != 0 {
                self.sound_turns.blow(side, ct as u16, |name| audio.play_unless_playing(side, name));
            }
            if c.act.cues & cue::HURT != 0 {
                self.sound_turns.cry(side, ct as u16, |name| audio.play_unless_playing(side, name));
            }
        }
    }

    /// Runs one predicted tick of a network fight and sends this side's input.
    fn tick_network_battle(&mut self, input: u8) {
        let Some(rollback) = self.rollback.as_mut() else {
            return;
        };
        let walk = &self.walk;
        let step = |s: &mut BattleState, i: [u8; 2]| s.step(walk, [Some(i[0]), Some(i[1])]);
        match rollback.advance(input, step) {
            Some(packet) => {
                self.battle_presses = Default::default();
                if let Some(t) = self.net_tx.as_mut() {
                    let _ = t.send(&NetMessage::BattleInput { battle: self.battle_seq, packet });
                }
            }
            None if rollback.is_stalled() => self.status_msg = "WAITING FOR PEER".to_string(),
            None => {}
        }
        self.battle = rollback.predicted().clone();
    }

    /// Takes in the peer's battle input, re-running guessed ticks. Once both sides agree
    /// that someone died, `battle` is set to that state so the fight can be finished.
    fn poll_battle_peer(&mut self) {
        let (Some(rollback), Some(t)) = (self.rollback.as_mut(), self.net_tx.as_mut()) else {
            return;
        };
        let walk = &self.walk;
        let mut said = Vec::new();
        // Stop reading once the fight is decided: what follows belongs to the strategic board.
        while !rollback.confirmed().is_over() {
            match t.try_recv() {
                Ok(Some(NetMessage::BattleInput { battle, packet })) if battle == self.battle_seq => {
                    rollback.receive(packet, |s, i| s.step(walk, [Some(i[0]), Some(i[1])]));
                }
                Ok(Some(NetMessage::Chat(txt))) => said.push(txt),
                Ok(Some(NetMessage::DebugEnd { fight })) if fight == self.battle_seq => {
                    self.debug_stopped = true;
                    break;
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(_) => {
                    self.peer_gone = true;
                    break;
                }
            }
        }
        // A death that is only guessed stays on screen as hp 0 until it is confirmed.
        let shown = if rollback.confirmed().is_over() {
            rollback.confirmed()
        } else {
            rollback.predicted()
        };
        self.battle = shown.clone();
        said.into_iter().for_each(|text| self.hear(text));
    }

    /// Takes in what the other player has done on the board. Returns whether there was anything.
    fn hear_peer(&mut self) -> bool {
        let Some(t) = self.net_tx.as_mut().filter(|_| !self.peer_gone) else { return false };
        let msg = match t.try_recv() {
            Ok(Some(msg)) => msg,
            Ok(None) => return false,
            Err(_) => {
                self.peer_gone = true;
                return true;
            }
        };
        let remote = self.local_player.map_or(1 - self.active_player, |local| 1 - local);
        match msg {
            NetMessage::EndTurn => {
                self.leave_view();
                self.active_player = 1 - self.active_player;
                self.session.tick_clock();
                self.session.begin_player_turn(self.active_player);
                self.selected_slot = None;
                self.reachable.clear();
                self.announce_turn();
            }
            // Left over from a fight that has already finished here.
            NetMessage::BattleInput { .. } => {}
            NetMessage::Chat(txt) => self.hear(txt),
            other => {
                // The attacker stands on the move's origin until the battle ends.
                let attacker = match &other {
                    NetMessage::StrategicMove(m) => {
                        dl_sim::board_ext::get_unit_id_at(&self.session.board, m.from_x as usize, m.from_y as usize)
                            .unwrap_or(0)
                    }
                    NetMessage::Action(GameAction::Teleport { slot, .. }) => (remote * 100) as u16 + *slot as u16 + 1,
                    NetMessage::Action(GameAction::IssueOrder { unit_id, .. }) => *unit_id,
                    _ => 0,
                };
                if let Some(MoveOutcome::EnteredCombat { defender_unit_id }) =
                    self.session.apply_remote_message(remote, other)
                {
                    let at = unit_by_id(&self.session.board, defender_unit_id).map(|u| (u.x(), u.y()));
                    let (x, y) = at.unwrap_or((10, 10));
                    self.next_fight = Some((attacker, defender_unit_id, x, y));
                }
            }
        }
        true
    }

    /// Syncs surviving HP back to `StrategicBoard`, removes defeated unit, and returns
    /// `Some(winner)` if an Orb Keeper died (`combat_sync_to_unit` `0x20768`).
    fn finish_battle(&mut self, cfg: &LauncherConfig) -> Option<Option<usize>> {
        // In a network fight only a death both peers have confirmed counts.
        if self.rollback.as_ref().is_some_and(|r| !r.confirmed().is_over()) {
            return None;
        }
        // A dying Wizard finishes falling first.
        if !self.battle.is_over() {
            return None;
        }
        let outcome = resolve_combat_outcome(&self.battle.c0, &self.battle.c1);
        if outcome == CombatOutcome::Draw {
            return None;
        }
        let killed = match outcome {
            CombatOutcome::Player0Wins => Some((self.battle_attacker_id, self.battle_defender_id)),
            CombatOutcome::Player1Wins => Some((self.battle_defender_id, self.battle_attacker_id)),
            _ => None,
        }
        .and_then(|(winner, loser)| Some((winner, unit_by_id(&self.session.board, loser)?.clone())));
        match outcome {
            CombatOutcome::Player0Wins => {
                if self.battle_defender_id != 0 {
                    self.session.illusions.remove_for_parent(&mut self.session.board, self.battle_defender_id);
                    remove_unit(&mut self.session.board, self.battle_defender_id);
                }
                let (dest_x, dest_y) = self.battle_tile;
                let mut old_coords: Option<(i16, i16)> = None;
                if let Some(u) = unit_by_id_mut(&mut self.session.board, self.battle_attacker_id) {
                    combat_sync_to_unit(&self.battle.c0, u);
                    old_coords = Some((u.x(), u.y()));
                    if dest_x >= 0 && dest_y >= 0 {
                        u.set_x(dest_x);
                        u.set_y(dest_y);
                    }
                }
                if let Some((ox, oy)) = old_coords {
                    if ox >= 0 && oy >= 0 && dest_x >= 0 && dest_y >= 0 {
                        let old_idx = (ox as usize) * 100 + (oy as usize);
                        let new_idx = (dest_x as usize) * 100 + (dest_y as usize);
                        if old_idx < self.session.board.occupancy.len()
                            && self.session.board.occupancy[old_idx] == self.battle_attacker_id
                        {
                            self.session.board.occupancy[old_idx] = 0;
                        }
                        if new_idx < self.session.board.occupancy.len()
                            && self.session.board.occupancy[new_idx] == 0
                        {
                            self.session.board.occupancy[new_idx] = self.battle_attacker_id;
                        }
                    }
                }
                self.status_msg = "BATTLE WON!".to_string();
            }
            CombatOutcome::Player1Wins => {
                if let Some(u) = unit_by_id_mut(&mut self.session.board, self.battle_defender_id) {
                    combat_sync_to_unit(&self.battle.c1, u);
                }
                if self.battle_attacker_id != 0 {
                    remove_unit(&mut self.session.board, self.battle_attacker_id);
                }
                self.status_msg = "UNIT LOST!".to_string();
            }
            CombatOutcome::MutualKill => {
                if self.battle_defender_id != 0 {
                    self.session.illusions.remove_for_parent(&mut self.session.board, self.battle_defender_id);
                    remove_unit(&mut self.session.board, self.battle_defender_id);
                }
                if self.battle_attacker_id != 0 {
                    remove_unit(&mut self.session.board, self.battle_attacker_id);
                }
                self.status_msg = "MUTUAL KILL!".to_string();
            }
            CombatOutcome::Draw => {}
        }
        self.session.bury_dead();
        if let Some((winner, victim)) = killed {
            if self.session.raise_zombie(winner, &victim, self.battle_tile) {
                self.status_msg = "A ZOMBIE RISES!".to_string();
            }
        }
        if let Some((player, slot)) = dl_sim::movement::decode_unit_id(self.battle_attacker_id) {
            self.session.see_through(player, slot);
        }
        self.in_battle = false;
        self.rollback = None;
        self.selected_slot = None;
        self.reachable.clear();
        if let Some(a) = &mut self.audio {
            a.next_song(&cfg.game_dir, false);
        }
        if self.session.board.orb_alive[0] == 0 || self.session.board.orb_alive[1] == 0 {
            let w = if self.session.board.orb_alive[0] == 0 && self.session.board.orb_alive[1] == 0 {
                None
            } else if self.session.board.orb_alive[1] == 0 {
                Some(0)
            } else {
                Some(1)
            };
            Some(w)
        } else {
            None
        }
    }
}

/// As much of a message as goes on the status line.
const SHORT_MESSAGE: usize = 48;

fn short_message(who: &str, text: &str) -> String {
    match text.char_indices().nth(SHORT_MESSAGE) {
        Some((end, _)) => format!("{who}: {}...", &text[..end]),
        None => format!("{who}: {text}"),
    }
}

/// What a button of the main menu does.
fn menu_button(m: &mut OgMainMenu, what: Pressed, cfg: &LauncherConfig) -> Option<AppState> {
    let files = |kind| AppState::LoadDialog { dlg: Box::new(Files::load(&cfg.game_dir, kind)), return_to: None };
    match what {
        Pressed::Main(OgMenuAction::Start) => m.show_quick_start = true,
        Pressed::Main(OgMenuAction::Load) => return Some(files(Kind::LoadGame)),
        Pressed::Main(OgMenuAction::Link) => {
            m.show_link_screen = true;
            m.link_host_addr = cfg.link_address.clone();
            m.link_port = cfg.link_port.to_string();
            m.link_mine = lobby::own_address().unwrap_or_else(|| "UNKNOWN".to_string());
        }
        Pressed::Main(OgMenuAction::Quit) => m.confirm_quit = true,
        Pressed::Quick(QuickStartAction::QuickStart) => return Some(files(Kind::QuickStart)),
        Pressed::Quick(QuickStartAction::Setup) => {
            return Some(AppState::Setup(Box::new(SetupState::load(&cfg.game_dir))));
        }
    }
    None
}

/// Back to the game from which the files were opened, or to the menu.
fn leave_files(return_to: &mut Option<Box<PlayingState>>, cfg: &LauncherConfig) -> AppState {
    match return_to.take() {
        Some(p) => AppState::Playing(p),
        None => AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir))),
    }
}

fn save_slot(
    dlg: &mut Files,
    return_to: &mut Option<Box<PlayingState>>,
    slot: usize,
    name: &str,
    cfg: &LauncherConfig,
) -> Option<AppState> {
    let p = return_to.as_mut()?;
    let saved = p.session.to_saved_game(p.active_player, p.player_human);
    if let Err(why) = std::fs::write(dlg.path(&cfg.game_dir, slot), saved.to_bytes()) {
        dlg.say(format!("CANNOT SAVE THE GAME. {why}").to_ascii_uppercase());
        return None;
    }
    dlg.name_slot(&cfg.game_dir, slot, name);
    p.status_msg = format!("SAVED SLOT {}", slot + 1);
    Some(leave_files(return_to, cfg))
}

fn load_slot(
    dlg: &mut Files,
    return_to: &Option<Box<PlayingState>>,
    slot: usize,
    cfg: &LauncherConfig,
    global_audio: &mut Option<AudioEngine>,
) -> Option<AppState> {
    debug_assert!(!dlg.kind().is_save());
    if return_to.as_ref().is_some_and(|p| p.net_tx.is_some()) {
        dlg.say("NOT DURING A NETWORK GAME.");
        return None;
    }
    let read = std::fs::read(dlg.path(&cfg.game_dir, slot)).ok().and_then(|bytes| SavedGame::parse(&bytes).ok());
    let session = read.and_then(|s| {
        let human = match [s.player_is_human[0] != 0, s.player_is_human[1] != 0] {
            [false, false] => [true, false],
            human => human,
        };
        Some((GameSession::from_saved_game(&s).ok()?, human))
    });
    let Some((session, human)) = session else {
        dlg.say("CANNOT LOAD SAVED GAME.");
        return None;
    };
    match PlayingState::from_session(cfg, session, human, global_audio.take(), true, None) {
        Ok(p) => Some(AppState::Playing(Box::new(p))),
        Err(why) => {
            dlg.say(why.to_ascii_uppercase());
            None
        }
    }
}

fn enter_game_over(
    p: &mut PlayingState,
    cfg: &LauncherConfig,
    winner: Option<usize>,
    global_audio: &mut Option<AudioEngine>,
) -> AppState {
    let ph = p.player_human;
    // Two people at one machine: the one whose turn it is.
    let viewer = p.local_player.unwrap_or(match ph {
        [true, true] => p.active_player,
        [first, _] => usize::from(!first),
    });
    *global_audio = p.audio.take();
    AppState::GameOver(Box::new(GameOverState::load(&cfg.game_dir, winner, ph, viewer)))
}

fn check_orb_winner(board: &StrategicBoard) -> Option<Option<usize>> {
    if board.orb_alive[0] == 0 || board.orb_alive[1] == 0 {
        let w = if board.orb_alive[0] == 0 && board.orb_alive[1] == 0 {
            None
        } else if board.orb_alive[1] == 0 {
            Some(0)
        } else {
            Some(1)
        };
        Some(w)
    } else {
        None
    }
}

/// Moves the computer's units, stopping for a battle. Hands the turn back once none is left.
fn computer_moves(p: &mut PlayingState) {
    let ai_p = p.active_player;
    p.next_fight = p.session.run_computer_moves(ai_p);
    if p.next_fight.is_some() || check_orb_winner(&p.session.board).is_some() {
        return;
    }
    p.active_player = 1 - ai_p;
    p.session.tick_clock();
    p.session.begin_player_turn(p.active_player);
    p.announce_turn();
}

/// The game of an army placed here.
fn placed_session(placed: &PlacementState) -> GameSession {
    let mut session = GameSession::from_board(placed.board.clone());
    session.computers = placed.computers.clone();
    session.orders = placed.orders.clone();
    session.moves_per_turn_limit = placed.moves_limit;
    session.moves_remaining = placed.moves_limit;
    session
}

/// Starts the game the launcher or the command line asks for: the saved one, or a wait for the
/// other machine.
fn open_game(cfg: &LauncherConfig, audio: &mut Option<AudioEngine>) -> Result<AppState, String> {
    if !cfg.game_dir.join("SETUP.GIF").exists() {
        return Err("NO GAME FILES THERE. CHOOSE THEM WITH GAME DATA DIR.".to_string());
    }
    Ok(match cfg.net_mode {
        NetMode::Local => AppState::Playing(Box::new(PlayingState::load(cfg, audio.take())?)),
        NetMode::Host(_) => {
            let path = cfg.game_dir.join(&cfg.save_name);
            let bytes = std::fs::read(&path).map_err(|e| format!("READ {}: {e}", path.display()))?;
            let saved = SavedGame::parse(&bytes).map_err(|e| format!("SAVE ERROR: {e}"))?;
            let session = GameSession::from_saved_game(&saved).map_err(|e| format!("{e}"))?;
            AppState::Lobby(Box::new(Lobby::host(cfg, Offer::Saved(Box::new(session), [true, true]))?))
        }
        NetMode::Join(_) => AppState::Lobby(Box::new(Lobby::join(cfg)?)),
    })
}

/// Goes from the editor to the setting up of a game on a map.
fn play_map(cfg: &LauncherConfig, map: &str) -> AppState {
    if !cfg.game_dir.join("SETUP.GIF").exists() {
        return menu_saying(cfg, "NO GAME FILES THERE. CHOOSE THEM WITH GAME DATA DIR.".to_string());
    }
    let mut setup = SetupState::load(&cfg.game_dir);
    if let Some(index) = setup.maps.iter().position(|m| m.eq_ignore_ascii_case(map)) {
        setup.map_idx = index;
    }
    AppState::Setup(Box::new(setup))
}

/// Leaves the link screen to host a game, or to call one, remembering what was typed.
fn link_up(
    host: bool,
    menu: &mut OgMainMenu,
    cfg: &mut LauncherConfig,
    audio: &mut Option<AudioEngine>,
) -> Option<AppState> {
    cfg.link_port = menu.link_port.parse().ok().filter(|&p| p > 0).unwrap_or(7777);
    if !menu.link_host_addr.is_empty() {
        cfg.link_address = menu.link_host_addr.clone();
    }
    let _ = cfg.save_to_file(&launcher_cfg());
    (menu.show_link_screen, menu.link_active_field) = (false, None);
    if host {
        cfg.net_mode = NetMode::Host(format!("0.0.0.0:{}", cfg.link_port));
        return Some(AppState::Setup(Box::new(SetupState::load(&cfg.game_dir))));
    }
    cfg.net_mode = NetMode::Join(format!("{}:{}", cfg.link_address, cfg.link_port));
    match open_game(cfg, audio) {
        Ok(next) => Some(next),
        Err(e) => {
            menu.status_msg = e;
            None
        }
    }
}

/// What follows the choosing of the terms: the buying screen, or for a fast buy the board
/// itself, where things are bought as they are put down.
fn buying(cfg: &LauncherConfig, purchase: ArmyPurchaseState, fast: bool) -> AppState {
    if fast {
        match PlacementState::from_purchase(&cfg.game_dir, &purchase) {
            Ok(mut placing) => {
                placing.set_wide(cfg.wide_board);
                placing.shop_here(&cfg.game_dir, &purchase);
                return AppState::Placement(Box::new(placing));
            }
            Err(why) => return menu_saying(cfg, why),
        }
    }
    AppState::Purchase(Box::new(purchase))
}

/// What follows the setup screen: buying, or for a host the wait for someone to buy against.
fn after_setup(cfg: &LauncherConfig, setup: &SetupState) -> AppState {
    if !matches!(cfg.net_mode, NetMode::Host(_)) {
        return buying(cfg, ArmyPurchaseState::from_setup(&cfg.game_dir, setup), setup.fast_buy);
    }
    let map = match std::fs::read(cfg.game_dir.join("MAPS").join(setup.selected_map())) {
        Ok(map) => map,
        Err(e) => return menu_saying(cfg, format!("READ {}: {e}", setup.selected_map())),
    };
    let terms = Terms {
        map_name: setup.selected_map().to_string(),
        map,
        credits: setup.credits,
        moves_limit: setup.moves_limit(true),
        fast_buy: setup.fast_buy,
    };
    match Lobby::host(cfg, Offer::New(terms)) {
        Ok(lobby) => AppState::Lobby(Box::new(lobby)),
        Err(e) => menu_saying(cfg, e),
    }
}

/// The main menu, with why one is back at it.
fn menu_saying(cfg: &LauncherConfig, why: String) -> AppState {
    let mut menu = OgMainMenu::load(&cfg.game_dir);
    menu.status_msg = why;
    AppState::OgMenu(Box::new(menu))
}

/// Takes up what a wait in the lobby has brought.
fn after_waiting(
    arrived: Arrived,
    cfg: &LauncherConfig,
    audio: &mut Option<AudioEngine>,
    building: &mut Option<Building>,
) -> AppState {
    let next = match arrived {
        Arrived::Build(peer, terms) => {
            let Terms { map_name, map, credits, moves_limit, fast_buy } = terms;
            ArmyPurchaseState::for_network(&cfg.game_dir, &map_name, &map, credits, moves_limit, peer.player).map(|shop| {
                *building = Some(Building { peer, theirs: None });
                buying(cfg, shop, fast_buy)
            })
        }
        Arrived::Linked(_) => Err("THE OTHER SIDE IS NOT ON THE SAME SCREEN".to_string()),
        Arrived::Play { peer, session, player_human, begun } => {
            PlayingState::from_session(cfg, *session, player_human, audio.take(), begun, Some(peer))
                .map(|playing| AppState::Playing(Box::new(playing)))
        }
    };
    next.unwrap_or_else(|why| menu_saying(cfg, why))
}

/// What follows a click or a key while an army is being placed: the game, or the main menu.
fn after_placing(
    next: Next,
    placed: &PlacementState,
    cfg: &LauncherConfig,
    audio: &mut Option<AudioEngine>,
    building: &mut Option<Building>,
) -> Option<AppState> {
    if let (Next::Click | Next::Place, Some(a)) = (next, &*audio) {
        a.play("BUTTON.RAW");
    }
    match next {
        // In a network game the two armies have yet to meet.
        Next::Place if placed.solo => {
            let mut building = building.take()?;
            let session = placed_session(placed);
            Some(match (building.peer.player, building.theirs.take()) {
                (0, theirs) => {
                    building.theirs = theirs;
                    AppState::Lobby(Box::new(Lobby::awaiting_army(building, session)))
                }
                _ => {
                    let army = session.to_saved_game(0, [true, true]).to_bytes();
                    match Lobby::send_army(building.peer, army) {
                        Ok(lobby) => AppState::Lobby(Box::new(lobby)),
                        Err(why) => menu_saying(cfg, why),
                    }
                }
            })
        }
        Next::Place => {
            let playing = PlayingState::from_placement(cfg, placed, audio.take()).ok()?;
            Some(AppState::Playing(Box::new(playing)))
        }
        Next::Leave => Some(AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)))),
        Next::Stay | Next::Click => None,
    }
}

/// What follows once everything has been shown: a fight, the end, or the computer's next moves.
/// Returns whether anything did.
fn carry_on(
    p: &mut PlayingState,
    cfg: &LauncherConfig,
    global_audio: &mut Option<AudioEngine>,
) -> (bool, Option<AppState>) {
    if p.turn_box {
        return (false, None);
    }
    if let Some((attacker, defender, x, y)) = p.next_fight.take() {
        p.start_battle(cfg, attacker, defender, x, y);
        return (true, None);
    }
    if let Some(w) = check_orb_winner(&p.session.board).or(p.session.winner.map(Some)) {
        return (true, Some(enter_game_over(p, cfg, w, global_audio)));
    }
    let plays = p.computer_to_play();
    if plays {
        computer_moves(p);
    }
    (plays, None)
}

/// Pause, pressed in a fight. In a debug fight it ends the fight instead: returns the screen
/// to go to.
fn pause_battle(p: &mut PlayingState, link: &mut DebugLink, global_audio: &mut Option<AudioEngine>) -> Option<AppState> {
    if p.debug.is_some() {
        if let Some(t) = p.net_tx.as_mut() {
            let _ = t.send(&NetMessage::DebugEnd { fight: p.battle_seq });
        }
        return Some(leave_debug(p, link, global_audio));
    }
    // Pausing one side of a network fight would only stall the other.
    p.battle_paused = !p.battle_paused && p.rollback.is_none();
    None
}

/// Goes back to the debug screen, taking the connection along.
fn leave_debug(p: &mut PlayingState, link: &mut DebugLink, global_audio: &mut Option<AudioEngine>) -> AppState {
    let mut setup = p.debug.clone().unwrap_or_default();
    *global_audio = p.audio.take();
    match (p.net_tx.take(), p.local_player) {
        (Some(net), Some(player)) if !p.peer_gone => {
            let (drawn_hitboxes, new_balance) = (p.hit_art.is_some(), p.new_balance);
            link.give_back(Peer { net, player, drawn_hitboxes, new_balance }, &mut setup);
        }
        (_, Some(_)) => link.lost(&mut setup),
        _ => {}
    }
    AppState::DebugFight { setup, status_msg: String::new() }
}

/// Starts the debug screen's fight, alone or with the other machine.
fn start_debug_fight(
    cfg: &mut LauncherConfig,
    setup: &mut DebugFight,
    status_msg: &mut String,
    link: &mut DebugLink,
    global_audio: &mut Option<AudioEngine>,
) -> Option<AppState> {
    let peer = match link.start(setup, cfg) {
        Ok(Start::Alone) => None,
        Ok(Start::Together(peer, fight)) => Some((peer, fight)),
        Ok(Start::Wait) => {
            status_msg.clear();
            return None;
        }
        Err(e) => {
            *status_msg = e;
            return None;
        }
    };
    match PlayingState::debug_fight(cfg, setup, global_audio.take(), peer) {
        Ok(p) => Some(AppState::Playing(Box::new(p))),
        Err(e) => {
            *status_msg = e;
            None
        }
    }
}

/// Ends the battle if it is decided.
fn after_battle(
    p: &mut PlayingState,
    cfg: &LauncherConfig,
    global_audio: &mut Option<AudioEngine>,
    link: &mut DebugLink,
) -> Option<AppState> {
    if p.debug.is_some() {
        if p.debug_stopped || p.peer_gone {
            return Some(leave_debug(p, link, global_audio));
        }
        // With another machine, only a death that both have confirmed counts.
        if p.rollback.as_ref().is_some_and(|r| !r.confirmed().is_over()) {
            return None;
        }
        // Leave the result on screen for a moment; nothing is carried back to a board.
        if !p.battle.is_over() {
            return None;
        }
        let since = p.debug_over.get_or_insert_with(std::time::Instant::now);
        if since.elapsed() < std::time::Duration::from_secs(2) {
            return None;
        }
        return Some(leave_debug(p, link, global_audio));
    }
    p.finish_battle(cfg).map(|w| enter_game_over(p, cfg, w, global_audio))
}

/// The view a player starts the game with, `n` tiles across: their Orb Holder, or else whoever they have.
fn home_view(board: &dl_sim::board::StrategicBoard, viewer: usize, n: i32) -> (i32, i32) {
    let orb_id = board.orb_alive[viewer];
    let anchor_unit = if orb_id != 0 {
        unit_by_id(board, orb_id)
    } else {
        None
    }
    .or_else(|| {
        board
            .players
            .get(viewer)
            .and_then(|p| p.units.iter().find(|u| u.max_hp() > 0 && u.hp() > 0))
    });
    if let Some(u) = anchor_unit {
        let max_x = (board.width as i32 - n).max(0);
        let max_y = (board.height as i32 - n).max(0);
        (
            (u.x() as i32 - n / 2).clamp(0, max_x),
            (u.y() as i32 - n / 2).clamp(0, max_y),
        )
    } else {
        (0, 0)
    }
}

/// Gives the turn to the other player.
fn hand_over(p: &mut PlayingState) {
    if let Some(t) = p.net_tx.as_mut() {
        let _ = t.send(&NetMessage::EndTurn);
    }
    p.leave_view();
    p.active_player = 1 - p.active_player;
    p.session.tick_clock();
    p.session.begin_player_turn(p.active_player);
    p.selected_slot = None;
    p.reachable.clear();
    p.announce_turn();
}

fn advance_turn(p: &mut PlayingState, cfg: &LauncherConfig) {
    hand_over(p);
    let auto_saved = p.session.to_saved_game(p.active_player, p.player_human);
    let _ = std::fs::write(cfg.game_dir.join("SLOT9.GAM"), auto_saved.to_bytes());
    if let Some(a) = &p.audio {
        a.play("BUTTON.RAW");
    }
}

enum AppState {
    Intro(Box<IntroPlayer>),
    OgMenu(Box<OgMainMenu>),
    LoadDialog {
        dlg: Box<Files>,
        return_to: Option<Box<PlayingState>>,
    },
    Setup(Box<SetupState>),
    Purchase(Box<ArmyPurchaseState>),
    Placement(Box<PlacementState>),
    /// Waiting for the other machine.
    Lobby(Box<Lobby>),
    Launcher { status_msg: String },
    DebugFight { setup: DebugFight, status_msg: String },
    KeyBindings(KeyEditor),
    Jukebox(Box<Jukebox>),
    Editor(Box<editor::Editor>),
    /// The last thing before the game ends.
    Credits(Credits),
    Playing(Box<PlayingState>),
    GameOver(Box<GameOverState>),
}

/// The screens that draw no pointer of their own, so the desktop's one must show.
fn uses_system_cursor(state: &AppState) -> bool {
    matches!(
        state,
        AppState::Launcher { .. }
            | AppState::DebugFight { .. }
            | AppState::KeyBindings(_)
            | AppState::Jukebox(_)
            | AppState::Editor(_)
    )
}

/// Sees to the music, and to what sounds in the background.
fn tend_sounds(state: &mut AppState, global_audio: &mut Option<AudioEngine>, game_dir: &Path) {
    let lit = matches!(state, AppState::Playing(p) if !p.in_battle && p.storm.is_lit(std::time::Instant::now()));
    renderer::LIGHTNING.store(lit, std::sync::atomic::Ordering::Relaxed);
    if let AppState::Playing(p) = state {
        if !p.in_battle {
            p.tend_sounds(game_dir);
        }
        return;
    }
    let Some(audio) = global_audio else { return };
    let fire = matches!(state, AppState::OgMenu(m) if m.door_state == DoorState::Open);
    audio.set_loop(Lasting::Fire, if fire { 127 } else { 0 });
    audio.set_loop(Lasting::Water, 0);
    audio.set_loop(Lasting::Wind, 0);
    if matches!(state, AppState::OgMenu(_)) && !audio.has_begun() {
        // The first song begins once the intro is over (`0x13E44`).
        audio.next_song(game_dir, false);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let skip_launcher = args.iter().any(|a| a == "--play");
    let start_intro = args.iter().any(|a| a == "--intro");
    let start_debug = args.iter().any(|a| a == "--debug-fight");
    // Shows the launcher's tools for testing.
    let debug_menu = start_debug || args.iter().any(|a| a == "--debug");
    let filtered_args: Vec<String> = args
        .into_iter()
        .filter(|a| a != "--play" && a != "--intro" && a != "--launcher" && a != "--debug-fight" && a != "--debug")
        .collect();

    let mut cfg = match LauncherConfig::load(&filtered_args, &launcher_cfg()) {
        Ok(c) => c,
        Err(msg) => {
            println!("{msg}");
            return;
        }
    };
    let no_game_dir = cfg.find_game_dir(LauncherConfig::default_game_dir());
    font::init_og_font(&cfg.game_dir);

    let event_loop = EventLoop::new().expect("EventLoop");
    let window = Rc::new(
        WindowBuilder::new()
            .with_title("Dark Legions Remake")
            .with_inner_size(LogicalSize::new(
                DEFAULT_STRATEGIC_WIDTH as f64,
                DEFAULT_STRATEGIC_HEIGHT as f64,
            ))
            .build(&event_loop)
            .expect("Window"),
    );

    let context = softbuffer::Context::new(window.clone()).expect("softbuffer Context");
    let mut surface = softbuffer::Surface::new(&context, window.clone()).expect("softbuffer Surface");

    let mut global_audio = AudioEngine::try_new(
        &cfg.game_dir,
        cfg.soundfont.as_deref(),
        cfg.no_music,
        cfg.music_mode,
    );

    let mut app_state = if start_debug {
        AppState::DebugFight {
            setup: DebugFight::load(Path::new(debug_fight::TUNE_FILE), cfg.new_balance).at(&cfg.link_address),
            status_msg: String::new(),
        }
    } else if skip_launcher {
        open_game(&cfg, &mut global_audio).unwrap_or_else(|e| AppState::Launcher { status_msg: e })
    } else if start_intro && cfg.game_dir.join("OPENDOOR.GIF").exists() {
        AppState::Intro(Box::new(IntroPlayer::load(&cfg.game_dir)))
    } else {
        AppState::Launcher {
            status_msg: no_game_dir.unwrap_or_default(),
        }
    };
    let mut cursor_pos = (
        (DEFAULT_STRATEGIC_WIDTH as f64) * 0.5,
        (DEFAULT_STRATEGIC_HEIGHT as f64) * 0.5,
    );
    let mut held_keys: std::collections::HashSet<KeyCode> = std::collections::HashSet::new();
    let mut pads = pad::Pads::new();
    let mut focused = true;
    // The fight the pads were last read in, so that nothing pressed before one counts in it.
    let mut pad_fight = 0;
    let mut cursor_visible: Option<bool> = None;
    // A network game whose armies are being bought.
    let mut building: Option<Building> = None;
    let mut debug_link = DebugLink::default();
    // The launcher shows its options.
    let mut options_open = false;
    // Whether a game was being set up or played, so that leaving it can be told.
    let mut was_in_game = false;
    let mut last_base_fb: Option<Framebuffer> = None;
    let mut scene_dirty = true;
    let mut last_surface_size: (u32, u32) = (0, 0);
    let mut last_edge_scroll = std::time::Instant::now();
    // What the wheel has turned short of a notch.
    let mut wheel_rest = 0.0_f32;
    let mut last_pal_cycle = std::time::Instant::now();
    let mut modifiers = winit::keyboard::ModifiersState::empty();
    // Ctrl+S was pressed: the next picture drawn is also saved.
    let mut shot_wanted = false;
    window.request_redraw();

    let _ = event_loop.run(move |event, elwt| match event {
        Event::WindowEvent { window_id, event } if window_id == window.id() => {
            if !matches!(event, WindowEvent::CursorMoved { .. } | WindowEvent::RedrawRequested) {
                scene_dirty = true;
            }
            match event {
            WindowEvent::CloseRequested => elwt.exit(),
            WindowEvent::MouseWheel { delta, .. } => {
                wheel_rest += match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(at) => at.y as f32 / 40.0,
                };
                let notches = wheel_rest.trunc() as i32;
                wheel_rest -= notches as f32;
                for _ in 0..notches.abs() {
                    let down = notches < 0;
                    match &mut app_state {
                        AppState::DebugFight { setup, .. } => setup.wheel(down),
                        AppState::Editor(editor) => editor.wheel(down),
                        AppState::Setup(s) => s.wheel(down),
                        AppState::Purchase(p) => p.wheel(down),
                        AppState::Placement(pl) => {
                            let size = window.inner_size();
                            let (_, oy) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                            pl.wheel(down, oy);
                        }
                        AppState::Playing(p) => {
                            if let Some(roster) = &mut p.roster {
                                roster.wheel(down, &p.session.board.players[roster.owner].units);
                            } else if p.zoomable
                                && p.og_strategic_res
                                && !(p.in_battle || p.overhead_view || p.covered() || p.unsettled())
                            {
                                p.zoom(if down { -1 } else { 1 });
                                scene_dirty = true;
                            }
                        }
                        _ => {}
                    }
                }
                window.request_redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let prev = cursor_pos;
                cursor_pos = (position.x, position.y);
                if let AppState::Editor(editor) = &mut app_state {
                    let size = window.inner_size();
                    editor.moved(window_to_og_coords(position.x, position.y, size.width, size.height));
                    window.request_redraw();
                }
                if let AppState::Playing(p) = &mut app_state {
                    if p.dragged_slider.is_some() {
                        let size = window.inner_size();
                        let (x, _) = window_to_og_coords(position.x, position.y, size.width, size.height);
                        p.drag_slider(x, &mut cfg.options);
                        scene_dirty = true;
                        window.request_redraw();
                    }
                }
                if let AppState::DebugFight { setup, .. } = &mut app_state {
                    if setup.hover(position.x as i32, position.y as i32) {
                        scene_dirty = true;
                        window.request_redraw();
                    }
                }
                if !uses_system_cursor(&app_state)
                    && !matches!(app_state, AppState::Credits(_))
                    && !matches!(&app_state, AppState::Playing(p) if p.in_battle)
                {
                    let size = window.inner_size();
                    let p_og = window_to_og_coords(prev.0, prev.1, size.width, size.height);
                    let n_og = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    if p_og != n_og {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => match &mut app_state {
                AppState::Lobby(_) => {
                    let size = window.inner_size();
                    let (ox, oy) =
                        window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    if Lobby::gives_up(ox, oy) {
                        app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                    }
                    window.request_redraw();
                }
                AppState::Playing(p) if p.peer_gone => {
                    app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                    window.request_redraw();
                }
                AppState::Intro(intro) => {
                    intro.skip();
                    app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                    window.request_redraw();
                }
                AppState::OgMenu(m) => {
                    if m.door_state == DoorState::Closed {
                        let size = window.inner_size();
                        let (ox, oy) =
                            window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                        if hit_test_closed_door(ox, oy) {
                            if let Some(a) = &global_audio {
                                a.play("UNLOCK.RAW");
                                a.play("DOORS.RAW");
                            }
                            m.begin_open_door();
                            window.request_redraw();
                        }
                        return;
                    }
                    if m.door_state == DoorState::Opening {
                        return;
                    }
                    if m.is_pressed() {
                        return;
                    }
                    if m.show_quick_start {
                        let size = window.inner_size();
                        let (ox, oy) =
                            window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                        if let Some(what) = hit_test_quick_start(ox, oy) {
                            if let Some(a) = &global_audio {
                                a.play("BUTTON.RAW");
                            }
                            m.press(Pressed::Quick(what));
                            window.request_redraw();
                        }
                        return;
                    }
                    if m.show_link_screen {
                        let size = window.inner_size();
                        let (ox, oy) =
                            window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                        if let Some(a) = &global_audio {
                            a.play("BUTTON.RAW");
                        }
                        match hit_test_link_screen(ox, oy) {
                            Some(LinkAction::Host) => {
                                if let Some(next) = link_up(true, m, &mut cfg, &mut global_audio) {
                                    app_state = next;
                                }
                            }
                            Some(LinkAction::Join) => {
                                if let Some(next) = link_up(false, m, &mut cfg, &mut global_audio) {
                                    app_state = next;
                                }
                            }
                            Some(LinkAction::EditAddress) => m.link_active_field = Some(0),
                            Some(LinkAction::EditPort) => m.link_active_field = Some(1),
                            Some(LinkAction::Back) => {
                                m.link_active_field = None;
                                m.show_link_screen = false;
                            }
                            None => {}
                        }
                        window.request_redraw();
                        return;
                    }
                    let size = window.inner_size();
                    let (ox, oy) =
                        window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    if m.confirm_quit {
                        // Only its two buttons answer the question.
                        if let Some(yes) = shop::answer(true, ox, oy) {
                            if let Some(a) = &global_audio {
                                a.play("BUTTON.RAW");
                            }
                            m.confirm_quit = false;
                            if yes {
                                app_state = AppState::Credits(Credits::roll());
                                scene_dirty = true;
                            }
                        }
                        window.request_redraw();
                        return;
                    }
                    if let Some(action) = hit_test_og_menu(ox, oy) {
                        if let Some(a) = &global_audio {
                            a.play("BUTTON.RAW");
                        }
                        m.press(Pressed::Main(action));
                        window.request_redraw();
                    }
                }
                AppState::LoadDialog { dlg, return_to } => {
                    let size = window.inner_size();
                    let (ox, oy) =
                        window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    let next = match dlg.click(ox, oy, std::time::Instant::now()) {
                        Picked::Slot(slot) => load_slot(dlg, return_to, slot, &cfg, &mut global_audio),
                        Picked::Nothing => None,
                        Picked::Button => {
                            let audio = return_to.as_ref().and_then(|p| p.audio.as_ref()).or(global_audio.as_ref());
                            if let Some(a) = audio {
                                a.play("BUTTON.RAW");
                            }
                            None
                        }
                    };
                    if let Some(next) = next {
                        app_state = next;
                    }
                    window.request_redraw();
                }
                AppState::Setup(s) => {
                    let size = window.inner_size();
                    let (ox, oy) =
                        window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    let next = s.click(ox, oy);
                    if let (Next::Click | Next::Place, Some(a)) = (next, &global_audio) {
                        a.play("BUTTON.RAW");
                    }
                    if next == Next::Place {
                        app_state = after_setup(&cfg, s);
                    }
                    window.request_redraw();
                }
                AppState::Purchase(p) => {
                    let size = window.inner_size();
                    let (ox, oy) =
                        window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    let next = p.click(ox, oy, &cfg.game_dir);
                    if let (Next::Click, Some(a)) = (next, &global_audio) {
                        a.play("BUTTON.RAW");
                    }
                    if next == Next::Place {
                        if let Ok(mut pl) = PlacementState::from_purchase(&cfg.game_dir, p) {
                            pl.set_wide(cfg.wide_board);
                            pl.grid = cfg.options.grid;
                            app_state = AppState::Placement(Box::new(pl));
                        }
                    }
                    window.request_redraw();
                }
                AppState::Placement(pl) => {
                    let size = window.inner_size();
                    let (ox, oy) =
                        window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    let next = pl.click(ox, oy);
                    if let Some(state) = after_placing(next, pl, &cfg, &mut global_audio, &mut building) {
                        app_state = state;
                    }
                    window.request_redraw();
                }
                AppState::Editor(editor) => {
                    let size = window.inner_size();
                    let at = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    match editor.press(at, false) {
                        editor::Out::Stay => {}
                        editor::Out::Leave => app_state = AppState::Launcher { status_msg: String::new() },
                        editor::Out::Play(map) => app_state = play_map(&cfg, &map),
                    }
                    window.request_redraw();
                }
                AppState::Launcher { status_msg } => {
                    let (px, py) = (cursor_pos.0 as i32, cursor_pos.1 as i32);
                    if let Some(action) = hit_test_launcher(px, py, options_open, debug_menu) {
                        match action {
                            LauncherAction::OpenOptions => options_open = true,
                            LauncherAction::CloseOptions => options_open = false,
                            LauncherAction::Choose(mode) => {
                                cfg.choose(mode);
                                let _ = cfg.save_to_file(&launcher_cfg());
                            }
                            LauncherAction::PickGameDir => {
                                if let Some(dir) = rfd::FileDialog::new()
                                    .set_parent(&*window)
                                    .set_directory(&cfg.game_dir)
                                    .pick_folder()
                                {
                                    cfg.game_dir = dir;
                                    font::init_og_font(&cfg.game_dir);
                                    let _ = cfg.save_to_file(&launcher_cfg());
                                    status_msg.clear();
                                }
                            }
                            LauncherAction::PickSoundFont => {
                                if let Some(sf) = rfd::FileDialog::new()
                                    .set_parent(&*window)
                                    .add_filter("SoundFont", &["sf2"])
                                    .pick_file()
                                {
                                    cfg.soundfont = Some(sf);
                                    let _ = cfg.save_to_file(&launcher_cfg());
                                    status_msg.clear();
                                }
                            }
                            LauncherAction::LaunchGame => {
                                global_audio = AudioEngine::try_new(
                                    &cfg.game_dir,
                                    cfg.soundfont.as_deref(),
                                    cfg.no_music,
                                    cfg.music_mode,
                                );
                                if cfg.game_dir.join("OPENDOOR.GIF").exists() {
                                    app_state = AppState::Intro(Box::new(IntroPlayer::load(&cfg.game_dir)));
                                } else {
                                    match open_game(&cfg, &mut global_audio) {
                                        Ok(next) => app_state = next,
                                        Err(e) => *status_msg = e,
                                    }
                                }
                            }
                            LauncherAction::DebugFight => {
                                app_state = AppState::DebugFight {
                                    setup: DebugFight::load(Path::new(debug_fight::TUNE_FILE), cfg.new_balance).at(&cfg.link_address),
                                    status_msg: String::new(),
                                };
                                window.request_redraw();
                            }
                            LauncherAction::KeyBindings => {
                                app_state = AppState::KeyBindings(KeyEditor::default());
                            }
                            LauncherAction::MapEditor => match editor::Editor::open(&cfg.game_dir) {
                                Ok(editor) => app_state = AppState::Editor(Box::new(editor)),
                                Err(why) => *status_msg = why,
                            },
                            LauncherAction::Jukebox => {
                                // Anew, since another soundfont may have been picked.
                                global_audio = AudioEngine::try_new(
                                    &cfg.game_dir,
                                    cfg.soundfont.as_deref(),
                                    cfg.no_music,
                                    cfg.music_mode,
                                );
                                app_state = AppState::Jukebox(Box::new(Jukebox::new(&cfg.game_dir)));
                            }
                            LauncherAction::ToggleNoMusic => {
                                cfg.no_music = !cfg.no_music;
                                let _ = cfg.save_to_file(&launcher_cfg());
                            }
                            LauncherAction::ToggleShotBlood => {
                                cfg.shot_blood = !cfg.shot_blood;
                                let _ = cfg.save_to_file(&launcher_cfg());
                            }
                            LauncherAction::ToggleShadows => {
                                cfg.shadows = !cfg.shadows;
                                let _ = cfg.save_to_file(&launcher_cfg());
                            }
                            LauncherAction::ToggleHitboxes => {
                                cfg.drawn_hitboxes = !cfg.drawn_hitboxes;
                                let _ = cfg.save_to_file(&launcher_cfg());
                            }
                            LauncherAction::ToggleWideBoard => {
                                cfg.wide_board = !cfg.wide_board;
                                let _ = cfg.save_to_file(&launcher_cfg());
                                window.request_redraw();
                            }
                            LauncherAction::ToggleStaminaColours => {
                                cfg.stamina_colours = !cfg.stamina_colours;
                                let _ = cfg.save_to_file(&launcher_cfg());
                                window.request_redraw();
                            }
                            LauncherAction::ToggleSharpFarView => {
                                cfg.sharp_far_view = !cfg.sharp_far_view;
                                let _ = cfg.save_to_file(&launcher_cfg());
                                window.request_redraw();
                            }
                            LauncherAction::ToggleNewBalance => {
                                cfg.new_balance = !cfg.new_balance;
                                let _ = cfg.save_to_file(&launcher_cfg());
                            }
                            LauncherAction::NextBoardSpeed => {
                                cfg.next_board_speed();
                                let _ = cfg.save_to_file(&launcher_cfg());
                            }
                            LauncherAction::ToggleMusicMode => {
                                cfg.music_mode = match cfg.music_mode {
                                    MusicMode::GeneralMidi => MusicMode::Opl,
                                    MusicMode::Opl => MusicMode::GeneralMidi,
                                };
                                let _ = cfg.save_to_file(&launcher_cfg());
                            }
                        }
                        window.request_redraw();
                    }
                }
                AppState::Jukebox(jukebox) => {
                    let (x, y) = (cursor_pos.0 as i32, cursor_pos.1 as i32);
                    if jukebox.click(x, y, &mut global_audio, &cfg.game_dir) {
                        global_audio.iter_mut().for_each(AudioEngine::stop_music);
                        app_state = AppState::Launcher { status_msg: String::new() };
                    }
                    window.request_redraw();
                }
                AppState::KeyBindings(editor) => {
                    match editor.click(cursor_pos.0 as i32, cursor_pos.1 as i32, &mut cfg.keys) {
                        Outcome::Nothing => {}
                        Outcome::Changed => {
                            let _ = cfg.save_to_file(&launcher_cfg());
                        }
                        Outcome::Leave => {
                            app_state = AppState::Launcher { status_msg: String::new() };
                        }
                    }
                    window.request_redraw();
                }
                AppState::DebugFight { setup, status_msg } => {
                    if setup.click(cursor_pos.0 as i32, cursor_pos.1 as i32, 1) {
                        if let Some(next) = start_debug_fight(&mut cfg, setup, status_msg, &mut debug_link, &mut global_audio) {
                            app_state = next;
                        }
                    }
                    window.request_redraw();
                }
                AppState::Playing(p) if !p.in_battle && p.trap_puzzle.is_some() => {
                    let size = window.inner_size();
                    let (x, y) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    p.lock_held = og_ui::hit_test_trap_lock(x, y);
                    window.request_redraw();
                }
                AppState::Playing(p) if p.unsettled() => p.show.iter_mut().for_each(Show::skip),
                AppState::Playing(p) if !p.in_battle => {
                    if p.show_options {
                        let size = window.inner_size();
                        let (ox, oy) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                        let Some(control) = options::control_at(ox, oy).filter(|_| p.pressed.is_none()) else { return };
                        match control {
                            options::Control::Exit => p.press_button(Button::LeaveSettings),
                            options::Control::Music | options::Control::Sound => {
                                p.dragged_slider = Some(control);
                                p.drag_slider(ox, &mut cfg.options);
                                if let Some(a) = p.audio.as_mut().filter(|_| control == options::Control::Sound) {
                                    a.set_loop(Lasting::Volume, 127);
                                }
                                cfg.options = p.options(cfg.options);
                                let _ = cfg.save_to_file(&launcher_cfg());
                            }
                            _ => p.press_button(Button::Setting(control)),
                        }
                        window.request_redraw();
                        return;
                    }
                    if p.pressed.is_some() {
                        return;
                    }
                    if p.notice.is_some() {
                        let size = window.inner_size();
                        let (x, y) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                        if shop::answer(false, x, y).is_some() {
                            p.press_button(Button::Seen);
                            window.request_redraw();
                        }
                        return;
                    }
                    if let Some(roster) = &mut p.roster {
                        let size = window.inner_size();
                        let (x, y) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                        let army = &p.session.board.players[roster.owner].units;
                        if let roster::Click::Leave = roster.click(x, y, army) {
                            p.press_button(Button::LeaveRoster);
                        }
                        window.request_redraw();
                        return;
                    }
                    if p.confirm_end || p.confirm_nova || p.confirm_leave || p.confirm_order.is_some() {
                        let size = window.inner_size();
                        let (x, y) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                        let Some(yes) = shop::answer(true, x, y) else { return };
                        p.press_button(if yes { Button::Yes } else { Button::No });
                        window.request_redraw();
                        return;
                    }
                    if p.confirm_menu {
                        let size = window.inner_size();
                        let (x, y) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                        let choice = shop::game_menu_choice(x, y);
                        if let Some(a) = choice.and(global_audio.as_ref().or(p.audio.as_ref())) {
                            a.play("BUTTON.RAW");
                        }
                        match choice {
                            Some(shop::MenuChoice::MainMenu) => {
                                global_audio = p.audio.take();
                                app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                            }
                            Some(shop::MenuChoice::Retire) => {
                                let winner = Some(1 - p.active_player);
                                p.perform(GameAction::Retire);
                                app_state = enter_game_over(p, &cfg, winner, &mut global_audio);
                            }
                            Some(shop::MenuChoice::Resume) => p.confirm_menu = false,
                            None => {}
                        }
                        window.request_redraw();
                        return;
                    }
                    if let Some(open) = &mut p.spell_picker {
                        let size = window.inner_size();
                        let (x, y) = if p.og_strategic_res || p.overhead_view {
                            window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height)
                        } else {
                            (cursor_pos.0 as i32, cursor_pos.1 as i32)
                        };
                        if let Some(button) = picker::button_at(x, y) {
                            open.picker.press(button, std::time::Instant::now());
                            window.request_redraw();
                        }
                        return;
                    }
                    if p.inspect_unit_id.is_some() || p.show_credits.is_some() || p.show_keys_of.is_some() {
                        p.inspect_unit_id = None;
                        p.show_credits = None;
                        p.show_keys_of = None;
                        window.request_redraw();
                        return;
                    }
                    let size = window.inner_size();
                    let (ox, oy) =
                        window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    let in_perspective = p.og_strategic_res && !p.overhead_view;
                    // The gargoyles open and close the menu, with its own sound (`0x4A4F0`).
                    if in_perspective && on_statue(ox, oy) {
                        let frame_count = p.atlas.as_ref().map(|a| a.sface_frames.len()).unwrap_or(0);
                        if frame_count > 0 {
                            let now = std::time::Instant::now();
                            if p.show_toolbar {
                                p.sface_anim = Some((frame_count - 1, false, now));
                            } else {
                                p.sface_anim = Some((0, true, now));
                            }
                        } else {
                            p.show_toolbar = !p.show_toolbar;
                        }
                        if let Some(a) = &p.audio {
                            a.play("INT.RAW");
                        }
                        window.request_redraw();
                        return;
                    }
                    // The open menu takes all clicks (`0x4A7DC`). The board gets them again once
                    // an icon that points at something is picked.
                    let aiming = p.active_cursor != 0 || p.pending_order.is_some() || p.pending_special.is_some();
                    if in_perspective && p.show_toolbar && !aiming && p.button_at(ox, oy).is_none() {
                        return;
                    }
                    if p.is_my_turn() && (p.og_strategic_res || p.overhead_view) && on_end_turn(p.overhead_view, ox, oy) {
                        p.confirm_end = true;
                        if let Some(a) = &p.audio {
                            a.play("BUTTON.RAW");
                        }
                        window.request_redraw();
                        return;
                    }
                    let toolbar_btn_hit = p.button_at(ox, oy);
                    if let Some(btn_id) = toolbar_btn_hit {
                        if true {
                            if let Some(a) = &p.audio {
                                a.play("BUTTON.RAW");
                            }
                            if let 4..=7 = btn_id {
                                p.tool_in = Some((btn_id as usize - 4, std::time::Instant::now()));
                            }
                            match btn_id {
                                // The orders wait for one's own turn.
                                10..=16 if !p.is_my_turn() => {}
                                4 => {
                                    p.confirm_leave = true;
                                }
                                5 => p.open_chat(),
                                6 => {
                                    // One's own army: in a network game, not the one whose turn it is.
                                    let owner = p.local_player.unwrap_or(p.active_player);
                                    p.roster = Some(roster::Roster::open(&cfg.game_dir, owner, (ox, oy)));
                                }
                                7 => {
                                    // `move_check` case 7: open interactive `OPTIONS.GIF` (`options_page @ 0x48C30`).
                                    p.show_options = !p.show_options;
                                    window.request_redraw();
                                    return;
                                }
                                8 | 9 => {
                                    // `ui_board_toolbar_loop @ 0x4A7DC` cases 8, 9 set `byte_DCFE1 = 1`:
                                    // toggle the simplified 2D overhead board view (NOT End Turn!).
                                    p.active_cursor = 0;
                                    p.set_overhead(!p.overhead_view);
                                    p.show_toolbar = false;
                                    p.sface_anim = None;
                                    p.status_msg = if p.overhead_view {
                                        "OVERHEAD VIEW".to_string()
                                    } else {
                                        "3D VIEW".to_string()
                                    };
                                    window.request_redraw();
                                    return;
                                }
                                10 => {
                                    // `move_check` case 10: View Unit card (`board_show_unit_card_and_reload_overs`).
                                    if p.active_cursor == 1 {
                                        p.active_cursor = 0;
                                    } else {
                                        p.active_cursor = 1;
                                        if let Some(slot) = p.selected_slot {
                                            let uid = if p.active_player == 0 {
                                                (slot + 1) as u16
                                            } else {
                                                (slot + 101) as u16
                                            };
                                            p.inspect_unit_id = Some(uid);
                                        } else {
                                            p.status_msg = "CLICK A UNIT TO VIEW".to_string();
                                        }
                                    }
                                }
                                11 => {
                                    // `move_check` case 11: Cancel Order (`board_cancel_unit_order_by_id`).
                                    if p.active_cursor == 2 {
                                        p.active_cursor = 0;
                                    } else {
                                        p.active_cursor = 2;
                                        if let Some(slot) = p.selected_slot {
                                            let uid = if p.active_player == 0 {
                                                (slot + 1) as u16
                                            } else {
                                                (slot + 101) as u16
                                            };
                                            p.cancel_order(uid);
                                        } else {
                                            p.status_msg = "CLICK A UNIT TO CANCEL ORDER".to_string();
                                        }
                                    }
                                }
                                12 => {
                                    // `move_check` case 12: Special Power (`char_use_special_0 @ 0x35D5C`).
                                    if p.active_cursor == 3 {
                                        p.active_cursor = 0;
                                    } else {
                                        p.active_cursor = 3;
                                        p.cast_selected_special();
                                    }
                                }
                                13..=16 => {
                                    // `move_check` cases 13..16: Standing Orders (`board_issue_or_step_unit_order`).
                                    let target_cursor = (btn_id - 9) as u8;
                                    if p.active_cursor == target_cursor {
                                        p.active_cursor = 0;
                                    } else {
                                        p.active_cursor = target_cursor;
                                        if let Some(order) = order_of_cursor(target_cursor) {
                                            p.issue_order_for_selected(order);
                                        }
                                    }
                                }
                                _ => {
                                    if let Some(ToolbarAction::Options) = decode_toolbar_button(btn_id.max(0) as usize) {
                                        p.show_options = !p.show_options;
                                    }
                                }
                            }
                            window.request_redraw();
                            return;
                        }
                    }
                    let (cx, cy) = if p.og_strategic_res || p.overhead_view {
                        (ox, oy)
                    } else {
                        (cursor_pos.0 as i32, cursor_pos.1 as i32)
                    };
                    let fb_w = if p.og_strategic_res || p.overhead_view { 320 } else { size.width as i32 };
                    if !p.og_strategic_res && fb_w >= 216 && cx >= fb_w - 208 && cx < fb_w - 8 && cy >= 8 && cy < 208 {
                        let mx = (cx - (fb_w - 208)) / 2;
                        let my = (cy - 8) / 2;
                        p.cam_x = (mx - 12).clamp(0, (p.session.board.width as i32).saturating_sub(1));
                        p.cam_y = (my - 8).clamp(0, (p.session.board.height as i32).saturating_sub(1));
                        window.request_redraw();
                        return;
                    }
                    // Nor is anything on the board to be picked while the peer has the turn.
                    if !p.is_my_turn() {
                        return;
                    }
                    let (tx, ty) = if p.overhead_view {
                        let mut vp = dl_sim::board_ext::BoardViewport::new(
                            p.session.board.width as i32,
                            p.session.board.height as i32,
                        );
                        vp.span = p.geo.tiles;
                        vp.is_2d_mode = true;
                        vp.cam_x = p.cam_x;
                        vp.cam_y = p.cam_y;
                        vp.click_to_tile(cx, cy, None)
                            .map(|(x, y)| (x as i32, y as i32))
                            .unwrap_or((-1, -1))
                    } else if p.og_strategic_res {
                        p.board_tile(cx, cy, cursor_pos, size, &p.reachable)
                    } else {
                        (p.cam_x + (cx / STRAT_TILE_PX), p.cam_y + (cy / STRAT_TILE_PX))
                    };
                    if tx >= 0 && ty >= 0 {
                        let (ux, uy) = (tx as usize, ty as usize);
                        if let Some(order) = p.pending_order {
                            p.order_target_picked(order, (tx as i16, ty as i16));
                            window.request_redraw();
                            return;
                        }
                        if let Some(ps) = p.pending_special.take() {
                            if p.reachable.contains(&(tx as i16, ty as i16)) {
                                match ps.kind {
                                    PendingSpecialKind::WizardFreeze => {
                                        let action = GameAction::WizardFreeze {
                                            slot: ps.caster_slot as u8,
                                            x: tx as u8,
                                            y: ty as u8,
                                        };
                                        match p.perform(action) {
                                            ActionOutcome::WizardHit { killed } => {
                                                let verb = if killed { "KILLED" } else { "FROZE" };
                                                p.status_msg = format!("WIZARD {verb} ({tx},{ty})");
                                            }
                                            _ => p.status_msg.clear(),
                                        }
                                    }
                                    PendingSpecialKind::TemplarHeal => {
                                        let action = GameAction::TemplarHeal {
                                            slot: ps.caster_slot as u8,
                                            x: tx as u8,
                                            y: ty as u8,
                                        };
                                        p.status_msg = match p.perform(action) {
                                            ActionOutcome::Rejected(why) => why.to_string(),
                                            _ => String::new(),
                                        };
                                    }
                                    PendingSpecialKind::IllusionSpawn | PendingSpecialKind::ConjureSpawn => {
                                        // An enemy's trap there goes off once the creature is made (BF-37).
                                        p.status_msg.clear();
                                        p.open_picker(ps.caster_slot, Some((tx as i16, ty as i16)));
                                    }
                                    PendingSpecialKind::ThiefDisarm => {
                                        p.perform(GameAction::DisarmAttempt { slot: ps.caster_slot as u8 });
                                        let tb = p.session.board.trap_at(ux, uy).unwrap_or(0);
                                        if let Some(tt) = TrapType::from_trap_byte(tb) {
                                            p.trap_puzzle = Some((
                                                ps.caster_slot,
                                                ux,
                                                uy,
                                                TrapDecryptPuzzle::new(tt, dice()),
                                            ));
                                            p.status_msg.clear();
                                        } else {
                                            p.status_msg = "NO TRAP IS FOUND!".to_string();
                                        }
                                    }
                                    PendingSpecialKind::WaterTeleport | PendingSpecialKind::FlyTeleport => {
                                        let alert = p.alert_enabled && p.net_tx.is_none();
                                        let news = alert
                                            && dl_sim::movement::comes_into_sight(
                                                &p.session.board,
                                                p.active_player,
                                                (tx as i16, ty as i16),
                                            );
                                        let landed = p.perform(GameAction::Teleport {
                                            slot: ps.caster_slot as u8,
                                            x: tx as u8,
                                            y: ty as u8,
                                        });
                                        p.status_msg.clear();
                                        match landed {
                                            ActionOutcome::Teleported(MoveOutcome::EnteredCombat { defender_unit_id }) => {
                                                let attacker = (p.active_player * 100 + ps.caster_slot + 1) as u16;
                                                p.next_fight = Some((attacker, defender_unit_id, tx as i16, ty as i16));
                                            }
                                            ActionOutcome::Teleported(MoveOutcome::TriggeredTrap { trap_byte }) => {
                                                p.status_msg = TrapType::from_trap_byte(trap_byte)
                                                    .map_or("TRAP!".to_string(), |t| format!("{t:?} TRAP!"));
                                            }
                                            ActionOutcome::Rejected(why) => p.status_msg = why.to_string(),
                                            _ if news => p.status_msg = ENEMY_SEEN.to_string(),
                                            _ => {}
                                        }
                                    }
                                }
                                if let Some(a) = &p.audio {
                                    a.play("BUTTON.RAW");
                                }
                                p.active_cursor = 0;
                                p.selected_slot = None;
                                p.reachable.clear();
                                window.request_redraw();
                                return;
                            } else {
                                p.active_cursor = 0;
                                p.reachable.clear();
                                p.status_msg.clear();
                                // The original says so for these only (`0x4FFC4`).
                                if matches!(ps.kind, PendingSpecialKind::IllusionSpawn | PendingSpecialKind::ConjureSpawn) {
                                    p.status_msg = "CANCELLED!".to_string();
                                }
                                window.request_redraw();
                                return;
                            }
                        }
                        if let Some(slot) = p.selected_slot {
                            if p.reachable.contains(&(tx as i16, ty as i16)) {
                                let alert = p.alert_enabled && p.net_tx.is_none();
                                let Some(route) =
                                    p.session.plan_move(p.active_player, slot, (tx as i16, ty as i16), alert)
                                else {
                                    p.status_msg = NO_MOVES.to_string();
                                    window.request_redraw();
                                    return;
                                };
                                // It may be stopped on its way.
                                let dest = route.end();
                                let outcome = p.session.move_unit_and_sync(
                                    p.active_player,
                                    slot,
                                    dest.0,
                                    dest.1,
                                    p.net_tx.as_mut().map(|t| t as &mut dyn NetTransport),
                                );
                                if let Some(a) = &p.audio {
                                    a.play("BUTTON.RAW");
                                }
                                match outcome {
                                    MoveOutcome::EnteredCombat { defender_unit_id } => {
                                        let att_id = if p.active_player == 0 {
                                            (slot + 1) as u16
                                        } else {
                                            (slot + 101) as u16
                                        };
                                        p.next_fight = Some((att_id, defender_unit_id, dest.0, dest.1));
                                    }
                                    MoveOutcome::TriggeredTrap { trap_byte } => {
                                        let tname = TrapType::from_trap_byte(trap_byte)
                                            .map(|t| format!("{t:?} TRAP!"))
                                            .unwrap_or_else(|| "TRAP!".to_string());
                                        p.status_msg = tname;
                                    }
                                    MoveOutcome::Moved if route.spotted => {
                                        p.status_msg = ENEMY_SEEN.to_string();
                                    }
                                    _ => {}
                                }
                                p.selected_slot = None;
                                p.reachable.clear();
                                window.request_redraw();
                                return;
                            }
                        }

                        let occ = p.session.board.occupancy_at(ux, uy).unwrap_or(0);
                        if occ != 0 {
                            let (owner, slot) = if occ <= 100 {
                                (0usize, (occ - 1) as usize)
                            } else {
                                (1usize, (occ - 101) as usize)
                            };
                            if owner == p.active_player {
                                if let Some(u) = p.session.board.players[owner].units.get(slot) {
                                    let moves = p.session.turn_moves[owner].get(slot).copied().unwrap_or(0);
                                    // A second click lets go of the unit.
                                    if p.active_cursor == 0 && p.selected_slot == Some(slot) {
                                        p.selected_slot = None;
                                        p.reachable.clear();
                                        if let Some(a) = &p.audio {
                                            a.play("BUTTON.RAW");
                                        }
                                        window.request_redraw();
                                        return;
                                    }
                                    p.selected_slot = Some(slot);
                                    if p.active_cursor == 1 {
                                        // `move_check` case 10: View Unit card. The glass stays in
                                        // hand, ours, and what another could reach is forgotten.
                                        p.inspect_unit_id = Some(occ);
                                        p.reachable.clear();
                                    } else if p.active_cursor == 2 {
                                        // `move_check` case 11: Cancel standing order.
                                        p.cancel_order(occ);
                                        p.active_cursor = 0;
                                    } else if p.active_cursor == 3 {
                                        // `move_check` case 12: Special Power.
                                        p.cast_selected_special();
                                        p.active_cursor = 0;
                                    } else if let Some(order) = order_of_cursor(p.active_cursor) {
                                        // `move_check` cases 13..16.
                                        p.issue_order_for_selected(order);
                                    } else if p.session.out_of_moves() {
                                        p.selected_slot = None;
                                        p.reachable.clear();
                                        p.status_msg = NO_MOVES.to_string();
                                    } else if u.is_insane() {
                                        p.reachable.clear();
                                        p.status_msg = "THIS CHARACTER IS INSANE!".to_string();
                                    } else {
                                        p.reachable =
                                            reachable_tiles(&p.session.board, owner, u.char_type(), u.x(), u.y(), moves);
                                    }
                                    if let Some(a) = &p.audio {
                                        a.play("BUTTON.RAW");
                                    }
                                }
                            }
                            // Nobody else's card is to be seen: the original takes a click only on
                            // a unit of whoever has the turn (`0x3580A`).
                        } else {
                            p.selected_slot = None;
                            p.reachable.clear();
                        }
                        window.request_redraw();
                    }
                }
                AppState::Credits(_) => elwt.exit(),
                AppState::GameOver(end) => {
                    let size = window.inner_size();
                    let at = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    if end.go_on(Some(at)) {
                        app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                    }
                    window.request_redraw();
                }
                _ => {}
            },
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Right, .. } => {
                if let AppState::Editor(editor) = &mut app_state {
                    editor.release();
                }
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                if let AppState::Editor(editor) = &mut app_state {
                    editor.release();
                }
                if let AppState::Setup(setup) = &mut app_state {
                    setup.release();
                    window.request_redraw();
                }
                if let AppState::Playing(p) = &mut app_state {
                    if p.roster.as_mut().is_some_and(roster::Roster::release) {
                        window.request_redraw();
                    }
                    if p.dragged_slider.take().is_some() {
                        if let Some(a) = &mut p.audio {
                            a.set_loop(Lasting::Volume, 0);
                        }
                        let _ = cfg.save_to_file(&launcher_cfg());
                    }
                    if let Some(input) = p.lock_held.take() {
                        p.work_on_lock(input);
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => match &mut app_state {
                AppState::KeyBindings(editor) => {
                    match editor.right_click(cursor_pos.0 as i32, cursor_pos.1 as i32, &mut cfg.keys) {
                        Outcome::Nothing => {}
                        Outcome::Changed => {
                            let _ = cfg.save_to_file(&launcher_cfg());
                        }
                        Outcome::Leave => {
                            app_state = AppState::Launcher { status_msg: String::new() };
                        }
                    }
                    window.request_redraw();
                }
                AppState::DebugFight { setup, .. } => {
                    setup.click(cursor_pos.0 as i32, cursor_pos.1 as i32, -1);
                    window.request_redraw();
                }
                AppState::Playing(p) if !p.in_battle && p.inspect_unit_id.is_some() => {
                    p.inspect_unit_id = None;
                    window.request_redraw();
                }
                AppState::Playing(p) if !p.in_battle => {
                    // `player_turn @ 0x3540C` (byte_BF898 == 3): right-click cycles active cursor/tool mode.
                    p.active_cursor = match p.active_cursor {
                        0 => 3, // Special Power
                        3 => 1, // View Unit
                        _ => 0, // Default Move/Select
                    };
                    if let Some(a) = &p.audio {
                        a.play("BUTTON.RAW");
                    }
                    window.request_redraw();
                }
                AppState::Editor(editor) => {
                    let size = window.inner_size();
                    let at = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    editor.press(at, true);
                    window.request_redraw();
                }
                AppState::Placement(pl) => {
                    let size = window.inner_size();
                    let (ox, oy) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    pl.right_click(ox, oy);
                    window.request_redraw();
                }
                AppState::Playing(p) if !p.in_battle && p.is_my_turn() => {
                    if p.inspect_unit_id.is_some() {
                        p.inspect_unit_id = None;
                        window.request_redraw();
                    } else {
                        let size = window.inner_size();
                        let (cx, cy) = if p.og_strategic_res {
                            window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height)
                        } else {
                            (cursor_pos.0 as i32, cursor_pos.1 as i32)
                        };
                        let (tx, ty) = if p.og_strategic_res {
                            p.board_tile(cx, cy, cursor_pos, size, &[])
                        } else {
                            (p.cam_x + (cx / STRAT_TILE_PX), p.cam_y + (cy / STRAT_TILE_PX))
                        };
                        if tx >= 0 && ty >= 0 {
                            if let Some(occ) = dl_sim::board_ext::get_unit_id_at(
                                &p.session.board,
                                tx as usize,
                                ty as usize,
                            ) {
                                p.inspect_unit_id = Some(occ);
                                window.request_redraw();
                            }
                        }
                    }
                }
                _ => {}
            },
            WindowEvent::Focused(now_focused) => {
                focused = now_focused;
                if !focused {
                    held_keys.clear();
                    pads.release();
                }
            }
            WindowEvent::ModifiersChanged(now) => modifiers = now.state(),
            // Before every screen's own keys, so that the S does nothing else.
            WindowEvent::KeyboardInput { ref event, .. }
                if event.state == ElementState::Pressed
                    && matches!(event.physical_key, PhysicalKey::Code(code) if screenshot::is_shortcut(code, modifiers)) =>
            {
                if !event.repeat {
                    shot_wanted = true;
                    window.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Released => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    held_keys.remove(&code);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    held_keys.insert(code);
                    match &mut app_state {
                        AppState::Lobby(_) => {
                            if matches!(cfg.keys.find(&[Group::Menu], code), Some(Action::Back | Action::Confirm)) {
                                app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                                window.request_redraw();
                            }
                        }
                        AppState::Playing(p) if p.peer_gone => {
                            app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                            window.request_redraw();
                        }
                        AppState::Intro(intro) => {
                            intro.skip();
                            app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                            window.request_redraw();
                        }
                        AppState::LoadDialog { dlg, return_to } => {
                            if dlg.is_typing() {
                                let typed = event.text.as_deref().unwrap_or_default();
                                if let Some((slot, name)) = dlg.type_name(typed) {
                                    if let Some(next) = save_slot(dlg, return_to, slot, &name, &cfg) {
                                        app_state = next;
                                    }
                                }
                                window.request_redraw();
                                return;
                            }
                            let closes = match cfg.keys.find(&[Group::Menu], code) {
                                Some(Action::Back) => dlg.back(),
                                Some(Action::Confirm) if dlg.is_telling() => dlg.back(),
                                _ => false,
                            };
                            if closes {
                                app_state = leave_files(return_to, &cfg);
                            }
                            window.request_redraw();
                        }
                        AppState::OgMenu(m) => match cfg.keys.find(&[Group::MainMenu, Group::Menu], code) {
                            Some(Action::OpenLauncher) => {
                                app_state = AppState::Launcher {
                                    status_msg: String::new(),
                                };
                                window.request_redraw();
                            }
                            Some(Action::Back) => {
                                if m.show_link_screen {
                                    m.show_link_screen = false;
                                } else if m.show_quick_start {
                                    m.show_quick_start = false;
                                } else if m.confirm_quit {
                                    m.confirm_quit = false;
                                } else {
                                    m.confirm_quit = true;
                                }
                                window.request_redraw();
                            }
                            Some(Action::Yes) if m.confirm_quit => {
                                app_state = AppState::Credits(Credits::roll());
                                scene_dirty = true;
                                window.request_redraw();
                            }
                            Some(Action::No) if m.confirm_quit => {
                                m.confirm_quit = false;
                                window.request_redraw();
                            }
                            Some(Action::QuickStart) if !m.show_link_screen => {
                                app_state = AppState::LoadDialog {
                                    dlg: Box::new(Files::load(&cfg.game_dir, Kind::QuickStart)),
                                    return_to: None,
                                };
                                window.request_redraw();
                            }
                            Some(Action::HostGame) if m.show_link_screen && m.link_active_field.is_none() => {
                                if let Some(next) = link_up(true, m, &mut cfg, &mut global_audio) {
                                    app_state = next;
                                }
                                window.request_redraw();
                            }
                            Some(Action::JoinGame) if m.show_link_screen && m.link_active_field.is_none() => {
                                if let Some(next) = link_up(false, m, &mut cfg, &mut global_audio) {
                                    app_state = next;
                                }
                                window.request_redraw();
                            }
                            // Enter calls; anything else is typed.
                            Some(Action::Confirm) if m.show_link_screen => {
                                if let Some(next) = link_up(false, m, &mut cfg, &mut global_audio) {
                                    app_state = next;
                                }
                                window.request_redraw();
                            }
                            other if m.show_link_screen && other != Some(Action::Back) => {
                                let text = event.text.as_deref().unwrap_or_default();
                                m.type_link(text, text.contains('\u{8}'));
                                window.request_redraw();
                            }
                            Some(Action::Confirm) => {
                                app_state = AppState::Setup(Box::new(SetupState::load(&cfg.game_dir)));
                                window.request_redraw();
                            }
                            _ => {}
                        },
                        AppState::Setup(s) => {
                            if let Some(action) = cfg.keys.find(&[Group::Army, Group::Menu], code) {
                                let next = s.key(action);
                                if let (Next::Click, Some(a)) = (next, &global_audio) {
                                    a.play("BUTTON.RAW");
                                }
                                if next == Next::Place {
                                    app_state = after_setup(&cfg, s);
                                }
                                window.request_redraw();
                            }
                        }
                        AppState::Purchase(p) => {
                            if p.is_typing() {
                                p.type_name(event.text.as_deref().unwrap_or_default(), &cfg.game_dir);
                            } else if let Some(action) = cfg.keys.find(&[Group::Army, Group::Menu], code) {
                                let next = p.key(action, &cfg.game_dir);
                                if let (Next::Click, Some(a)) = (next, &global_audio) {
                                    a.play("BUTTON.RAW");
                                }
                                if next == Next::Place {
                                    if let Ok(mut pl) = PlacementState::from_purchase(&cfg.game_dir, p) {
                                        pl.set_wide(cfg.wide_board);
                                        pl.grid = cfg.options.grid;
                                        app_state = AppState::Placement(Box::new(pl));
                                    }
                                }
                            }
                            window.request_redraw();
                        }
                        AppState::Placement(pl) => {
                            if let Some(action) = cfg.keys.find(&[Group::Army, Group::Menu], code) {
                                let next = pl.key(action);
                                if cfg.options.grid != pl.grid {
                                    cfg.options.grid = pl.grid;
                                    let _ = cfg.save_to_file(&launcher_cfg());
                                }
                                if let Some(state) = after_placing(next, pl, &cfg, &mut global_audio, &mut building) {
                                    app_state = state;
                                }
                                window.request_redraw();
                            }
                        }
                        AppState::Editor(editor) => {
                            match editor.key(code) {
                                editor::Out::Stay => {}
                                _ => app_state = AppState::Launcher { status_msg: String::new() },
                            }
                            window.request_redraw();
                        }
                        AppState::Jukebox(jukebox) => {
                            let action = cfg.keys.find(&[Group::Menu], code);
                            if jukebox.press(action, &mut global_audio, &cfg.game_dir) {
                                global_audio.iter_mut().for_each(AudioEngine::stop_music);
                                app_state = AppState::Launcher { status_msg: String::new() };
                            }
                            window.request_redraw();
                        }
                        AppState::KeyBindings(editor) => {
                            match editor.press(code, &mut cfg.keys) {
                                Outcome::Nothing => {}
                                Outcome::Changed => {
                                    let _ = cfg.save_to_file(&launcher_cfg());
                                }
                                Outcome::Leave => {
                                    app_state = AppState::Launcher { status_msg: String::new() };
                                }
                            }
                            window.request_redraw();
                        }
                        AppState::Launcher { status_msg } => match cfg.keys.find(&[Group::Menu], code) {
                            Some(Action::Back | Action::Confirm) if options_open => {
                                options_open = false;
                                window.request_redraw();
                            }
                            Some(Action::Back) => elwt.exit(),
                            Some(Action::Confirm) => {
                                if cfg.game_dir.join("OPENDOOR.GIF").exists() {
                                    app_state = AppState::Intro(Box::new(IntroPlayer::load(&cfg.game_dir)));
                                    window.request_redraw();
                                } else {
                                    match open_game(&cfg, &mut global_audio) {
                                        Ok(next) => {
                                            app_state = next;
                                            window.request_redraw();
                                        }
                                        Err(e) => {
                                            *status_msg = e;
                                            window.request_redraw();
                                        }
                                    }
                                }
                            }
                            _ => {}
                        },
                        AppState::DebugFight { setup, status_msg } => {
                            let typed = event.text.as_deref().unwrap_or_default();
                            let action = cfg.keys.find(&[Group::Menu], code);
                            if setup.type_address(typed) {
                                window.request_redraw();
                                return;
                            }
                            match action {
                                Some(action) if setup.list_key(action) => {}
                                Some(Action::Back) => {
                                    debug_link = DebugLink::default();
                                    app_state = AppState::Launcher {
                                        status_msg: String::new(),
                                    };
                                }
                                Some(Action::MenuUp) => setup.move_row(-1),
                                Some(Action::MenuDown) => setup.move_row(1),
                                Some(Action::MenuLeft) => setup.change(-1),
                                Some(Action::MenuRight) => setup.change(1),
                                Some(Action::Confirm) if setup.on_start() => {
                                    if let Some(next) =
                                        start_debug_fight(&mut cfg, setup, status_msg, &mut debug_link, &mut global_audio)
                                    {
                                        app_state = next;
                                    }
                                }
                                _ => {}
                            }
                            window.request_redraw();
                        }
                        AppState::Credits(_) => elwt.exit(),
                        AppState::GameOver(end) => {
                            if !event.repeat && end.go_on(None) {
                                app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                            }
                            window.request_redraw();
                        }
                        AppState::Playing(p) if p.unsettled() => {
                            if !event.repeat {
                                p.show.iter_mut().for_each(Show::skip);
                            }
                        }
                        AppState::Playing(p) => {
                            if p.in_battle {
                                let action = cfg.keys.find(&[Group::Battle], code);
                                if let Some((player, attack)) = action.and_then(Action::attack) {
                                    // Presses take effect on the next battle tick.
                                    p.battle_presses[player][attack] = true;
                                } else if action == Some(Action::Pause) {
                                    if let Some(next) = pause_battle(p, &mut debug_link, &mut global_audio) {
                                        app_state = next;
                                    }
                                }
                                window.request_redraw();
                                return;
                            }
                            if p.chat_active {
                                let typed = match cfg.keys.find(&[Group::Chat], code) {
                                    Some(Action::ChatSend) => "\r",
                                    Some(Action::ChatErase) => "\x08",
                                    Some(Action::ChatCancel) => {
                                        p.chat_active = false;
                                        ""
                                    }
                                    _ => event.text.as_deref().unwrap_or(""),
                                };
                                let is_command = cfg.keys.find(&[Group::Chat], code).is_some();
                                for ch in typed.chars().filter(|c| is_command || !c.is_control()) {
                                    let before = p.chat_buf.len();
                                    let sent = apply_text_input_char(&mut p.chat_buf, ch, 200, true);
                                    if p.chat_buf.len() > before && !shop::fits_notice(&p.chat_buf) {
                                        p.chat_buf.pop();
                                    }
                                    if sent {
                                        if !p.chat_buf.is_empty() {
                                            if let Some(t) = p.net_tx.as_mut() {
                                                let _ = t.send(&NetMessage::Chat(p.chat_buf.clone()));
                                            }
                                            p.status_msg = short_message("CHAT", &p.chat_buf);
                                            p.chat_buf.clear();
                                        }
                                        p.chat_active = false;
                                    }
                                }
                                window.request_redraw();
                                return;
                            }
                            // What is open decides what a key means.
                            let groups: &[Group] = if p.notice.is_some() || p.spell_picker.is_some() {
                                &[Group::Menu]
                            } else if p.trap_puzzle.is_some() {
                                &[Group::TrapLock, Group::Menu]
                            } else if p.show_keys_of.is_some() {
                                &[Group::KeyScreen, Group::Board]
                            } else if p.confirm_menu || p.confirm_end || p.confirm_nova || p.confirm_leave || p.confirm_order.is_some() {
                                &[Group::Menu, Group::Board]
                            } else {
                                &[Group::Board]
                            };
                            let action = cfg.keys.find(groups, code);
                            // On the peer's turn only the view, menu and chat keys work.
                            if !p.is_my_turn()
                                && !matches!(
                                    action,
                                    Some(
                                        Action::GameMenu
                                            | Action::OpenChat
                                            | Action::PanUp
                                            | Action::PanDown
                                            | Action::PanLeft
                                            | Action::PanRight
                                            | Action::BoardOverhead
                                            | Action::BoardZoom
                                            | Action::Credits
                                            | Action::ShowKeys
                                            | Action::Grid
                                            | Action::EnemyAlert
                                            | Action::MusicDown
                                            | Action::MusicUp
                                            | Action::Yes
                                            | Action::No
                                            | Action::Back
                                            | Action::ShowP1
                                            | Action::ShowP2
                                            | Action::ResetBattleKeys
                                            | Action::CloseKeyScreen
                                    )
                                )
                            {
                                return;
                            }
                            if p.notice.is_some() {
                                if matches!(action, Some(Action::Confirm | Action::Back)) && p.pressed.is_none() {
                                    p.press_button(Button::Seen);
                                }
                                window.request_redraw();
                                return;
                            }
                            if let Some(open) = &mut p.spell_picker {
                                if let Some(button) = action.and_then(PickerButton::from_key) {
                                    open.picker.press(button, std::time::Instant::now());
                                }
                                window.request_redraw();
                                return;
                            }
                            if p.trap_puzzle.is_some() {
                                let input = match action {
                                    Some(Action::Rune1) => LockInput::Symbol(0),
                                    Some(Action::Rune2) => LockInput::Symbol(1),
                                    Some(Action::Rune3) => LockInput::Symbol(2),
                                    Some(Action::Rune4) => LockInput::Symbol(3),
                                    Some(Action::Rune5) => LockInput::Symbol(4),
                                    Some(Action::Rune6) => LockInput::Symbol(5),
                                    Some(Action::AutoDisarm) => LockInput::Auto,
                                    _ => return,
                                };
                                p.work_on_lock(input);
                                window.request_redraw();
                                return;
                            }
                            if p.show_keys_of.is_some() {
                                let shown = match action {
                                    Some(Action::ShowP1) => Some(Some(0)),
                                    Some(Action::ShowP2) => Some(Some(1)),
                                    Some(Action::ResetBattleKeys) => {
                                        cfg.keys.reset(Group::Battle);
                                        let _ = cfg.save_to_file(&launcher_cfg());
                                        Some(p.show_keys_of)
                                    }
                                    Some(Action::CloseKeyScreen) => Some(None),
                                    _ => None,
                                };
                                if let Some(shown) = shown {
                                    p.show_keys_of = shown;
                                    window.request_redraw();
                                    return;
                                }
                            }
                            match action {
                            Some(Action::BoardOverhead) => {
                                let mut vp = dl_sim::board_ext::BoardViewport::new(
                                    p.session.board.width as i32,
                                    p.session.board.height as i32,
                                );
                                vp.span = p.geo.tiles;
                                vp.is_2d_mode = p.overhead_view;
                                vp.handle_map_hotkeys(0, 0, true, false);
                                p.set_overhead(vp.is_2d_mode);
                                window.request_redraw();
                            }
                            Some(Action::BoardZoom) => {
                                p.og_strategic_res = !p.og_strategic_res;
                                window.request_redraw();
                            }
                            Some(Action::Credits) => {
                                p.show_credits = if p.show_credits.is_some() { None } else { Some(Credits::roll()) };
                                p.show_keys_of = None;
                                window.request_redraw();
                            }
                            Some(Action::ShowKeys) => {
                                p.show_keys_of = if p.show_keys_of.is_some() { None } else { Some(p.active_player) };
                                p.show_credits = None;
                                window.request_redraw();
                            }
                            Some(Action::Grid) => {
                                let mut vp = dl_sim::board_ext::BoardViewport::new(
                                    p.session.board.width as i32,
                                    p.session.board.height as i32,
                                );
                                vp.span = p.geo.tiles;
                                vp.grid_flag = p.show_grid;
                                vp.handle_map_hotkeys(0, 0, false, true);
                                p.show_grid = vp.grid_flag;
                                window.request_redraw();
                            }
                            Some(Action::EnemyAlert) => {
                                p.alert_enabled = !p.alert_enabled;
                                p.status_msg = format!(
                                    "ALERT: {}",
                                    if p.alert_enabled { "ON" } else { "OFF" }
                                );
                                window.request_redraw();
                            }
                            Some(Action::MusicDown) => {
                                if let Some(a) = &mut p.audio {
                                    let v = (a.adjust_music_volume(-0.1) * 100.0).round() as i32;
                                    p.status_msg = format!("MUSIC VOL: {v}%");
                                }
                                window.request_redraw();
                            }
                            Some(Action::MusicUp) => {
                                if let Some(a) = &mut p.audio {
                                    let v = (a.adjust_music_volume(0.1) * 100.0).round() as i32;
                                    p.status_msg = format!("MUSIC VOL: {v}%");
                                }
                                window.request_redraw();
                            }
                            Some(Action::CastSpecial) => {
                                p.cast_selected_special();
                                window.request_redraw();
                            }
                            Some(Action::DisarmTrap) => {
                                p.look_for_trap();
                                window.request_redraw();
                            }
                            Some(Action::OrderFollow) => {
                                p.issue_order_for_selected(OrderType::FollowLord);
                                window.request_redraw();
                            }
                            Some(Action::OrderChase) => {
                                p.issue_order_for_selected(OrderType::ChaseTemplar);
                                window.request_redraw();
                            }
                            Some(Action::OrderEscort) => {
                                p.issue_order_for_selected(OrderType::EscortUnit);
                                window.request_redraw();
                            }
                            Some(Action::OrderMove) => {
                                p.issue_order_for_selected(OrderType::MoveToTile);
                                window.request_redraw();
                            }
                            Some(Action::OrderCancel) => {
                                if let Some(slot) = p.selected_slot {
                                    let uid = if p.active_player == 0 {
                                        (slot + 1) as u16
                                    } else {
                                        (slot + 101) as u16
                                    };
                                    p.cancel_order(uid);
                                    window.request_redraw();
                                }
                            }
                            Some(Action::OpenChat) => {
                                p.open_chat();
                                window.request_redraw();
                            }
                            Some(Action::Yes) if p.confirm_end => {
                                p.confirm_end = false;
                                advance_turn(p, &cfg);
                                window.request_redraw();
                            }
                            Some(Action::Yes) if p.confirm_nova => {
                                p.go_nova();
                                window.request_redraw();
                            }
                            Some(Action::Yes) if p.confirm_order.is_some() => {
                                p.confirm_order.into_iter().for_each(|order| p.pick_order_target(order));
                                window.request_redraw();
                            }
                            Some(Action::Yes) => {
                                global_audio = p.audio.take();
                                app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                                window.request_redraw();
                            }
                            Some(Action::Retire) if p.confirm_order.is_none() && !p.confirm_end && !p.confirm_nova && !p.confirm_leave => {
                                let winner = Some(1 - p.active_player);
                                p.perform(GameAction::Retire);
                                app_state = enter_game_over(p, &cfg, winner, &mut global_audio);
                                window.request_redraw();
                            }
                            Some(Action::No | Action::Back) => {
                                p.drop_order();
                                p.active_cursor = 0;
                                p.confirm_menu = false;
                                p.confirm_end = false;
                                p.confirm_nova = false;
                                p.confirm_leave = false;
                                window.request_redraw();
                            }
                            Some(Action::GameMenu) => {
                                if p.pending_special.is_some() || p.pending_order.is_some() {
                                    p.pending_order = None;
                                    p.pending_special = None;
                                    p.active_cursor = 0;
                                    p.reachable.clear();
                                    p.status_msg = "CANCELLED".to_string();
                                    window.request_redraw();
                                } else if p.inspect_unit_id.take().is_some() {
                                    window.request_redraw();
                                } else if p.active_cursor != 0 {
                                    p.active_cursor = 0;
                                    window.request_redraw();
                                } else if let Some(roster) = &mut p.roster {
                                    roster.close();
                                    window.request_redraw();
                                } else if p.show_credits.is_some() || p.show_keys_of.is_some() || p.show_options || p.inspect_unit_id.is_some() {
                                    p.show_credits = None;
                                    p.show_keys_of = None;
                                    p.show_options = false;
                                    p.inspect_unit_id = None;
                                    window.request_redraw();
                                } else {
                                    p.confirm_menu = !p.confirm_menu;
                                    window.request_redraw();
                                }
                            }
                            Some(Action::SaveGame) => {
                                let tmp = std::mem::replace(
                                    &mut app_state,
                                    AppState::Launcher { status_msg: String::new() },
                                );
                                if let AppState::Playing(pl) = tmp {
                                    app_state = AppState::LoadDialog {
                                        dlg: Box::new(Files::load(&cfg.game_dir, Kind::SaveGame)),
                                        return_to: Some(pl),
                                    };
                                }
                                window.request_redraw();
                                return;
                            }
                            Some(Action::EndTurn) => {
                                advance_turn(p, &cfg);
                                window.request_redraw();
                            }
                            Some(Action::NextUnit) => {
                                let ap = p.active_player;
                                let units = &p.session.board.players[ap].units;
                                let start = p.selected_slot.map(|s| s + 1).unwrap_or(0);
                                let next = (0..100usize)
                                    .map(|off| (start + off) % 100)
                                    .find(|&s| {
                                        units.get(s).map(|u| u.max_hp() > 0 && u.hp() > 0).unwrap_or(false)
                                    });
                                if let Some(slot) = next {
                                    let u = &units[slot];
                                    let mut vp = dl_sim::board_ext::BoardViewport::new(
                                        p.session.board.width as i32,
                                        p.session.board.height as i32,
                                    );
                                    vp.span = p.geo.tiles;
                                    vp.is_2d_mode = p.overhead_view;
                                    vp.center_on_unit(u.x() as i32, u.y() as i32);
                                    p.cam_x = vp.cam_x;
                                    p.cam_y = vp.cam_y;
                                    p.selected_slot = Some(slot);
                                    let moves = p.session.turn_moves[ap].get(slot).copied().unwrap_or(0);
                                    p.reachable =
                                        reachable_tiles(&p.session.board, ap, u.char_type(), u.x(), u.y(), moves);
                                    let cnt = dl_sim::board_ext::count_active_units_for_player(
                                        &p.session.board,
                                        ap,
                                    );
                                    let mob = if dl_sim::board_ext::is_flying_or_mobile_unit_at(
                                        &p.session.board,
                                        u.x().max(0) as usize,
                                        u.y().max(0) as usize,
                                    ) {
                                        " FLY"
                                    } else {
                                        ""
                                    };
                                    p.status_msg = format!("UNIT {}{mob} ({cnt} ALIVE)", slot + 1);
                                }
                                window.request_redraw();
                            }
                            Some(Action::PanLeft) => {
                                p.cam_x = (p.cam_x - 1).max(0);
                                window.request_redraw();
                            }
                            Some(Action::PanRight) => {
                                p.cam_x = (p.cam_x + 1).min(p.session.board.width as i32 - 1);
                                window.request_redraw();
                            }
                            Some(Action::PanUp) => {
                                p.cam_y = (p.cam_y - 1).max(0);
                                window.request_redraw();
                            }
                            Some(Action::PanDown) => {
                                p.cam_y = (p.cam_y + 1).min(p.session.board.height as i32 - 1);
                                window.request_redraw();
                            }
                            _ => {}
                            }
                        }
                    }
                }
            }
            // The board is not drawn as it is until what led there has been shown, and nobody sees it
            // from the computer's side.
            WindowEvent::RedrawRequested
                if matches!(&app_state, AppState::Playing(p)
                    if p.shot().is_none() && (p.unsettled() || p.computer_to_play())) => {}
            WindowEvent::RedrawRequested => {
                renderer::SHADOWS.store(cfg.shadows, std::sync::atomic::Ordering::Relaxed);
                let size = window.inner_size();
                let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
                    return;
                };
                if (w.get(), h.get()) != last_surface_size {
                    last_surface_size = (w.get(), h.get());
                    let _ = surface.resize(w, h);
                }

                let mut fb = if !scene_dirty && last_base_fb.is_some() {
                    last_base_fb.clone().unwrap()
                } else {
                    scene_dirty = false;
                    let rendered = match &app_state {
                    AppState::Lobby(lobby) => {
                        let mut f = Framebuffer::new(ViewMode::Battle);
                        lobby.render(&mut f);
                        f
                    }
                    AppState::Intro(intro) => {
                        let mut f = Framebuffer::new(ViewMode::Battle);
                        intro.render(&mut f);
                        f
                    }
                    AppState::OgMenu(m) => {
                        let mut f = Framebuffer::new(ViewMode::Battle);
                        m.render(&mut f);
                        f
                    }
                    AppState::LoadDialog { dlg, .. } => {
                        let mut f = Framebuffer::new(ViewMode::Battle);
                        dlg.render(&mut f);
                        f
                    }
                    AppState::Setup(s) => {
                        let mut f = Framebuffer::new(ViewMode::Battle);
                        s.render(&mut f, std::time::Instant::now());
                        f
                    }
                    AppState::Purchase(p) => {
                        let mut f = Framebuffer::new(ViewMode::Battle);
                        p.render(&mut f, std::time::Instant::now());
                        f
                    }
                    AppState::Placement(pl) => {
                        // Each part fitted to the window by itself.
                        pl.render_window(size.width as usize, size.height as usize)
                    }
                    AppState::Editor(editor) => editor.render_window(size.width as usize, size.height as usize),
                    AppState::Launcher { status_msg } => {
                        let mut f = Framebuffer::new(ViewMode::Strategic {
                            width: size.width as usize,
                            height: size.height as usize,
                        });
                        render_launcher(&mut f, &cfg, status_msg, options_open, debug_menu);
                        f
                    }
                    AppState::Credits(credits) => {
                        let mut f = Framebuffer::new(ViewMode::Battle);
                        credits.render(&mut f, std::time::Instant::now());
                        f
                    }
                    AppState::Jukebox(jukebox) => {
                        let mut f = Framebuffer::new(ViewMode::Strategic {
                            width: size.width as usize,
                            height: size.height as usize,
                        });
                        jukebox.render(&mut f, global_audio.as_ref());
                        f
                    }
                    AppState::KeyBindings(editor) => {
                        let mut f = Framebuffer::new(ViewMode::Strategic {
                            width: size.width as usize,
                            height: size.height as usize,
                        });
                        editor.render(&mut f, &cfg.keys);
                        f
                    }
                    AppState::DebugFight { setup, status_msg } => {
                        let mut f = Framebuffer::new(ViewMode::Strategic {
                            width: size.width as usize,
                            height: size.height as usize,
                        });
                        setup.render(&mut f, &cfg.keys, status_msg);
                        f
                    }
                    AppState::GameOver(g) => {
                        let mut f = Framebuffer::new(ViewMode::Battle);
                        g.render(&mut f);
                        f
                    }
                    AppState::Playing(p) => {
                        // All views between near and far are sampled, so all get the finer frame.
                        let sharp = p.in_battle && cfg.sharp_far_view;
                        let mode = if sharp {
                            ViewMode::Strategic { width: 2 * BATTLE_WIDTH, height: 2 * BATTLE_HEIGHT }
                        } else if p.wide() {
                            let (width, height) = p.geo.frame();
                            ViewMode::Strategic { width, height }
                        } else if p.in_battle || p.og_strategic_res || p.overhead_view || p.trap_puzzle.is_some() {
                            ViewMode::Battle
                        } else {
                            ViewMode::Strategic {
                                width: size.width as usize,
                                height: size.height as usize,
                            }
                        };
                        let mut f = Framebuffer::new(mode);
                        let mut board_frame = None;
                        // How the ground shakes under a wide view.
                        let mut wide_shake = None;
                        if p.in_battle {
                            render_battle_arena(
                                &mut f,
                                &p.arena,
                                p.atlas.as_ref(),
                                p.battle_barren_num,
                                &p.battle.c0,
                                &p.battle.c1,
                                p.battle.tick,
                                p.battle_camera.window(),
                                p.hidden_fighters(),
                                cfg.stamina_colours,
                                p.blindness(),
                            );
                            if p.battle_paused {
                                let k = f.width as i32 / BATTLE_WIDTH as i32;
                                f.fill_rect(90 * k, 82 * k, 140 * k, 28 * k, 0x0010141E);
                                f.stroke_rect(90 * k, 82 * k, 140 * k, 28 * k, 0x00FFD700);
                                draw_text(&mut f, 114 * k, 92 * k, k, 0x00FFD700, "COMBAT PAUSED");
                            }
                        } else {
                            if p.overhead_view {
                                f.clear(0);
                                let vis = p.session.board.compute_visibility_grid(p.active_player);
                                let reach_mask = dl_sim::board_ext::build_reach_mask(&p.reachable);
                                board_fx::render_2d_map(
                                    &mut f,
                                    &p.session.board,
                                    p.atlas.as_ref().map_or(&[], |a| &a.sktiles),
                                    p.atlas.as_ref().and_then(|a| a.overturn_gif.as_ref()),
                                    &vis,
                                    &reach_mask,
                                    (p.cam_x, p.cam_y),
                                );
                            } else if p.og_strategic_res {
                                if let Some(shot) = p.shot() {
                                    render_strategic_og_7x7(
                                        &mut f,
                                        &shot.scene,
                                        p.atlas.as_ref(),
                                        shot.cam.0,
                                        shot.cam.1,
                                        shot.viewer,
                                        None,
                                        &[],
                                        p.show_grid,
                                        &shot.puppets,
                                        &[],
                                        false,
                                    );
                                    if shot.dissolved > 0 {
                                        let mut after = f.clone();
                                        render_strategic_og_7x7(
                                            &mut after,
                                            &shot.scene,
                                            p.atlas.as_ref(),
                                            shot.cam.0,
                                            shot.cam.1,
                                            shot.viewer,
                                            None,
                                            &[],
                                            p.show_grid,
                                            &[],
                                            &[],
                                            false,
                                        );
                                        renderer::dissolve(&mut f, &after, shot.dissolved, board_show::DISSOLVED);
                                    }
                                    if shot.shake > 0 {
                                        let jolt = |n: u32| (n % (2 * shot.shake as u32 + 1)) as i32 - shot.shake;
                                        let roll = dice() / 64;
                                        let by = (jolt(roll), jolt(roll / 16));
                                        if p.wide() {
                                            wide_shake = Some(by);
                                        } else {
                                            renderer::shake(&mut f, by.0, by.1);
                                        }
                                    }
                                } else {
                                    render_strategic_og_7x7(
                                        &mut f,
                                        &p.session.board,
                                        p.atlas.as_ref(),
                                        p.cam_x,
                                        p.cam_y,
                                        p.viewer().unwrap_or(p.active_player),
                                        p.selected_slot,
                                        &p.reachable,
                                        p.show_grid,
                                        &[],
                                        &p.squares(),
                                        false,
                                    );
                                }
                            } else {
                                render_strategic_board(
                                    &mut f,
                                    &p.session.board,
                                    p.atlas.as_ref(),
                                    p.cam_x,
                                    p.cam_y,
                                    p.active_player,
                                    p.selected_slot,
                                    &p.reachable,
                                );
                            }
                            // Whatever lies over the wide board is made at the original's size.
                            board_frame = p.wide().then(|| std::mem::replace(&mut f, Framebuffer::layer()));
                            let moves_left = p
                                .selected_slot
                                .and_then(|s| p.session.turn_moves[p.active_player].get(s).copied())
                                .unwrap_or(0);
                            // `board_3d_render @ 0x34BF8` / `ui_run_spellbook_or_sface_menu @ 0x4A4F0`:
                            // `OVERTURN.GIF` is for 2D Overview mode (`overview_mode != 0`);
                            // 3D perspective opens `SFACE.BDT` at `(160, 98)` with `SBUTS.BDT` icons at `SPELL_ICON_POSITIONS`.
                            if p.overhead_view || !p.og_strategic_res {
                                render_strategic_hud(
                                    &mut f,
                                    p.atlas.as_ref(),
                                    &p.session.board,
                                    p.active_player,
                                    p.selected_slot,
                                    moves_left,
                                    &p.status_msg,
                                );
                                if let Some(a) = p.atlas.as_ref() {
                                    for i in 0..13usize {
                                        // An empty place, and the view's own button, which is in the picture.
                                        if i == 4 || i == 5 {
                                            continue;
                                        }
                                        let pressed = p.tool_looks_pressed(i);
                                        let fidx = if pressed { i + 13 } else { i };
                                        if let Some((fw, fh, x_off, y_off, px)) = a.sbuts_frames.get(fidx) {
                                            let (bx, by) = og_ui::SPELL_ICON_POSITIONS[i + 13];
                                            f.blit_indexed(
                                                bx + (*x_off as i32),
                                                by + (*y_off as i32),
                                                *fw as usize,
                                                *fh as usize,
                                                px,
                                                &a.palette,
                                            );
                                        }
                                    }
                                }
                            } else if let Some(a) = p.atlas.as_ref() {
                                if let Some((fidx, _, _)) = p.sface_anim {
                                    if let Some((fw, fh, x_off, y_off, px)) = a.sface_frames.get(fidx) {
                                        f.blit_indexed(
                                            160 + (*x_off as i32),
                                            98 + (*y_off as i32),
                                            *fw as usize,
                                            *fh as usize,
                                            px,
                                            &a.palette,
                                        );
                                    }
                                } else if p.show_toolbar {
                                    if let Some((fw, fh, x_off, y_off, px)) = a.sface_frames.last() {
                                        f.blit_indexed(
                                            160 + (*x_off as i32),
                                            98 + (*y_off as i32),
                                            *fw as usize,
                                            *fh as usize,
                                            px,
                                            &a.palette,
                                        );
                                    }
                                    for i in 0..13usize {
                                        if i == 5 {
                                            continue;
                                        }
                                        let pressed = p.tool_looks_pressed(i);
                                        let fidx = if pressed { i + 13 } else { i };
                                        if let Some((fw, fh, x_off, y_off, px)) = a.sbuts_frames.get(fidx) {
                                            let (bx, by) = og_ui::SPELL_ICON_POSITIONS[i];
                                            f.blit_indexed(
                                                bx + (*x_off as i32),
                                                by + (*y_off as i32),
                                                *fw as usize,
                                                *fh as usize,
                                                px,
                                                &a.palette,
                                            );
                                        }
                                    }
                                }
                            }
                            if p.show_grid && !p.og_strategic_res {
                                let tile = STRAT_TILE_PX;
                                let cols = (f.width as i32 / tile) + 1;
                                let rows = (f.height as i32 / tile) + 1;
                                for c in 0..cols {
                                    f.fill_rect(c * tile, 0, 1, f.height as i32, 0x00333B48);
                                }
                                for r in 0..rows {
                                    f.fill_rect(0, r * tile, f.width as i32, 1, 0x00333B48);
                                }
                            }
                            if let Some(uid) = p.inspect_unit_id {
                                if let Some(u) = unit_by_id(&p.session.board, uid) {
                                    let is_orb = p.session.board.orb_alive[0] == uid
                                        || p.session.board.orb_alive[1] == uid;
                                    render_unit_stats_card(&mut f, p.atlas.as_ref(), u, is_orb);
                                }
                            } else if let Some(roster) = &p.roster {
                                let army = &p.session.board.players[roster.owner].units;
                                let holder = p.session.board.orb_alive[roster.owner];
                                let holder = holder.checked_sub(100 * roster.owner as u16 + 1);
                                roster.draw(&mut f, army, holder.map(usize::from), std::time::Instant::now());
                            } else if p.show_options {
                                if let Some(og_gif) = p.atlas.as_ref().and_then(|a| a.options_gif.as_ref()) {
                                    let gw = og_gif.width as usize;
                                    let gh = og_gif.height as usize;
                                    for y in 0..gh.min(f.height) {
                                        for x in 0..gw.min(f.width) {
                                            let idx = og_gif.pixels[y * gw + x] as usize;
                                            let [r, g, b] = og_gif.palette[idx];
                                            f.pixels[y * f.width + x] =
                                                ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                                        }
                                    }
                                } else {
                                    f.fill_rect(16, 16, 288, 176, 0x0010141E);
                                    f.stroke_rect(16, 16, 288, 176, 0x00FFD700);
                                }
                                let pressed = match p.pressed {
                                    Some((Button::Setting(control), _)) => Some(control),
                                    _ => None,
                                };
                                options::draw(&mut f, &p.options(cfg.options), p.board_speed, pressed);
                            } else if let Some(credits) = &p.show_credits {
                                credits.render(&mut f, std::time::Instant::now());
                            } else if let Some(shown) = p.show_keys_of {
                                if let Some(keys) = p.atlas.as_ref().and_then(|a| a.keys_gif.as_ref()) {
                                    let gw = keys.width as usize;
                                    let gh = keys.height as usize;
                                    for y in 0..gh.min(f.height) {
                                        for x in 0..gw.min(f.width) {
                                            let idx = keys.pixels[y * gw + x] as usize;
                                            let [r, g, b] = keys.palette[idx];
                                            f.pixels[y * f.width + x] =
                                                ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                                        }
                                    }
                                } else {
                                    f.clear(0);
                                }
                                og_ui::draw_keys(&mut f, shown, &cfg.keys);
                            } else if p.chat_active {
                                shop::draw_message(&mut f, &p.chat_buf);
                            } else if p.confirm_order.is_some() {
                                shop::draw_notice(
                                    &mut f,
                                    "CHARACTER ALREADY UNDER ORDERS.  DO YOU WANT TO GIVE NEW ORDERS TO THIS CHARACTER?",
                                    true,
                                );
                            } else if let Some(text) = &p.notice {
                                // It can be about the box in which one picks a creature.
                                if let (Some(open), Some(atlas)) = (&p.spell_picker, &p.atlas) {
                                    open.picker.draw(&mut f, atlas, std::time::Instant::now());
                                }
                                if p.turn_box {
                                    f.clear(0);
                                }
                                shop::draw_notice(&mut f, text, false);
                            } else if p.confirm_nova {
                                shop::draw_notice(&mut f, "DO YOU WANT YOUR FIRE ELEMENTAL TO GO NOVA?", true);
                            } else if p.confirm_end {
                                shop::draw_notice(&mut f, "DO YOU WANT TO END YOUR TURN?", true);
                            } else if p.confirm_leave {
                                shop::draw_notice(&mut f, "DO YOU WANT TO RETURN TO THE MAIN MENU?", true);
                            } else if p.confirm_menu {
                                shop::draw_game_menu(&mut f);
                            } else if let (Some(open), Some(atlas)) = (&p.spell_picker, &p.atlas) {
                                open.picker.draw(&mut f, atlas, std::time::Instant::now());
                            } else if let (Some((.., puzzle)), Some(atlas)) = (&p.trap_puzzle, &p.atlas) {
                                crate::renderer::render_trap_lock(&mut f, atlas, puzzle, p.lock_held);
                            }
                        }
                        if let Some((from, to)) = p.pressed.and_then(|(button, _)| button.pressed_picture()) {
                            // Colour 0 is left clear, so that the button keeps its border.
                            font::blit_sup1(&mut f, from, to, false);
                        }
                        if let Some(board_frame) = board_frame.filter(|_| !p.turn_box) {
                            // Fitted to the window one by one, so that what lies over the board
                            // is as sharp as ever.
                            let mut whole = Framebuffer::new(ViewMode::Strategic {
                                width: size.width as usize,
                                height: size.height as usize,
                            });
                            let (scene, cam_x) = match p.shot() {
                                Some(shot) => (&*shot.scene, shot.cam.0),
                                None => (&p.session.board, p.cam_x),
                            };
                            renderer::compose_wide(&mut whole, &board_frame, scene, p.atlas.as_ref(), p.show_grid, cam_x);
                            // The whole picture moves, in the original's pixels.
                            if let Some((x, y)) = wide_shake {
                                let k = size.width as i32 / 320;
                                renderer::shake(&mut whole, x * k, y * k);
                            }
                            whole.lay_over(&f);
                            f = whole;
                        }
                        let on_board = !p.in_battle && p.og_strategic_res;
                        if let (true, Some(shot), Some(atlas)) = (on_board, p.shot(), &p.atlas) {
                            renderer::render_void(&mut f, atlas, shot.risen, &shot.puppets);
                        }
                        if let Some(shot) = p.shot().filter(|shot| on_board && shot.dark > 0) {
                            renderer::dim(&mut f, shot.dark);
                        }
                        f
                    }
                };
                    last_base_fb = Some(rendered.clone());
                    rendered
                };
                let _ = &mut fb;
                let show_og_cursor = !uses_system_cursor(&app_state)
                    && !matches!(app_state, AppState::Credits(_))
                    && !matches!(&app_state, AppState::Playing(p) if p.in_battle);
                let peer_gone = matches!(&app_state, AppState::Playing(p) if p.peer_gone);
                if show_og_cursor || peer_gone {
                    let wide = matches!(&app_state, AppState::Playing(p) if p.wide())
                        || matches!(app_state, AppState::Placement(_));
                    let mut over = wide.then(Framebuffer::layer);
                    let sheet = over.as_mut().unwrap_or(&mut fb);
                    let (cox, coy) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                    // Drawn with the cursor, as it follows the mouse and the scene may not change.
                    if let AppState::Playing(p) = &app_state {
                        if let Some(text) = p.hint_at(cox, coy).or_else(|| p.message()) {
                            let width = (4 * text.len() as i32).min(312);
                            let height = if 4 * text.len() as i32 > width { 15 } else { 9 };
                            sheet.fill_rect(158 - width / 2, 180, width + 4, height, 0x00000000);
                            font::draw_og_paragraph(sheet, 160 - width / 2, 182, 164 + width / 2, text);
                        }
                    }
                    if peer_gone {
                        shop::draw_notice(sheet, "THE OTHER PLAYER HAS LEFT THE GAME", false);
                    }
                    let cursor_idx = match &app_state {
                        AppState::Playing(p) => p.active_cursor as usize,
                        AppState::Placement(pl) => pl.pointer(),
                        _ => 0,
                    };
                    font::draw_og_cursor(sheet, cursor_idx, cox, coy);
                    if let Some(over) = over {
                        fb.lay_over(&over);
                    }
                }
                if let Ok(mut buffer) = surface.buffer_mut() {
                    fb.present_to(&mut buffer, size.width as usize, size.height as usize);
                    if std::mem::take(&mut shot_wanted) {
                        let dir = config::packaged_dir().unwrap_or_default().join("screenshots");
                        let said = match screenshot::save(&dir, &buffer, size.width, size.height) {
                            Ok(path) => format!("saved {}", path.display()),
                            Err(e) => format!("screenshot failed: {e}"),
                        };
                        println!("{said}");
                        // The only place to say so without drawing over the game.
                        window.set_title(&format!("Dark Legions Remake - {said}"));
                    }
                    let _ = buffer.present();
                }
            }
            _ => {}
        }},
        Event::AboutToWait => {
            // Set here, after the events that may have changed the screen.
            let visible = uses_system_cursor(&app_state);
            if cursor_visible != Some(visible) {
                window.set_cursor_visible(visible);
                cursor_visible = Some(visible);
            }
            // Back at a menu, a network game is over.
            let at_menu = matches!(app_state, AppState::OgMenu(_) | AppState::Launcher { .. });
            if at_menu && was_in_game {
                (building, cfg.net_mode) = (None, NetMode::Local);
            }
            was_in_game = !at_menu && !matches!(app_state, AppState::Intro(_));
            if let Some(why) = building.as_mut().and_then(|b| b.poll().err()) {
                building = None;
                app_state = menu_saying(&cfg, why);
                scene_dirty = true;
                window.request_redraw();
            }
            let lit = renderer::LIGHTNING.load(std::sync::atomic::Ordering::Relaxed);
            tend_sounds(&mut app_state, &mut global_audio, &cfg.game_dir);
            if lit != renderer::LIGHTNING.load(std::sync::atomic::Ordering::Relaxed) {
                scene_dirty = true;
                window.request_redraw();
            }
            // Pads are only for the fights so far. Read them even so, so nothing piles up.
            let presses = pads.poll();
            let mut leave_to = None;
            if let AppState::Playing(p) = &mut app_state {
                let same_fight = std::mem::replace(&mut pad_fight, p.battle_seq) == p.battle_seq;
                if focused && same_fight && p.unsettled() {
                    if presses.iter().any(|&(_, what)| what == pad::Press::Attack(0)) {
                        p.show.iter_mut().for_each(Show::skip);
                        window.request_redraw();
                    }
                } else if focused && same_fight && p.in_battle {
                    for (player, what) in presses {
                        match what {
                            pad::Press::Attack(attack) => {
                                // With one person here, either pad is theirs.
                                let player = if p.two_at_this_machine() { player } else { 0 };
                                // Only player 1 has the fifth attack.
                                if player == 0 || attack < 4 {
                                    p.battle_presses[player][attack] = true;
                                }
                            }
                            pad::Press::Pause => {
                                if let Some(next) = pause_battle(p, &mut debug_link, &mut global_audio) {
                                    leave_to = Some(next);
                                    break;
                                }
                                window.request_redraw();
                                scene_dirty = true;
                            }
                        }
                    }
                }
            }
            if let Some(next) = leave_to {
                app_state = next;
                scene_dirty = true;
                window.request_redraw();
            }
            match &mut app_state {
                AppState::DebugFight { setup, status_msg } => {
                    let (fight, changed) = debug_link.poll(setup, &cfg);
                    if changed {
                        scene_dirty = true;
                        window.request_redraw();
                    }
                    if let Some(peer) = fight {
                        match PlayingState::debug_fight(&cfg, setup, global_audio.take(), Some(peer)) {
                            Ok(p) => app_state = AppState::Playing(Box::new(p)),
                            Err(e) => *status_msg = e,
                        }
                        scene_dirty = true;
                        window.request_redraw();
                    }
                    elwt.set_control_flow(ControlFlow::WaitUntil(
                        std::time::Instant::now() + std::time::Duration::from_millis(30),
                    ));
                }
                AppState::Lobby(lobby) => {
                    let arrived = lobby.poll(&cfg);
                    match arrived {
                        Ok(None) => {}
                        Ok(Some(arrived)) => {
                            app_state = after_waiting(arrived, &cfg, &mut global_audio, &mut building);
                            scene_dirty = true;
                            window.request_redraw();
                        }
                        Err(why) => {
                            app_state = menu_saying(&cfg, why);
                            scene_dirty = true;
                            window.request_redraw();
                        }
                    }
                    elwt.set_control_flow(ControlFlow::WaitUntil(
                        std::time::Instant::now() + std::time::Duration::from_millis(30),
                    ));
                }
                AppState::Intro(intro) => {
                    if intro.tick() {
                        if let (Some(sound), Some(a)) = (intro.sound(), &global_audio) {
                            a.play(sound);
                        }
                        if intro.is_done() {
                            app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                        }
                        scene_dirty = true;
                        window.request_redraw();
                    }
                    elwt.set_control_flow(ControlFlow::WaitUntil(
                        std::time::Instant::now() + std::time::Duration::from_millis(16),
                    ));
                }
                AppState::GameOver(end) => {
                    let now = std::time::Instant::now();
                    elwt.set_control_flow(match end.tick(now) {
                        Some(wait) => {
                            if wait.is_zero() {
                                scene_dirty = true;
                                window.request_redraw();
                            }
                            ControlFlow::WaitUntil(now + wait)
                        }
                        None => ControlFlow::Wait,
                    });
                }
                AppState::LoadDialog { dlg, return_to } => {
                    let now = std::time::Instant::now();
                    if dlg.has_left(now) {
                        app_state = leave_files(return_to, &cfg);
                        scene_dirty = true;
                        window.request_redraw();
                        return;
                    }
                    elwt.set_control_flow(match dlg.wait() {
                        Some(wait) => ControlFlow::WaitUntil(now + wait),
                        None => ControlFlow::Wait,
                    });
                }
                AppState::OgMenu(m) => {
                    if let Some(what) = m.take_pressed(std::time::Instant::now()) {
                        if let Some(next) = menu_button(m, what, &cfg) {
                            app_state = next;
                        }
                        scene_dirty = true;
                        window.request_redraw();
                        return;
                    }
                    if m.tick() {
                        scene_dirty = true;
                        window.request_redraw();
                    }
                    elwt.set_control_flow(ControlFlow::WaitUntil(
                        std::time::Instant::now() + std::time::Duration::from_millis(30),
                    ));
                }
                AppState::Credits(credits) => {
                    let now = std::time::Instant::now();
                    if credits.is_over(now) {
                        elwt.exit();
                        return;
                    }
                    scene_dirty = true;
                    window.request_redraw();
                    elwt.set_control_flow(ControlFlow::WaitUntil(now + credits::STEP));
                }
                AppState::Jukebox(jukebox) => {
                    elwt.set_control_flow(match jukebox.tick(&mut global_audio) {
                        Some(wait) => {
                            scene_dirty = true;
                            window.request_redraw();
                            ControlFlow::WaitUntil(std::time::Instant::now() + wait)
                        }
                        None => ControlFlow::Wait,
                    });
                }
                AppState::Setup(setup) => {
                    let now = std::time::Instant::now();
                    if setup.has_left(now) {
                        app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                        scene_dirty = true;
                        window.request_redraw();
                        return;
                    }
                    elwt.set_control_flow(match setup.tick(now) {
                        Some(wait) => {
                            scene_dirty = true;
                            window.request_redraw();
                            ControlFlow::WaitUntil(now + wait)
                        }
                        None => ControlFlow::Wait,
                    });
                }
                AppState::Purchase(p) => {
                    let now = std::time::Instant::now();
                    if p.has_left(now) {
                        app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                        scene_dirty = true;
                        window.request_redraw();
                        return;
                    }
                    elwt.set_control_flow(match p.tick(now) {
                        Some(wait) => {
                            scene_dirty = true;
                            window.request_redraw();
                            ControlFlow::WaitUntil(now + wait)
                        }
                        None => ControlFlow::Wait,
                    });
                }
                AppState::Editor(editor) => {
                    let now = std::time::Instant::now();
                    if now.duration_since(last_edge_scroll) >= EDGE_SCROLL {
                        let size = window.inner_size();
                        let (ox, oy) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                        let step = |at: i32, first: i32, last: i32| i32::from(at > last) - i32::from(at < first);
                        if editor.scroll(step(ox, 1, 318), step(oy, 1, 198)) {
                            last_edge_scroll = now;
                            window.request_redraw();
                        }
                    }
                    elwt.set_control_flow(ControlFlow::WaitUntil(now + EDGE_SCROLL));
                }
                AppState::Placement(pl) => {
                    let now = std::time::Instant::now();
                    if now.duration_since(last_edge_scroll) >= EDGE_SCROLL {
                        let size = window.inner_size();
                        let (ox, oy) =
                            window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                        let step = |at: i32, first: i32, last: i32| i32::from(at > last) - i32::from(at < first);
                        let scrolled = pl.scroll(step(ox, 1, 318), step(oy, 2, 198));
                        if scrolled {
                            last_edge_scroll = now;
                            scene_dirty = true;
                            window.request_redraw();
                        }
                    }
                    // The frame around what is picked runs.
                    let colors_run = now.duration_since(last_pal_cycle) >= std::time::Duration::from_millis(125);
                    if colors_run {
                        last_pal_cycle = now;
                        renderer::STRAT_PAL_TICK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    if pl.tick(now) || colors_run {
                        scene_dirty = true;
                        window.request_redraw();
                    }
                    elwt.set_control_flow(ControlFlow::WaitUntil(
                        now + pl.wait(now),
                    ));
                }
                AppState::Playing(p) => {
                    if let Some(credits) = p.show_credits.as_ref().filter(|_| !p.in_battle) {
                        let now = std::time::Instant::now();
                        if credits.is_over(now) {
                            p.show_credits = None;
                        }
                        scene_dirty = true;
                        window.request_redraw();
                        // The other player does not wait for them.
                        if p.net_tx.is_none() {
                            elwt.set_control_flow(ControlFlow::WaitUntil(now + credits::STEP));
                            return;
                        }
                    }
                    if !p.in_battle && p.debug.is_none() {
                        let now = std::time::Instant::now();
                        if let Some(due) = p.play_show(now, &mut scene_dirty) {
                            let pal_interval = std::time::Duration::from_millis(125);
                            if now.duration_since(last_pal_cycle) >= pal_interval {
                                last_pal_cycle = now;
                                renderer::STRAT_PAL_TICK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                scene_dirty = true;
                            }
                            if scene_dirty {
                                window.request_redraw();
                            }
                            elwt.set_control_flow(ControlFlow::WaitUntil(due.min(last_pal_cycle + pal_interval)));
                            return;
                        }
                        let (went_on, next) = carry_on(p, &cfg, &mut global_audio);
                        if let Some(next) = next {
                            app_state = next;
                            scene_dirty = true;
                            window.request_redraw();
                            return;
                        }
                        if scene_dirty || went_on {
                            scene_dirty = true;
                            window.request_redraw();
                        }
                        if went_on {
                            elwt.set_control_flow(ControlFlow::Poll);
                            return;
                        }
                    }
                    let now = std::time::Instant::now();
                    if let Some(roster) = &mut p.roster {
                        let army = &p.session.board.players[roster.owner].units;
                        if roster.repeat(now, army) {
                            scene_dirty = true;
                            window.request_redraw();
                        }
                    }
                    if p.roster.as_ref().is_some_and(|roster| roster.is_gone(now)) {
                        p.roster = None;
                    }
                    if p.pressed.is_none() && p.tell_next() {
                        scene_dirty = true;
                        window.request_redraw();
                    }
                    if p.let_tool_out(now) {
                        scene_dirty = true;
                        window.request_redraw();
                    }
                    if p.pressed.is_some_and(|(_, at)| now >= at + Button::HELD) {
                        scene_dirty = true;
                        window.request_redraw();
                        match p.pressed.take().map(|(button, _)| button) {
                            Some(Button::Seen) => p.see_notice(),
                            Some(Button::LeaveSettings) => p.show_options = false,
                            // The page was left with a key meanwhile.
                            Some(Button::Setting(_)) if !p.show_options => {}
                            Some(Button::Setting(control @ (options::Control::Save | options::Control::Load))) => {
                                p.show_options = false;
                                let menu = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                                if let AppState::Playing(playing) = std::mem::replace(&mut app_state, menu) {
                                    let saves = control == options::Control::Save;
                                    let kind = if saves { Kind::SaveGame } else { Kind::LoadGame };
                                    app_state = AppState::LoadDialog {
                                        dlg: Box::new(Files::load(&cfg.game_dir, kind)),
                                        return_to: Some(playing),
                                    };
                                }
                                return;
                            }
                            Some(Button::Setting(control)) => {
                                p.change_setting(control, &mut cfg);
                                let _ = cfg.save_to_file(&launcher_cfg());
                            }
                            Some(Button::LeaveRoster) => p.roster.iter_mut().for_each(roster::Roster::close),
                            Some(button @ (Button::Yes | Button::No)) => {
                                let yes = matches!(button, Button::Yes);
                                if std::mem::take(&mut p.confirm_nova) {
                                    if yes {
                                        p.go_nova();
                                    }
                                } else if std::mem::take(&mut p.confirm_end) {
                                    if yes {
                                        advance_turn(p, &cfg);
                                    }
                                } else if std::mem::take(&mut p.confirm_leave) {
                                    if yes {
                                        global_audio = p.audio.take();
                                        app_state = AppState::OgMenu(Box::new(OgMainMenu::load(&cfg.game_dir)));
                                        return;
                                    }
                                } else if let Some(order) = p.confirm_order.take() {
                                    if yes {
                                        p.pick_order_target(order);
                                    } else {
                                        p.active_cursor = 0;
                                    }
                                }
                            }
                            None => {}
                        }
                    }
                    if p.tick_picker(now) {
                        scene_dirty = true;
                        window.request_redraw();
                    }
                    if p.age_message(std::time::Instant::now()) {
                        scene_dirty = true;
                        window.request_redraw();
                    }
                    if !p.in_battle {
                        // `viewport_edge_scroll` (`0x33AF4`) + `viewport_sync_and_redraw` (`0x33B60`).
                        let now = std::time::Instant::now();
                        if now.duration_since(last_edge_scroll) >= EDGE_SCROLL {
                            let size = window.inner_size();
                            let (ox, oy) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                            let mut vp = dl_sim::board_ext::BoardViewport::new(
                                p.session.board.width as i32,
                                p.session.board.height as i32,
                            );
                            vp.span = p.geo.tiles;
                            vp.cam_x = p.cam_x;
                            vp.cam_y = p.cam_y;
                            vp.prev_cam_x = p.cam_x;
                            vp.prev_cam_y = p.cam_y;
                            vp.is_2d_mode = p.overhead_view;
                            vp.edge_scroll(ox, oy);
                            if vp.sync_and_redraw() {
                                vp.set_dirty(true);
                                p.cam_x = vp.cam_x;
                                p.cam_y = vp.cam_y;
                                last_edge_scroll = now;
                                scene_dirty = vp.dirty;
                                window.request_redraw();
                            }
                        }
                        if let Some((fidx, opening, last_t)) = p.sface_anim {
                            if now.duration_since(last_t) >= std::time::Duration::from_millis(45) {
                                let count = p.atlas.as_ref().map(|a| a.sface_frames.len()).unwrap_or(0);
                                if opening {
                                    if fidx + 1 < count {
                                        p.sface_anim = Some((fidx + 1, true, now));
                                    } else {
                                        p.show_toolbar = true;
                                        p.sface_anim = None;
                                    }
                                } else if fidx > 0 {
                                    p.sface_anim = Some((fidx - 1, false, now));
                                } else {
                                    p.show_toolbar = false;
                                    p.sface_anim = None;
                                }
                                scene_dirty = true;
                                window.request_redraw();
                            }
                            elwt.set_control_flow(ControlFlow::WaitUntil(
                                now + std::time::Duration::from_millis(45),
                            ));
                        } else {
                            let pal_interval = std::time::Duration::from_millis(125);
                            if p.anim_enabled {
                                let elapsed = now.duration_since(last_pal_cycle);
                                if elapsed >= pal_interval {
                                    last_pal_cycle = now;
                                    crate::renderer::STRAT_PAL_TICK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    scene_dirty = true;
                                    window.request_redraw();
                                    elwt.set_control_flow(ControlFlow::WaitUntil(now + pal_interval));
                                } else {
                                    elwt.set_control_flow(ControlFlow::WaitUntil(last_pal_cycle + pal_interval));
                                }
                            } else {
                                // There may be a next song to start, or thunder.
                                elwt.set_control_flow(ControlFlow::WaitUntil(now + std::time::Duration::from_secs(1)));
                            }
                        }
                        if p.storm.flash.is_some_and(|start| start.elapsed().as_millis() < 900) {
                            elwt.set_control_flow(ControlFlow::WaitUntil(now + std::time::Duration::from_millis(10)));
                        }
                        if let Some(due) = p.button_due() {
                            elwt.set_control_flow(ControlFlow::WaitUntil(due));
                        }
                        // With the pointer at an edge, wake for the next step.
                        let size = window.inner_size();
                        let (ox, oy) = window_to_og_coords(cursor_pos.0, cursor_pos.1, size.width, size.height);
                        if !p.in_battle && (!(1..=318).contains(&ox) || !(2..=198).contains(&oy)) {
                            let due = Some(last_edge_scroll + EDGE_SCROLL).filter(|&due| due > now);
                            elwt.set_control_flow(ControlFlow::WaitUntil(due.unwrap_or(now + EDGE_SCROLL)));
                        }
                    }
                    if p.in_battle {
                        p.poll_battle_peer();
                        if let Some(next) = after_battle(p, &cfg, &mut global_audio, &mut debug_link) {
                            app_state = next;
                            scene_dirty = true;
                            window.request_redraw();
                            return;
                        }
                    }
                    if p.in_battle && !p.battle_paused && !p.peer_gone {
                        let now = std::time::Instant::now();
                        let late = now.duration_since(p.battle_last_tick);
                        if late >= BATTLE_FRAME {
                            // Kept to the beat, as the timer wakes late, unless a whole frame was lost.
                            p.battle_last_tick =
                                if late < 2 * BATTLE_FRAME { p.battle_last_tick + BATTLE_FRAME } else { now };

                            // Continuous 8-way key-state polling (`kbd_read_direction` `0x3EDD8`).
                            // Player 1's keys, and player 2's when both sit at this machine.
                            let two_here = p.two_at_this_machine();
                            let input = [0, 1].map(|player| {
                                // Keys come before the pad; with one person here, either pad will do.
                                let mut ways = vec![cfg.keys.direction(player, &held_keys)];
                                if focused {
                                    ways.push(pads.direction(player));
                                    if player == 0 && !two_here {
                                        ways.push(pads.direction(1));
                                    }
                                }
                                let (ix, iy) = ways.into_iter().find(|&way| way != (0, 0)).unwrap_or((0, 0));
                                let [first, second, third, fourth] = keys::buttons(p.battle_presses[player]);
                                battle_input(ix, iy, first, second, third, fourth)
                            });

                            if p.rollback.is_some() {
                                p.tick_network_battle(input[0]);
                            } else {
                                p.battle_presses = Default::default();
                                let hotseat = p.player_human[0] && p.player_human[1];
                                let computer = p.battle_computer;
                                let inputs = if hotseat {
                                    input.map(Some)
                                } else {
                                    // The keyboard drives whichever side the computer does not.
                                    computer.map(|is_computer| (!is_computer).then_some(input[0]))
                                };
                                // The defender goes first, whoever drives it.
                                p.battle.begin_tick(&p.walk, [None, None]);
                                for side in [1, 0] {
                                    if p.battle.is_over() {
                                        break;
                                    }
                                    if let Some(input) = inputs[side] {
                                        p.battle.drive(&p.walk, side, input);
                                    } else if computer[side] {
                                        p.act_computer_fighter(side);
                                    }
                                }
                                p.battle.end_tick(&p.walk);
                            }

                            p.play_battle_cues();
                            p.battle_camera.update([&p.battle.c0, &p.battle.c1]);
                            if let Some(next) = after_battle(p, &cfg, &mut global_audio, &mut debug_link) {
                                app_state = next;
                            }
                            // Without this the window is given the last picture again.
                            scene_dirty = true;
                            window.request_redraw();
                        }
                        let next_frame = match &app_state {
                            AppState::Playing(p) => p.battle_last_tick + BATTLE_FRAME,
                            _ => now,
                        };
                        elwt.set_control_flow(ControlFlow::WaitUntil(next_frame));
                    } else if p.in_battle && p.battle_paused {
                        // Nothing else wakes a paused fight to read the pads.
                        elwt.set_control_flow(ControlFlow::WaitUntil(
                            std::time::Instant::now() + std::time::Duration::from_millis(30),
                        ));
                    } else if p.net_tx.is_some() && !p.peer_gone {
                        if p.hear_peer() {
                            scene_dirty = true;
                            window.request_redraw();
                        }
                        elwt.set_control_flow(ControlFlow::WaitUntil(
                            std::time::Instant::now() + std::time::Duration::from_millis(16),
                        ));
                    }
                    // NOTE: Do NOT add an `else { elwt.set_control_flow(ControlFlow::Wait); }` here!
                    // That previously overwrote the strategic board's `WaitUntil` animation timer
                    // set above, stalling all animation until mouse movement woke the event loop.
                }
                _ => {
                    elwt.set_control_flow(ControlFlow::Wait);
                }
            }
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first saved game, with the second player about to play. No sound.
    fn playing() -> (LauncherConfig, PlayingState) {
        let args = ["dl-app", "--game-dir", concat!(env!("CARGO_MANIFEST_DIR"), "/../../../game")].map(String::from);
        // Loading writes the settings back.
        let settings = std::env::temp_dir().join(format!("dl-app-{:?}.cfg", std::thread::current().id()));
        let mut cfg = LauncherConfig::load(&args, &settings).unwrap();
        let _ = std::fs::remove_file(settings);
        cfg.no_music = true;
        let bytes = std::fs::read(cfg.game_dir.join("SLOT0.QGM")).unwrap();
        let mut session = GameSession::from_saved_game(&SavedGame::parse(&bytes).unwrap()).unwrap();
        session.board.active_player = 1;
        let mut p = PlayingState::from_session(&cfg, session, [true, false], None, false, None).unwrap();
        p.audio = None;
        (cfg, p)
    }

    /// Two machines on the debug screen, over a real socket, with keys pressed at random and
    /// the other's arriving late.
    #[test]
    fn two_machines_see_the_same_debug_fight() {
        let (mut cfg, _) = playing();
        let mut seed = 12345u32;
        let mut dice = move |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) % n
        };
        let mut hurt = 0;
        for character in 0..15u8 {
            (cfg.new_balance, cfg.drawn_hitboxes) = (character % 2 == 0, character % 3 == 0);
            let mut host = DebugFight::default();
            (host.sides[0].character, host.sides[1].character) = (character, (character + 7) % 15);
            // Long-lived, so that the fight goes on.
            let mut wire = host.to_wire();
            (wire[4], wire[4 + 8 + 7]) = (character, (character + 7) % 15);
            (wire[5], wire[4 + 41 + 1]) = (255, 255);
            assert!(host.take_wire(&wire));
            let mut joiner = DebugFight::default();
            assert!(joiner.take_wire(&host.to_wire()));

            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let calling = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let called = listener.accept().unwrap().0;
            let mut both: Vec<PlayingState> = [(called, host), (calling, joiner)]
                .into_iter()
                .enumerate()
                .map(|(player, (stream, setup))| {
                    let net = dl_net::transport::TcpTransport::from_stream(stream).unwrap();
                    let (drawn_hitboxes, new_balance) = (cfg.drawn_hitboxes, cfg.new_balance);
                    let peer = Peer { net, player, drawn_hitboxes, new_balance };
                    PlayingState::debug_fight(&cfg, &setup, None, Some((peer, 1))).unwrap()
                })
                .collect();

            let mut held = [0u8; 2];
            for tick in 0..600 {
                for side in 0..2 {
                    if dice(6) == 0 {
                        let buttons = dice(16);
                        let [a, b, c, d] = [1, 2, 4, 8].map(|bit| buttons & bit != 0 && dice(3) == 0);
                        held[side] = battle_input(dice(3) as i32 - 1, dice(3) as i32 - 1, a, b, c, d);
                    }
                    both[side].tick_network_battle(held[side]);
                    if (tick + side) % 3 == 0 {
                        both[side].poll_battle_peer();
                    }
                }
                // A thread of its own takes in what the other side sends.
                std::thread::sleep(std::time::Duration::from_micros(100));
            }
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(2));
                both.iter_mut().for_each(PlayingState::poll_battle_peer);
            }
            let [a, b] = [0, 1].map(|side| both[side].rollback.as_ref().unwrap().confirmed());
            assert!(a.tick > 100, "character {character} got only to tick {}", a.tick);
            hurt += usize::from(a.c0.hp < a.c0.max_hp || a.c1.hp < a.c1.max_hp);
            if a.is_over() || b.is_over() {
                let outcome = |s: &BattleState| resolve_combat_outcome(&s.c0, &s.c1);
                assert_eq!(outcome(a), outcome(b), "character {character}");
            } else {
                assert_eq!((a.tick, &a.c0, &a.c1), (b.tick, &b.c0, &b.c1), "character {character}");
            }
        }
        assert!(hurt > 5, "only {hurt} fights drew blood");
    }

    #[test]
    fn a_death_returns_both_debug_screens_with_the_connection() {
        let (cfg, _) = playing();
        // Two Fire Elementals with next to no life, who cannot but hurt each other.
        let mut setup = DebugFight::default();
        let mut wire = setup.to_wire();
        for side in [4, 4 + 41] {
            (wire[side], wire[side + 1]) = (10, 1);
        }
        assert!(setup.take_wire(&wire));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let calling = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let called = listener.accept().unwrap().0;
        let mut both: Vec<PlayingState> = [called, calling]
            .into_iter()
            .enumerate()
            .map(|(player, stream)| {
                let net = dl_net::transport::TcpTransport::from_stream(stream).unwrap();
                let peer = Peer { net, player, drawn_hitboxes: false, new_balance: false };
                PlayingState::debug_fight(&cfg, &setup, None, Some((peer, 1))).unwrap()
            })
            .collect();

        let over = |p: &PlayingState| p.rollback.as_ref().is_some_and(|r| r.confirmed().is_over());
        for tick in 0..4000 {
            // They walk at each other, pressing everything now and then.
            for side in [0, 1] {
                let battle = &both[side].battle;
                let (me, foe) = if side == 0 { (&battle.c0, &battle.c1) } else { (&battle.c1, &battle.c0) };
                // Round a tree, now and then.
                let aside = if tick / 60 % 3 == 2 { side as i32 * 2 - 1 } else { 0 };
                let (x, y) = ((foe.x - me.x).signum() + aside, (foe.y - me.y).signum() - aside);
                let input = battle_input(x.signum(), y.signum(), tick % 12 < 3, tick % 40 < 3, false, false);
                both[side].tick_network_battle(input);
                both[side].poll_battle_peer();
            }
            if both.iter().all(over) {
                break;
            }
            // A thread of its own takes in what the other side sends.
            std::thread::sleep(std::time::Duration::from_micros(100));
        }
        assert!(both.iter().all(over), "nobody died");
        for (side, p) in both.iter_mut().enumerate() {
            let (mut audio, mut link) = (None, DebugLink::default());
            // The result stays up a while first.
            assert!(after_battle(p, &cfg, &mut audio, &mut link).is_none());
            p.debug_over = Some(std::time::Instant::now() - std::time::Duration::from_secs(3));
            let Some(AppState::DebugFight { setup, .. }) = after_battle(p, &cfg, &mut audio, &mut link) else {
                panic!("side {side} did not go back");
            };
            assert!(p.net_tx.is_none() && setup.link_status.starts_with("CONNECTED"), "{}", setup.link_status);
        }
    }

    #[test]
    fn a_figure_does_not_hide_the_ground_one_is_aiming_at() {
        let (figure, ground) = (Some((5, 6)), Some((5, 5)));
        assert_eq!(clicked_tile(figure, ground, &[]), (5, 6));
        assert_eq!(clicked_tile(figure, ground, &[(5, 5)]), (5, 5));
        // A figure that can itself be reached, as an enemy to attack, keeps the click.
        assert_eq!(clicked_tile(figure, ground, &[(5, 5), (5, 6)]), (5, 6));
        assert_eq!(clicked_tile(None, ground, &[]), (5, 5));
        assert_eq!(clicked_tile(None, None, &[]), (-1, -1));
    }

    #[test]
    fn it_thunders_more_often_near_an_orb_and_lights_up_eleven_times() {
        for dice in [0, 1, 39_999, 40_000, u32::MAX] {
            assert!((10_000..=50_000).contains(&Storm::wait(0, dice)));
            assert!((40_000..=90_000).contains(&Storm::wait(1, dice)));
            assert!((80_000..=120_000).contains(&Storm::wait(2, dice)));
        }
        let mut storm = Storm::new();
        let start = std::time::Instant::now();
        assert!(!storm.is_lit(start));
        storm.flash = Some(start);
        let lit = |ms| storm.is_lit(start + std::time::Duration::from_millis(ms));
        assert_eq!((1..1000).filter(|&ms| lit(ms) && !lit(ms - 1)).count(), 11);
    }

    #[test]
    fn the_computers_turn_is_shown_before_anything_comes_of_it() {
        for animated in [true, false] {
            let (cfg, mut p) = playing();
            p.anim_enabled = animated;
            let mut now = std::time::Instant::now();
            let mut shown = 0;
            let mut steps = 0;
            while (p.active_player == 1 || p.unsettled()) && !p.in_battle {
                steps += 1;
                assert!(steps < 100_000, "it never ends");
                let mut changed = false;
                if p.play_show(now, &mut changed).is_some() {
                    shown += 1;
                    assert_eq!(p.shot().unwrap().viewer, 0);
                    now += std::time::Duration::from_secs(10);
                    // Halfway, somebody loses patience.
                    if shown == 100 {
                        p.show.iter_mut().for_each(Show::skip);
                    }
                    continue;
                }
                assert!(p.show.is_none());
                let (went_on, over) = carry_on(&mut p, &cfg, &mut None);
                assert!(over.is_none());
                assert!(went_on || p.active_player == 0);
            }
            assert_eq!(shown > 0, animated);
            assert!(!p.unsettled() && p.shot().is_none());
        }
    }

    #[test]
    fn a_fight_waits_for_the_attacker_to_arrive() {
        let (cfg, mut p) = playing();
        p.player_human = [true, true];
        p.session.events = Some(Vec::new());
        let ids = [0, 1].map(|player: usize| {
            let slot = p.session.board.players[player].units.iter().position(|u| u.hp() > 0).unwrap();
            (player * 100 + slot + 1) as u16
        });
        let (x, y) = unit_by_id(&p.session.board, ids[0]).map(|u| (u.x(), u.y())).unwrap();
        p.next_fight = Some((ids[1], ids[0], x, y));
        assert!(p.unsettled() && !p.in_battle);
        let (went_on, over) = carry_on(&mut p, &cfg, &mut None);
        assert!(went_on && over.is_none() && p.in_battle && !p.unsettled());
    }

    /// The first player's Orc on open ground, and whoever else, with their turn begun.
    fn field(others: &[(usize, u8, (i16, i16))]) -> PlayingState {
        let (_, mut p) = playing();
        let board = &mut p.session.board;
        board.terrain.fill(4);
        board.traps.fill(0);
        board.occupancy.fill(0);
        for player in &mut board.players {
            player.units.iter_mut().for_each(|unit| unit.raw.fill(0));
        }
        let mut count = [0; 2];
        for &(player, kind, (x, y)) in [(0, 3, (10, 10))].iter().chain(others) {
            let mut unit = dl_sim::placement::new_unit(kind, kind).unwrap();
            (unit.set_x(x), unit.set_y(y));
            board.players[player].units[count[player]] = unit;
            count[player] += 1;
            board.occupancy[x as usize * 100 + y as usize] = (player * 100 + count[player]) as u16;
        }
        board.orb_alive = [2, 101];
        p.active_player = 0;
        p.session.orders.orders.clear();
        p.session.begin_player_turn(0);
        p.selected_slot = Some(0);
        p
    }

    fn whereabouts(p: &PlayingState) -> (i16, i16) {
        dl_sim::movement::position(&p.session.board, 1).unwrap()
    }

    #[test]
    fn each_order_button_gives_the_order_it_shows() {
        // An order's number is its button's, and the cursor picked up there is that less 9.
        for button in 13..=16u8 {
            assert_eq!(order_of_cursor(button - 9).map(|order| order as u8), Some(button));
        }
    }

    #[test]
    fn buttons_go_in_until_what_they_opened_is_gone() {
        let mut p = field(&[(0, 8, (20, 10)), (1, 3, (35, 35))]);
        let now = std::time::Instant::now();
        let later = now + Button::HELD;
        (p.tool_in, p.confirm_leave) = (Some((0, now)), true);
        assert!(!p.let_tool_out(later) && p.tool_looks_pressed(0) && !p.tool_looks_pressed(1));
        p.confirm_leave = false;
        assert!(!p.let_tool_out(now) && p.button_due() == Some(later));
        assert!(p.let_tool_out(later) && !p.tool_looks_pressed(0));

        let (mut cfg, _) = playing();
        font::init_og_font(&cfg.game_dir);
        let grid = p.show_grid;
        p.change_setting(options::Control::Grid, &mut cfg);
        assert_eq!([p.show_grid, cfg.options.grid], [!grid; 2]);
        let page = |pressed| {
            let mut fb = Framebuffer::new(ViewMode::Battle);
            let gif = std::fs::read(cfg.game_dir.join("OPTIONS.GIF")).unwrap();
            shop::copy(&mut fb, &dl_assets::gif::GifImage::parse(&gif).unwrap(), [0, 0, 320, 200], (0, 0), true);
            options::draw(&mut fb, &cfg.options, 100, pressed);
            fb
        };
        let (out, inside) = (page(None), page(Some(options::Control::Grid)));
        // Only that button looks different.
        let changed: Vec<_> = (0..64_000).filter(|&i| out.pixels[i] != inside.pixels[i]).collect();
        assert!(!changed.is_empty());
        assert!(changed.iter().all(|i| (26..131).contains(&(i % 320)) && (125..147).contains(&(i / 320))));
        if let Ok(to) = std::env::var("SHOW_DIR") {
            let mut ppm = b"P6 320 200 255\n".to_vec();
            ppm.extend(inside.pixels.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
            std::fs::write(Path::new(&to).join("settings-in.ppm"), ppm).unwrap();
        }
    }

    #[test]
    fn the_overhead_view_gives_the_camera_back() {
        let mut p = field(&[(0, 8, (20, 10)), (1, 3, (35, 35))]);
        let low = (0, p.session.board.height as i32 - 7);
        (p.cam_x, p.cam_y) = low;
        p.set_overhead(true);
        assert_ne!((p.cam_x, p.cam_y), low);
        p.set_overhead(false);
        assert_eq!((p.cam_x, p.cam_y), low);
        // Unless it was moved while overhead.
        p.set_overhead(true);
        p.cam_y -= 1;
        let moved = (p.cam_x, p.cam_y);
        p.set_overhead(false);
        assert_eq!((p.cam_x, p.cam_y), moved);
    }

    #[test]
    fn orders_are_given_by_picking_a_target() {
        let mut p = field(&[(0, 8, (20, 10)), (1, 3, (35, 35))]);
        p.issue_order_for_selected(OrderType::MoveToTile);
        assert_eq!(whereabouts(&p), (10, 10));
        // Not onto one's own.
        p.order_target_picked(OrderType::MoveToTile, (20, 10));
        assert_eq!(p.status_msg, "MUST GO TO AN UNOCCUPIED AREA!");
        assert!(p.to_tell.is_empty());
        p.selected_slot = Some(0);
        p.issue_order_for_selected(OrderType::MoveToTile);
        p.order_target_picked(OrderType::MoveToTile, (10, 25));
        assert!(whereabouts(&p).1 > 10 && p.pending_order.is_none());
        // Asked first, it is told to go elsewhere, and gets there turn by turn.
        p.selected_slot = Some(0);
        p.issue_order_for_selected(OrderType::ChaseTemplar);
        assert!(p.confirm_order.is_some() && p.pending_order.is_none());
        p.pick_order_target(OrderType::ChaseTemplar);
        assert_eq!(p.reachable, [(20, 10)]);
        p.order_target_picked(OrderType::ChaseTemplar, (20, 10));
        for _ in 0..12 {
            p.session.begin_player_turn(0);
        }
        let (x, y) = whereabouts(&p);
        assert!((x - 20).abs() <= 1 && (y - 10).abs() <= 1, "{x} {y}");
        // Its Templar dies.
        remove_unit(&mut p.session.board, 2);
        p.session.begin_player_turn(0);
        p.announce_turn();
        assert_eq!(p.to_tell.back().unwrap(), "YOUR TEMPLAR HAS DIED. ORDER IS CANCELLED.");
    }

    #[test]
    fn a_message_outlasts_the_box_over_it() {
        let mut p = field(&[(1, 3, (35, 35))]);
        let (now, second) = (std::time::Instant::now(), std::time::Duration::from_secs(1));
        (p.status_msg, p.notice) = (ENEMY_SEEN.to_string(), Some("A BOX".to_string()));
        assert!(p.age_message(now) && !p.age_message(now + second * 10));
        p.see_notice();
        assert!(!p.age_message(now + second * 13) && p.status_msg == ENEMY_SEEN);
        assert!(p.age_message(now + second * 14) && p.status_msg.is_empty());
    }

    /// Does what the window's loop does for a network game, until `done`.
    fn play_until(p: &mut PlayingState, cfg: &LauncherConfig, done: impl Fn(&PlayingState) -> bool) {
        let since = std::time::Instant::now();
        while !done(p) {
            if p.turn_box {
                p.see_notice();
            }
            let (a, b) = (p.battle.c0.clone(), p.battle.c1.clone());
            assert!(
                since.elapsed().as_secs() < 10,
                "{} fight {} on {} tick {}: {:?} {:?}, turn of {}",
                p.status_msg,
                p.battle_seq,
                p.in_battle,
                p.battle.tick,
                (a.x, a.y, a.hp),
                (b.x, b.y, b.hp),
                p.active_player,
            );
            if p.in_battle {
                p.poll_battle_peer();
                assert!(after_battle(p, cfg, &mut None, &mut DebugLink::default()).is_none());
                if p.in_battle {
                    // Both make for the other, and strike now and then.
                    let side = p.rollback.as_ref().unwrap().local_side();
                    let (me, foe) = if side == 0 { (a, b) } else { (b, a) };
                    let strike = p.battle.tick % 12 == 0;
                    let way = |from: i32, to: i32| if (to - from).abs() < 6 { 0 } else { (to - from).signum() };
                    let input = battle_input(way(me.x, foe.x), way(me.y, foe.y), strike, false, false, false);
                    p.tick_network_battle(input);
                }
            } else if p.play_show(std::time::Instant::now(), &mut false).is_none() && !carry_on(p, cfg, &mut None).0 {
                p.hear_peer();
            }
            std::thread::sleep(std::time::Duration::from_micros(300));
        }
    }

    /// The game that two machines have come together for.
    fn met(mut lobby: Lobby, cfg: &LauncherConfig) -> PlayingState {
        let since = std::time::Instant::now();
        loop {
            if let Some(Arrived::Play { peer, session, player_human, begun }) = lobby.poll(cfg).unwrap() {
                return PlayingState::from_session(cfg, *session, player_human, None, begun, Some(peer)).unwrap();
            }
            assert!(since.elapsed().as_secs() < 20, "nobody came");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn two_games_play_each_other() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let address = format!("127.0.0.1:{port}");
        let state = |p: &PlayingState| p.session.to_saved_game(p.active_player, p.player_human).to_bytes();
        let over = |p: &PlayingState| p.battle_seq == 1 && !p.in_battle;

        let host_at = address.clone();
        let host = std::thread::spawn(move || {
            let (cfg, _) = playing();
            // An Orc, its Templar, and a Phantom that it does not see, on a square whose arena has
            // nothing between the two.
            let mut session = field(&[(0, 8, (20, 10)), (1, 5, (10, 9)), (1, 3, (35, 35))]).session;
            (session.board.orb_alive, session.board.active_player) = ([2, 102], 0);
            let offer = lobby::Offer::Saved(Box::new(session), [true, true]);
            let cfg = LauncherConfig { net_mode: NetMode::Host(host_at), ..cfg };
            let mut p = met(Lobby::host(&cfg, offer).unwrap(), &cfg);
            (p.audio, p.anim_enabled) = (None, false);
            assert_eq!((p.local_player, p.is_my_turn()), (Some(0), true));
            p.selected_slot = Some(0);
            p.issue_order_for_selected(OrderType::MoveToTile);
            p.order_target_picked(OrderType::MoveToTile, (10, 5));
            assert_eq!(p.next_fight, Some((1, 101, 10, 9)));
            play_until(&mut p, &cfg, over);
            hand_over(&mut p);
            let after_fight = state(&p);
            // The other's turn, and mine again.
            play_until(&mut p, &cfg, |p| p.is_my_turn());
            (after_fight, state(&p))
        });

        let (mut cfg, _) = playing();
        // It needs no game of its own.
        cfg.save_name = "NONE.QGM".to_string();
        cfg.net_mode = NetMode::Join(address);
        let mut p = met(Lobby::join(&cfg).unwrap(), &cfg);
        (p.audio, p.anim_enabled) = (None, false);
        assert_eq!((p.local_player, p.is_my_turn()), (Some(1), false));
        play_until(&mut p, &cfg, |p| p.battle_seq == 1 && p.is_my_turn());
        let after_fight = state(&p);
        hand_over(&mut p);
        let next_turn = state(&p);
        // The other game ends, and this one hears of it.
        play_until(&mut p, &cfg, |p| p.peer_gone);
        let (hosts_fight, hosts_turn) = host.join().unwrap();
        assert!(hosts_fight == after_fight, "the fight ended differently");
        assert!(hosts_turn == next_turn, "the next turn began differently");
        // One of the two fighters is dead.
        let fallen = [(0, 0), (1, 0)].map(|(player, slot)| p.session.board.players[player].units[slot].is_empty());
        assert_ne!(fallen[0], fallen[1]);
    }

    #[test]
    fn nothing_is_shown_before_the_next_player_is_there() {
        let mut p = field(&[(0, 8, (20, 10)), (1, 3, (35, 35))]);
        p.player_human = [true, true];
        p.issue_order_for_selected(OrderType::ChaseTemplar);
        p.order_target_picked(OrderType::ChaseTemplar, (20, 10));
        remove_unit(&mut p.session.board, 2);
        p.to_tell.clear();
        p.session.board.players[0].units[0].set_revitalization(-5);
        p.session.board.orb_alive[0] = 1;
        p.session.begin_player_turn(0);
        p.announce_turn();
        assert_eq!(p.notice.as_deref(), Some("PLAYER 1 ..."));
        let (cfg, _) = playing();
        p.next_fight = Some((1, 102, 35, 35));
        assert!(!p.unsettled() && !carry_on(&mut p, &cfg, &mut None).0 && !p.tell_next());
        p.see_notice();
        assert!(p.unsettled() && !p.tell_next());
        // Then it is told one by one, and of the Orb Holder only once.
        p.next_fight = None;
        while p.play_show(std::time::Instant::now(), &mut false).is_some() {
            p.show.iter_mut().for_each(Show::skip);
        }
        let mut told = Vec::new();
        while p.tell_next() {
            told.extend(p.notice.take());
        }
        p.session.notices = vec!["ORDER COMPLETED!", "SANITY IS REGAINED!", "ORDER COMPLETED!"];
        p.announce_turn();
        assert_eq!(p.status_msg, "ORDER COMPLETED! SANITY IS REGAINED!");
        assert_eq!(told[0], "YOUR TEMPLAR HAS DIED. ORDER IS CANCELLED.");
        assert!(told[1].starts_with("YOUR ORBKEEPER'S") && told.len() == 2);
        p.announce_turn();
        assert!(p.to_tell.is_empty());
        // Against a computer there is nobody to hide from.
        p.see_notice();
        p.player_human = [true, false];
        p.announce_turn();
        assert!(p.notice.is_none() && !p.turn_box);
    }

    /// Two at one machine do not get each other's view (`0x36360`).
    #[test]
    fn each_player_gets_their_own_view_back() {
        let mut p = field(&[(0, 8, (20, 10)), (1, 3, (35, 35))]);
        p.player_human = [true, true];
        p.session.board.orb_alive = [1, 101];
        (p.cam_x, p.cam_y) = (5, 6);
        hand_over(&mut p);
        assert_eq!((p.cam_x, p.cam_y), home_view(&p.session.board, 1, p.geo.tiles));
        assert_ne!((p.cam_x, p.cam_y), (5, 6));
        (p.cam_x, p.cam_y) = (30, 31);
        hand_over(&mut p);
        assert_eq!((p.cam_x, p.cam_y), (5, 6));
        hand_over(&mut p);
        assert_eq!((p.cam_x, p.cam_y), (30, 31));
    }

    #[test]
    fn an_order_can_lead_into_a_fight() {
        // Nobody sees a Phantom without a Seer.
        for order in [OrderType::EscortUnit, OrderType::MoveToTile] {
            let mut p = field(&[(0, 8, (20, 10)), (1, 5, (11, 10))]);
            p.issue_order_for_selected(order);
            p.order_target_picked(order, if order == OrderType::MoveToTile { (15, 10) } else { (20, 10) });
            assert_eq!(p.next_fight, Some((1, 101, 11, 10)));
            assert_eq!(whereabouts(&p), (10, 10));
        }
    }

    #[test]
    fn a_creature_is_called_to_a_tile_picked_first() {
        let mut p = field(&[(0, 8, (20, 10)), (0, 2, (15, 15)), (1, 3, (35, 35))]);
        p.selected_slot = Some(2);
        let life = p.session.board.players[0].units[2].hp();
        p.cast_selected_special();
        assert!(p.pending_special.is_some() && p.spell_picker.is_none());
        assert!(p.reachable.contains(&(15, 16)));
        p.open_picker(2, Some((15, 16)));
        let mut now = std::time::Instant::now() + std::time::Duration::from_secs(1);
        // The first on offer, a Phantom, for 12.
        p.spell_picker.as_mut().unwrap().picker.press(PickerButton::Take, now);
        for _ in 0..2 {
            now += std::time::Duration::from_secs(1);
            assert!(p.tick_picker(now));
        }
        assert!(p.spell_picker.is_none());
        let board = &p.session.board;
        assert_eq!(board.players[0].units[2].hp(), life - 12);
        assert_eq!(board.occupancy_at(15, 16), Some(4));
        assert_eq!(board.players[0].units[3].char_type(), 5);
        // Nobody but a Water Elemental comes out on water, and nothing is paid.
        p.session.board.terrain[15 * 100 + 14] = (0..=255).find(|&t| dl_sim::movement::terrain_class(t) == 3).unwrap();
        p.open_picker(2, Some((15, 14)));
        let open = p.spell_picker.take().unwrap();
        p.call_creature(&open, picker::Taken { who: 5, cost: 12 });
        assert!(p.notice.take().is_some_and(|text| text.starts_with("ONLY WATER")));
        assert_eq!(p.session.board.players[0].units[2].hp(), life - 12);
    }

    #[test]
    fn a_computer_can_call_a_creature_into_a_trap() {
        let mut p = field(&[(0, 8, (30, 30)), (1, 2, (10, 14)), (1, 8, (35, 35))]);
        p.session.board.orb_alive = [2, 102];
        let around: Vec<usize> = (9..=11).flat_map(|x| (13..=15).map(move |y| x * 100 + y)).collect();
        around.iter().filter(|&&tile| tile != 1014).for_each(|&tile| p.session.board.traps[tile] = 17);
        p.session.begin_player_turn(1);
        p.session.run_computer_moves(1);
        let events = p.session.events.as_ref().unwrap();
        let called = events.iter().position(|event| matches!(event.what, session::Happening::Action(GameAction::Summon { .. })));
        let called = called.expect("a creature is called");
        let session::Happening::Action(GameAction::Summon { x, y, .. }) = events[called].what else { unreachable!() };
        assert!(matches!(events[called + 1].what, session::Happening::Trap { slot: 2, .. }));
        // The Void takes it, the caster has paid, and the trap is known from then on.
        let after = &events[called + 1].after;
        assert!(after.players[1].units[2].is_empty() && after.players[1].units[0].hp() <= 30 - 10);
        assert_ne!(p.session.board.traps[usize::from(x) * 100 + usize::from(y)] & 0x40, 0);
    }

    #[test]
    fn a_fire_elemental_asks_before_it_bursts() {
        let mut p = field(&[(0, 10, (15, 15)), (0, 8, (20, 10)), (1, 3, (35, 35))]);
        p.session.board.orb_alive = [3, 101];
        p.selected_slot = Some(1);
        p.cast_selected_special();
        assert!(p.confirm_nova);
        assert!(!p.session.board.players[0].units[1].is_empty());
        p.go_nova();
        assert!(p.session.board.players[0].units[1].is_empty());
    }

    #[test]
    fn why_a_power_cannot_be_used() {
        let mut p = field(&[(0, 13, (15, 15)), (0, 8, (20, 10)), (1, 3, (35, 35))]);
        p.selected_slot = Some(1);
        p.session.board.players[0].units[1].set_moved(true);
        p.cast_selected_special();
        assert_eq!(p.notice.take().as_deref(), Some("YOU HAVE ALREADY MOVED THIS CHARACTER."));
        p.session.board.players[0].units[1].set_moved(false);
        p.cast_selected_special();
        assert!(p.notice.is_none() && p.pending_special.take().is_some());
        p.session.board.players[0].units[1].set_hp(11);
        p.cast_selected_special();
        assert_eq!(p.notice.as_deref(), Some("YOU DO NOT HAVE ENOUGH LIFEFORCE TO PERFORM A SPECIAL."));
    }
}
