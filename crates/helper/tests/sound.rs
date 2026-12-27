//! The real helper for sound behind the real listener: what is heard at a time is what the film has there.
//!
//! The films are silent for one second. From then on they have a tone of 1000 Hz, left a quarter as loud as
//! can be, and right half of that; or, in the one with six channels, in the centre alone. ffmpeg, which
//! made them, hears it begin within two samples of 48,000.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "in a test, a panic is the report"
)]

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use capstan_keeper::{Listener, Why};
use capstan_talk::{BLOCK, Language, Reason};

const STEREO: &str = include_str!("../films/ac3.mp4.hex");
const SIX: &str = include_str!("../films/eac3.mp4.hex");
const SILENT: &str = include_str!("../films/greys.mp4.hex");

/// Samples a second of all of them.
const RATE: u64 = 48_000;

/// Blocks that hold all of a film, and some after it.
const ALL: u64 = 32;

fn bytes(film: &str) -> Vec<u8> {
    let digits: Vec<_> = film.chars().filter_map(|own| own.to_digit(16)).collect();
    digits.chunks(2).map(|two| u8::try_from(two[0] * 16 + two[1]).unwrap()).collect()
}

/// A film in a file that is gone with the test.
struct Film(PathBuf);

impl Film {
    fn new(name: &str, bytes: &[u8]) -> Self {
        let own = std::env::temp_dir().join(format!("capstan-sound-{}-{name}", std::process::id()));
        fs::write(&own, bytes).unwrap();
        Self(own)
    }

    fn listen(&self) -> Listener {
        self.listen_to(None)
    }

    fn listen_to(&self, track: Option<u8>) -> Listener {
        let program = env!("CARGO_BIN_EXE_capstan-helper").into();
        Listener::new(program, self.0.clone(), track, Duration::from_secs(5)).unwrap()
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        fs::remove_file(&self.0).unwrap();
    }
}

fn long() -> u64 {
    u64::try_from(BLOCK).unwrap()
}

/// All of a film from its beginning.
fn all(listener: &mut Listener) -> Vec<f32> {
    (0..ALL).flat_map(|own| listener.block(own * long()).unwrap()).collect()
}

/// One channel.
fn side(all: &[f32], own: usize) -> Vec<f32> {
    all.iter().skip(own).step_by(2).copied().collect()
}

fn loudest(all: &[f32]) -> f32 {
    all.iter().fold(0.0, |most, own| own.abs().max(most))
}

/// The tone is where it belongs, and as loud on each side as it should be.
fn has_the_tone(name: &str, film: &str, loud: [f32; 2], from: usize) {
    let film = Film::new(name, &bytes(film));
    let mut listener = film.listen();
    assert_eq!(listener.track().map(|own| u64::from(own.rate.get())), Ok(RATE));
    let all = all(&mut listener);
    for (own, loud) in loud.into_iter().enumerate() {
        let side = side(&all, own);
        let second = usize::try_from(RATE).unwrap();
        let begins = side.iter().position(|own| own.abs() > loud / 12.0).unwrap();
        assert!(begins.abs_diff(from) <= 4, "{name}: begins at {begins}");
        // From a tenth of a second on: half a second of the tone, by how often it goes up through zero.
        let tone = &side[from + second / 10..from + second / 10 * 6];
        let ups = tone.windows(2).filter(|own| own[0] < 0.0 && own[1] >= 0.0).count();
        assert!((499..=501).contains(&ups), "{name}: {ups}");
        let most = loudest(tone);
        assert!((most / loud - 1.0).abs() < 0.1, "{name}: {most} for {loud}");
        // The tone ends after one and a half seconds, and at most two frames, the longest of which have 2048 samples.
        assert_eq!(loudest(&side[from + second / 2 * 3 + 4096..]).to_bits(), 0, "{name}");
    }
}

/// How loud the centre is where a film has six channels: less, so that they never sum up to too much.
const SHARE: f32 = std::f32::consts::FRAC_1_SQRT_2 / (1.0 + 2.0 * std::f32::consts::FRAC_1_SQRT_2);

#[test]
fn sound_is_where_the_film_has_it() {
    has_the_tone("stereo", STEREO, [0.25, 0.125], 48_000);
    has_the_tone("six", SIX, [0.25 * SHARE; 2], 48_000);
}

/// The last two are made by an encoder that begins later than it says, and ffmpeg hears their tone at 51,010 and
/// 52,034.
#[cfg(feature = "aac")]
#[test]
fn aac_is_where_the_film_has_it() {
    has_the_tone("aac", AAC[0], [0.25, 0.125], 48_000);
    has_the_tone("aac-six", AAC[1], [0.25 * SHARE; 2], 48_000);
    has_the_tone("aac-high", AAC[2], [0.25, 0.125], 51_010);
    has_the_tone("aac-split", AAC[3], [0.25, 0.125], 52_034);
}

