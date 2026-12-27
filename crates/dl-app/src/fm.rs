//! Plays music as the original does on an FM card: its own driver (`0x5AA14` to `0x5C341`), with
//! its instruments (`MELODIC.BNK`, `DRUM.BNK`), on an emulated chip.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use nuked_opl3::Opl3Chip;
use rodio::Source;

const SAMPLE_RATE: u32 = 44_100;
const DRUMS: u8 = 9;
const VOICES: usize = 9;

/// The registers of the two operators of each voice (`0x9DB11`): the one that shapes, and the one heard.
const OPERATORS: [[u8; 2]; VOICES] =
    [[0, 3], [1, 4], [2, 5], [8, 11], [9, 12], [10, 13], [16, 19], [17, 20], [18, 21]];

/// Pitches of an octave from C (`0x9D864`). An octave up is the next block.
const PITCHES: [u16; 12] = [343, 363, 385, 408, 432, 458, 485, 514, 544, 577, 611, 647];
/// The pitches below C, going down (`0x9DA00`).
const BELOW: [u16; 12] = [324, 306, 289, 272, 257, 248, 229, 216, 204, 193, 182, 172];
/// How many notes a full bend is.
const BEND_NOTES: usize = 2;

/// How much each loudness takes away (`0x9DD8C`), by half the loudness.
const QUIETNESS: [u8; 64] = [
    63, 58, 53, 48, 44, 41, 37, 34, 31, 29, 26, 24, 22, 20, 19, 17, 16, 14, 13, 12, 11, 10, 9, 9, 8, 7, 7, 6, 6, 5, 5,
    4, 4, 4, 3, 3, 3, 3, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// An instrument as the chip takes it. In pairs, for the two operators.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Instrument {
    /// `0x20`: tremolo, vibrato, whether it holds, scaling, multiple.
    flags: [u8; 2],
    /// `0x40`: how much quieter it is.
    level: [u8; 2],
    /// `0x60` and `0x80`: attack and decay, sustain and release.
    attack: [u8; 2],
    sustain: [u8; 2],
    wave: [u8; 2],
    /// `0xC0`: feedback, and whether both operators are heard.
    feedback: u8,
    /// The note a drum is played at.
    note: u8,
}

/// Reads an AdLib instrument bank, as `0x5BF66` does.
fn read_bank(bytes: &[u8]) -> Option<Vec<Instrument>> {
    let number = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize);
    let (names, sounds) = (number(12)?, number(16)?);
    if bytes.get(2..8)? != b"ADLIB-" {
        return None;
    }
    (0..128)
        .map(|i| {
            let b = bytes.get(sounds + 30 * i..sounds + 30 * (i + 1))?;
            // Both operators have 13 numbers.
            let [m, c] = [&b[2..15], &b[15..28]];
            let pair = |of: fn(&[u8]) -> u8| [of(m), of(c)];
            Some(Instrument {
                flags: pair(|o| o[9] << 7 | (o[10] & 1) << 6 | (o[5] & 1) << 5 | (o[11] & 1) << 4 | o[1] & 15),
                level: pair(|o| o[0] << 6 | o[8] & 63),
                attack: pair(|o| o[3] << 4 | o[6] & 15),
                sustain: pair(|o| o[4] << 4 | o[7] & 15),
                wave: [b[28] & 3, b[29] & 3],
                feedback: (m[2] & 7) << 1 | m[12] & 1,
                note: *bytes.get(names + 12 * i + 2)?,
            })
        })
        .collect()
}

/// The instruments and drums that come with the game.
#[derive(Debug)]
pub struct Banks {
    melodic: Vec<Instrument>,
    drums: Vec<Instrument>,
}

