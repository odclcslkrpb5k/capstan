//! The real helper for subtitles, behind the real watchdog. ffmpeg put the texts into the films.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "in a test, a panic is the report"
)]

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use capstan_keeper::{Speller, Why};
use capstan_talk::{Cue, Language, Place, Reason};
use capstan_time::Offset;

/// A file that is gone with the test.
struct Film(PathBuf);

impl Film {
    fn new(name: &str, bytes: &[u8]) -> Self {
        let own = std::env::temp_dir().join(format!("capstan-texts-{}-{name}", std::process::id()));
        fs::write(&own, bytes).unwrap();
        Self(own)
    }

    fn read(&self, track: Option<u8>) -> Speller {
        let program = env!("CARGO_BIN_EXE_capstan-helper").into();
        Speller::new(program, self.0.clone(), track, Duration::from_secs(5)).unwrap()
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        fs::remove_file(&self.0).unwrap();
    }
}

fn bytes(film: &str) -> Vec<u8> {
    let digits: Vec<_> = film.chars().filter_map(|own| own.to_digit(16)).collect();
    digits.chunks(2).map(|two| u8::try_from(two[0] * 16 + two[1]).unwrap()).collect()
}

fn at(thousandths: u64) -> Offset {
    Offset::from_nanos(thousandths * 1_000_000)
}

/// All of what is said from a time on: when each begins and ends, and its text.
fn told(own: &mut Speller, from: u64) -> Vec<(u64, u64, String)> {
    let time = |own: Offset| own.nanos() / 1_000_000;
    let one = |own: Cue| (time(own.from), time(own.until), own.text);
    own.cues(at(from)).unwrap().unwrap().0.into_iter().map(one).collect()
}

/// As the texts were told to ffmpeg.
fn english() -> Vec<(u64, u64, String)> {
    vec![
        (500, 1000, "Who is there?".to_owned()),
        (1000, 2000, "Nobody.\nGo on.".to_owned()),
        (1500, 2200, "Both at once.".to_owned()),
    ]
}

#[test]
fn a_film_has_the_texts_that_were_put_into_it() {
    let film = Film::new("texts.mkv", &bytes(include_str!("../films/texts.mkv.hex")));
    let mut own = film.read(Some(0));
    let its = own.texts().unwrap();
    assert_eq!((its.number, its.count, its.language), (0, 2, Language::new(*b"eng")));
    assert_eq!(told(&mut own, 0), english());
    // In the middle of two of them.
    assert_eq!(told(&mut own, 1700), english()[1..]);
    // The other is the one that is meant for all.
    let mut own = film.read(None);
    let its = own.texts().unwrap();
    assert_eq!((its.number, its.language), (1, Language::new(*b"deu")));
    let (cues, _) = own.cues(at(0)).unwrap().unwrap();
    let (place, colour) = (Place::Top, Some([255, 255, 0]));
    let (from, until, text) = (at(500), at(1000), "Wer ist da?".to_owned());
    assert_eq!(cues, [Cue { from, until, place, is_italic: false, colour, text }]);
}

/// Whichever of them is read.
#[test]
fn every_track_of_texts_has_its_language() {
    let film = Film::new("languages.mkv", &bytes(include_str!("../films/texts.mkv.hex")));
    for wanted in [None, Some(0), Some(1)] {
        let own = film.read(wanted).languages();
        assert_eq!(own, Ok([b"eng", b"deu"].map(|own| Language::new(*own)).to_vec()));
    }
}

/// MP4 has one text at a time: ffmpeg ends the one as the next begins.
#[test]
fn a_film_in_mp4_has_texts_too() {
    let film = Film::new("texts.mp4", &bytes(include_str!("../films/texts.mp4.hex")));
    let mut own = film.read(None);
    assert_eq!(own.texts().unwrap().language, Language::new(*b"fra"));
    let all = told(&mut own, 0);
    assert_eq!(all[0], english()[0]);
    assert_eq!(
        all.iter().map(|own| own.2.as_str()).collect::<Vec<_>>(),
        ["Who is there?", "Nobody.\nGo on.", "Both at once."]
    );
}

#[test]
fn a_file_of_its_own_is_read_too() {
    let text = "WEBVTT\n\n00:01.000 --> 00:02.000 line:0\nAbove\n";
    let film = Film::new("texts.vtt", text.as_bytes());
    let mut own = film.read(None);
    let its = own.texts().unwrap();
    assert_eq!((its.number, its.count, its.language), (0, 1, None));
    assert_eq!(told(&mut own, 0), [(1000, 2000, "Above".to_owned())]);
    assert_eq!(told(&mut own, 2000), []);
}

#[test]
fn where_there_are_none_it_is_said() {
    for (name, film) in [
        ("greys.mp4", bytes(include_str!("../films/greys.mp4.hex"))),
        ("noise", (0..9000_u32).map(|own| own.wrapping_mul(97).to_le_bytes()[0]).collect()),
        ("empty", Vec::new()),
    ] {
        let film = Film::new(name, &film);
        assert_eq!(film.read(None).texts(), Err(Why::Said(Reason::NoFilm)), "{name}");
    }
}
