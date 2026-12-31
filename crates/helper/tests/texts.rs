//! The real helper for subtitles, behind the real watchdog. ffmpeg put the texts into the films.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::panic,
    reason = "in a test, a panic is the report"
)]

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use capstan_keeper::{Seen, Speller, Why};
use capstan_talk::{Cue, Drawing, Language, Listed, Place, Reason};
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

fn texts(own: &mut Speller, from: u64) -> Vec<Cue> {
    match own.look(at(from)).unwrap().unwrap().0 {
        Seen::Texts(own) => own,
        Seen::Drawing(_) => panic!("these are no texts"),
    }
}

/// All of what is said from a time on: when each begins and ends, and its text.
fn told(own: &mut Speller, from: u64) -> Vec<(u64, u64, String)> {
    let time = |own: Offset| own.nanos() / 1_000_000;
    let one = |own: Cue| (time(own.from), time(own.until), own.text);
    texts(own, from).into_iter().map(one).collect()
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
    let cues = texts(&mut own, 0);
    let (place, colour) = (Place::Top, Some([255, 255, 0]));
    let (from, until, text) = (at(500), at(1000), "Wer ist da?".to_owned());
    assert_eq!(cues, [Cue { from, until, place, is_italic: false, colour, text }]);
}

/// Whichever of them is read.
#[test]
fn every_track_of_texts_has_its_language() {
    let film = Film::new("languages.mkv", &bytes(include_str!("../films/texts.mkv.hex")));
    for wanted in [None, Some(0), Some(1)] {
        let own = film.read(wanted).listed();
        let wanted = [b"eng", b"deu"].map(|own| {
            let language = Language::new(*own);
            Listed { language, is_drawn: false, is_forced: false }
        });
        assert_eq!(own, Ok(wanted.to_vec()));
    }
}

/// Which of them are forced, in the film: the second here.
#[test]
fn a_track_of_texts_that_is_forced_is_known() {
    let film = Film::new("forced.mkv", &bytes(include_str!("../films/texts-forced.mkv.hex")));
    let own = film.read(None).listed().unwrap();
    assert_eq!(own.iter().map(|own| own.is_forced).collect::<Vec<_>>(), [false, true]);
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

/// What is seen at a time, in thousandths of a second, and until when it says that nothing changes.
fn seen(own: &mut Speller, from: u64) -> (Option<Drawing>, u64) {
    match own.look(at(from)).unwrap().unwrap() {
        (Seen::Drawing(own), until) => (own, until.nanos() / 1_000_000),
        (Seen::Texts(_), _) => panic!("these are no pictures"),
    }
}

/// White in a frame of black, and three dots of its first corner are clear. The parts are at (30, 60) and, forced, at (8, 4), of a frame of 160 by 90.
/// From a second to the next: the first; nothing; both; both with other colours, by a packet that says no more than that; nothing; the second; nothing.
#[test]
fn subtitles_of_discs_are_seen_as_they_are_meant() {
    const LOW: ((u16, u16), (u16, u16), bool) = ((30, 60), (40, 20), false);
    const HIGH: ((u16, u16), (u16, u16), bool) = ((8, 4), (24, 12), true);
    for (name, film) in [
        ("discs.mkv", include_str!("../films/pictures.mkv.hex")),
        ("discs.m2ts", include_str!("../films/pictures.m2ts.hex")),
        ("discs.sup", include_str!("../films/pictures.sup.hex")),
    ] {
        let film = Film::new(name, &bytes(film));
        let mut own = film.read(None);
        let its = own.texts().unwrap();
        assert_eq!((its.number, its.count), (0, 1), "{name}");
        let first = if name == "discs.sup" { 1000 } else { 0 };
        // Forth, and then back.
        for (second, wanted, white) in [
            (0, &[LOW][..], 255),
            (1, &[], 0),
            (2, &[LOW, HIGH], 255),
            (3, &[LOW, HIGH], 0),
            (4, &[], 0),
            (5, &[HIGH], 255),
            (3, &[LOW, HIGH], 0),
            (0, &[LOW], 255),
        ] {
            let from = first + second * 1000;
            for at in [from, from + 500, from + 999] {
                let (own, until) = seen(&mut own, at);
                assert_eq!(until, from + 1000, "{name} at {at}");
                let Some(own) = own else {
                    assert!(wanted.is_empty(), "{name}: nothing at {at}");
                    continue;
                };
                assert_eq!(own.frame, (160, 90));
                let parts: Vec<_> =
                    own.parts.iter().map(|own| (own.at, own.size, own.is_forced)).collect();
                assert_eq!(parts, wanted, "{name} at {at}");
                // By BT.601, as for all that are as small.
                let colours = [
                    [0; 4],
                    [white, white, white, if white == 0 { 128 } else { 255 }],
                    [0, 0, 0, 255],
                ];
                for own_part in &own.parts {
                    for (place, dot) in own_part.dots.iter().enumerate() {
                        let (wide, high) =
                            (usize::from(own_part.size.0), usize::from(own_part.size.1));
                        let (x, y) = (place % wide, place / wide);
                        let is_edge = x == 0 || y == 0 || x == wide - 1 || y == high - 1;
                        let wanted = colours[if x + y < 3 {
                            0
                        } else if is_edge {
                            2
                        } else {
                            1
                        }];
                        assert_eq!(
                            own.colours[usize::from(*dot)],
                            wanted,
                            "{name} at {at}: {x}, {y}"
                        );
                    }
                }
            }
        }
    }
}

/// As ffmpeg makes them of the first and the third of those above. It has one picture of all that is seen at once.
#[test]
fn subtitles_of_dvds_are_seen_too() {
    let film = Film::new("dvd.mkv", &bytes(include_str!("../films/pictures-dvd.mkv.hex")));
    let mut own = film.read(None);
    for (at, place, size) in [(500, (30, 60), (40, 20)), (2500, (8, 4), (62, 76))] {
        let drawn = seen(&mut own, at).0.unwrap();
        assert_eq!((drawn.frame, drawn.parts.len()), ((160, 90), 1), "at {at}");
        let part = &drawn.parts[0];
        assert_eq!((part.at, part.size), (place, size), "at {at}");
        let colour =
            |x: usize, y: usize| drawn.colours[usize::from(part.dots[y * usize::from(size.0) + x])];
        // What is within the lower of both, and in its edge.
        let (x, y) = (usize::from(size.0) - 20, usize::from(size.1) - 10);
        assert_eq!(colour(x, y), [255, 255, 255, 255], "at {at}");
        assert_eq!(colour(x, usize::from(size.1) - 1), [0, 0, 0, 255], "at {at}");
    }
}
