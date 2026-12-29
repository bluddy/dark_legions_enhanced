//! What the character handlers of battle share: per-fighter state, stamina, death, the hit
//! tests of the battle loop (`combat_loop` `0x209AC`) and the computer's steering.

use crate::battle::move_fighter;
use crate::berserker::{self, BERSERKER};
use crate::combat::{rotate_point_deg, ArenaWalkability, Combatant};
use crate::art::HitArt;
use crate::demon::{self, DEMON};
use crate::fire::{self, FIRE};
use crate::splash::{self, Splash};
use crate::hit_tables::{BODY_BOXES, SPRITE_CENTERS};
use crate::conjurer::{self, CONJURER};
use crate::illusionist::{self, ILLUSIONIST};
use crate::orc::{self, ORC};
use crate::phantom::{self, PHANTOM};
use crate::seer::{self, SEER};
use crate::templar::{self, TEMPLAR};
use crate::thief::{self, THIEF};
use crate::tune;
use crate::troll::{self, TROLL};
use crate::vampire::{self, VAMPIRE};
use crate::water::{self, WATER};
use crate::wizard::{self, Shot, WIZARD};
use crate::wraith::{self, WRAITH};

/// Sounds a fighter makes this frame, as bits of [`Action::cues`].
pub mod cue {
    pub const CAST_BOLT: u32 = 1;
    pub const CAST_FREEZE: u32 = 2;
    pub const BURST_BOLT: u32 = 4;
    pub const BURST_FREEZE: u32 = 8;
    /// A blow connects.
    pub const STRIKE: u32 = 16;
    pub const HURT: u32 = 32;
    pub const DEATH: u32 = 64;
    /// The Illusionist fades out or in.
    pub const WARP: u32 = 512;
    pub const CHARGE: u32 = 128;
    /// A weapon cuts the air.
    pub const SWISH: u32 = 256;
    /// The Troll brings its club down two-handed.
    pub const SLAM: u32 = 1024;
    /// The Seer's spell takes hold.
    pub const SPELL: u32 = 2048;
    /// A blow is turned aside.
    pub const PARRY: u32 = 4096;
    /// The Water Elemental's wave breaks on its victim.
    pub const CRASH: u32 = 8192;
    /// The Fire Elemental flares up.
    pub const NOVA: u32 = 16384;
    /// The Thief's somersault ends in its victim.
    pub const STAB: u32 = 32768;
    /// The Vampire beats its wings.
    pub const FLAP: u32 = 65536;
    /// Its tongue goes back in.
    pub const RETRACT: u32 = 131072;
    /// The Wraith takes in life.
    pub const DRINK: u32 = 262144;
}

/// Frame each character type is stuck in while frozen (`0x9B1CE`).
const FROZEN_FRAMES: [u8; 15] = [63, 35, 70, 67, 80, 78, 77, 77, 79, 58, 76, 87, 44, 91, 1];
/// Character types whose attacks the computer backs away from (`0x9998E`).
const THREATS: [bool; 15] = [
    true, true, false, true, false, false, false, false, false, true, true, true, true, false, false,
];
/// How near (on each axis) the computer counts as being on top of its opponent (`0x99970`).
const CLOSE: [i32; 15] = [0, 0, 70, 45, 45, 45, 70, 45, 70, 0, 50, 0, 55, 50, 50];

pub fn frozen_frame(char_type: u16) -> u8 {
    FROZEN_FRAMES[(char_type as usize).min(14)]
}

/// Frames a dying fighter takes to fall (`0x99E0F`, `0x99FDB`, `0x99D3D`).
fn death_length(char_type: u16) -> u8 {
    match char_type {
        ORC => orc::DEATH_LENGTH,
        ILLUSIONIST => illusionist::DEATH_LENGTH,
        CONJURER => conjurer::DEATH_LENGTH,
        BERSERKER => berserker::DEATH_LENGTH,
        PHANTOM => phantom::DEATH_LENGTH,
        TROLL => troll::DEATH_LENGTH,
        SEER => seer::DEATH_LENGTH,
        TEMPLAR => templar::DEATH_LENGTH,
        WATER => water::DEATH_LENGTH,
        FIRE => fire::DEATH_LENGTH,
        THIEF => thief::DEATH_LENGTH,
        VAMPIRE => vampire::DEATH_LENGTH,
        WRAITH => wraith::DEATH_LENGTH,
        DEMON => demon::DEATH_LENGTH,
        _ => wizard::DEATH_LENGTH,
    }
}

/// Whether this fighter is dead and done falling.
pub fn finished(c: &Combatant) -> bool {
    c.hp <= 0 && c.act.dying > death_length(c.char_type)
}