impl Banks {
    pub fn load(game_dir: &Path) -> Option<Self> {
        let bank = |name: &str| read_bank(&std::fs::read(game_dir.join(name)).ok()?);
        Some(Self { melodic: bank("MELODIC.BNK")?, drums: bank("DRUM.BNK")? })
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Voice {
    /// What it plays, or 0 if nothing.
    note: u8,
    channel: u8,
    velocity: u8,
    /// The last pitch, with its block.
    pitch: u16,
    instrument: Instrument,
}

#[derive(Debug, Clone, Copy)]
struct Channel {
    program: u8,
    volume: u8,
    bend: u8,
    /// Whether it was ever bent.
    bent: bool,
    pedal: bool,
}

/// Volumes are scaled by the game's own (127 at most) and halved (`0x5C7FF`).
fn scaled(volume: u8) -> u8 {
    ((u16::from(volume) * 127) >> 8) as u8
}

fn pitch(note: u8) -> u16 {
    let i = usize::from(note.clamp(12, 107)) - 12;
    PITCHES[i % 12] + 1024 * (i / 12) as u16
}

/// The pitch of a note that is bent by its channel, 64 being not at all (`0x5B40A`).
fn bent_pitch(note: u8, bend: u8) -> u16 {
    let i = usize::from(note.clamp(12, 107)) - 12;
    let (own, bend) = (pitch(note), u32::from(bend));
    if bend >= 64 {
        let (from, to) = if i % 12 + BEND_NOTES < 12 {
            (own, pitch(note + BEND_NOTES as u8))
        } else {
            // From one block to the next, it starts from the same pitch as the next one has it.
            (BELOW[11 - i % 12] | ((own & 0x1C00) + 1024), pitch(note + BEND_NOTES as u8))
        };
        from + ((((1000 * (bend - 64)) >> 6) * u32::from(to.saturating_sub(from))) / 1000) as u16
    } else {
        let below = if i % 12 >= BEND_NOTES {
            PITCHES[i % 12 - BEND_NOTES]
        } else {
            BELOW[BEND_NOTES - 1]
        };
        let range = u32::from((own & 0x3FF).saturating_sub(below));
        own - ((((1000 * (63 - bend)) >> 6) * range) / 1000) as u16
    }
}

/// How quiet the heard operator is made, for a note this loud on a channel this loud (`0x5B200`).
fn level(own: u8, velocity: u8, volume: u8) -> u8 {
    let loud = (u32::from(velocity) * ((u32::from(volume) << 7) / 127)) >> 7;
    let quiet = u32::from(QUIETNESS[(loud as usize >> 1) & 63]);
    own & 0xC0 | ((0x2000 - (64 - u32::from(own & 63)) * 2 * (64 - quiet)) >> 7).min(63) as u8
}

struct Driver {
    /// On the heap: it is big, and a song is passed around by value on its way to the speakers.
    chip: Box<Opl3Chip>,
    banks: Arc<Banks>,
    voices: [Voice; VOICES],
    channels: [Channel; 16],
}

impl Driver {
    fn new(banks: Arc<Banks>) -> Self {
        let channel = Channel { program: 0, volume: scaled(127), bend: 64, bent: false, pedal: false };
        let mut driver = Self {
            chip: Box::new(Opl3Chip::new(SAMPLE_RATE)),
            banks,
            voices: Default::default(),
            channels: [channel; 16],
        };
        driver.write(0x01, 0x20);
        driver.write(0xBD, 0);
        driver
    }

    fn write(&mut self, register: u8, value: u8) {
        // One after the other, as the chip needs its time.
        self.chip.write_register_buffered(register.into(), value);
    }

    fn event(&mut self, [status, a, b]: [u8; 3]) {
        let channel = status & 15;
        let state = &mut self.channels[usize::from(channel)];
        match (status >> 4, a) {
            (9, _) if b > 0 => self.play(a, b, channel),
            (8 | 9, _) if !state.pedal => {
                for voice in 0..VOICES {
                    let v = self.voices[voice];
                    if v.note == a && v.channel == channel {
                        self.release(voice);
                    }
                }
            }
            (0xB, 7) => {
                state.volume = scaled(b);
                for voice in 0..VOICES {
                    if self.voices[voice].note != 0 && self.voices[voice].channel == channel {
                        self.set_level(voice);
                    }
                }
            }
            (0xB, 64) => {
                state.pedal = b > 0;
                if b == 0 {
                    for voice in 0..VOICES {
                        if self.voices[voice].channel == channel {
                            self.release(voice);
                        }
                    }
                }
            }
            (0xC, _) => state.program = a,
            (0xE, _) if channel != DRUMS => {
                (state.bend, state.bent) = (b, true);
                for voice in 0..VOICES {
                    let v = self.voices[voice];
                    if v.note != 0 && v.channel == channel {
                        self.set_pitch(voice, bent_pitch(v.note, b));
                    }
                }
            }
            _ => {}
        }
    }

    /// A voice for a new note (`0x5B5A9`): a free one, or else one from the first channel that has
    /// never been bent.
    fn find_voice(&self, channel: u8) -> usize {
        let taken = |c: usize| self.voices.iter().position(|v| usize::from(v.channel) == c);
        let steal = || (0..16).filter(|&c| !self.channels[c].bent).find_map(taken);
        let free = self.voices.iter().position(|v| v.note == 0);
        free.or_else(steal).unwrap_or(usize::from(channel) % VOICES)
    }

    /// Starts a note (`0x5B97D`).
    fn play(&mut self, note: u8, velocity: u8, channel: u8) {
        let voice = self.find_voice(channel);
        self.release(voice);
        // What the voice still sounds of is cut short.
        for _ in 0..5 {
            for operator in [1, 0] {
                let sustain = self.voices[voice].instrument.sustain[operator];
                self.write(0x80 + OPERATORS[voice][operator], sustain | 15);
            }
        }
        let state = self.channels[usize::from(channel)];
        let drum = channel == DRUMS;
        let instrument = if drum {
            self.banks.drums[usize::from(note & 127)]
        } else {
            self.banks.melodic[usize::from(state.program & 127)]
        };
        self.voices[voice] = Voice { note, channel, velocity, pitch: 0, instrument };
        for (operator, at) in OPERATORS[voice].into_iter().enumerate() {
            self.write(0x20 + at, instrument.flags[operator]);
            if operator == 0 {
                self.write(0x40 + at, instrument.level[0]);
            }
            self.write(0x60 + at, instrument.attack[operator]);
            self.write(0x80 + at, instrument.sustain[operator]);
            self.write(0xE0 + at, instrument.wave[operator]);
        }
        self.write(0xC0 + voice as u8, instrument.feedback);
        self.set_level(voice);
        self.set_pitch(voice, match (drum, state.bent) {
            (true, _) => pitch(instrument.note),
            (false, true) => bent_pitch(note, state.bend),
            (false, false) => pitch(note),
        });
    }

    fn set_level(&mut self, voice: usize) {
        let v = self.voices[voice];
        let volume = self.channels[usize::from(v.channel)].volume;
        self.write(0x40 + OPERATORS[voice][1], level(v.instrument.level[1], v.velocity, volume));
    }

    fn set_pitch(&mut self, voice: usize, pitch: u16) {
        self.voices[voice].pitch = pitch;
        self.write(0xA0 + voice as u8, pitch as u8);
        self.write(0xB0 + voice as u8, (pitch >> 8) as u8 | 0x20);
    }

    fn release(&mut self, voice: usize) {
        if self.voices[voice].note != 0 {
            self.voices[voice].note = 0;
            self.write(0xB0 + voice as u8, (self.voices[voice].pitch >> 8) as u8);
        }
    }
}

/// Every event but the meta ones, with when it comes, and when the song is over. In ticks.
type Score = (Vec<(u32, [u8; 3])>, u32);

fn read_score(tracks: &[u8]) -> Option<Score> {
    let (mut events, mut end) = (Vec::new(), 0);
    let mut rest = tracks;
    while rest.len() > 8 {
        let length = u32::from_be_bytes(rest[4..8].try_into().ok()?) as usize;
        let track = rest.get(8..8 + length)?;
        rest = &rest[8 + length..];
        let (mut at, mut tick, mut status) = (0, 0, 0);
        let number = |at: &mut usize| {
            let mut n = 0;
            loop {
                let b = *track.get(*at)?;
                *at += 1;
                n = n << 7 | u32::from(b & 127);
                if b < 128 {
                    return Some(n);
                }
            }
        };
        while at < track.len() {
            tick += number(&mut at)?;
            if *track.get(at)? >= 128 {
                status = track[at];
                at += 1;
            }
            match status {
                0xFF => {
                    at += 1;
                    at += number(&mut at)? as usize;
                }
                0xF0.. => at += number(&mut at)? as usize,
                0xC0..=0xDF => {
                    events.push((tick, [status, *track.get(at)?, 0]));
                    at += 1;
                }
                _ => {
                    events.push((tick, [status, *track.get(at)?, *track.get(at + 1)?]));
                    at += 2;
                }
            }
        }
        end = end.max(tick);
    }
    // Those of one moment stay in the order of their tracks.
    events.sort_by_key(|event| event.0);
    // The original gives out the channels in the order they are first heard from (`0x5C7FF`).
    let mut given = [None; 16];
    given[usize::from(DRUMS)] = Some(DRUMS);
    let mut free = (0..16).filter(|&c| c != DRUMS);
    for (_, event) in &mut events {
        let channel = &mut given[usize::from(event[0] & 15)];
        event[0] = event[0] & 0xF0 | *channel.get_or_insert_with(|| free.next().unwrap_or(15));
    }
    Some((events, end))
}

/// A song on an FM card.
pub struct FmSource {
    driver: Driver,
    events: Vec<(u32, [u8; 3])>,
    end: u32,
    ticks_per_second: u32,
    looped: bool,
    next: usize,
    /// How many samples of the song have been made, for each ear.
    made: u64,
    buffer: Vec<i16>,
    read: usize,
}

impl FmSource {
    /// Takes a standard MIDI file of the kind that [`dl_assets::midi`] makes: two beats a second.
    pub fn new(banks: Arc<Banks>, midi: &[u8], looped: bool) -> Option<Self> {
        let ticks_per_second = 2 * u32::from(u16::from_be_bytes(midi.get(12..14)?.try_into().ok()?));
        let (events, end) = read_score(&midi[14..])?;
        if end == 0 || ticks_per_second == 0 {
            return None;
        }
        Some(Self {
            driver: Driver::new(banks),
            events,
            end,
            ticks_per_second,
            looped,
            next: 0,
            made: 0,
            buffer: Vec::new(),
            read: 0,
        })
    }

    fn sample_at(&self, tick: u32) -> u64 {
        u64::from(tick) * u64::from(SAMPLE_RATE) / u64::from(self.ticks_per_second)
    }

    /// Makes the samples up to the next event. Returns whether there are any.
    fn make_more(&mut self) -> bool {
        if self.made >= self.sample_at(self.end) {
            if !self.looped {
                return false;
            }
            self.driver = Driver::new(self.driver.banks.clone());
            (self.next, self.made) = (0, 0);
        }
        while let Some(&(tick, event)) = self.events.get(self.next) {
            if self.sample_at(tick) > self.made {
                break;
            }
            self.driver.event(event);
            self.next += 1;
        }
        let until = self.events.get(self.next).map_or(self.end, |event| event.0);
        let count = (self.sample_at(until) - self.made).clamp(1, 512);
        self.made += count;
        self.buffer.resize(2 * count as usize, 0);
        self.read = 0;
        self.driver.chip.generate_stream(&mut self.buffer).is_ok()
    }
}

impl Iterator for FmSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.read >= self.buffer.len() && !self.make_more() {
            return None;
        }
        self.read += 1;
        Some(f32::from(self.buffer[self.read - 1]) / 32768.0)
    }
}

