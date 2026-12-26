//! The real helper behind the real keeper, on real films: the picture that is wanted is the one that
//! comes, and files of any kind end in an answer.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "in a test, a panic is the report"
)]

use std::fs::{self, File};
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use capstan_keeper::{Event, Keeper, Setup, Why};
use capstan_talk::{Buffer, Reason, Size, Which, Wish};
use capstan_time::Offset;
use rustix::fs::MemfdFlags;

const LONG: Duration = Duration::from_secs(20);

/// 60 pictures of one grey each, 24000 in 1001 seconds; decoding can begin at each 20th.
const GREYS: &str = include_str!("../films/greys.hex");

/// Red and green over blue and white, as BT.709 has them.
const QUARTERS: &str = include_str!("../films/quarters.hex");

/// The bytes of a film, which is stored as text so that the gate can look for hidden characters.
fn bytes(film: &str) -> Vec<u8> {
    let digits: Vec<_> = film.chars().filter_map(|own| own.to_digit(16)).collect();
    digits.chunks(2).map(|two| u8::try_from(two[0] * 16 + two[1]).unwrap()).collect()
}

struct Player {
    keeper: Keeper,
    heard: Receiver<Event>,
    buffers: [File; 4],
}

impl Player {
    fn new(film: &Path) -> Self {
        let program = env!("CARGO_BIN_EXE_capstan-helper").into();
        let buffers =
            [0; 4].map(|_| File::from(rustix::fs::memfd_create("b", MemfdFlags::CLOEXEC).unwrap()));
        let theirs = buffers.each_ref().map(|own| OwnedFd::from(own.try_clone().unwrap()));
        let (say, heard) = channel();
        let patience = Duration::from_secs(5);
        let setup = Setup { program, film: film.into(), buffers: theirs, patience };
        let keeper = Keeper::start(setup, move |event| say.send(event).unwrap_or(())).unwrap();
        Self { keeper, heard, buffers }
    }

    fn hear(&self) -> Event {
        self.heard.recv_timeout(LONG).unwrap()
    }

    fn want(&self, number: u64, at: u64, which: Which, (width, height): (u32, u32)) {
        let buffer = Buffer::new(u8::try_from(number % 4).unwrap()).unwrap();
        let (at, size) = (Offset::from_nanos(at), Size::new(width, height).unwrap());
        self.keeper.want(Wish { number, at, which, buffer, size });
    }

    /// The pixels of a picture, its times, and nothing else heard before it.
    fn picture(&self, number: u64, size: (u32, u32)) -> (Vec<u8>, u64, u64) {
        let Event::Shown { number: shown, from, until, .. } = self.hear() else {
            panic!("no picture")
        };
        assert_eq!(shown, number);
        let mut pixels = vec![0; usize::try_from(size.0 * size.1 * 4).unwrap()];
        self.buffers[usize::try_from(number % 4).unwrap()].read_exact_at(&mut pixels, 0).unwrap();
        (pixels, from.nanos(), until.nanos())
    }
}