/// What a fighter is in the middle of doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Action {
    /// Whether the last frame was spent walking, for turning without a new start (DD-7).
    pub striding: bool,
    /// With the new balance on, frames until the Vampire's next beam (DD-7).
    pub reload: u8,
    /// Sprite sheet frame, `1`-based; `0` before the handler has run.
    pub frame: u8,
    /// Position in the current animation.
    pub step: u8,
    /// `0` none, `1` bolt, `2` freeze.
    pub cast: u8,
    /// Direction the fighter is turning to.
    pub wanted: u8,
    /// Power of the hit still to be landed.
    pub power: u8,
    pub stamina_wait: u8,
    /// Frames for which the fighter can do nothing.
    pub stun: u16,
    pub shot: Option<Shot>,
    /// A blow landed that cancels the cast in progress.
    pub interrupted: bool,
    /// Frames since death.
    pub dying: u8,
    pub cues: u32,
    /// Velocity of a charge under way.
    pub charge: Option<(i32, i32)>,
    /// A charge has struck home and the damage is still to be dealt.
    pub rammed: bool,
    /// How far the blow this frame threw the opponent, per half.
    pub shove: (i32, i32),
    /// Where the attack under way struck home.
    pub(crate) landed: Option<(i32, i32)>,
    /// Blood it drew.
    pub splash: Option<Splash>,
    /// Steps of a teleport under way, plus one.
    pub warp: u8,
    /// Where the next teleport jumps.
    pub jump_spot: u8,
    /// Which way the body points in degrees clockwise from north, when not the facing.
    pub angle: Option<u16>,
    /// Where a spin under way ends.
    pub spin_to: Option<u16>,
    /// A Wraith has taken in the life its blow was worth.
    pub fed: bool,
    /// Where a Thief in the air was last on open ground.
    pub(crate) ground: (i32, i32),
    /// Where a tuned attack has got to.
    pub(crate) course: tune::Course,
    /// Frames for which it has been told to walk, without a break.
    pub(crate) walked: u8,
    /// Frames for which a Seer's spell still keeps it from seeing (DD-7).
    pub blind: u8,
    /// Which of two swings comes next.
    pub alternate: bool,
    /// Swing on the next frame, as if the button were still down.
    pub again: bool,
    /// A Seer has muddled which way is which, and how often it has.
    pub scrambled: bool,
    pub scrambles: u8,
    pub ai: Brain,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum AiState {
    #[default]
    Wait,
    Retreat,
    Approach,
    Attack,
    Charge,
    /// The Seer's.
    Spell,
    /// The Thief's back-flip.
    Dodge,
}

/// What the computer remembers while driving a fighter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Brain {
    /// Difficulty, `0..=4`.
    pub level: u8,
    /// Whether the computer controls this fighter.
    pub(crate) driving: bool,
    /// Dithers for longer.
    pub(crate) slowed: bool,
    pub(crate) state: AiState,
    /// Frames before the next decision.
    pub(crate) hold: u8,
    /// Frames left of getting round an obstacle to shoot.
    pub(crate) around: u8,
    /// Frames before the next cast, after a shot hit a wall.
    pub(crate) cooldown: u8,
    /// Which way to turn when a path is obstructed.
    probe: u8,
    /// Where it takes a foe it cannot see to be, for how long it has, and how many places it has
    /// tried since (BF-30).
    pub(crate) sought: Option<(i32, i32)>,
    sought_for: u16,
    swung: bool,
    searched: u8,
    /// Offset aimed at to sidestep shots.
    pub(crate) lead: (i32, i32),
    /// Where the attack picker is in its pattern, and in its round of attacks. The original
    /// shares these between the two fighters.
    beat: u8,
    turn: u8,
}

impl Brain {
    /// Frames the computer dithers after deciding or turning (`0x22948`).
    pub(crate) fn hesitation(self) -> u8 {
        16 * if self.slowed { 5u8 } else { 2 }.saturating_sub(self.level)
    }
}

/// One frame's controls. `dir` is `0` for none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Controls {
    pub dir: u8,
    pub primary: bool,
    pub secondary: bool,
    /// Not in the original: tries out attacks nothing there starts.
    pub third: bool,
    /// Likewise.
    pub fourth: bool,
}

pub(crate) fn regen(c: &mut Combatant, amount: i32) {
    c.act.stamina_wait = c.act.stamina_wait.saturating_sub(1);
    if c.act.stamina_wait == 0 {
        c.stamina = (c.stamina + amount).min(c.max_stamina);
        c.act.stamina_wait = c.stamina_regen_delay;
    }
}

fn wake(c: &mut Combatant) {
    if c.act.frame == 0 {
        c.act.frame = match c.char_type {
            BERSERKER => berserker::IDLE_FRAME,
            ILLUSIONIST => illusionist::IDLE_FRAME,
            CONJURER => conjurer::IDLE_FRAME,
            _ => 1,
        };
        c.act.wanted = c.facing;
        c.act.stamina_wait = c.stamina_regen_delay;
        c.act.ai.lead = (40, 40);
        c.act.ai.hold = c.act.ai.hesitation();
    }
}

/// The stamina each of a fighter's attacks takes, cheapest first: an attack needs more than that.
/// Teleporting and the Vampire's tongue, which costs nothing to put out, count as attacks. What
/// the remake added to try out does not.
pub fn prices(char_type: u16, new_balance: bool) -> &'static [i32] {
    match char_type {
        WIZARD if new_balance => &[4, 13],
        SEER if new_balance => &[1, 10],
        VAMPIRE if new_balance => &[0, 12],
        DEMON if new_balance => &[6, 12],
        ORC => &[1, 2, 8],
        ILLUSIONIST => &[3, 10],
        CONJURER => &[2, 8, 16],
        BERSERKER => &[2, 3, 20],
        PHANTOM => &[1, 2, 3],
        TROLL => &[2, 4, 6],
        SEER => &[1, 20],
        TEMPLAR => &[5, 20],
        WATER => &[4, 12],
        FIRE => &[6, 12],
        THIEF => &[3, 5, 6],
        VAMPIRE => &[0, 5],
        WRAITH => &[3, 12],
        DEMON => &[6, 9],
        _ => &[4, 15],
    }
}

/// Which of [`prices`] could be had if the button were pressed now.
pub fn ready(c: &Combatant) -> [bool; 3] {
    let mut ready = [false; 3];
    for (ready, &price) in ready.iter_mut().zip(prices(c.char_type, c.new_balance)) {
        *ready = c.hp > 0 && c.act.stun == 0 && c.stamina > price;
    }
    // With the new balance on, a shot is set aside once its attack is over.
    let set_aside = c.new_balance && c.loosed.iter().any(Option::is_none);
    if c.act.shot.is_some() && !set_aside {
        // Nothing can be had while a shot is in the air, but that the Illusionist can teleport.
        let teleport = c.char_type == ILLUSIONIST && ready[1];
        ready = [false, teleport, false];
    }
    if c.char_type == VAMPIRE && c.act.reload > 1 {
        ready[1] = false;
    }
    ready
}