impl Source for FmSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        2
    }

    fn sample_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dl_assets::midi::HmpSong;
    use std::path::PathBuf;

    fn game_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game")
    }

    fn banks() -> Arc<Banks> {
        Arc::new(Banks::load(&game_dir()).unwrap())
    }

    #[test]
    fn the_banks_are_read_as_the_driver_does() {
        let banks = banks();
        assert_eq!((banks.melodic.len(), banks.drums.len()), (128, 128));
        // The first of MELODIC.BNK is 2 1 4 15 4 1 2 5 15 0 0 0 0, then 0 1 4 15 7 1 2 6 6 0 0 0 1.
        let first = banks.melodic[0];
        assert_eq!((first.flags, first.level), ([0x21, 0x21], [0x8F, 0x06]));
        assert_eq!((first.attack, first.sustain), ([0xF2, 0xF2], [0x45, 0x76]));
        assert_eq!((first.feedback, first.wave), (8, [0, 0]));
        assert_eq!(banks.drums[0].note, 0x23);
    }

    #[test]
    fn notes_have_their_pitch_and_bend_by_two() {
        let hertz = |pitch: u16| f64::from(pitch & 0x3FF) * 49_716.0 * f64::from(1 << (pitch >> 10)) / 1_048_576.0;
        for note in 14..=105 {
            let right = |n: f64| 440.0 * 2f64.powf((n - 69.0) / 12.0);
            let off = |pitch: u16, n: f64| (hertz(pitch) / right(n) - 1.0).abs();
            assert!(off(pitch(note), note.into()) < 0.01, "{note}");
            assert!(off(bent_pitch(note, 64), note.into()) < 0.02, "{note}");
            assert!(off(bent_pitch(note, 127), f64::from(note) + 2.0) < 0.02, "{note} up");
            // A C sharp goes down as far as a C does, in the original too.
            let down = if note % 12 == 1 { 3.0 } else { 2.0 };
            assert!(off(bent_pitch(note, 0), f64::from(note) - down) < 0.02, "{note} down");
        }
        assert!(level(0, 127, 63) < level(0, 60, 63) && level(0, 1, 1) > 60);
        assert_eq!(level(0xC5, 127, 127) & 0xC0, 0xC0);
    }

    #[test]
    fn a_note_sounds_at_its_pitch_and_ends() {
        let mut driver = Driver::new(banks());
        // A flute, which holds.
        driver.event([0xC0, 73, 0]);
        driver.event([0x90, 69, 127]);
        let mut sound = vec![0i16; 2 * 44_100];
        driver.chip.generate_stream(&mut sound).unwrap();
        let left: Vec<f64> = sound[44_100..].iter().step_by(2).map(|&s| s.into()).collect();
        let power = |hz: f64| {
            let turn = std::f64::consts::TAU * hz / 44_100.0;
            let sum = |f: fn(f64) -> f64| left.iter().enumerate().map(|(i, s)| s * f(turn * i as f64)).sum::<f64>();
            sum(f64::sin).hypot(sum(f64::cos))
        };
        let best = (200..1000).step_by(2).max_by(|&a, &b| power(a.into()).total_cmp(&power(b.into()))).unwrap();
        assert!([440, 880].iter().any(|hz: &i32| hz.abs_diff(best) < 8), "{best}");
        driver.event([0x80, 69, 0]);
        for _ in 0..4 {
            driver.chip.generate_stream(&mut sound).unwrap();
        }
        assert!(sound[44_100..].iter().all(|s| s.abs() < 40));
    }

    /// A big one overflows the main thread's stack as it is handed to the audio library.
    #[test]
    fn a_song_is_small_enough_to_pass_around() {
        assert!(std::mem::size_of::<FmSource>() < 1024, "{}", std::mem::size_of::<FmSource>());
    }

    #[test]
    fn every_song_sounds() {
        let banks = banks();
        std::thread::scope(|scope| {
            for name in ["AB", "CD", "G", "NO", "GO", "DA", "EF"] {
                let banks = banks.clone();
                scope.spawn(move || {
                    let file = std::fs::read(game_dir().join(format!("{name}F.HMP"))).unwrap();
                    let midi = HmpSong::parse(&file).unwrap().to_smf().unwrap();
                    let whole = std::env::var("SOUND_DIR").ok();
                    let seconds = if whole.is_some() { 60 } else { 8 };
                    let sound: Vec<f32> = FmSource::new(banks, &midi, false).unwrap().take(seconds * 88_200).collect();
                    let loudest = sound.iter().fold(0f32, |a, s| a.max(s.abs()));
                    let mean = (sound.iter().map(|s| s * s).sum::<f32>() / sound.len() as f32).sqrt();
                    println!("{name}: loudest {loudest:.3}, mean {mean:.3}");
                    assert!(loudest > 0.05, "{name}");
                    if let Some(dir) = whole {
                        let samples: Vec<u8> =
                            sound.iter().flat_map(|s| ((s * 32767.0) as i16).to_le_bytes()).collect();
                        std::fs::write(Path::new(&dir).join(format!("{name}.pcm")), samples).unwrap();
                    }
                });
            }
        });
    }
}