/// A folder that is gone with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let own =
            std::env::temp_dir().join(format!("capstan-helper-{}-{name}", std::process::id()));
        fs::create_dir(&own).unwrap();
        Self(own)
    }

    fn film(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let own = self.0.join(name);
        fs::write(&own, bytes).unwrap();
        own
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

/// The first nanosecond of a picture.
fn begins(number: u64) -> u64 {
    (number * 1001 * 1_000_000_000).div_ceil(24_000)
}

/// Which picture this is, by its grey.
fn number_of(pixels: &[u8]) -> u64 {
    let light = f64::from(pixels[0]) * 219.0 / 255.0 + 16.0;
    let number = ((light - 20.0) / 3.0).round();
    (0..60_u32).find(|own| (f64::from(*own) - number).abs() < 0.5).map(u64::from).unwrap()
}

#[test]
fn each_time_has_its_picture() {
    let folder = Folder::new("exact");
    let player = Player::new(&folder.film("greys", &bytes(GREYS)));
    let size = Size::new(64, 48).unwrap();
    assert_eq!(player.hear(), Event::Film { size, length: Offset::from_nanos(begins(60)) });
    // Its first moment, its last, forwards, backwards, across where decoding begins, and past the end.
    let wanted = [0, 1, 2, 19, 20, 21, 59, 40, 39, 5, 5, 45, 0, 58];
    let mut number = 0;
    for picture in wanted {
        for at in [begins(picture), begins(picture + 1) - 1] {
            number += 1;
            player.want(number, at, Which::Exact, (64, 48));
            let (pixels, from, until) = player.picture(number, (64, 48));
            assert_eq!(number_of(&pixels), picture, "at {at}");
            assert_eq!((from, until), (begins(picture), begins(picture + 1)));
            assert!(pixels.chunks(4).all(|own| own == &pixels[..4]));
        }
    }
    player.want(number + 1, u64::MAX, Which::Exact, (64, 48));
    assert_eq!(number_of(&player.picture(number + 1, (64, 48)).0), 59);
}

/// While the shuttle is dragged, a picture near by will do, and says which it is.
#[test]
fn a_picture_near_by_says_its_own_time() {
    let folder = Folder::new("near");
    let player = Player::new(&folder.film("greys", &bytes(GREYS)));
    player.hear();
    for (number, (wanted, shown)) in [(39, 20), (1, 0), (0, 0), (59, 40)].into_iter().enumerate() {
        let number = u64::try_from(number).unwrap() + 1;
        player.want(number, begins(wanted), Which::Near, (64, 48));
        let (pixels, from, _) = player.picture(number, (64, 48));
        let own = number_of(&pixels);
        assert_eq!(from, begins(own));
        assert!(own == shown || own == wanted, "{own} for {wanted}");
    }
}

#[test]
fn colours_are_right_at_any_size() {
    let folder = Folder::new("colours");
    let player = Player::new(&folder.film("quarters", &bytes(QUARTERS)));
    player.hear();
    for (number, (width, height)) in
        [(64, 48), (640, 360), (33, 77), (8, 8)].into_iter().enumerate()
    {
        let number = u64::try_from(number).unwrap() + 1;
        player.want(number, 0, Which::Exact, (width, height));
        let (pixels, ..) = player.picture(number, (width, height));
        for (x, y, wanted) in [
            (width / 4, height / 4, [0, 0, 255]),
            (width * 3 / 4, height / 4, [0, 255, 0]),
            (width / 4, height * 3 / 4, [255, 0, 0]),
            (width * 3 / 4, height * 3 / 4, [255, 255, 255]),
        ] {
            let at = usize::try_from((y * width + x) * 4).unwrap();
            let own = &pixels[at..at + 3];
            let near = own.iter().zip(&wanted).all(|(a, b)| a.abs_diff(*b) <= 12);
            assert!(near, "{own:?} is not {wanted:?} at {x}, {y} of {width}, {height}");
        }
    }
}

/// Only the last of many wishes counts.
#[test]
fn a_newer_wish_replaces_the_others() {
    let folder = Folder::new("newer");
    let player = Player::new(&folder.film("greys", &bytes(GREYS)));
    player.hear();
    for number in 1..=200 {
        player.want(number, begins(number % 60), Which::Exact, (64, 48));
    }
    loop {
        let Event::Shown { number, from, .. } = player.hear() else { panic!("no picture") };
        assert_eq!(from.nanos(), begins(number % 60));
        if number == 200 {
            return;
        }
    }
}

#[test]
fn what_is_no_film_is_said_to_be_none() {
    let folder = Folder::new("none");
    let greys = bytes(GREYS);
    let mut other = greys.clone();
    other[8..12].copy_from_slice(b"VP90");
    for (name, own, reason) in [
        ("empty", &[][..], Reason::NoFilm),
        ("text", &[b'a'; 5000][..], Reason::NoFilm),
        ("header", &greys[..32], Reason::NoFilm),
        ("vp9", &other, Reason::Unsupported),
    ] {
        let player = Player::new(&folder.film(name, own));
        assert_eq!(player.hear(), Event::Over(Why::Said(reason)), "{name}");
    }
    for path in [folder.0.join("absent"), folder.0.clone(), PathBuf::from("/dev/zero")] {
        let player = Player::new(&path);
        assert_eq!(player.hear(), Event::Over(Why::Said(Reason::Unreadable)), "{}", path.display());
    }
}

/// A film that is cut off plays as far as it goes, and one with a hole goes on after it.
#[test]
fn a_damaged_film_shows_what_is_left() {
    let folder = Folder::new("damaged");
    let greys = bytes(GREYS);
    let player = Player::new(&folder.film("half", &greys[..greys.len() / 2]));
    assert!(matches!(player.hear(), Event::Film { .. }));
    player.want(1, 0, Which::Exact, (64, 48));
    assert_eq!(number_of(&player.picture(1, (64, 48)).0), 0);

    // The bytes of the first sample; its header of 12 is after the file's 32.
    let mut holed = greys.clone();
    let size = usize::try_from(u32::from_le_bytes(greys[32..36].try_into().unwrap())).unwrap();
    holed[44..44 + size].fill(0xff);
    let player = Player::new(&folder.film("holed", &holed));
    player.hear();
    player.want(1, 0, Which::Exact, (64, 48));
    assert!(matches!(player.hear(), Event::None { number: 1, why: Why::Said(_) }));
    player.want(2, begins(47), Which::Exact, (64, 48));
    assert_eq!(number_of(&player.picture(2, (64, 48)).0), 47);
}