/// Runs a fighter's handler for one frame. Returns `true` when an attack starts.
pub fn update(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &mut Combatant,
    input: Controls,
) -> bool {
    update_drawn(walk, None, c, foe, input)
}

/// [`update`] where hits are judged by what is drawn, which a tuned attack needs to know.
pub(crate) fn update_drawn(
    walk: &ArenaWalkability,
    art: Option<&HitArt>,
    c: &mut Combatant,
    foe: &mut Combatant,
    input: Controls,
) -> bool {
    wake(c);
    splash::update(c);
    c.act.reload = c.act.reload.saturating_sub(1);
    wizard::loose(c);
    wizard::fly_loosed(c);
    if c.hp <= 0 {
        die(c);
        if matches!(c.char_type, WIZARD | ILLUSIONIST | WATER | FIRE | THIEF | VAMPIRE) {
            wizard::fly(c);
        }
        return false;
    }
    let input = if c.act.stun > 0 { Controls::default() } else { input };
    let (facing, frame) = (c.facing, c.act.frame);
    let striding = std::mem::take(&mut c.act.striding);
    let started = tune::drive(walk, art, c, foe, input, handle);
    let walking = input.dir != 0 && !(input.primary || input.secondary) && c.act.cast == 0;
    // A turn puts a fighter back to standing, from which walking has to be started over. With the
    // new balance, one that was walking keeps its stride.
    if c.new_balance && striding && walking && c.facing != facing {
        c.act.frame = frame;
    }
    c.act.striding = walking;
    if c.act.cast == 0 || c.act.power > 0 {
        c.act.landed = None;
    }
    started
}

/// The character's own handler.
fn handle(walk: &ArenaWalkability, c: &mut Combatant, foe: &mut Combatant, input: Controls) -> bool {
    match c.char_type {
        ORC => orc::update(walk, c, foe, input),
        ILLUSIONIST => illusionist::update(walk, c, foe, input),
        CONJURER => conjurer::update(walk, c, foe, input),
        BERSERKER => berserker::update(walk, c, foe, input),
        PHANTOM => phantom::update(walk, c, foe, input),
        TROLL => troll::update(walk, c, foe, input),
        SEER => seer::update(walk, c, foe, input),
        TEMPLAR => templar::update(walk, c, foe, input),
        WATER => water::update(walk, c, foe, input),
        FIRE => fire::update(walk, c, foe, input),
        THIEF => thief::update(walk, c, foe, input),
        VAMPIRE => vampire::update(walk, c, foe, input),
        WRAITH => wraith::update(walk, c, foe, input),
        DEMON => demon::update(walk, c, foe, input),
        _ => wizard::update(walk, c, foe, input),
    }
}

fn die(c: &mut Combatant) {
    let length = death_length(c.char_type);
    if c.act.dying == 0 {
        c.act.cues |= cue::DEATH;
    }
    if c.act.dying <= length {
        c.act.dying += 1;
        if c.act.dying <= length {
            c.act.frame = match c.char_type {
                ORC => orc::death_frame(c.act.dying),
                ILLUSIONIST => illusionist::death_frame(c.act.dying),
                CONJURER => conjurer::death_frame(c.act.dying),
                BERSERKER => berserker::death_frame(c.act.dying),
                PHANTOM => phantom::death_frame(c.act.dying),
                TROLL => troll::death_frame(c.act.dying),
                SEER => seer::death_frame(c.act.dying),
                TEMPLAR => templar::death_frame(c.act.dying),
                WATER => water::death_frame(c.act.dying),
                FIRE => fire::death_frame(c.act.dying),
                THIEF => thief::death_frame(c.act.dying),
                VAMPIRE => vampire::death_frame(c.act.dying),
                WRAITH => wraith::death_frame(c.act.dying),
                DEMON => demon::death_frame(c.act.dying),
                _ => (41 + c.act.dying / 3).min(62),
            };
        }
    }
}

// --- Hits ---

/// A character's body box `(x, y, w, h)` on the arena.
pub fn body_box(c: &Combatant) -> (i32, i32, i32, i32) {
    let ct = (c.char_type as usize).min(14);
    let [x, y, w, h] = BODY_BOXES[ct][c.facing.clamp(1, 8) as usize - 1];
    (c.center_x() - SPRITE_CENTERS[ct] + x, c.center_y() - SPRITE_CENTERS[ct] + y, w, h)
}