#[cfg(feature = "aac")]
const AAC: [&str; 4] = [
    include_str!("../films/aac.mp4.hex"),
    include_str!("../films/aac-six.mp4.hex"),
    include_str!("../films/aac-high.mp4.hex"),
    include_str!("../films/aac-split.mp4.hex"),
];

#[cfg(feature = "aac")]
#[test]
fn aac_is_the_same_from_wherever_it_begins() {
    is_the_same_from_anywhere("aac-from", AAC[0], 0.0);
    is_the_same_from_anywhere("aac-from-six", AAC[1], 0.0);
    // High sounds are made from all that was before, whose last digits stay: 68 dB less than the tone.
    is_the_same_from_anywhere("aac-from-high", AAC[2], 1e-4);
    is_the_same_from_anywhere("aac-from-split", AAC[3], 1e-4);
}

/// Many files have half of it for HE-AAC, as is true of the low sounds alone.
#[cfg(feature = "aac")]
#[test]
fn how_many_samples_a_second_is_told_by_the_sound() {
    for (name, film) in [("half", AAC[2]), ("half-split", AAC[3])] {
        let mut film = bytes(film);
        // It is a number of 16 bits before the point and 16 after, 28 bytes after where the name begins.
        let at = film.windows(4).position(|own| own == b"mp4a").unwrap() + 28;
        assert_eq!(film[at..at + 4], (48_000_u32 << 16).to_be_bytes(), "{name}");
        film[at..at + 4].copy_from_slice(&(24_000_u32 << 16).to_be_bytes());
        let film = Film::new(name, &film);
        assert_eq!(film.listen().track().map(|own| u64::from(own.rate.get())), Ok(RATE), "{name}");
    }
}

/// Films name MP2 and MP3 as they name AAC, and a number tells them apart.
#[test]
fn mp2_mp3_and_opus_are_where_the_film_has_them() {
    has_the_tone("mp2", MP2, [0.25, 0.125], 48_000);
    has_the_tone("mp3", MP3, [0.25, 0.125], 48_000);
    has_the_tone("opus", OPUS[0], [0.25, 0.125], 48_000);
    has_the_tone("opus-six", OPUS[1], [0.25 * SHARE; 2], 48_000);
}

const MP2: &str = include_str!("../films/mp2.mp4.hex");
const MP3: &str = include_str!("../films/mp3.mp4.hex");
const OPUS: [&str; 2] =
    [include_str!("../films/opus.mp4.hex"), include_str!("../films/opus-six.mp4.hex")];

#[test]
fn mp2_mp3_and_opus_are_the_same_from_wherever_they_begin() {
    is_the_same_from_anywhere("mp2-from", MP2, 0.0);
    is_the_same_from_anywhere("mp3-from", MP3, 0.0);
    // What was before fades, and never quite ends.
    is_the_same_from_anywhere("opus-from", OPUS[0], 1e-6);
    is_the_same_from_anywhere("opus-from-six", OPUS[1], 1e-6);
}

/// Its packets lie among those of the pictures.
#[test]
fn sound_in_packets_is_where_the_film_has_it() {
    for (name, film) in PACKED {
        has_the_tone(name, film, [0.25, 0.125], 48_000);
        is_the_same_from_anywhere(&format!("{name}-from"), film, 0.0);
    }
}

/// It says itself what it is there, and no other box does.
#[cfg(feature = "aac")]
#[test]
fn aac_in_packets_is_where_the_film_has_it() {
    let film = include_str!("../films/h264.ts.hex");
    has_the_tone("h264.ts", film, [0.25, 0.125], 48_000);
    is_the_same_from_anywhere("h264.ts-from", film, 0.0);
}

const PACKED: [(&str, &str); 3] = [
    ("mpeg2.ts", include_str!("../films/mpeg2.ts.hex")),
    ("mpeg2.mpg", include_str!("../films/mpeg2.mpg.hex")),
    ("mpeg1.mpg", include_str!("../films/mpeg1.mpg.hex")),
];

/// What is under AAC's name and is neither that nor MPEG sound is not taken for one of them.
#[test]
fn sound_of_no_known_kind_is_not_taken_for_noise() {
    let mut film = bytes(MP3);
    // The number of the kind, after what else its box has: 0x6B is MPEG-1 sound.
    let esds = film.windows(4).position(|own| own == b"esds").unwrap();
    let at = esds + film[esds..].iter().position(|own| *own == 0x6B).unwrap();
    film[at] = 0xE1;
    let film = Film::new("kind", &film);
    assert_eq!(film.listen().track(), Err(Why::Said(Reason::Unsupported)));
}

#[cfg(not(feature = "aac"))]
#[test]
fn a_build_without_aac_says_so() {
    let film = Film::new("aac-none", &bytes(include_str!("../films/aac.mp4.hex")));
    assert_eq!(film.listen().track(), Err(Why::Said(Reason::Unsupported)));
}

