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
use capstan_talk::{BLOCK, Reason};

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
        let program = env!("CARGO_BIN_EXE_capstan-helper").into();
        Listener::new(program, self.0.clone(), Duration::from_secs(5)).unwrap()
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

#[test]
fn sound_is_where_the_film_has_it() {
    // A film's six channels are made less loud, so that they never sum up to too much.
    let share = std::f32::consts::FRAC_1_SQRT_2 / (1.0 + 2.0 * std::f32::consts::FRAC_1_SQRT_2);
    for (name, film, loud) in
        [("stereo", STEREO, [0.25, 0.125]), ("six", SIX, [0.25 * share, 0.25 * share])]
    {
        let film = Film::new(name, &bytes(film));
        let mut listener = film.listen();
        assert_eq!(listener.rate().map(|own| u64::from(own.get())), Ok(RATE));
        let all = all(&mut listener);
        for (own, loud) in loud.into_iter().enumerate() {
            let side = side(&all, own);
            let second = usize::try_from(RATE).unwrap();
            let begins = side.iter().position(|own| own.abs() > loud / 12.0).unwrap();
            assert!(begins.abs_diff(second) <= 4, "{name}: begins at {begins}");
            // From a tenth of a second on: half a second of the tone, by how often it goes up through zero.
            let tone = &side[second + second / 10..second + second / 10 * 6];
            let ups = tone.windows(2).filter(|own| own[0] < 0.0 && own[1] >= 0.0).count();
            assert!((499..=501).contains(&ups), "{name}: {ups}");
            let most = loudest(tone);
            assert!((most / loud - 1.0).abs() < 0.1, "{name}: {most} for {loud}");
            // The film ends after two and a half seconds and at most a frame.
            assert_eq!(loudest(&side[second / 2 * 5 + 1536..]).to_bits(), 0, "{name}");
        }
    }
}

/// Wherever it begins, it is to the bit what is heard there by who hears all of the film.
#[test]
fn sound_is_the_same_from_wherever_it_begins() {
    for (name, film) in [("from", STEREO), ("from-six", SIX)] {
        let film = Film::new(name, &bytes(film));
        let mut listener = film.listen();
        let all = all(&mut listener);
        for from in [0, 1, 1279, 1280, 1281, 47_000, 48_000, 60_001, 60_001, 30_000, 118_000] {
            // Two in a row, the second of which goes on from the first.
            for from in [from, from + long()] {
                let at = usize::try_from(from * 2).unwrap();
                let own = listener.block(from).unwrap();
                assert!(own == all[at..at + BLOCK * 2], "{name}: from {from}");
            }
        }
        assert_eq!(loudest(&listener.block(u64::MAX).unwrap()).to_bits(), 0);
    }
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
        assert_eq!(film.listen().rate(), Err(Why::Said(reason)), "{name}");
    }
    let program = env!("CARGO_BIN_EXE_capstan-helper").into();
    let mut gone = Listener::new(program, "/nowhere".into(), Duration::from_secs(5)).unwrap();
    assert_eq!(gone.rate(), Err(Why::Said(Reason::Unreadable)));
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