pub(crate) fn overlaps(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

pub(crate) fn hurt(victim: &mut Combatant) {
    if victim.hp > 0 {
        victim.act.cues |= cue::HURT;
    }
}

pub(crate) fn damage(attacker: &mut Combatant, victim: &mut Combatant) {
    hurt(victim);
    let dmg = attacker.strength.max(0) * attacker.act.power as i32;
    victim.hp = (victim.hp - dmg).max(0);
}

pub(crate) fn facing_angle(facing: u8) -> u16 {
    (facing.clamp(1, 8) as u16 - 1) * 45
}

/// Which way a fighter's body points, in degrees clockwise from north.
pub fn angle(c: &Combatant) -> u16 {
    c.act.angle.unwrap_or_else(|| facing_angle(c.facing))
}

/// The point a frame's weapon strikes at when facing north (`0x9A54C`..`0x9A9DC`).
fn strike_point(char_type: u16, frame: u8) -> Option<(i32, i32)> {
    match (char_type, frame) {
        (WIZARD, 22 | 23) => Some((7, -32)),
        (WIZARD, 39 | 40) => Some((7, -37)),
        // The hand itself, as the illusion leaves it.
        (ILLUSIONIST, 17 | 18) => Some((7, -32)),
        (ORC, 17 | 25) => Some((3, -27)),
        (ORC, 36) => Some((1, -25)),
        (ORC, 37) => Some((1, -20)),
        (CONJURER, 20) => Some((-24, -45)),
        (CONJURER, 21) => Some((-8, -62)),
        (CONJURER, 22) => Some((24, -45)),
        (CONJURER, 23) => Some((8, -62)),
        (CONJURER, 29) => Some((-12, -44)),
        (CONJURER, 30) => Some((12, -62)),
        (CONJURER, 31) => Some((0, -80)),
        (CONJURER, 34) => Some((-8, -54)),
        (CONJURER, 35) => Some((8, -74)),
        (CONJURER, 36) => Some((0, -93)),
        (CONJURER, 39) => Some((0, -62)),
        (CONJURER, 44) => Some((-9, -50)),
        (CONJURER, 45) => Some((9, -64)),
        (CONJURER, 46) => Some((0, -78)),
        (BERSERKER, 18) => Some((22, -44)),
        (BERSERKER, 19) => Some((10, -45)),
        (BERSERKER, 29) => Some((-22, -43)),
        (BERSERKER, 30) => Some((-10, -46)),
        (BERSERKER, 38) => Some((-3, -43)),
        (PHANTOM, 22) => Some((7, -17)),
        (PHANTOM, 23) => Some((3, -30)),
        (PHANTOM, 28) => Some((31, -10)),
        (PHANTOM, 29) => Some((11, -29)),
        (PHANTOM, 30) => Some((-35, 0)),
        (PHANTOM, 40) => Some((2, -23)),
        (PHANTOM, 41) => Some((2, -26)),
        (PHANTOM, 48) => Some((-6, -17)),
        (PHANTOM, 49) => Some((-2, -30)),
        (PHANTOM, 54) => Some((-10, -30)),
        (PHANTOM, 55) => Some((37, 0)),
        (PHANTOM, 61) => Some((-30, -10)),
        (TROLL, 22) => Some((-2, -59)),
        (TROLL, 34) => Some((-18, -45)),
        (TROLL, 35) => Some((3, -52)),
        (TROLL, 36) => Some((30, -45)),
        (TROLL, 46) => Some((2, -52)),
        (TROLL, 47) => Some((2, -67)),
        (SEER, 32) => Some((7, -37)),
        (SEER, 42) => Some((3, -42)),
        (TEMPLAR, 25) => Some((1, -28)),
        (TEMPLAR, 26) => Some((1, -48)),
        (TEMPLAR, 36) => Some((3, -27)),
        (TEMPLAR, 48) => Some((-1, -28)),
        (TEMPLAR, 49) => Some((1, -48)),
        (WATER, 39) => Some((7, -32)),
        (VAMPIRE, 15..=24) => Some((0, -40)),
        (DEMON, 24) => Some((0, -36)),
        (DEMON, 25) => Some((-10, -47)),
        (DEMON, 26) => Some((10, -47)),
        (DEMON, 27) => Some((-20, -57)),
        (DEMON, 28) => Some((0, -60)),
        (DEMON, 29) => Some((20, -57)),
        (DEMON, 37 | 50) => Some((20, -35)),
        (DEMON, 38 | 49) => Some((0, -35)),
        (DEMON, 39 | 48) => Some((-20, -35)),
        (WRAITH, 24) => Some((-1, -36)),
        (WRAITH, 37) => Some((3, -36)),
        (WRAITH, 48) => Some((7, -36)),
        (THIEF, 25) => Some((7, -32)),
        (THIEF, 50) => Some((-1, -36)),
        (FIRE, 15) => Some((7, -32)),
        // The nova licks round on all four sides.
        (FIRE, 33) => Some((3, -47)),
        (FIRE, 34) => Some((3, 47)),
        (FIRE, 35) => Some((-40, 3)),
        (FIRE, 36) => Some((40, 3)),
        (FIRE, 37) => Some((7, -25)),
        (FIRE, 38) => Some((3, 25)),
        _ => None,
    }
}

/// What a parry costs. The original holds the animations of the Orc's and the Berserker's parries
/// but nothing that plays them, so this and the rules in [`parries`] are the remake's.
pub(crate) const PARRY_COST: i32 = 2;
/// Blows stronger than this go through a parry: the Troll's overhead and the Berserker's spin.
const PARRY_MAX_POWER: u8 = 4;

/// Whether `victim` turns this blow aside: blades up, face to face as the original's guard needs
/// (`0x209AC`), against a weapon and not a summoning, a tongue or fire.
fn parries(victim: &Combatant, attacker: &Combatant) -> bool {
    let blades_up = match victim.char_type {
        ORC => orc::blades_up(victim),
        BERSERKER => berserker::blades_up(victim),
        _ => false,
    };
    blades_up
        && victim.hp > 0
        && victim.act.stun == 0
        && victim.facing == (attacker.facing + 3) % 8 + 1
        && !matches!(attacker.char_type, CONJURER | VAMPIRE)
        && !(attacker.char_type == DEMON && attacker.act.cast == demon::BREATH)
        && attacker.act.power <= PARRY_MAX_POWER
}

/// Whether a blow lands by the original's reckoning (`0x22684`).
fn square_strikes(attacker: &Combatant, victim: &Combatant) -> bool {
    let (cx, cy) = (attacker.center_x(), attacker.center_y());
    // What a Conjurer calls up comes through its gate and out to the strike point, so it takes
    // whoever stands on the way too (BF-31).
    let from = if attacker.char_type == CONJURER { 1 } else { 4 };
    struck_at(attacker).is_some_and(|(x, y)| {
        (from..=4).any(|k| {
            let (x, y) = (cx + (x - cx) * k / 4, cy + (y - cy) * k / 4);
            overlaps((x - 10, y - 10, 20, 20), body_box(victim))
        })
    })
}

/// Where on the arena the weapon strikes, on the frames that do.
fn struck_at(attacker: &Combatant) -> Option<(i32, i32)> {
    let point = strike_point(attacker.char_type, attacker.act.frame)?;
    let (cx, cy) = (attacker.center_x(), attacker.center_y());
    Some(rotate_point_deg(cx + point.0, cy + point.1, angle(attacker) as usize, cx, cy))
}

/// Lands a blow: a weapon on the frame that strikes, or a charge that has arrived. Either way
/// it uses up the attack's power.
pub fn contact_hit(art: Option<&HitArt>, attacker: &mut Combatant, victim: &mut Combatant) {
    // The Fire Elemental's nova only marks who is near; the drawn flames know better.
    let rammed = std::mem::take(&mut attacker.act.rammed)
        && !(art.is_some() && attacker.char_type == FIRE);
    if attacker.act.power == 0 || thief::hops(victim, attacker) {
        return;
    }
    if !rammed {
        let struck = match art {
            Some(art) => art.strikes(attacker, victim),
            None => square_strikes(attacker, victim),
        };
        // A weapon goes through one already falling (`0x21742`), and so keeps its power.
        if !struck || attacker.act.stun > 0 || victim.act.dying > 0 {
            return;
        }
        if parries(victim, attacker) {
            // Spent power tells the Wraith it has fed, so it keeps its own and plays a miss.
            if attacker.char_type != WRAITH {
                attacker.act.power = 0;
            }
            victim.act.cues |= cue::PARRY;
            return;
        }
        if victim.hp > 0 {
            attacker.act.cues |= cue::STRIKE;
        }
        victim.act.interrupted = true;
        attacker.act.landed = struck_at(attacker).or(Some((victim.center_x(), victim.center_y())));
        thief::stabbed(attacker, victim);
    }
    if victim.is_illusion {
        victim.hp = 0;
        attacker.act.power = 0;
    } else if attacker.char_type == VAMPIRE {
        // It only takes hold; the draining is done by the handler.
        attacker.act.power = 0;
    } else {
        damage(attacker, victim);
        if attacker.char_type == PHANTOM {
            // Its touch slows the victim's recovery.
            victim.stamina_regen_delay =
                victim.stamina_regen_delay.saturating_add(attacker.act.power).min(99);
        }
        attacker.act.power = 0;
    }
}

// --- The computer's side (`battle_ai_*`) ---

/// Direction `1..=8` of an offset, treating anything within 5 pixels as level; `9` on top.
pub(crate) fn heading(dx: i32, dy: i32) -> u8 {
    const LUT: [u8; 11] = [9, 1, 5, 0, 3, 2, 4, 0, 7, 8, 6];
    let x = if dx < -5 { 8 } else if dx > 5 { 4 } else { 0 };
    let y = if dy < -5 { 1 } else if dy > 5 { 2 } else { 0 };
    LUT[x + y]
}

pub(crate) fn towards(from: &Combatant, to: &Combatant) -> (i32, i32) {
    (to.center_x() - from.center_x(), to.center_y() - from.center_y())
}

/// Whether `a` faces `b` closely enough to hit it with something that flies straight (`0x4DDE8`).
pub(crate) fn in_line(a: &Combatant, b: &Combatant) -> bool {
    let (dx, dy) = towards(a, b);
    let diagonal = (dx.abs() - dy.abs()).abs() < 32;
    match a.facing {
        1 => dx.abs() < 32 && dy < 0,
        2 => diagonal && dx > 0 && dy < 0,
        3 => dy.abs() < 32 && dx > 0,
        4 => diagonal && dx > 0 && dy > 0,
        5 => dx.abs() < 32 && dy > 0,
        6 => diagonal && dx < 0 && dy > 0,
        7 => dy.abs() < 32 && dx < 0,
        8 => diagonal && dx < 0 && dy < 0,
        _ => false,
    }
}

pub(crate) fn threatens(c: &Combatant) -> bool {
    THREATS[(c.char_type as usize).min(14)]
}

pub(crate) fn can_step(walk: &ArenaWalkability, c: &Combatant, foe: &Combatant, dir: u8) -> bool {
    let mut probe = c.clone();
    let (dx, dy) = crate::battle::dir_delta(dir, c.speed);
    move_fighter(walk, &mut probe, foe, dx, dy);
    (probe.x, probe.y) != (c.x, c.y)
}

pub(crate) fn update_lead(c: &mut Combatant) {
    let (x, y) = (c.center_x(), c.center_y());
    if x > 540 {
        c.act.ai.lead.0 = -40;
    } else if x < 100 {
        c.act.ai.lead.0 = 40;
    }
    if y > 240 {
        c.act.ai.lead.1 = -40;
    } else if y < 80 {
        c.act.ai.lead.1 = 40;
    }
}

/// Whether the two are on top of each other as far as the computer is concerned (`0x4E63C`).
pub(crate) fn close(c: &Combatant, foe: &Combatant) -> bool {
    let reach = CLOSE[(c.char_type as usize).min(14)];
    let (dx, dy) = towards(c, foe);
    dx.abs() < reach && dy.abs() < reach
}

/// The computer's choice among attacks `1..=8` costing `costs`, or `0` (`0x4E804`): usually the
/// next affordable one in turn, sometimes the dearest.
pub(crate) fn pick_attack(c: &mut Combatant, costs: [i32; 9]) -> u8 {
    const TAKE_DEAREST: u16 = 0b0101_0000_0110_0010;
    let affordable = |i: u8| costs[i as usize] != 0 && costs[i as usize] < c.stamina;
    let mut best = 0;
    for i in 1..=8 {
        if affordable(i) && costs[i as usize] > costs[best as usize] {
            best = i;
        }
    }
    c.act.ai.beat = (c.act.ai.beat + 1) & 15;
    if TAKE_DEAREST >> c.act.ai.beat & 1 == 1 {
        return best;
    }
    c.act.ai.turn = (c.act.ai.turn + 1) & 7;
    (1..=8)
        .map(|k| (c.act.ai.turn + k) % 8 + 1)
        .find(|&i| affordable(i))
        .unwrap_or(best)
}

/// The decision most fighters with weapons share (`battle_ai_decide_state_type_2` `0x4E4EC`).
pub(crate) fn decide_standard(c: &mut Combatant, foe: &Combatant, cheap: i32) {
    let brain = c.act.ai;
    let (dx, dy) = towards(c, foe);
    let engaged = matches!(brain.state, AiState::Approach | AiState::Attack);
    c.act.ai.state = if brain.hold > 0 {
        c.act.ai.hold -= 1;
        AiState::Wait
    } else if close(c, foe) && c.facing == heading(dx, dy) && engaged {
        c.act.ai.hold = brain.hesitation();
        if c.stamina > cheap {
            AiState::Attack
        } else {
            AiState::Retreat
        }
    } else {
        press_on_or_rest(c, foe, cheap, c.max_stamina / 2)
    };
}

/// What to do when not in a position to hit. `rested` is the stamina that brings a fighter back
/// into the fight.
pub(crate) fn press_on_or_rest(
    c: &Combatant,
    foe: &Combatant,
    cheap: i32,
    rested: i32,
) -> AiState {
    let engaged = !matches!(c.act.ai.state, AiState::Wait | AiState::Retreat);
    if (c.stamina >= cheap && engaged) || c.stamina >= rested {
        return AiState::Approach;
    }
    // Winded: rest if there is room to, else back off.
    let (dx, dy) = towards(c, foe);
    let far = dx.abs() >= 110 || dy.abs() >= 110;
    if far && (!threatens(foe) || !in_line(foe, c) || c.act.ai.level == 0) {
        AiState::Wait
    } else {
        AiState::Retreat
    }
}

/// Walks at the opponent or away from it, sweeping round past obstacles (`0x4DA6C`).
pub(crate) fn steer(
    walk: &ArenaWalkability,
    c: &mut Combatant,
    foe: &Combatant,
    away: bool,
) -> u8 {
    // The turning sense at each probe count (`0x998F0`); a set bit is anticlockwise.
    const TURNS: u32 = 0x6596E919;
    update_lead(c);
    let (mut dx, mut dy) = towards(c, foe);
    if threatens(foe) && c.act.ai.level > 0 && !close(c, foe) {
        dx += c.act.ai.lead.0;
        dy += c.act.ai.lead.1;
    }
    let toward = (heading(dx, dy) - 1) % 8 + 1;
    let first = if away { (toward + 3) % 8 + 1 } else { toward };
    let step = if TURNS >> c.act.ai.probe & 1 == 1 { 7 } else { 1 };
    for turn in 0..8 {
        let dir = (first - 1 + step * turn) % 8 + 1;
        if can_step(walk, c, foe, dir) {
            if turn == 0 {
                c.act.ai.probe = (c.act.ai.probe + 1) & 31;
            }
            return dir;
        }
    }
    0
}

/// The controls the computer holds this frame for a fighter with a handler.
pub fn computer_controls(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant) -> Controls {
    wake(c);
    c.act.ai.driving = true;
    if c.hp <= 0 {
        Controls::default()
    } else {
        let guess = guessed(c, foe);
        let foe = guess.as_ref().unwrap_or(foe);
        let input = match c.char_type {
            ORC => orc::computer_controls(walk, c, foe),
            ILLUSIONIST => illusionist::computer_controls(walk, c, foe),
            CONJURER => conjurer::computer_controls(walk, c, foe),
            BERSERKER => berserker::computer_controls(walk, c, foe),
            PHANTOM => phantom::computer_controls(walk, c, foe),
            TROLL => troll::computer_controls(walk, c, foe),
            SEER => seer::computer_controls(walk, c, foe),
            TEMPLAR => templar::computer_controls(walk, c, foe),
            WATER => water::computer_controls(walk, c, foe),
            FIRE => fire::computer_controls(walk, c, foe),
            THIEF => thief::computer_controls(walk, c, foe),
            VAMPIRE => vampire::computer_controls(walk, c, foe),
            WRAITH => wraith::computer_controls(walk, c, foe),
            DEMON => demon::computer_controls(walk, c, foe),
            _ => wizard::computer_controls(walk, c, foe),
        };
        hold_fire(walk, c, foe, input)
    }
}

/// Frames the computer goes on making its way round what stands between it and its foe.
const AROUND: u8 = 24;

/// Whether a charge or a wave begun now would break on something before it got to `foe`.
fn rush_blocked(walk: &ArenaWalkability, c: &Combatant, foe: &Combatant, faster: i32) -> bool {
    let (dx, dy) = crate::battle::dir_delta(c.facing, c.speed + faster);
    let mut there = c.clone();
    for _ in 0..80 {
        (there.x, there.y) = (there.x + dx, there.y + dy);
        let passed = (foe.center_x() - there.center_x()) * dx + (foe.center_y() - there.center_y()) * dy <= 0;
        if passed || crate::battle::fighters_overlap(&there, foe) {
            return false;
        }
        if walk.is_fighter_blocked(there.char_type, there.center_x(), there.center_y()) {
            return true;
        }
    }
    false
}

/// The computer goes by whether it is lined up with its foe, not by what is between them. Instead
/// of shooting, charging or riding into a tree it moves in until the way is clear (BF-33).
fn hold_fire(walk: &ArenaWalkability, c: &mut Combatant, foe: &Combatant, mut input: Controls) -> Controls {
    let rush = match (c.char_type, input.primary, input.secondary) {
        (ORC, true, true) => Some(orc::CHARGE_SPEED),
        (WATER, _, true) => Some(water::WAVE_SPEED),
        _ => None,
    }
    // One under way is left to run.
    .filter(|_| c.act.cast == 0);
    let shot = match (c.char_type, input.primary, input.secondary) {
        (WIZARD, true, _) => Some(wizard::ShotKind::Bolt),
        (WIZARD, _, true) => Some(wizard::ShotKind::Freeze),
        (ILLUSIONIST, true, _) => Some(wizard::ShotKind::Illusion),
        (WATER, true, _) => Some(wizard::ShotKind::Water),
        (FIRE, true, _) => Some(wizard::ShotKind::Fire),
        (THIEF, true, false) => Some(wizard::ShotKind::Knife),
        (VAMPIRE, true, _) => Some(wizard::ShotKind::Beam),
        _ => None,
    };
    let blocked = rush
        .map(|faster| rush_blocked(walk, c, foe, faster))
        .or_else(|| shot.map(|kind| wizard::shot_blocked(walk, c, foe, kind)));
    match blocked {
        Some(true) => c.act.ai.around = AROUND,
        Some(false) => {
            c.act.ai.around = 0;
            return input;
        }
        None if c.act.ai.around == 0 || c.act.cast != 0 => return input,
        // A blow at hand needs no clear way.
        None if input.primary || input.secondary => return input,
        None => c.act.ai.around -= 1,
    }
    (input.primary, input.secondary) = (false, false);
    input.dir = steer(walk, c, foe, false);
    input
}

/// Places to look for a foe that is out of sight.
const SEARCH: [(i32, i32); 5] = [(516, 240), (76, 100), (516, 100), (76, 240), (296, 170)];
/// Frames it goes on looking in one place.
const SEARCH_FOR: u16 = 150;

/// What the computer goes by while its foe is a Phantom out of sight: one standing where it last
/// saw it, and once it has attacked there, or looked long enough, somewhere else (BF-30). The
/// original's computer goes straight for the unseen one.
fn guessed(c: &mut Combatant, foe: &Combatant) -> Option<Combatant> {
    let unseen = phantom::unseen(foe, c) || c.act.blind > 0;
    let brain = &mut c.act.ai;
    if !unseen {
        (brain.sought, brain.sought_for, brain.swung) = (Some((foe.x, foe.y)), 0, false);
        return None;
    }
    // At the first frame of a fight it stands where fighters start.
    let mut at = *brain.sought.get_or_insert((foe.x, foe.y));
    let attacking = c.act.cast != 0 || c.act.shot.is_some();
    let arrived = (c.x - at.0).abs() < 8 && (c.y - at.1).abs() < 8;
    let done = brain.swung && !attacking;
    brain.swung = attacking;
    brain.sought_for += 1;
    if done || arrived || brain.sought_for > SEARCH_FOR {
        // The next place that is not where it is itself.
        loop {
            at = SEARCH[brain.searched as usize % SEARCH.len()];
            brain.searched = brain.searched.wrapping_add(1);
            if (c.x - at.0).abs().max((c.y - at.1).abs()) > 100 {
                break;
            }
        }
        (brain.sought, brain.sought_for) = (Some(at), 0);
    }
    let mut guess = foe.clone();
    (guess.x, guess.y) = at;
    Some(guess)
}

#[cfg(test)]
mod search_tests {
    use super::*;
    use crate::placement::new_unit;
    use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};

    #[test]
    fn the_computer_cannot_tell_where_an_unseen_phantom_has_gone() {
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        for ct in 0..15u8 {
            if ct == SEER as u8 {
                continue;
            }
            let units = [ct, PHANTOM as u8].map(|ct| new_unit(ct, ct).unwrap());
            let [mut a, mut there] =
                Combatant::pair([&units[0], &units[1]], [(76, 100), (400, 100)], 0, [false; 2], 2);
            let mut b = a.clone();
            let mut elsewhere = there.clone();
            // Both have seen it in the same place.
            there.act.cast = 1;
            computer_controls(&walk, &mut a, &there);
            computer_controls(&walk, &mut b, &there);
            there.act.cast = 0;
            (elsewhere.x, elsewhere.y) = (100, 240);
            for frame in 0..100 {
                let one = computer_controls(&walk, &mut a, &there);
                let other = computer_controls(&walk, &mut b, &elsewhere);
                assert_eq!(one, other, "type {ct}, frame {frame}");
            }
        }
    }
}