/// Wherever it begins, it is to the bit what is heard there by who hears all of the film.
#[test]
fn sound_is_the_same_from_wherever_it_begins() {
    is_the_same_from_anywhere("from", STEREO, 0.0);
    is_the_same_from_anywhere("from-six", SIX, 0.0);
}

fn is_the_same_from_anywhere(name: &str, film: &str, most: f32) {
    let film = Film::new(name, &bytes(film));
    let mut listener = film.listen();
    let all = all(&mut listener);
    for from in [0, 1, 1279, 1280, 1281, 47_000, 48_000, 60_001, 60_001, 30_000, 118_000] {
        // Two in a row, the second of which goes on from the first.
        for from in [from, from + long()] {
            let at = usize::try_from(from * 2).unwrap();
            let own = listener.block(from).unwrap();
            let off = own.iter().zip(&all[at..at + BLOCK * 2]).map(|(own, all)| own - all);
            let off = loudest(&off.collect::<Vec<_>>());
            assert!(off <= most, "{name}: {off} from {from}");
        }
    }
    assert_eq!(loudest(&listener.block(u64::MAX).unwrap()).to_bits(), 0);
}

#[test]
fn a_film_with_nothing_to_hear_says_so() {
    let cut = bytes(STEREO);
    let mut unknown = cut.clone();
    let at = unknown.windows(4).position(|own| own == b"ac-3").unwrap();
    unknown[at..at + 4].copy_from_slice(b"zz-3");
    for (name, film, reason) in [
        ("silent", bytes(SILENT), Reason::NoFilm),
        ("unknown", unknown, Reason::Unsupported),
        ("text", b"This is no film, but a line of text.".repeat(9), Reason::NoFilm),
        ("cut", cut[..200].to_vec(), Reason::Damaged),
    ] {
        let film = Film::new(name, &film);
        assert_eq!(film.listen().track(), Err(Why::Said(reason)), "{name}");
    }
    let program = env!("CARGO_BIN_EXE_capstan-helper").into();
    let mut gone = Listener::new(program, "/nowhere".into(), None, Duration::from_secs(5)).unwrap();
    assert_eq!(gone.track(), Err(Why::Said(Reason::Unreadable)));
}

/// What is broken costs what it is part of, and the rest is heard.
#[test]
fn damage_is_heard_only_where_it_is() {
    let whole = Film::new("whole", &bytes(STEREO));
    let all = all(&mut whole.listen());
    let mut broken = bytes(STEREO);
    // The film's last samples are the last bytes of its file: some of the end are spoilt.
    let end = broken.len() - 4000;
    broken[end..end + 900].fill(0x55);
    let broken = Film::new("broken", &broken);
    let mut listener = broken.listen();
    let own: Vec<f32> = (0..ALL).flat_map(|own| listener.block(own * long()).unwrap()).collect();
    let other = own.iter().zip(&all).filter(|(own, all)| own.to_bits() != all.to_bits()).count();
    // No more than the frames that were hit, and one after them.
    assert!((1..=1536 * 2 * 6).contains(&other), "{other}");
}

/// Four tracks: a tone in English; one in FLAC, which is not there yet; silence in German, which is the one that is meant for all; and
/// a tone in no language, whose right side is the louder one.
#[test]
fn each_track_can_be_heard_that_can_be_played() {
    let film = Film::new("tracks", &bytes(include_str!("../films/tracks.mp4.hex")));
    let [english, german] = [*b"eng", *b"ger"].map(Language::new);
    for (wanted, number, language, loud) in [
        (None, 1, german, [0.0, 0.0]),
        (Some(0), 0, english, [0.25, 0.125]),
        (Some(1), 1, german, [0.0, 0.0]),
        (Some(2), 2, None, [0.125, 0.25]),
        // There is none, so it is as if nobody had chosen.
        (Some(3), 1, german, [0.0, 0.0]),
    ] {
        let mut listener = film.listen_to(wanted);
        let own = listener.track().unwrap();
        assert_eq!((own.number, own.count, own.language), (number, 3, language), "{wanted:?}");
        let all = all(&mut listener);
        for (own, loud) in loud.into_iter().enumerate() {
            let most = loudest(&side(&all, own));
            assert!((most - loud).abs() < 0.03, "{wanted:?}: {most} for {loud}");
        }
    }
}

/// An encoder's first samples come before the sound. Here both begin so much later that there is room for them: 256 samples of AC-3, and
/// 1024 of AAC. With Opus the film says instead that they are not to be heard.
#[test]
fn sound_in_matroska_is_where_the_film_has_it() {
    let film = include_str!("../films/greys.mkv.hex");
    has_the_tone("ac3.mkv", film, [0.25, 0.125], 48_256);
    is_the_same_from_anywhere("ac3.mkv-from", film, 0.0);
    let film = include_str!("../films/greys.webm.hex");
    has_the_tone("opus.webm", film, [0.25, 0.125], 48_000);
    #[cfg(feature = "aac")]
    has_the_tone("aac.mkv", include_str!("../films/h264.mkv.hex"), [0.25, 0.125], 49_024);
}
