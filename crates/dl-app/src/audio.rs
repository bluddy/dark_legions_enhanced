//! Audio playback engine for OG `.RAW` 11,025 Hz PCM SFX and `.HMP` General MIDI music via SoundFont (`.sf2`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::config::MusicMode;
use dl_assets::audio::RawPcmSound;
use crate::fm::{Banks, FmSource};
use dl_assets::midi::HmpSong;
use rodio::buffer::SamplesBuffer;
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};
use rustysynth::{MidiFile, MidiFileSequencer, SoundFont, Synthesizer, SynthesizerSettings};

const SYNTH_SAMPLE_RATE: i32 = 44_100;
const SYNTH_BLOCK_LEN: usize = 512;

/// Streaming `rodio::Source` wrapping `rustysynth::MidiFileSequencer`.
pub struct MidiSynthSource {
    sequencer: MidiFileSequencer,
    left: Vec<f32>,
    right: Vec<f32>,
    interleaved: Vec<f32>,
    cursor: usize,
}

impl MidiSynthSource {
    pub fn new(soundfont: Arc<SoundFont>, midi: Arc<MidiFile>, looped: bool) -> Result<Self, String> {
        let settings = SynthesizerSettings::new(SYNTH_SAMPLE_RATE);
        let synth = Synthesizer::new(&soundfont, &settings).map_err(|e| format!("{e:?}"))?;
        let mut sequencer = MidiFileSequencer::new(synth);
        sequencer.play(&midi, looped);
        Ok(Self {
            sequencer,
            left: vec![0.0; SYNTH_BLOCK_LEN],
            right: vec![0.0; SYNTH_BLOCK_LEN],
            interleaved: Vec::with_capacity(SYNTH_BLOCK_LEN * 2),
            cursor: 0,
        })
    }

    fn refill(&mut self) {
        self.sequencer.render(&mut self.left, &mut self.right);
        self.interleaved.clear();
        for i in 0..SYNTH_BLOCK_LEN {
            self.interleaved.push(self.left[i]);
            self.interleaved.push(self.right[i]);
        }
        self.cursor = 0;
    }
}

impl Iterator for MidiSynthSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.cursor >= self.interleaved.len() {
            if self.sequencer.end_of_sequence() {
                return None;
            }
            self.refill();
        }
        let sample = self.interleaved[self.cursor];
        self.cursor += 1;
        Some(sample)
    }
}

impl Source for MidiSynthSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        2
    }

    fn sample_rate(&self) -> u32 {
        SYNTH_SAMPLE_RATE as u32
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// Searches the `DL_SOUNDFONT` env var, then `game_dir`, then the `soundfont` folder that
/// comes with the game: beside the program, or in the source tree.
pub fn find_soundfont(game_dir: &Path) -> Option<PathBuf> {
    if let Ok(p) = std::env::var("DL_SOUNDFONT") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("soundfont")));
    let places = [
        Some(game_dir.to_path_buf()),
        beside,
        Some(PathBuf::from("soundfont")),
        Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../soundfont")),
    ];
    places.iter().flatten().find_map(|dir| first_soundfont(dir))
}

/// A soundfont's path as the launcher shows it: short for the one that comes with the game.
pub fn shown_soundfont(path: &Path) -> String {
    let ours = crate::config::packaged_dir().map(|dir| dir.join("soundfont"));
    match path.file_name() {
        Some(name) if path.parent() == ours.as_deref() => format!("./soundfont/{}", name.to_string_lossy()),
        _ => path.display().to_string(),
    }
}

fn first_soundfont(dir: &Path) -> Option<PathBuf> {
    let files = std::fs::read_dir(dir).ok()?.flatten().map(|entry| entry.path());
    files
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("sf2")))
        .min()
}

/// Maps an `.HMP` track name to the General MIDI (`*M.HMP`) or OPL FM (`*F.HMP`) variant.
pub fn hmp_track_for_mode(filename: &str, mode: MusicMode) -> String {
    let upper = filename.to_ascii_uppercase();
    if let Some(stem) = upper.strip_suffix(".HMP") {
        if stem.ends_with('F') || stem.ends_with('M') {
            let base = &stem[..stem.len() - 1];
            let suffix = match mode {
                MusicMode::GeneralMidi => 'M',
                MusicMode::Opl => 'F',
            };
            return format!("{base}{suffix}.HMP");
        }
    }
    filename.to_string()
}