#[cfg(test)]
mod price_tests {
    use super::*;
    use crate::battle::BattleState;
    use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};
    use crate::placement::new_unit;

    #[test]
    fn prices_are_what_the_handlers_charge() {
        // The buttons for each price, in order.
        let buttons = |ct: u16| -> &'static [(bool, bool)] {
            const A: (bool, bool) = (true, false);
            const B: (bool, bool) = (false, true);
            const BOTH: (bool, bool) = (true, true);
            match ct {
                ORC => &[A, B, BOTH],
                CONJURER => &[B, A, BOTH],
                BERSERKER => &[B, A, BOTH],
                PHANTOM | TROLL => &[A, B, BOTH],
                THIEF => &[A, BOTH, B],
                VAMPIRE => &[B, A],
                _ => &[A, B],
            }
        };
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        for ct in 0..15u8 {
            for (at, &price) in prices(ct.into(), false).iter().enumerate() {
                for spare in [0, 1] {
                    if price == 0 && spare == 0 {
                        continue;
                    }
                    let units = [ct, 3].map(|ct| new_unit(ct, ct).unwrap());
                    let [mut c, mut foe] =
                        Combatant::pair([&units[0], &units[1]], [(40, 80), (240, 80)], 0, [false; 2], 2);
                    (c.stamina, c.max_stamina) = (price + spare, 40);
                    let (primary, secondary) = buttons(ct.into())[at];
                    // Facing the way it wants to, as nothing fires while turning.
                    let input = Controls { primary, secondary, ..Default::default() };
                    let began = update(&walk, &mut c, &mut foe, input) || c.act.warp > 0;
                    assert_eq!(began, spare == 1, "type {ct}, price {price}, spare {spare}");
                }
            }
        }
    }

    #[test]
    fn a_shot_in_the_air_holds_the_next_one_back() {
        let units = [0, 3].map(|ct| new_unit(ct, ct).unwrap());
        let pair = Combatant::pair([&units[0], &units[1]], [(40, 80), (240, 80)], 0, [false; 2], 2);
        let mut battle = BattleState::new(pair[0].clone(), pair[1].clone());
        assert_eq!(ready(&battle.c0), [true, true, false]);
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles: [0; AMP_COLS * AMP_ROWS] });
        for _ in 0..20 {
            battle.step(&walk, [Some(crate::battle::battle_input(0, 0, true, false, false, false)), None]);
            if battle.c0.act.shot.is_some() {
                break;
            }
        }
        assert_eq!(ready(&battle.c0), [false; 3]);
        battle.c0.new_balance = true;
        assert!(ready(&battle.c0)[0]);
    }

    #[test]
    fn the_computer_does_not_charge_into_a_tree() {
        use crate::battle::BattleState;
        use crate::placement::new_unit;
        use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};
        let mut tiles = [0; AMP_COLS * AMP_ROWS];
        tiles[8 * AMP_ROWS + 5] = 1;
        assert!(!ArenaWalkability::is_pixel_walkable(&ArenaWalkability::new(ArenaObstacleMap { tiles }), 270, 172));
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles });
        for (ct, faster) in [(3u8, orc::CHARGE_SPEED), (9, water::WAVE_SPEED)] {
            let a = Combatant::from_unit(&new_unit(ct, ct).unwrap(), 150, 160, 3);
            let b = Combatant::from_unit(&new_unit(3, 3).unwrap(), 400, 160, 7);
            let mut battle = BattleState::new(a, b);
            battle.c0.act.ai.level = 2;
            let (mut rushes, mut got_there) = (0, false);
            for _ in 0..900 {
                let foe = battle.c1.clone();
                let before = battle.c0.clone();
                let input = computer_controls(&walk, &mut battle.c0, &foe);
                let rush = input.secondary && (ct == 9 || input.primary);
                if rush && before.act.cast == 0 {
                    assert!(!rush_blocked(&walk, &before, &foe, faster), "{ct} at {} {}", before.x, before.y);
                    rushes += 1;
                }
                battle.control(&walk, 0, input);
                battle.end_tick(&walk);
                got_there |= battle.c0.x > 320;
                // Back to their places once it has had its go.
                if before.act.cast != 0 && battle.c0.act.cast == 0 {
                    (battle.c0.x, battle.c0.y) = (before.x.min(150), 160);
                }
                (battle.c1.x, battle.c1.y, battle.c1.hp, battle.c0.stamina) = (400, 160, 50, 30);
            }
            // Once round, it may as well walk up and fight.
            assert!(rushes > 0 || got_there, "{ct} was left behind the tree");
        }
    }

    #[test]
    fn the_computer_does_not_shoot_into_a_tree() {
        use crate::battle::BattleState;
        use crate::placement::new_unit;
        use dl_assets::amp::{ArenaObstacleMap, AMP_COLS, AMP_ROWS};
        let mut tiles = [0; AMP_COLS * AMP_ROWS];
        tiles[8 * AMP_ROWS + 5] = 1;
        assert!(!ArenaWalkability::is_pixel_walkable(&ArenaWalkability::new(ArenaObstacleMap { tiles }), 270, 172));
        let walk = ArenaWalkability::new(ArenaObstacleMap { tiles });
        for ct in [0u8, 1, 9, 10, 11, 12] {
            // Lined up across the tree, facing east.
            let a = Combatant::from_unit(&new_unit(ct, ct).unwrap(), 150, 160, 3);
            let b = Combatant::from_unit(&new_unit(3, 3).unwrap(), 400, 160, 7);
            let mut battle = BattleState::new(a, b);
            battle.c0.act.ai.level = 2;
            let mut shots = 0;
            for _ in 0..600 {
                let foe = battle.c1.clone();
                let before = battle.c0.clone();
                let input = computer_controls(&walk, &mut battle.c0, &foe);
                let kind = match ct {
                    0 => wizard::ShotKind::Bolt,
                    1 => wizard::ShotKind::Illusion,
                    9 => wizard::ShotKind::Water,
                    10 => wizard::ShotKind::Fire,
                    11 => wizard::ShotKind::Knife,
                    _ => wizard::ShotKind::Beam,
                };
                if input.primary {
                    assert!(!wizard::shot_blocked(&walk, &before, &foe, kind), "{ct} at {} {}", before.x, before.y);
                    shots += 1;
                }
                battle.control(&walk, 0, input);
                battle.end_tick(&walk);
                (battle.c1.hp, battle.c1.act.stun) = (50, 0);
            }
            assert!(shots > 0, "{ct} never got a clear shot");
        }
    }
}