/// Non-blocking SFX + SoundFont/OPL MIDI music player backed by `rodio`.
pub struct AudioEngine {
    _stream: OutputStream,
    handle: OutputStreamHandle,
    sounds: HashMap<String, RawPcmSound>,
    /// The last sound started by [`Self::play_unless_playing`], by name.
    lasting: RefCell<HashMap<(usize, String), Sink>>,
    soundfont: Option<Arc<SoundFont>>,
    fm_banks: Option<Arc<Banks>>,
    music_sink: Option<Sink>,
    pub music_volume: f32,
    pub no_music: bool,
    pub music_mode: MusicMode,
    pub sfx_volume: f32,
    /// How loud each of [`Lasting`] is to be, up to 127, and what plays it.
    loops: [(u8, Option<Sink>); 4],
    /// The last song, counted within [`SONGS`]. None has been played at first.
    song: Option<usize>,
}

/// Sounds that go on until they are told to stop: the wind over what nobody can cross (`0x55324`),
/// water (`0x551D8`), the fire in the main menu (`0x12FB8`), and what tells how loud sounds are
/// while their slider is held (`0x4974C`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lasting {
    Wind,
    Water,
    Fire,
    Volume,
}

const LASTING: [&str; 4] = ["EDGE.RAW", "WATERL.RAW", "MENUF.RAW", "VOLUME.RAW"];

/// Songs for the board (`0x52DF0`) and for fights (`0x52E00`). Both go by the same count.
/// The original's board list has CD twice and EF nowhere (`0x52DF0`); EF has the second place
/// here (BF-36).
const SONGS: [&[&str]; 2] = [&["ABF.HMP", "CDF.HMP", "EFF.HMP", "GF.HMP"], &["NOF.HMP", "GOF.HMP", "DAF.HMP"]];

impl AudioEngine {
    /// Attempts to open the default audio device, preload `.RAW` SFX, and load an `.sf2` if found.
    pub fn try_new(
        game_dir: &Path,
        explicit_sf2: Option<&Path>,
        no_music: bool,
        music_mode: MusicMode,
    ) -> Option<Self> {
        let (stream, handle) = OutputStream::try_default().ok()?;
        let mut sounds = HashMap::new();
        if let Ok(entries) = std::fs::read_dir(game_dir) {
            for ent in entries.flatten() {
                let p = ent.path();
                let is_raw = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("RAW"))
                    .unwrap_or(false);
                if is_raw {
                    if let (Some(fname), Ok(bytes)) = (
                        p.file_name().and_then(|n| n.to_str()),
                        std::fs::read(&p),
                    ) {
                        sounds.insert(fname.to_ascii_uppercase(), RawPcmSound::from_bytes(&bytes));
                    }
                }
            }
        }
        let sf_path = explicit_sf2
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .or_else(|| find_soundfont(game_dir));
        let soundfont = sf_path.and_then(|p| {
            let mut f = File::open(p).ok()?;
            SoundFont::new(&mut f).ok().map(Arc::new)
        });
        Some(Self {
            _stream: stream,
            handle,
            sounds,
            soundfont,
            fm_banks: Banks::load(game_dir).map(Arc::new),
            music_sink: None,
            music_volume: 0.6,
            no_music,
            music_mode,
            lasting: RefCell::default(),
            sfx_volume: 1.0,
            loops: Default::default(),
            song: None,
        })
    }

    /// Plays a preloaded `.RAW` sound by filename (e.g. `"BUTTON.RAW"`).
    pub fn play(&self, name: &str) {
        let Some(pcm) = self.sounds.get(&name.to_ascii_uppercase()) else {
            return;
        };
        if let Ok(sink) = Sink::try_new(&self.handle) {
            sink.set_volume(self.sfx_volume);
            sink.append(SamplesBuffer::new(1, pcm.sample_rate, pcm.to_f32_samples()));
            sink.detach();
        }
    }

    /// Has a lasting sound go on this loud (0 to 127).
    pub fn set_loop(&mut self, which: Lasting, level: u8) {
        let i = which as usize;
        if std::mem::replace(&mut self.loops[i].0, level) == level {
            return;
        }
        let volume = level as f32 / 127.0 * self.sfx_volume;
        let sink = &mut self.loops[i].1;
        if level == 0 {
            *sink = None;
        } else if let Some(sink) = sink {
            sink.set_volume(volume);
        } else if let (Some(pcm), Ok(new)) = (self.sounds.get(LASTING[i]), Sink::try_new(&self.handle)) {
            new.set_volume(volume);
            new.append(SamplesBuffer::new(1, pcm.sample_rate, pcm.to_f32_samples()).repeat_infinite());
            *sink = Some(new);
        }
    }

    /// Stops what lasts, for a fight (`0x556A0`).
    pub fn hush(&mut self) {
        // The original forgets nothing here, so water and wind stay silent after a fight until the
        // view finds more or less of them. Now they come back with the board (BF-22).
        self.loops = Default::default();
    }

    /// Sets how loud sounds are, from 0 to 1.
    pub fn set_sfx_volume(&mut self, volume: f32) {
        self.sfx_volume = volume.clamp(0.0, 1.0);
        for (level, sink) in &self.loops {
            if let Some(sink) = sink {
                sink.set_volume(*level as f32 / 127.0 * self.sfx_volume);
            }
        }
    }

    /// Plays a fighter's sound unless its last one of the same name is still going (`0x55F00`).
    /// Says whether it did.
    pub fn play_unless_playing(&self, side: usize, name: &str) -> bool {
        let mut lasting = self.lasting.borrow_mut();
        let key = (side, name.to_string());
        if lasting.get(&key).is_some_and(|sink| !sink.empty()) {
            return false;
        }
        let Some(pcm) = self.sounds.get(&name.to_ascii_uppercase()) else {
            return true;
        };
        if let Ok(sink) = Sink::try_new(&self.handle) {
            sink.set_volume(self.sfx_volume);
            sink.append(SamplesBuffer::new(1, pcm.sample_rate, pcm.to_f32_samples()));
            lasting.insert(key, sink);
        }
        true
    }

    /// Goes on to the next song, for the board (`0x53388`) or a fight (`0x534F0`).
    pub fn next_song(&mut self, game_dir: &Path, fight: bool) {
        let songs = SONGS[usize::from(fight)];
        let next = self.song.map_or(0, |last| last + 1);
        let next = if next < songs.len() { next } else { 0 };
        self.song = Some(next);
        self.play_hmp_music(game_dir, songs[next], fight);
    }

    /// Plays a piece by its name, whatever the settings say about music.
    pub fn play_piece(&mut self, game_dir: &Path, piece: &str, version: MusicMode) {
        let settings = (self.no_music, self.music_mode);
        (self.no_music, self.music_mode) = (false, version);
        self.play_hmp_music(game_dir, &format!("{piece}F.HMP"), false);
        (self.no_music, self.music_mode) = settings;
    }

    /// Plays a sound in place of the music and of the last one played this way.
    pub fn play_alone(&mut self, name: &str) {
        self.stop_music();
        if let (Some(pcm), Ok(sink)) = (self.sounds.get(name), Sink::try_new(&self.handle)) {
            sink.set_volume(self.sfx_volume);
            sink.append(SamplesBuffer::new(1, pcm.sample_rate, pcm.to_f32_samples()));
            self.music_sink = Some(sink);
        }
    }

    pub fn stop_music(&mut self) {
        self.music_sink = None;
    }

    pub fn has_soundfont(&self) -> bool {
        self.soundfont.is_some()
    }

    /// Whether any song has been played yet.
    pub fn has_begun(&self) -> bool {
        self.song.is_some()
    }

    /// Goes on to the next song for the board if the last one is over (`0x53368`).
    pub fn keep_music_going(&mut self, game_dir: &Path) {
        if !self.no_music && self.music_sink.as_ref().is_some_and(Sink::empty) {
            self.next_song(game_dir, false);
        }
    }

    /// Plays a song. Those for General MIDI are marked to be repeated for good; those for FM come to
    /// an end unless `again`.
    fn play_hmp_music(&mut self, game_dir: &Path, filename: &str, again: bool) {
        if self.no_music {
            if let Some(old) = self.music_sink.take() {
                old.stop();
            }
            return;
        }
        let mode = if self.soundfont.is_some() { self.music_mode } else { MusicMode::Opl };
        let resolved = hmp_track_for_mode(filename, mode);
        let bytes = std::fs::read(game_dir.join(&resolved))
            .or_else(|_| std::fs::read(game_dir.join(filename)));
        let Ok(bytes) = bytes else {
            return;
        };
        let Ok(song) = HmpSong::parse(&bytes) else {
            return;
        };
        let Ok(smf) = song.to_smf() else {
            return;
        };
        // Without a soundfont, General MIDI is played by the FM card.
        let midi_file = match (self.music_mode, &self.soundfont) {
            (MusicMode::GeneralMidi, Some(soundfont)) => {
                let file = MidiFile::new(&mut Cursor::new(&smf)).ok();
                file.and_then(|file| MidiSynthSource::new(soundfont.clone(), Arc::new(file), true).ok())
            }
            _ => None,
        };
        let Ok(sink) = Sink::try_new(&self.handle) else { return };
        sink.set_volume(self.music_volume);
        if let Some(source) = midi_file {
            sink.append(source);
        } else if let Some(source) = self.fm_banks.clone().and_then(|banks| FmSource::new(banks, &smf, again)) {
            sink.append(source);
        } else {
            return;
        }
        self.music_sink = Some(sink);
    }

    /// Adjusts music volume (`0.0..=1.0`) and updates any active `music_sink`.
    pub fn adjust_music_volume(&mut self, delta: f32) -> f32 {
        self.music_volume = (self.music_volume + delta).clamp(0.0, 1.0);
        if let Some(sink) = &self.music_sink {
            sink.set_volume(self.music_volume);
        }
        self.music_volume
    }
}

/// How loud water (`0x551D8`) and wind (`0x55324`) are with this many tiles of it in view, up to 127.
pub fn loudness(water: usize, wind: usize) -> (u8, u8) {
    ((4 * water.min(32)).saturating_sub(1) as u8, 6 * wind.min(21) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_pcm_to_samples_buffer_is_valid() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        let bytes = std::fs::read(game_dir.join("BUTTON.RAW")).expect("read BUTTON.RAW");
        let pcm = RawPcmSound::from_bytes(&bytes);
        let buf = SamplesBuffer::new(1, pcm.sample_rate, pcm.to_f32_samples());
        assert_eq!(rodio::Source::channels(&buf), 1);
        assert_eq!(rodio::Source::sample_rate(&buf), 11_025);
    }

    #[test]
    fn rustysynth_parses_converted_hmp_midi() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        assert_eq!(hmp_track_for_mode("GM.HMP", MusicMode::Opl), "GF.HMP");
        assert_eq!(hmp_track_for_mode("GF.HMP", MusicMode::GeneralMidi), "GM.HMP");

        let bytes = std::fs::read(game_dir.join("GM.HMP")).expect("read GM.HMP");
        let song = HmpSong::parse(&bytes).expect("parse GM.HMP");
        let smf = song.to_smf().expect("convert GM.HMP to SMF");
        let midi = MidiFile::new(&mut Cursor::new(smf.clone())).expect("rustysynth parses converted SMF");
        assert!(midi.get_length() > 0.0);

    }

    #[test]
    fn the_board_gets_louder_with_water_and_wind() {
        let game_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../game");
        assert_eq!(loudness(0, 0), (0, 0));
        assert_eq!(loudness(10, 10), (39, 60));
        assert_eq!(loudness(49, 49), (127, 126));
        for name in SONGS.concat().iter().chain(&LASTING) {
            assert!(game_dir.join(name).exists(), "{name}");
        }
    }
}
