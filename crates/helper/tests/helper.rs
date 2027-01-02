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

use capstan_keeper::{Event, Keeper, Setup, When, Why};
use capstan_talk::{Buffer, Glimpse, Quarters, Reason, Scales, Size, Which, Wish};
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
        Self::lent(film, None)
    }

    fn lent(film: &Path, chip: Option<(PathBuf, When)>) -> Self {
        let program = env!("CARGO_BIN_EXE_capstan-helper").into();
        let buffers =
            [0; 4].map(|_| File::from(rustix::fs::memfd_create("b", MemfdFlags::CLOEXEC).unwrap()));
        let theirs = buffers.each_ref().map(|own| OwnedFd::from(own.try_clone().unwrap()));
        let (say, heard) = channel();
        let patience = Duration::from_secs(5);
        let setup = Setup { program, film: film.into(), chip, buffers: theirs, patience };
        let keeper = Keeper::start(setup, move |event| say.send(event).unwrap_or(())).unwrap();
        Self { keeper, heard, buffers }
    }

    fn hear(&self) -> Event {
        self.heard.recv_timeout(LONG).unwrap()
    }

    fn want(&self, number: u64, at: u64, which: Which, (width, height): (u32, u32)) {
        let (at, size) = (Offset::from_nanos(at), Size::new(width, height).unwrap());
        self.want_turned(number, at, which, size, Quarters::default());
    }

    fn want_turned(&self, number: u64, at: Offset, which: Which, size: Size, turn: Quarters) {
        let buffer = Buffer::new(u8::try_from(number % 4).unwrap()).unwrap();
        self.keeper.want(Wish {
            number,
            at,
            which,
            buffer,
            size,
            turn,
            scales: Scales::default(),
            shown: None,
        });
    }

    /// The pixels of a picture, its times, and nothing else heard before it.
    fn picture(&self, number: u64, size: (u32, u32)) -> (Vec<u8>, u64, u64) {
        let heard = self.hear();
        let Event::Shown { number: shown, from, until, .. } = heard else {
            panic!("no picture: {heard:?}")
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
    assert_eq!(
        player.hear(),
        Event::Film { size, length: Offset::from_nanos(begins(60)), drawn_of: None }
    );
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

/// The greys as MPEG has them, whose times are counted in 90,000ths of a second. Pictures there are made of later ones, and
/// some that come after one where decoding can begin are made of others before it.
#[test]
fn films_in_packets_have_their_pictures_too() {
    let folder = Folder::new("packets");
    let films = [
        ("mpeg2.ts", include_str!("../films/mpeg2.ts.hex")),
        ("mpeg2.mpg", include_str!("../films/mpeg2.mpg.hex")),
        ("mpeg4.ts", include_str!("../films/mpeg4.ts.hex")),
        // Their headers come only once, before the first picture.
        ("mpeg2-once.ts", include_str!("../films/mpeg2-once.ts.hex")),
        ("mpeg4-once.ts", include_str!("../films/mpeg4-once.ts.hex")),
        ("mpeg1.mpg", include_str!("../films/mpeg1.mpg.hex")),
        ("bare.m2v", include_str!("../films/bare.m2v.hex")),
        #[cfg(feature = "h264")]
        ("h264.ts", include_str!("../films/h264.ts.hex")),
        #[cfg(feature = "hevc")]
        ("hevc.ts", include_str!("../films/hevc.ts.hex")),
    ];
    for (name, film) in films {
        has_the_greys(&folder, name, film, 0, 1_000_000_000 / 90_000 + 1);
    }
}

/// The greys in Matroska, whose times are counted in thousandths of a second; in some, sound begins before the first picture.
#[test]
fn films_in_matroska_have_their_pictures_too() {
    let folder = Folder::new("matroska");
    for (name, film, first) in [
        ("greys.mkv", include_str!("../films/greys.mkv.hex"), 5),
        ("greys.webm", include_str!("../films/greys.webm.hex"), 0),
        ("mpeg2.mkv", include_str!("../films/mpeg2.mkv.hex"), 5),
        ("mpeg4.mkv", include_str!("../films/mpeg4.mkv.hex"), 0),
        ("theora.mkv", include_str!("../films/theora.mkv.hex"), 0),
        // Both have pictures that are only there for others to be made of, and are never shown.
        ("vp8.webm", include_str!("../films/vp8.webm.hex"), 0),
        ("vp9.webm", include_str!("../films/vp9.webm.hex"), 0),
        // Made of that one, with its times.
        ("vp9.mp4", include_str!("../films/vp9.mp4.hex"), 0),
        #[cfg(feature = "h264")]
        ("h264.mkv", include_str!("../films/h264.mkv.hex"), 21),
        #[cfg(feature = "hevc")]
        ("hevc.mkv", include_str!("../films/hevc.mkv.hex"), 0),
    ] {
        has_the_greys(&folder, name, film, first * 1_000_000, 1_000_000);
    }
}

/// All pictures that are asked for are there, the first of which is shown at `first`, in a film whose times are of so many nanoseconds.
fn has_the_greys(folder: &Folder, name: &str, film: &str, first: u64, unit: u64) {
    are_the_greys(folder, name, &bytes(film), first, unit);
}

/// The same of a film that is bytes already.
fn are_the_greys(folder: &Folder, name: &str, film: &[u8], first: u64, unit: u64) {
    let player = Player::new(&folder.film(name, film));
    let Event::Film { size, length, .. } = player.hear() else { panic!("{name}: no film") };
    let begins = |own| first + begins(own);
    assert_eq!(size, Size::new(64, 48).unwrap(), "{name}");
    assert!(length.nanos().abs_diff(begins(60)) <= 2 * unit, "{name}: {length:?}");
    for (number, wanted) in (1..).zip([0, 1, 2, 18, 19, 20, 21, 59, 40, 39, 38, 5, 45, 0, 58]) {
        let middle = begins(wanted).midpoint(begins(wanted + 1));
        player.want(number, middle, Which::Exact, (64, 48));
        let (pixels, from, until) = player.picture(number, (64, 48));
        assert_eq!(number_of(&pixels), wanted, "{name}");
        assert!(from.abs_diff(begins(wanted)) <= 2 * unit, "{name}: {wanted} from {from}");
        assert!(until.abs_diff(begins(wanted + 1)) <= 2 * unit, "{name}: {wanted} {until}");
    }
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
        // Where decoding begins, or a later one that was already made ahead: that is nearer. Never one after what is wanted.
        assert!((shown..=wanted).contains(&own), "{own} for {wanted}");
    }
}

/// Not even its buffer is touched. Another picture comes as ever.
#[test]
fn the_picture_that_is_shown_is_not_made_again() {
    let folder = Folder::new("same");
    let film = folder.film("greys", &bytes(GREYS));
    let size = Size::new(64, 48).unwrap();
    let buffer = Buffer::new(1).unwrap();
    // The 20th is where decoding begins, and so what is near, as long as nothing was decoded ahead.
    for (which, shown) in [(Which::Exact, 30), (Which::Near, 20)] {
        let player = Player::new(&film);
        player.hear();
        let want = |number, picture: u64, which| {
            let shown = Some(Offset::from_nanos(begins(shown)));
            let at = Offset::from_nanos(begins(picture + 1) - 1);
            player.keeper.want(Wish {
                number,
                at,
                which,
                buffer,
                size,
                turn: Quarters::default(),
                scales: Scales::default(),
                shown,
            });
        };
        want(1, 30, which);
        assert_eq!(player.hear(), Event::Same { number: 1 });
        // Again, while the helper works ahead or after.
        for number in 2..200 {
            want(number, shown, which);
            assert_eq!(player.hear(), Event::Same { number });
        }
        assert_eq!(player.buffers[1].metadata().unwrap().len(), 0);
        want(201, 31, Which::Exact);
        assert_eq!(number_of(&player.picture(201, (64, 48)).0), 31);
    }
}

/// Each is the picture where decoding begins, and wishes in between are answered as ever.
#[test]
fn stills_for_the_film_strip_come_when_there_is_time() {
    let folder = Folder::new("strip");
    let player = Player::new(&folder.film("greys", &bytes(GREYS)));
    player.hear();
    let ask = |number, at| {
        let size = Size::new(12, 9).unwrap();
        player.keeper.glimpse(Glimpse::new(number, Offset::from_nanos(at), size).unwrap());
    };
    for (number, (wanted, seen)) in (1..).zip([(0, 0), (19, 0), (20, 20), (59, 40), (30, 20)]) {
        ask(number, begins(wanted));
        player.want(number, begins(wanted), Which::Exact, (64, 48));
        let mut heard = [player.hear(), player.hear()];
        heard.sort_by_key(|own| matches!(own, Event::Shown { .. }));
        let [Event::Glimpse { number: own, pixels: Some(pixels) }, Event::Shown { .. }] = heard
        else {
            panic!("{heard:?}")
        };
        assert_eq!((own, pixels.len()), (number, 12 * 9 * 4));
        assert_eq!(number_of(&pixels), seen, "for {wanted}");
        assert!(pixels.chunks(4).all(|own| own == &pixels[..4]));
    }
}

/// Nothing but time is given to it, and what is near by becomes what is wanted.
#[test]
fn idle_time_goes_to_what_is_wanted() {
    let folder = Folder::new("idle");
    let player = Player::new(&folder.film("greys", &bytes(GREYS)));
    player.hear();
    let begun = std::time::Instant::now();
    for number in 1.. {
        player.want(number, begins(17), Which::Near, (64, 48));
        if number_of(&player.picture(number, (64, 48)).0) == 17 {
            return;
        }
        assert!(begun.elapsed() < LONG, "it never comes");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Drags through the same places again find what was decoded there, whatever was shown in between.
#[test]
fn what_was_decoded_elsewhere_is_still_there() {
    let folder = Folder::new("held");
    let player = Player::new(&folder.film("greys", &bytes(GREYS)));
    player.hear();
    for (number, wanted) in [(1, 10), (2, 50), (3, 30)] {
        player.want(number, begins(wanted), Which::Exact, (64, 48));
        assert_eq!(number_of(&player.picture(number, (64, 48)).0), wanted);
    }
    for (number, (wanted, held)) in (4..).zip([(18, 10), (58, 50), (38, 30), (17, 10)]) {
        player.want(number, begins(wanted), Which::Near, (64, 48));
        let own = number_of(&player.picture(number, (64, 48)).0);
        assert!((held..=wanted).contains(&own), "{own} for {wanted}");
    }
}

/// Though a later one is decoded: the 12th is, before those around it.
#[test]
fn a_picture_near_by_is_never_a_later_one() {
    let folder = Folder::new("later");
    let film = folder.film("greys", &bytes(GREYS));
    for wanted in 2..19 {
        let player = Player::new(&film);
        player.hear();
        // The first wish has all samples read, and only the first decoded.
        player.want(1, begins(19), Which::Near, (64, 48));
        assert_eq!(number_of(&player.picture(1, (64, 48)).0), 0);
        player.want(2, begins(12), Which::Exact, (64, 48));
        player.picture(2, (64, 48));
        player.want(3, begins(wanted), Which::Near, (64, 48));
        let own = number_of(&player.picture(3, (64, 48)).0);
        assert!(own <= wanted, "{own} for {wanted}");
    }
}

#[test]
fn colours_are_right_at_any_size() {
    let folder = Folder::new("colours");
    has_the_colours(&folder.film("quarters", &bytes(QUARTERS)));
}

/// VP8 mixes its colours in one way, at any size. A film this large that says nothing is otherwise taken for one of the newer way.
#[test]
fn a_large_film_of_vp8_has_its_colours() {
    let folder = Folder::new("vp8-large");
    has_the_colours(&folder.film("large", &bytes(include_str!("../films/vp8-large.hex"))));
}

fn has_the_colours(film: &Path) {
    let player = Player::new(film);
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
    other[8..12].copy_from_slice(b"NONE");
    // Packets of a transport stream, with nothing in them.
    let mut packet = [0xFF; 188];
    packet[..4].copy_from_slice(&[0x47, 0x1F, 0xFF, 0x10]);
    let packets = packet.repeat(5000);
    for (name, own, reason) in [
        ("packets", &packets[..], Reason::NoFilm),
        ("empty", &[][..], Reason::NoFilm),
        ("text", &[b'a'; 5000][..], Reason::NoFilm),
        ("header", &greys[..32], Reason::NoFilm),
        ("unknown", &other, Reason::Unsupported),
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

/// The same pictures in MP4: the index last, first, and in parts; and after a track of sound.
#[test]
fn films_in_mp4_are_as_exact() {
    let folder = Folder::new("mp4");
    for (name, film) in [
        ("last", include_str!("../films/greys.mp4.hex")),
        ("first", include_str!("../films/greys-first.mp4.hex")),
        ("parts", include_str!("../films/greys-parts.mp4.hex")),
        ("sound", include_str!("../films/greys-sound.mp4.hex")),
    ] {
        let player = Player::new(&folder.film(name, &bytes(film)));
        let Event::Film { size, .. } = player.hear() else { panic!("{name}: no film") };
        assert_eq!(size, Size::new(64, 48).unwrap());
        let mut number = 0;
        for picture in [0, 1, 19, 20, 45, 21, 3, 58] {
            for at in [begins(picture), begins(picture + 1) - 1] {
                number += 1;
                player.want(number, at, Which::Exact, (64, 48));
                let (pixels, from, until) = player.picture(number, (64, 48));
                assert_eq!(number_of(&pixels), picture, "{name} at {at}");
                assert_eq!((from, until), (begins(picture), begins(picture + 1)), "{name}");
            }
        }
    }
}

/// A film that was cut out of another begins at its picture 25. Those from 20 on are in it to decode
/// that one, and must never be seen.
#[test]
fn what_is_only_there_to_decode_others_is_not_shown() {
    let folder = Folder::new("cut");
    let film = include_str!("../films/greys-cut.mp4.hex");
    let player = Player::new(&folder.film("cut", &bytes(film)));
    assert!(matches!(player.hear(), Event::Film { .. }));
    let mut number = 0;
    // The far one near by comes first, while nothing is decoded that would make another quick.
    for which in [Which::Near, Which::Exact] {
        for wanted in [9, 1, 0] {
            number += 1;
            player.want(number, begins(wanted), which, (64, 48));
            let (pixels, from, _) = player.picture(number, (64, 48));
            let own = number_of(&pixels);
            assert!(own >= 25, "{own}");
            assert_eq!(from, begins(own - 25));
            assert!(which == Which::Near || own == wanted + 25, "{own} for {wanted}");
        }
    }
}

/// Four quarters, turned by one to the left: green and white over red and blue.
#[test]
fn pictures_are_upright_and_their_pixels_square() {
    let folder = Folder::new("upright");
    let film = include_str!("../films/quarters-turned.mp4.hex");
    let player = Player::new(&folder.film("turned", &bytes(film)));
    let Event::Film { size, .. } = player.hear() else { panic!("no film") };
    assert_eq!(size, Size::new(48, 64).unwrap());
    player.want(1, 0, Which::Exact, (48, 64));
    let (pixels, ..) = player.picture(1, (48, 64));
    for (x, y, wanted) in [
        (12, 16, [0, 255, 0]),
        (36, 16, [255, 255, 255]),
        (12, 48, [0, 0, 255]),
        (36, 48, [255, 0, 0]),
    ] {
        let at = (y * 48 + x) * 4;
        let own = &pixels[at..at + 3];
        assert!(own.iter().zip(&wanted).all(|(a, b)| a.abs_diff(*b) <= 12), "{own:?} at {x}, {y}");
    }
    // Turned on by the user, it lies as it does in the file, and a small one goes with it.
    let (size, turn) = (Size::new(64, 48).unwrap(), Quarters::new(1).unwrap());
    player.want_turned(2, Offset::default(), Which::Exact, size, turn);
    let (pixels, ..) = player.picture(2, (64, 48));
    let small = Size::new(12, 9).unwrap();
    player.keeper.glimpse(Glimpse::new(1, Offset::default(), small).unwrap().with(turn));
    let Event::Glimpse { pixels: Some(few), .. } = player.hear() else { panic!("no glimpse") };
    for (x, y, wanted) in
        [(1, 1, [0, 0, 255]), (3, 1, [0, 255, 0]), (1, 3, [255, 0, 0]), (3, 3, [255, 255, 255])]
    {
        for (pixels, wide, high) in [(&pixels, 64, 48), (&few, 12, 9)] {
            let at = (y * high / 4 * wide + x * wide / 4) * 4;
            let own = &pixels[at..at + 3];
            assert!(
                own.iter().zip(&wanted).all(|(a, b)| a.abs_diff(*b) <= 12),
                "{own:?} at {x}, {y}"
            );
        }
    }
    // Its pixels are twice as wide as high.
    let film = include_str!("../films/quarters-wide.mp4.hex");
    let player = Player::new(&folder.film("wide", &bytes(film)));
    let Event::Film { size, .. } = player.hear() else { panic!("no film") };
    assert_eq!(size, Size::new(128, 48).unwrap());
}

/// High dynamic range is brought into the ordinary one, whether the codec says that a film has it or only the file, as with VP9. They were made with
/// ffmpeg, without loss, of five fields: black, a grey card, a colour, white paper as PQ has it, and the brightest. What they are to be was worked
/// out by BT.2100-3 and the curve of BT.2408-9, apart from this program.
#[test]
fn high_dynamic_range_is_shown_in_the_ordinary_one() {
    let folder = Folder::new("high");
    for (name, film, colour, paper) in [
        ("pq-av1", include_str!("../films/pq-av1.mp4.hex"), [139, 90, 0], 230),
        ("hlg-vp9", include_str!("../films/hlg-vp9.mp4.hex"), [119, 98, 65], 169),
        // That one, with a record that its lightest pixel has 4,000 candela.
        ("pq-bright", include_str!("../films/pq-bright.mp4.hex"), [139, 90, 0], 210),
        #[cfg(feature = "hevc")]
        ("pq-hevc", include_str!("../films/pq-hevc.mp4.hex"), [139, 90, 0], 230),
    ] {
        let player = Player::new(&folder.film(name, &bytes(film)));
        assert!(matches!(player.hear(), Event::Film { .. }), "{name}");
        player.want(1, 100_000_000, Which::Exact, (64, 48));
        let (pixels, ..) = player.picture(1, (64, 48));
        let row = pixels.as_chunks::<4>().0.get(24 * 64..25 * 64).unwrap();
        let wanted = [[0; 3], [110; 3], colour, [paper; 3], [255; 3]];
        for (wanted, column) in wanted.into_iter().zip([8, 22, 34, 46, 58]) {
            let [own @ .., _] = row[column];
            for (own, wanted) in own.into_iter().zip(wanted) {
                assert!(own.abs_diff(wanted) <= 2, "{name}, {column}: {row:?}");
            }
        }
    }
}

/// Of the four quarters that are turned by one to the left, 20 by 30 pixels from (26, 14) of 64 by 48 as they are stored: so they meet
/// at (10, 14) of 30 by 20.
#[test]
fn only_what_the_file_says_is_seen() {
    let folder = Folder::new("part");
    let film = include_str!("../films/quarters-cut.mp4.hex");
    let player = Player::new(&folder.film("part", &bytes(film)));
    let Event::Film { size, .. } = player.hear() else { panic!("no film") };
    assert_eq!(size, Size::new(30, 20).unwrap());
    player.want(1, 0, Which::Exact, (30, 20));
    let (pixels, ..) = player.picture(1, (30, 20));
    player.keeper.glimpse(Glimpse::new(1, Offset::default(), size).unwrap());
    let Event::Glimpse { pixels: Some(small), .. } = player.hear() else { panic!("no glimpse") };
    for (x, y, wanted) in [
        (5, 11, [0, 255, 0]),
        (14, 11, [255, 255, 255]),
        (5, 17, [0, 0, 255]),
        (14, 17, [255, 0, 0]),
    ] {
        for pixels in [&pixels, &small] {
            let at = (y * 30 + x) * 4;
            let own = &pixels[at..at + 3];
            assert!(
                own.iter().zip(&wanted).all(|(a, b)| a.abs_diff(*b) <= 12),
                "{own:?} at {x}, {y}"
            );
        }
    }
}

/// The index comes first, and says more than there is.
#[test]
fn an_mp4_that_is_cut_off_plays_as_far_as_it_goes() {
    let folder = Folder::new("short");
    let film = bytes(include_str!("../films/greys-first.mp4.hex"));
    let player = Player::new(&folder.film("short", &film[..film.len() - 700]));
    assert!(matches!(player.hear(), Event::Film { .. }));
    player.want(1, begins(3), Which::Exact, (64, 48));
    assert_eq!(number_of(&player.picture(1, (64, 48)).0), 3);
    player.want(2, begins(59), Which::Exact, (64, 48));
    assert!(matches!(player.hear(), Event::None { number: 2, why: Why::Said(_) }));
    player.want(3, begins(4), Which::Exact, (64, 48));
    assert_eq!(number_of(&player.picture(3, (64, 48)).0), 4);
}

/// Where there is no graphics processor, or it has no use for a film, the pictures are the same, and it is said once.
#[test]
fn without_a_graphics_processor_a_film_is_shown_as_well_and_that_is_said() {
    let folder = Folder::new("lent");
    let films = [
        ("greys", GREYS),
        #[cfg(feature = "h264")]
        ("h264", include_str!("../films/h264.mp4.hex")),
    ];
    for (name, film) in films {
        let film = folder.film(name, &bytes(film));
        let [with, without] = [Some(("/none".into(), When::AtOnce)), None].map(|chip| {
            let player = Player::lent(&film, chip);
            assert!(matches!(player.hear(), Event::Film { .. }), "{name}");
            let mut said = 0;
            let all: Vec<_> = (0..8)
                .map(|number| {
                    player.want(number, begins(number), Which::Exact, (64, 48));
                    let mut own = player.hear();
                    if own == Event::Alone {
                        said += 1;
                        own = player.hear();
                    }
                    let is_shown =
                        matches!(own, Event::Shown { number: shown, .. } if shown == number);
                    assert!(is_shown, "{name}: {own:?}");
                    let mut pixels = vec![0; 64 * 48 * 4];
                    let buffer = &player.buffers[usize::try_from(number % 4).unwrap()];
                    buffer.read_exact_at(&mut pixels, 0).unwrap();
                    pixels
                })
                .collect();
            (all, said)
        });
        assert!(with.0 == without.0, "{name}");
        assert_eq!((with.1, without.1), (1, 0), "{name}");
    }
}

/// The program with the driver is started for a film whose pictures take longer than they are shown, and for no other. Here it cannot help, which
/// is seen once it is asked, and costs no picture.
#[test]
#[cfg(all(feature = "h264", feature = "chip"))]
fn a_driver_runs_only_where_a_film_is_too_slow() {
    let folder = Folder::new("slow");
    let good = bytes(include_str!("../films/h264.mp4.hex"));
    // The same with a clock that is a million times as fast: no picture can be made in time.
    let mut quick = good.clone();
    let at = quick.windows(4).position(|own| own == b"mdhd").unwrap() + 16;
    let second = u32::from_be_bytes(quick[at..at + 4].try_into().unwrap());
    let faster = second.saturating_mul(1_000_000).min(u32::MAX / 2);
    quick[at..at + 4].copy_from_slice(&faster.to_be_bytes());
    for (name, film, is_slow) in [("good", &good, false), ("quick", &quick, true)] {
        let film = folder.film(name, film);
        let player = Player::lent(&film, Some(("/none".into(), When::Slow)));
        let Event::Film { .. } = player.hear() else { panic!("no film") };
        let (mut said, mut at) = (false, 0);
        for number in 0..60 {
            player.want(number, at, Which::Exact, (64, 48));
            let mut own = player.hear();
            if own == Event::Alone {
                (said, own) = (true, player.hear());
            }
            let Event::Shown { until, .. } = own else { panic!("{name}: {own:?}") };
            let mut pixels = vec![0; 64 * 48 * 4];
            let buffer = &player.buffers[usize::try_from(number % 4).unwrap()];
            buffer.read_exact_at(&mut pixels, 0).unwrap();
            assert_eq!(number_of(&pixels), number, "{name}");
            at = until.nanos();
        }
        assert_eq!(said, is_slow, "{name}");
    }
}

/// Nor does it wait for that where the first picture is far from all that can be begun with: then it is started for this one. Here it cannot help, and
/// costs no picture.
#[test]
#[cfg(all(feature = "h264", feature = "chip"))]
fn a_driver_runs_for_a_picture_that_is_far_away() {
    let folder = Folder::new("far");
    let film = folder.film("far", &bytes(include_str!("../films/far.mp4.hex")));
    // Pictures of 1920x1080, of which only the first needs none before it, for 40 ms each.
    for (picture, which, is_far) in
        [(1, Which::Exact, false), (45, Which::Near, false), (45, Which::Exact, true)]
    {
        let player = Player::lent(&film, Some(("/none".into(), When::Slow)));
        assert!(matches!(player.hear(), Event::Film { .. }));
        let at = picture * 40_000_000;
        player.want(1, at, which, (64, 36));
        let own = player.hear();
        let Event::Shown { from, .. } = own else { panic!("{picture} {which:?}: {own:?}") };
        assert!(which == Which::Near || from.nanos() == at, "{picture}: {from:?}");
        // That the driver was of no use is heard after the picture.
        player.want(2, at, which, (64, 36));
        assert_eq!(player.hear() == Event::Alone, is_far, "{picture} {which:?}");
    }
}

/// A film of a codec that was not built in is no broken film, and the player says so.
#[test]
#[cfg(not(feature = "h264"))]
fn a_codec_that_was_left_out_is_said_to_be_missing() {
    let folder = Folder::new("h264-none");
    let film = include_str!("../films/h264.mp4.hex");
    let player = Player::new(&folder.film("h264", &bytes(film)));
    assert_eq!(player.hear(), Event::Over(Why::Said(Reason::Unsupported)));
}

/// Pictures that are made of later ones. In the second film, those before a key picture are made of pictures
/// on both sides of it: decoded from there, they would be others.
#[test]
#[cfg(feature = "h264")]
fn films_in_h264_are_as_exact() {
    are_as_exact(
        "h264",
        [include_str!("../films/h264.mp4.hex"), include_str!("../films/h264-open.mp4.hex")],
        [b"avc1", b"avc3"],
    );
}

#[test]
#[cfg(feature = "hevc")]
fn films_in_hevc_are_as_exact() {
    are_as_exact(
        "hevc",
        [include_str!("../films/hevc.mp4.hex"), include_str!("../films/hevc-open.mp4.hex")],
        [b"hvc1", b"hev1"],
    );
}

#[cfg(any(feature = "h264", feature = "hevc"))]
fn are_as_exact(codec: &str, films: [&str; 2], names: [&[u8; 4]; 2]) {
    let folder = Folder::new(codec);
    let [closed, open] = films.map(bytes);
    // The other name for it, of films that may have settings among their samples too.
    let mut renamed = closed.clone();
    let at = renamed.windows(4).position(|own| own == names[0]).unwrap();
    // The first may be in the list of what the file is compatible with.
    let at =
        renamed[at + 4..].windows(4).position(|own| own == names[0]).map_or(at, |own| at + 4 + own);
    renamed[at..at + 4].copy_from_slice(names[1]);
    for (name, film) in [("closed", closed), ("renamed", renamed), ("open", open)] {
        let player = Player::new(&folder.film(name, &film));
        let size = Size::new(64, 48).unwrap();
        assert_eq!(
            player.hear(),
            Event::Film { size, length: Offset::from_nanos(begins(60)), drawn_of: None }
        );
        // Into a group and then before its key picture; on over it; and then all, forwards and back.
        let some = [21, 17, 19, 20, 18, 41, 39, 37, 59, 0, 58, 38];
        let wanted = some.into_iter().chain(0..60).chain((0..60).rev());
        for (number, picture) in (1..).zip(wanted) {
            player.want(number, begins(picture), Which::Exact, (64, 48));
            let (pixels, from, until) = player.picture(number, (64, 48));
            assert_eq!(number_of(&pixels), picture, "{name}");
            assert_eq!((from, until), (begins(picture), begins(picture + 1)), "{name}");
        }
    }
}

/// Films of `DivX` and Xvid. AVI tells no times, and some of its pictures are stored before others that are seen earlier; or two of them as
/// one, and nothing later. All come at their time, in any order.
#[test]
fn films_of_divx_and_xvid_are_as_exact() {
    let folder = Folder::new("mpeg4");
    for (name, film, late) in [
        ("mpeg4.mp4", include_str!("../films/mpeg4.mp4.hex"), 0),
        ("mpeg4.avi", include_str!("../films/mpeg4.avi.hex"), 0),
        // Its second sample is empty, so that the first picture is seen twice, and each other one place later. ffmpeg has it so too.
        ("xvid.avi", include_str!("../films/xvid.avi.hex"), 1),
        // Two in a sample, and then one that is as good as empty.
        ("packed.avi", include_str!("../films/packed.avi.hex"), 0),
        ("unpacked.avi", include_str!("../films/unpacked.avi.hex"), 0),
    ] {
        let player = Player::new(&folder.film(name, &bytes(film)));
        let size = Size::new(64, 48).unwrap();
        assert_eq!(
            player.hear(),
            Event::Film { size, length: Offset::from_nanos(begins(60)), drawn_of: None }
        );
        let some = [21, 17, 19, 20, 18, 41, 39, 37, 59, 0, 58, 38];
        let wanted = some.into_iter().chain(0..60).chain((0..60).rev());
        for (number, picture) in (1..).zip(wanted) {
            player.want(number, begins(picture), Which::Exact, (64, 48));
            let (pixels, from, until) = player.picture(number, (64, 48));
            assert_eq!(number_of(&pixels), picture.saturating_sub(late), "{name}");
            // The one that is seen twice is one that lasts longer.
            let wanted = if picture <= late {
                (0, begins(late + 1))
            } else {
                (begins(picture), begins(picture + 1))
            };
            assert_eq!((from, until), wanted, "{name}");
        }
    }
}

/// The same AVI, where only the first sample has the settings of its codec: those of later ones become filler of the same length.
#[cfg(all(feature = "h264", feature = "hevc"))]
fn set_once(film: &[u8], kind: fn(u8) -> Unit, filler: u8) -> Vec<u8> {
    let mut film = film.to_vec();
    let find = |name: &[u8]| film.windows(4).position(|own| own == name).unwrap();
    let (from, until) = (find(b"movi"), find(b"idx1"));
    let begin = [0, 0, 1];
    let units: Vec<_> = (from..until).filter(|at| film[*at..].starts_with(&begin)).collect();
    let (mut is_later, mut count) = (false, 0);
    for at in units.into_iter().map(|at| at + begin.len()) {
        match kind(film[at]) {
            Unit::Settings if is_later => {
                film[at] = filler;
                count += 1;
            }
            Unit::Slice => is_later = true,
            Unit::Settings | Unit::Other => {}
        }
    }
    assert!(count > 0, "no later settings");
    film
}

/// What a part of a sample is, by its first byte.
#[cfg(all(feature = "h264", feature = "hevc"))]
enum Unit {
    Settings,
    Slice,
    Other,
}

/// AVI tells no times, and H.264 and HEVC store pictures long before they are seen, over key pictures too. Some have their settings only once.
#[test]
#[cfg(all(feature = "h264", feature = "hevc"))]
fn films_out_of_order_without_times_are_as_exact() {
    let folder = Folder::new("untimed");
    let h264 = bytes(include_str!("../films/h264-open.avi.hex"));
    let hevc = bytes(include_str!("../films/hevc-open.avi.hex"));
    // ITU-T H.264, table 7-1: 7 and 8 are settings, 12 is filler.
    let h264_once = set_once(
        &h264,
        |own| match own & 31 {
            7 | 8 => Unit::Settings,
            1..=5 => Unit::Slice,
            _ => Unit::Other,
        },
        12,
    );
    // ITU-T H.265, table 7-1: 32 to 34 are settings, 38 is filler.
    let hevc_once = set_once(
        &hevc,
        |own| match own >> 1 {
            32..=34 => Unit::Settings,
            0..=31 => Unit::Slice,
            _ => Unit::Other,
        },
        38 << 1,
    );
    for (name, film) in [
        ("h264.avi", h264),
        ("hevc.avi", hevc),
        ("h264-once.avi", h264_once),
        ("hevc-once.avi", hevc_once),
    ] {
        let player = Player::new(&folder.film(name, &film));
        let size = Size::new(64, 48).unwrap();
        assert_eq!(
            player.hear(),
            Event::Film { size, length: Offset::from_nanos(begins(60)), drawn_of: None }
        );
        let some = [21, 17, 19, 20, 18, 41, 39, 37, 59, 0, 58, 38];
        let wanted = some.into_iter().chain(0..60).chain((0..60).rev());
        for (number, picture) in (1..).zip(wanted) {
            player.want(number, begins(picture), Which::Exact, (64, 48));
            let (pixels, from, until) = player.picture(number, (64, 48));
            assert_eq!(number_of(&pixels), picture, "{name}");
            assert_eq!((from, until), (begins(picture), begins(picture + 1)), "{name}");
        }
    }
}

/// The light of each picture in the order in which they are seen, by the decoder alone; or in the one in which they are stored.
#[cfg(feature = "vc1")]
fn lights(mut run: paranoid_vc1::Run, film: &[u8], is_stored: bool) -> Vec<Vec<u8>> {
    // After the name of the list of samples; each has a name and its length before it, and an even place.
    let mut at = film.windows(4).position(|own| own == b"movi").unwrap() + 4;
    let mut samples = Vec::new();
    while film[at..].starts_with(b"00dc") {
        let long = u32::from_le_bytes(film[at + 4..at + 8].try_into().unwrap());
        let long = usize::try_from(long).unwrap();
        samples.push(&film[at + 8..at + 8 + long]);
        at += 8 + long.next_multiple_of(2);
    }
    for sample in &samples {
        run.push(sample).unwrap();
    }
    let never = std::sync::atomic::AtomicBool::new(false);
    let mut all = vec![Vec::new(); samples.len()];
    for sample in 0..samples.len() {
        // The last one that others are made of has its place at the end.
        let place = if is_stored { sample } else { run.place(sample).unwrap_or(samples.len() - 1) };
        let own = run.picture(sample, |own| samples[own], &never).unwrap().unwrap();
        all[place].clone_from(&own.planes[0].samples);
    }
    all
}

/// Windows Media Video 9 and VC-1, whose settings are what the film's description ends with. The pictures of these two films are chance, so
/// each is known by its light, and some are stored before others that are seen earlier. The first is there as Windows has it too, whose
/// times are whole milliseconds, and are those of decoding.
#[test]
#[cfg(feature = "vc1")]
fn films_of_vc1_are_as_exact() {
    use paranoid_vc1::{Limits, Run};
    let folder = Folder::new("vc1");
    let wmv3 = bytes(include_str!("../films/wmv3.avi.hex"));
    let wvc1 = bytes(include_str!("../films/wvc1.avi.hex"));
    // Where the description ends with it: after its 40 bytes, in a chunk of its own.
    let setup = |film: &[u8]| {
        let at = film.windows(4).position(|own| own == b"strf").unwrap() + 4;
        let long = usize::from(film[at]);
        film[at + 44..at + 4 + long].to_vec()
    };
    let mut simple = Run::new(Limits::default());
    simple.setup_simple(&setup(&wmv3), (46, 64)).unwrap();
    let simple = lights(simple, &wmv3, false);
    let advanced = |is_stored| {
        let mut own = Run::new(Limits::default());
        own.setup(&setup(&wvc1)).unwrap();
        lights(own, &wvc1, is_stored)
    };
    // The same pictures, whose times these files say, and so that they are seen as they are stored. In one the description is a box, in the other it is before
    // the first picture.
    let mp4 = bytes(include_str!("../films/wvc1.mp4.hex"));
    let packets = bytes(include_str!("../films/wvc1.ts.hex"));
    // Here they come only once.
    let once = bytes(include_str!("../films/wvc1-once.ts.hex"));
    let asf = bytes(include_str!("../films/wmv3.wmv.hex"));
    let exact: fn(u64) -> u64 = begins;
    let rounded: fn(u64) -> u64 = |own| (begins(own) + 500_000) / 1_000_000 * 1_000_000;
    // Counted in parts of a second of which there are 90,000: a picture of 1001/24000 s has 3753.75 of them, and what is left over is cut off.
    let counted: fn(u64) -> u64 = |own| (own * 15_015 / 4 * 100_000).div_ceil(9);
    for (name, film, lights, size, begins) in [
        ("wmv3.avi", wmv3, simple.clone(), (46, 64), exact),
        ("wmv3.wmv", asf, simple, (46, 64), rounded),
        ("wvc1.avi", wvc1.clone(), advanced(false), (70, 68), exact),
        ("wvc1.mp4", mp4, advanced(true), (70, 68), exact),
        ("wvc1.ts", packets, advanced(false), (70, 68), counted),
        ("wvc1-once.ts", once, advanced(false), (70, 68), counted),
    ] {
        let player = Player::new(&folder.film(name, &film));
        let length = Offset::from_nanos(begins(u64::try_from(lights.len()).unwrap()));
        let whole = Size::new(size.0, size.1).unwrap();
        assert_eq!(player.hear(), Event::Film { size: whole, length, drawn_of: None }, "{name}");
        let count = lights.len();
        let wanted =
            (0..count).chain((0..count).rev()).chain((0..count).map(|own| own * 5 % count));
        for (number, picture) in (1..).zip(wanted) {
            let at = begins(u64::try_from(picture).unwrap());
            player.want(number, at, Which::Exact, size);
            let (pixels, from, _) = player.picture(number, size);
            assert_eq!(from, at, "{name}");
            // How far it is from each: by BT.601, as so small a film has it.
            let far = |light: &Vec<u8>| -> u64 {
                let own = pixels.as_chunks::<4>().0.iter().zip(light);
                own.map(|([blue, green, red, _], light)| {
                    let own =
                        114 * u64::from(*blue) + 587 * u64::from(*green) + 299 * u64::from(*red);
                    (16 + own * 219 / 255_000).abs_diff(u64::from(*light))
                })
                .sum()
            };
            let least = lights.iter().map(far).min();
            assert_eq!(Some(far(&lights[picture])), least, "{name}: picture {picture}");
        }
    }
}

/// Asks for pictures of a film by lot, each of which has to be at its time, and nearer to what `FFmpeg` makes of it than to what it makes of any other: `lights` has
/// how light each picture is, in parts of 8 by 8.
fn has_the_lights(
    player: &Player,
    name: &str,
    size: (u32, u32),
    (times, lights): (&[u64], &[&[u8]]),
    wanted: &[usize],
) {
    let wide = usize::try_from(size.0).unwrap();
    for (number, &picture) in (1..).zip(wanted) {
        player.want(number, times[picture], Which::Exact, size);
        let (pixels, from, _) = player.picture(number, size);
        assert_eq!(from, times[picture], "{name}: {picture}");
        let mut own = vec![0_u64; lights[0].len()];
        for (at, [blue, green, red, _]) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let [blue, green, red] = [blue, green, red].map(|own| u64::from(*own));
            // By BT.601, as so small a film has it.
            let light = 16_000 + (114 * blue + 587 * green + 299 * red) * 219 / 255;
            own[at / wide / 8 * (wide / 8) + at % wide / 8] += light;
        }
        let far = |light: &&[u8]| -> u64 {
            let each = own.iter().zip(*light);
            each.map(|(own, light)| (own / 64_000).abs_diff(u64::from(*light))).sum()
        };
        let least = lights.iter().map(far).min();
        assert_eq!(Some(far(&lights[picture])), least, "{name}: picture {picture}");
    }
}

/// `RealVideo` 3 and 4: films by lot of paranoid-codecs' making, in which some pictures are seen before others that are stored earlier. What `FFmpeg` makes of
/// them is beside them: how light each picture is, in parts of 8 by 8. The time in the head of each is what counts.
#[test]
#[cfg(feature = "realvideo")]
fn later_films_of_real_are_as_exact() {
    let folder = Folder::new("later-real");
    let third = (include_str!("../films/rv30.rm.hex"), include_str!("../films/rv30.light.hex"));
    let fourth = (include_str!("../films/rv40.rm.hex"), include_str!("../films/rv40.light.hex"));
    let times = [0, 61, 135, 197, 268, 299, 372, 445, 520, 568, 604].map(|own| own * 1_000_000);
    for (name, (film, light)) in [("third.rm", third), ("fourth.rmvb", fourth)] {
        let player = Player::new(&folder.film(name, &bytes(film)));
        let Event::Film { size, .. } = player.hear() else { panic!("{name}: no film") };
        assert_eq!(size, Size::new(64, 48).unwrap(), "{name}");
        let light = bytes(light);
        let all: Vec<_> = light.chunks(48).collect();
        let wanted = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 4, 1, 8, 2, 10, 0];
        has_the_lights(&player, name, (64, 48), (&times, &all), &wanted);
    }
}

/// What Microsoft had before VC-1: MS-MPEG4, for whose first version no encoder is at hand, so that its film is by lot, and Windows Media Video 7 and 8. What `FFmpeg`
/// makes of them is beside them: how light each picture is, in parts of 8 by 8.
#[test]
#[cfg(feature = "vc1")]
fn films_from_before_vc1_are_as_exact() {
    let folder = Folder::new("before-vc1");
    for (name, film, light, size) in [
        (
            "mpg4.avi",
            include_str!("../films/mpg4.avi.hex"),
            include_str!("../films/mpg4.light.hex"),
            (56, 32),
        ),
        (
            "mp42.avi",
            include_str!("../films/mp42.avi.hex"),
            include_str!("../films/mp42.light.hex"),
            (64, 48),
        ),
        (
            "mp43.avi",
            include_str!("../films/mp43.avi.hex"),
            include_str!("../films/mp43.light.hex"),
            (64, 48),
        ),
        // As FFmpeg copies it into Matroska, where it has a name of its own.
        (
            "mp43.mkv",
            include_str!("../films/mp43.mkv.hex"),
            include_str!("../films/mp43.light.hex"),
            (64, 48),
        ),
        (
            "wmv1.wmv",
            include_str!("../films/wmv1.wmv.hex"),
            include_str!("../films/wmv1.light.hex"),
            (64, 48),
        ),
        (
            "wmv2.wmv",
            include_str!("../films/wmv2.wmv.hex"),
            include_str!("../films/wmv2.light.hex"),
            (64, 48),
        ),
    ] {
        let player = Player::new(&folder.film(name, &bytes(film)));
        let Event::Film { size: own, .. } = player.hear() else { panic!("{name}: no film") };
        assert_eq!(own, Size::new(size.0, size.1).unwrap(), "{name}");
        let light = bytes(light);
        let parts = usize::try_from(size.0 * size.1 / 64).unwrap();
        let all: Vec<_> = light.chunks(parts).collect();
        let times: Vec<_> =
            (0..all.len()).map(|own| u64::try_from(own).unwrap() * 100_000_000).collect();
        // Forwards, back, and across.
        let count = all.len();
        let across = (0..count).map(|own| own * 5 % count);
        let wanted: Vec<_> = (0..count).chain((0..count).rev()).chain(across).collect();
        has_the_lights(&player, name, size, (&times, &all), &wanted);
    }
}

/// Windows Media Video 8 has a second kind of pictures that are made of nothing else, which their decoder does not know. The last one before it is seen in its
/// place, and those that are made of it are made of that one.
#[test]
#[cfg(feature = "vc1")]
fn a_picture_of_an_unknown_kind_does_not_end_the_film() {
    /// What the first picture of the second group begins with: that it is made of nothing else, seven bits that do not matter, five of its scale, and then the
    /// one that says which kind it is.
    const BEGINS: [u8; 4] = [0x00, 0x20, 0x5C, 0x02];
    const KIND: u8 = 0b100;
    let folder = Folder::new("other-kind");
    let mut film = bytes(include_str!("../films/wmv2.wmv.hex"));
    let at = film.windows(4).position(|own| own == BEGINS).unwrap();
    film[at + 1] |= KIND;
    let player = Player::new(&folder.film("other.wmv", &film));
    let Event::Film { .. } = player.hear() else { panic!("no film") };
    let size = (64, 48);
    // The seventh is of that kind. (Asked for first too, when nothing before it was read yet.)
    let seen: Vec<_> = (1..)
        .zip([6, 5, 6, 7, 11, 6])
        .map(|(number, picture)| {
            let at = picture * 100_000_000;
            player.want(number, at, Which::Exact, size);
            let (pixels, from, _) = player.picture(number, size);
            assert_eq!(from, at);
            pixels
        })
        .collect();
    assert!([0, 2, 5].iter().all(|own| seen[*own] == seen[1]));
    assert!(seen[3] != seen[1] && seen[4] != seen[3]);
}

/// VP6 as each kind of file has it: three pictures of 48 by 32, by lot, of paranoid-codecs' making. Flash says before each that 8 columns and 8 rows are to be left out, and
/// may have two in one, the second of which would say what the first covers; AVI says the same size, and has the lowest row first.
#[test]
fn films_of_vp6_are_as_exact() {
    let folder = Folder::new("vp6");
    let flash: [[u8; 15]; 3] = [
        [128, 128, 137, 137, 137, 128, 128, 133, 135, 136, 128, 128, 130, 132, 134],
        [128, 131, 133, 134, 134, 128, 131, 130, 131, 134, 208, 210, 180, 155, 144],
        [128, 128, 133, 134, 134, 128, 128, 130, 131, 134, 209, 209, 208, 208, 208],
    ];
    let turned: [[u8; 15]; 3] = [
        [128, 128, 129, 131, 132, 128, 128, 130, 132, 134, 128, 128, 133, 135, 136],
        [208, 205, 187, 128, 135, 208, 210, 180, 155, 144, 128, 131, 130, 131, 134],
        [208, 208, 210, 208, 209, 209, 209, 208, 208, 208, 128, 128, 130, 131, 134],
    ];
    let times = [0, 40_000_000, 80_000_000];
    for (name, film, lights) in [
        ("vp6.flv", include_str!("../films/vp6.flv.hex"), &flash),
        ("vp6a.flv", include_str!("../films/vp6a.flv.hex"), &flash),
        ("vp61.avi", include_str!("../films/vp61.avi.hex"), &turned),
    ] {
        let player = Player::new(&folder.film(name, &bytes(film)));
        let Event::Film { size, .. } = player.hear() else { panic!("{name}: no film") };
        assert_eq!(size, Size::new(40, 24).unwrap(), "{name}");
        let lights: Vec<_> = lights.iter().map(<[u8; 15]>::as_slice).collect();
        has_the_lights(&player, name, (40, 24), (&times, &lights), &[0, 1, 2, 1, 0, 2]);
    }
}

/// Motion JPEG: four fields of colour, which get darker by a third with each picture. They are stored with all colours, with one for four pixels side by side or in
/// a square, and as red, green and blue.
#[test]
fn films_of_jpegs_are_as_exact() {
    let folder = Folder::new("jpeg");
    for (name, film) in [
        ("usual.avi", include_str!("../films/jpeg-usual.avi.hex")),
        ("four.avi", include_str!("../films/jpeg-four.avi.hex")),
        ("rgb.avi", include_str!("../films/jpeg-rgb.avi.hex")),
    ] {
        let player = Player::new(&folder.film(name, &bytes(film)));
        let Event::Film { size, .. } = player.hear() else { panic!("{name}: no film") };
        assert_eq!(size, Size::new(64, 48).unwrap(), "{name}");
        for (number, picture) in (1..).zip([0, 1, 2, 1, 0, 2]) {
            let at = picture * 100_000_000;
            player.want(number, at, Which::Exact, (64, 48));
            let (pixels, from, _) = player.picture(number, (64, 48));
            assert_eq!(from, at, "{name}");
            let light = |own: u64| u8::try_from((own * (3 - picture) + 1) / 3).unwrap();
            // Blue, green and red, as they are painted; and beside the edges as well, where colours that lie elsewhere would show.
            for (x, y, colour) in [
                (16, 12, [0, 0, 255]),
                (27, 12, [0, 0, 255]),
                (48, 12, [0, 255, 0]),
                (36, 12, [0, 255, 0]),
                (16, 36, [255, 0, 0]),
                (48, 36, [128, 128, 128]),
            ] {
                is_near(&pixels, y * 64 + x, colour.map(light));
            }
        }
    }
}

/// Two JPEGs in each sample, of every other line: the first is of the earlier time, whichever lines it says it has.
#[test]
fn jpegs_of_two_fields_are_seen_as_two_pictures() {
    let folder = Folder::new("jpeg-fields");
    for (name, film) in [
        ("upper.avi", include_str!("../films/jpeg-upper.avi.hex")),
        ("lower.avi", include_str!("../films/jpeg-lower.avi.hex")),
    ] {
        let player = Player::new(&folder.film(name, &bytes(film)));
        assert!(matches!(player.hear(), Event::Film { .. }), "{name}");
        for (number, grey) in (0..).zip([60, 100, 140, 180]) {
            let at = number * 50_000_000;
            player.want(number + 1, at, Which::Exact, (64, 48));
            let (pixels, from, until) = player.picture(number + 1, (64, 48));
            assert_eq!((from, until), (at, at + 50_000_000), "{name}");
            for at in [0, 64, 128, 1000, 3071] {
                is_near(&pixels, at, [grey; 3]);
            }
        }
    }
}

/// That a pixel is as these three say it, or nearly.
fn is_near(pixels: &[u8], at: usize, wanted: [u8; 3]) {
    let own = &pixels[at * 4..at * 4 + 3];
    assert!(own.iter().zip(&wanted).all(|(a, b)| a.abs_diff(*b) <= 3), "{own:?} for {wanted:?}");
}

/// How bright 8 bits of a film are on a screen.
fn on_screen(light: u64) -> u8 {
    u8::try_from(((light - 16) * 255).div_euclid(219)).unwrap()
}

/// What cameras and studios record: each picture stands alone. Each has another grey, and any comes at its time, also one after a drag.
#[test]
fn films_of_prores_are_as_exact() {
    let folder = Folder::new("prores");
    for (name, film) in [
        ("whole.mov", include_str!("../films/prores.mov.hex")),
        ("fields.mov", include_str!("../films/prores-fields.mov.hex")),
    ] {
        let player = Player::new(&folder.film(name, &bytes(film)));
        let size = Size::new(96, 64).unwrap();
        // Ten pictures of 40 ms.
        let long = Offset::from_nanos(400_000_000);
        assert_eq!(player.hear(), Event::Film { size, length: long, drawn_of: None });
        let wanted = [3, 9, 0, 5].into_iter().chain((0..10).rev());
        for (number, picture) in (1..).zip(wanted) {
            let which = if number % 2 == 0 { Which::Near } else { Which::Exact };
            player.want(number, picture * 40_000_000, which, (96, 64));
            let (pixels, from, _) = player.picture(number, (96, 64));
            assert_eq!(from, picture * 40_000_000, "{name}");
            is_near(&pixels, 32 * 96 + 48, [on_screen(40 + 16 * picture); 3]);
        }
    }
}

/// With a colour for each pixel, 12 bits, and how much is seen through it, which nobody asks for.
#[test]
fn prores_with_all_colours_has_them_in_their_places() {
    let folder = Folder::new("prores-full");
    let film = bytes(include_str!("../films/prores-full.mov.hex"));
    let player = Player::new(&folder.film("full.mov", &film));
    player.hear();
    player.want(1, 0, Which::Exact, (96, 64));
    let (pixels, ..) = player.picture(1, (96, 64));
    // Dark and light, side by side; less blue above, and more of it below.
    for (x, y, is_light, is_blue) in
        [(20, 12, false, false), (70, 12, true, false), (20, 50, false, true), (70, 50, true, true)]
    {
        let at = (y * 96 + x) * 4;
        let [blue, green, red] = [0, 1, 2].map(|own| pixels[at + own]);
        assert_eq!(green > 128, is_light, "{x}, {y}");
        assert_eq!(blue > red, is_blue, "{x}, {y}: {blue} {green} {red}");
    }
}

/// What editors work with, by Avid's codec: each picture stands alone here too.
#[test]
fn films_of_dnxhr_are_as_exact() {
    let folder = Folder::new("dnxhr");
    for (name, film) in [
        ("dnxhr.mov", include_str!("../films/dnxhr.mov.z.hex")),
        ("dnxhr.mkv", include_str!("../films/dnxhr.mkv.z.hex")),
    ] {
        let player = Player::new(&folder.film(name, &unpacked(film)));
        let Event::Film { size, .. } = player.hear() else { panic!("{name}: no film") };
        assert_eq!(size, Size::new(256, 128).unwrap(), "{name}");
        // Ten pictures of 40 ms.
        let wanted = [3, 9, 0, 5].into_iter().chain((0..10).rev());
        for (number, picture) in (1..).zip(wanted) {
            let which = if number % 2 == 0 { Which::Near } else { Which::Exact };
            player.want(number, picture * 40_000_000, which, (256, 128));
            let (pixels, from, _) = player.picture(number, (256, 128));
            assert_eq!(from, picture * 40_000_000, "{name}");
            is_near(&pixels, 64 * 256 + 128, [on_screen(40 + 16 * picture); 3]);
        }
    }
}

/// As red, green and blue, with one of each for each pixel; and as light and two colours of 12 bits, with one for two pixels.
#[test]
fn colours_of_dnxhr_are_in_their_places() {
    let folder = Folder::new("dnxhr-colours");
    let corners = [(40, 30), (200, 30), (40, 100), (200, 100)];
    let film = unpacked(include_str!("../films/dnxhr-rgb.mov.z.hex"));
    let player = Player::new(&folder.film("rgb.mov", &film));
    player.hear();
    player.want(1, 0, Which::Exact, (256, 128));
    let (pixels, ..) = player.picture(1, (256, 128));
    // FFmpeg made it of 100 and 800 (of 1023) of red and 200 and 900 of green side by side, and 100 and 900 of blue above each other. But it stores light
    // and colours as other films do, and what the head says means another scale of colours: by ST 2019-1, 9.4.1.2, they are stronger by a
    // 45th. These are worked out by that, from what is stored.
    for ((x, y), wanted) in
        corners.into_iter().zip([[24, 50, 24], [21, 225, 200], [229, 50, 24], [225, 225, 200]])
    {
        is_near(&pixels, y * 256 + x, wanted);
    }
    let film = unpacked(include_str!("../films/dnxhr-hqx.mov.z.hex"));
    let player = Player::new(&folder.film("hqx.mov", &film));
    player.hear();
    player.want(1, 0, Which::Exact, (256, 128));
    let (pixels, ..) = player.picture(1, (256, 128));
    for (x, y) in corners {
        let at = (y * 256 + x) * 4;
        let [blue, green, red] = [0, 1, 2].map(|own| pixels[at + own]);
        assert_eq!(green > 128, x > 128, "{x}, {y}: {blue} {green} {red}");
        assert_eq!(blue > red, y > 64, "{x}, {y}: {blue} {green} {red}");
    }
}

/// `FFmpeg`'s films of red, green and blue are marked as light and two colours. Only MOV tells them from such, as it says that they use all numbers.
#[test]
fn dnxhr_that_is_marked_wrongly_has_its_colours() {
    let folder = Folder::new("dnxhr-gbr");
    let film = unpacked(include_str!("../films/dnxhr-gbr.mov.z.hex"));
    let player = Player::new(&folder.film("gbr.mov", &film));
    player.hear();
    player.want(1, 0, Which::Exact, (256, 128));
    let (pixels, ..) = player.picture(1, (256, 128));
    for (x, y) in [(40, 30), (200, 30), (40, 100), (200, 100)] {
        // Of 1023: 100 and 800 of red and 200 and 900 of green side by side, and 100 and 900 of blue above each other.
        let (green, red) = if x < 128 { (50, 25) } else { (224, 199) };
        is_near(&pixels, y * 256 + x, [if y < 64 { 25 } else { 224 }, green, red]);
    }
}

/// Each picture stands alone in `CineForm` too.
#[test]
fn films_of_cineform_are_as_exact() {
    let folder = Folder::new("cineform");
    for (name, film) in [
        ("cineform.mov", include_str!("../films/cineform.mov.z.hex")),
        ("cineform.avi", include_str!("../films/cineform.avi.z.hex")),
    ] {
        let player = Player::new(&folder.film(name, &unpacked(film)));
        let Event::Film { size, .. } = player.hear() else { panic!("{name}: no film") };
        assert_eq!(size, Size::new(128, 96).unwrap(), "{name}");
        let wanted = [3, 9, 0, 5].into_iter().chain((0..10).rev());
        for (number, picture) in (1..).zip(wanted) {
            let which = if number % 2 == 0 { Which::Near } else { Which::Exact };
            player.want(number, picture * 40_000_000, which, (128, 96));
            let (pixels, from, _) = player.picture(number, (128, 96));
            assert_eq!(from, picture * 40_000_000, "{name}");
            is_near(&pixels, 48 * 128 + 64, [on_screen(40 + 16 * picture); 3]);
        }
    }
}

/// Older programs put the pictures of two samples into the first. That one is also 48 lines high, of which the film has 44; the others are neither dark nor
/// light, and not to be seen.
#[test]
fn cineform_in_pairs_has_both_its_pictures() {
    let folder = Folder::new("cineform-pairs");
    let film = unpacked(include_str!("../films/cineform-pairs.avi.z.hex"));
    let player = Player::new(&folder.film("pairs.avi", &film));
    let Event::Film { size, .. } = player.hear() else { panic!("no film") };
    assert_eq!(size, Size::new(64, 44).unwrap());
    // The second of a pair first: it is found by going back.
    for (number, picture) in (1..).zip([3, 0, 1, 2, 1, 3, 2, 0]) {
        player.want(number, picture * 40_000_000, Which::Exact, (64, 44));
        let (pixels, from, _) = player.picture(number, (64, 44));
        assert_eq!(from, picture * 40_000_000);
        // 800 and 200 of 1023, of which 64 to 940 are used.
        let grey = if picture % 2 == 0 { 214 } else { 40 };
        for line in [0, 20, 40, 43] {
            is_near(&pixels, line * 64 + 30, [grey; 3]);
        }
    }
}

/// As red, green and blue of 12 bits, all of whose numbers are used.
#[test]
fn colours_of_cineform_are_in_their_places() {
    let folder = Folder::new("cineform-colours");
    let film = unpacked(include_str!("../films/cineform-rgb.mov.z.hex"));
    let player = Player::new(&folder.film("rgb.mov", &film));
    player.hear();
    player.want(1, 0, Which::Exact, (128, 96));
    let (pixels, ..) = player.picture(1, (128, 96));
    for (x, y) in [(20, 20), (100, 20), (20, 76), (100, 76)] {
        // Of 4095: 400 and 3200 of red and 800 and 3600 of green side by side, and 400 and 3600 of blue above each other.
        let (green, red) = if x < 64 { (50, 25) } else { (224, 199) };
        is_near(&pixels, y * 128 + x, [if y < 48 { 25 } else { 224 }, green, red]);
    }
}

/// What phones record for editing. Each picture stands alone there too.
#[test]
fn films_of_apv_are_as_exact() {
    let folder = Folder::new("apv");
    let player =
        Player::new(&folder.film("apv.mp4", &unpacked(include_str!("../films/apv.mp4.z.hex"))));
    let Event::Film { size, .. } = player.hear() else { panic!("no film") };
    assert_eq!(size, Size::new(64, 48).unwrap());
    let wanted = [3, 9, 0, 5].into_iter().chain((0..10).rev());
    for (number, picture) in (1..).zip(wanted) {
        let which = if number % 2 == 0 { Which::Near } else { Which::Exact };
        player.want(number, picture * 40_000_000, which, (64, 48));
        let (pixels, from, _) = player.picture(number, (64, 48));
        assert_eq!(from, picture * 40_000_000);
        is_near(&pixels, 24 * 64 + 32, [on_screen(40 + 16 * picture); 3]);
    }
}

/// As green, blue and red, all of whose numbers are used, as only the pictures themselves say.
#[test]
fn colours_of_apv_are_in_their_places() {
    let folder = Folder::new("apv-colours");
    let film = unpacked(include_str!("../films/apv-rgb.mp4.z.hex"));
    let player = Player::new(&folder.film("rgb.mp4", &film));
    player.hear();
    player.want(1, 0, Which::Exact, (64, 48));
    let (pixels, ..) = player.picture(1, (64, 48));
    for (x, y) in [(10, 10), (50, 10), (10, 40), (50, 40)] {
        // Of 1023: 200 and 900 of green and 100 and 800 of red side by side, and 100 and 900 of blue above each other.
        let (green, red) = if x < 32 { (50, 25) } else { (224, 199) };
        is_near(&pixels, y * 64 + x, [if y < 24 { 25 } else { 224 }, green, red]);
    }
}

/// The films of `QuickTime` from 1998 on: each picture but two needs others, and of the later codec some are stored after one that is seen later.
#[test]
fn films_of_sorenson_are_as_exact() {
    let folder = Folder::new("sorenson");
    for (name, film) in [
        ("svq1.mov", include_str!("../films/svq1.mov.z.hex")),
        ("svq3.mov", include_str!("../films/svq3.mov.z.hex")),
    ] {
        let player = Player::new(&folder.film(name, &unpacked(film)));
        let Event::Film { size, .. } = player.hear() else { panic!("{name}: no film") };
        assert_eq!(size, Size::new(64, 48).unwrap(), "{name}");
        for (number, picture) in (1..).zip([3, 9, 0, 5].into_iter().chain((0..10).rev())) {
            player.want(number, picture * 40_000_000, Which::Exact, (64, 48));
            let (pixels, from, _) = player.picture(number, (64, 48));
            assert_eq!(from, picture * 40_000_000, "{name}");
            let grey = u8::try_from(40 + 16 * picture).unwrap();
            is_near(&pixels, 24 * 64 + 32, [grey; 3]);
        }
    }
}

/// And some trailers have stills of a title in tracks of their own, before that of the film.
#[test]
fn a_film_is_shown_before_a_still_in_another_track() {
    let folder = Folder::new("still-track");
    let film = unpacked(include_str!("../films/still-in-its-own-track.mov.z.hex"));
    let player = Player::new(&folder.film("still.mov", &film));
    assert!(matches!(player.hear(), Event::Film { .. }));
    player.want(1, 280_000_000, Which::Exact, (64, 48));
    let (pixels, from, _) = player.picture(1, (64, 48));
    assert_eq!(from, 280_000_000);
    is_near(&pixels, 24 * 64 + 32, [152; 3]);
}

/// Indeo 3, of films of Windows from 1992 on. Its films keep black at 16 and white at 235, and a picture has one colour here.
#[test]
fn films_of_indeo_3_are_as_exact() {
    let folder = Folder::new("indeo3");
    let film = unpacked(include_str!("../films/indeo3.avi.z.hex"));
    let player = Player::new(&folder.film("indeo3.avi", &film));
    let Event::Film { size, .. } = player.hear() else { panic!("no film") };
    assert_eq!(size, Size::new(16, 16).unwrap());
    // By BT.601, of what the samples were made with: 128, 12, 236, 2, 254, 54 and 194 of light, and then three with colours.
    let seen = [
        [130; 3],
        [0; 3],
        [255; 3],
        [0; 3],
        [255; 3],
        [44; 3],
        [207; 3],
        [211, 147, 67],
        [50, 114, 194],
        [186, 126, 255],
    ];
    for (number, picture) in (1..).zip([7, 1, 9, 0, 8, 5, 2, 6, 3, 4]) {
        player.want(number, picture * 40_000_000, Which::Exact, (16, 16));
        let (pixels, from, _) = player.picture(number, (16, 16));
        assert_eq!(from, picture * 40_000_000);
        is_near(&pixels, 8 * 16 + 8, seen[usize::try_from(picture).unwrap()]);
    }
}

/// And Indeo 4 and 5, of which half of the pictures here are each made of the one before.
#[test]
fn films_of_indeo_4_and_5_are_as_exact() {
    let folder = Folder::new("indeo5");
    for (name, film, seen) in [
        (
            "indeo4.avi",
            include_str!("../films/indeo4.avi.z.hex"),
            [108, 118, 147, 176, 133, 78, 128, 141, 161, 25],
        ),
        (
            "indeo5.avi",
            include_str!("../films/indeo5.avi.z.hex"),
            [108, 118, 125, 132, 133, 121, 128, 141, 146, 116],
        ),
    ] {
        let player = Player::new(&folder.film(name, &unpacked(film)));
        let Event::Film { size, length, .. } = player.hear() else { panic!("{name}: no film") };
        assert_eq!(size, Size::new(64, 48).unwrap(), "{name}");
        let each = length.nanos() / 10;
        for (number, picture) in (1..).zip([3, 9, 0, 5].into_iter().chain((0..10).rev())) {
            player.want(number, picture * each, Which::Exact, (64, 48));
            let (pixels, from, _) = player.picture(number, (64, 48));
            assert_eq!(from, picture * each, "{name}");
            let light = seen[usize::try_from(picture).unwrap()];
            is_near(&pixels, 24 * 64 + 32, [on_screen(light); 3]);
        }
    }
}

/// It has one sample of each colour for 4 by 4 pixels.
#[test]
fn colours_of_sorenson_1_are_in_their_places() {
    let folder = Folder::new("svq1-colours");
    let film = unpacked(include_str!("../films/svq1-colours.mov.z.hex"));
    let player = Player::new(&folder.film("colours.mov", &film));
    player.hear();
    player.want(1, 0, Which::Exact, (64, 48));
    let (pixels, ..) = player.picture(1, (64, 48));
    for (x, y) in [(12, 10), (52, 10), (12, 38), (52, 38)] {
        // By BT.601, of 127 of light: blue 90 or 160 side by side, and red 100 or 170 above each other.
        let wanted = match (x < 32, y < 24) {
            (true, true) => [60, 160, 88],
            (false, true) => [184, 136, 88],
            (true, false) => [60, 110, 186],
            (false, false) => [184, 86, 186],
        };
        is_near(&pixels, y * 64 + x, wanted);
    }
}

/// Some old films begin with a still of another codec, which our decoder cannot read: then the first picture of the film itself is there.
#[test]
fn a_still_of_another_codec_is_passed_over() {
    let folder = Folder::new("still-first");
    let film = unpacked(include_str!("../films/svq1-after-a-still.mov.z.hex"));
    let player = Player::new(&folder.film("still.mov", &film));
    assert!(matches!(player.hear(), Event::Film { .. }));
    // The still is there for the first 40 ms.
    for (number, picture) in (1..).zip([0, 1, 4, 10, 0, 7]) {
        player.want(number, picture * 40_000_000, Which::Exact, (64, 48));
        let (pixels, from, _) = player.picture(number, (64, 48));
        let own = picture.max(1);
        assert_eq!(from, own * 40_000_000);
        is_near(&pixels, 24 * 64 + 32, [u8::try_from(40 + 16 * (own - 1)).unwrap(); 3]);
    }
}

/// What cameras and studios put their films in: `DNxHD`, and MPEG-2 with pictures that are seen in another order than they are stored in.
#[test]
fn films_in_mxf_are_as_exact() {
    let folder = Folder::new("mxf");
    for (name, film, (width, height), step, count) in [
        ("dnxhd.mxf", include_str!("../films/dnxhd.mxf.z.hex"), (1920, 1080), 60, 3),
        ("mpeg2.mxf", include_str!("../films/mpeg2.mxf.z.hex"), (720, 576), 16, 10),
    ] {
        let player = Player::new(&folder.film(name, &unpacked(film)));
        assert!(matches!(player.hear(), Event::Film { .. }), "{name}");
        for (number, picture) in (1..).zip((0..count).chain((0..count).rev())) {
            player.want(number, picture * 40_000_000, Which::Exact, (width, height));
            let (pixels, from, _) = player.picture(number, (width, height));
            assert_eq!(from, picture * 40_000_000, "{name}");
            let middle = usize::try_from((height / 2 * width) + width / 2).unwrap();
            is_near(&pixels, middle, [on_screen(40 + step * picture); 3]);
        }
    }
}

/// Every other line of `DNxHD` may be of a later time, always the second and those after it.
#[test]
fn dnxhd_of_two_fields_is_seen_as_two_pictures() {
    let folder = Folder::new("dnxhd-fields");
    let film = unpacked(include_str!("../films/dnxhd-fields.mov.z.hex"));
    let player = Player::new(&folder.film("fields.mov", &film));
    assert!(matches!(player.hear(), Event::Film { .. }));
    for (number, light) in (0..).zip([60, 80, 100, 120]) {
        let at = number * 20_000_000;
        // (Made small, both would be mixed.)
        player.want(number + 1, at, Which::Exact, (1920, 1080));
        let (pixels, from, until) = player.picture(number + 1, (1920, 1080));
        assert_eq!((from, until), (at, at + 20_000_000));
        is_near(&pixels, 500 * 1920 + 900, [on_screen(light); 3]);
    }
}

/// That its 1440 samples a line are as wide as 1920, its pictures say, and this file does not.
#[test]
fn dnxhd_says_how_wide_it_is() {
    let folder = Folder::new("dnxhd-narrow");
    let film = unpacked(include_str!("../films/dnxhd-narrow.avi.z.hex"));
    let player = Player::new(&folder.film("narrow.avi", &film));
    let Event::Film { size, .. } = player.hear() else { panic!("no film") };
    assert_eq!(size, Size::new(1920, 1080).unwrap());
}

/// A film that is mostly the same bytes, as it is beside the others.
fn unpacked(film: &str) -> Vec<u8> {
    paranoid_inflate::zlib(&bytes(film), 1 << 22).data
}

/// Tapes: how large a picture is seen is told by its own first blocks, and the colours of those with 30 pictures a second lie four pixels apart.
#[test]
fn films_of_tapes_are_as_exact() {
    let folder = Folder::new("tapes");
    let film = |own| paranoid_inflate::zlib(&bytes(own), 1 << 20).data;
    let pal = film(include_str!("../films/pal.dv.z.hex"));
    let player = Player::new(&folder.film("pal.dv", &pal));
    // 4 by 3 are 704 of its 720 columns.
    let (size, length) = (Size::new(785, 576).unwrap(), Offset::from_nanos(200_000_000));
    assert_eq!(player.hear(), Event::Film { size, length, drawn_of: None });
    for (number, picture) in (1..).zip([4, 0, 2, 3, 1]) {
        player.want(number, picture * 40_000_000, Which::Exact, (72, 57));
        let (pixels, from, _) = player.picture(number, (72, 57));
        assert_eq!(from, picture * 40_000_000);
        is_near(&pixels, 28 * 72 + 36, [on_screen(40 + 40 * picture); 3]);
    }
    let ntsc = film(include_str!("../films/ntsc.dv.z.hex"));
    let player = Player::new(&folder.film("ntsc.dv", &ntsc));
    let Event::Film { size, .. } = player.hear() else { panic!("no film") };
    assert_eq!(size, Size::new(872, 480).unwrap());
    // Its third, of light 120, blue 90 and red 170, by BT.601.
    player.want(1, 70_000_000, Which::Exact, (87, 48));
    let (pixels, ..) = player.picture(1, (87, 48));
    for at in [24 * 87 + 1, 24 * 87 + 43, 24 * 87 + 85] {
        is_near(&pixels, at, [44, 102, 188]);
    }
}

/// While the shuttle is dragged, what comes is the picture of the time that is said, over key pictures too.
#[test]
#[cfg(feature = "h264")]
fn a_drag_over_an_open_group_shows_no_false_picture() {
    shows_no_false_picture("h264-drag", include_str!("../films/h264-open.mp4.hex"));
}

#[test]
#[cfg(feature = "hevc")]
fn a_drag_over_an_open_group_of_hevc_shows_no_false_picture() {
    shows_no_false_picture("hevc-drag", include_str!("../films/hevc-open.mp4.hex"));
}

#[cfg(any(feature = "h264", feature = "hevc"))]
fn shows_no_false_picture(codec: &str, film: &str) {
    let folder = Folder::new(codec);
    let player = Player::new(&folder.film("open", &bytes(film)));
    player.hear();
    for (number, wanted) in (1..).zip((12..48).rev().chain(12..48).chain((0..60).step_by(7))) {
        player.want(number, begins(wanted), Which::Near, (64, 48));
        let (pixels, from, _) = player.picture(number, (64, 48));
        let own = number_of(&pixels);
        assert_eq!(from, begins(own));
        assert!(own <= wanted, "{own} for {wanted}");
    }
}

/// Colours in their places, from samples of 8 bits; and a film of 10.
#[test]
#[cfg(feature = "h264")]
fn colours_and_depths_of_h264_are_kept() {
    keeps_colours_and_depths(
        "h264-colours",
        include_str!("../films/h264-quarters.mp4.hex"),
        include_str!("../films/h264-ten.mp4.hex"),
    );
}

#[test]
#[cfg(feature = "hevc")]
fn colours_and_depths_of_hevc_are_kept() {
    keeps_colours_and_depths(
        "hevc-colours",
        include_str!("../films/hevc-quarters.mp4.hex"),
        include_str!("../films/hevc-ten.mp4.hex"),
    );
}

/// The film of 10 bits is one of VP9, as Theora and VP8 have none.
#[test]
fn colours_and_depths_of_mpeg4_theora_vp8_and_vp9_are_kept() {
    let ten = include_str!("../films/vp9-ten.webm.hex");
    keeps_colours_and_depths(
        "theora-colours",
        include_str!("../films/theora-quarters.ogv.hex"),
        ten,
    );
    keeps_colours_and_depths("mpeg4-colours", include_str!("../films/mpeg4-quarters.avi.hex"), ten);
    keeps_colours_and_depths("vp8-colours", include_str!("../films/vp8-quarters.webm.hex"), ten);
    keeps_colours_and_depths("vp9-colours", include_str!("../films/vp9-quarters.webm.hex"), ten);
}

fn keeps_colours_and_depths(codec: &str, quarters: &str, ten: &str) {
    let folder = Folder::new(codec);
    let player = Player::new(&folder.film("quarters", &bytes(quarters)));
    player.hear();
    player.want(1, 0, Which::Exact, (64, 48));
    let (pixels, ..) = player.picture(1, (64, 48));
    for (x, y, wanted) in [
        (16, 12, [0, 0, 255]),
        (48, 12, [0, 255, 0]),
        (16, 36, [255, 0, 0]),
        (48, 36, [255, 255, 255]),
    ] {
        let at = (y * 64 + x) * 4;
        let own = &pixels[at..at + 3];
        assert!(own.iter().zip(&wanted).all(|(a, b)| a.abs_diff(*b) <= 12), "{own:?} at {x}, {y}");
    }
    let player = Player::new(&folder.film("ten", &bytes(ten)));
    player.hear();
    // Within the picture, whose beginning Matroska rounds.
    player.want(1, begins(7).midpoint(begins(8)), Which::Exact, (64, 48));
    assert_eq!(number_of(&player.picture(1, (64, 48)).0), 7);
}

/// Without its settings no picture can be had, and that is said before one is wanted.
#[test]
#[cfg(feature = "h264")]
fn h264_without_its_settings_is_said_to_be_damaged() {
    is_damaged_without("h264-bare", include_str!("../films/h264.mp4.hex"), *b"avcC");
}

#[test]
#[cfg(feature = "hevc")]
fn hevc_without_its_settings_is_said_to_be_damaged() {
    is_damaged_without("hevc-bare", include_str!("../films/hevc.mp4.hex"), *b"hvcC");
}

#[cfg(any(feature = "h264", feature = "hevc"))]
fn is_damaged_without(codec: &str, film: &str, settings: [u8; 4]) {
    let folder = Folder::new(codec);
    let mut film = bytes(film);
    let at = film.windows(4).position(|own| own == settings.as_slice()).unwrap();
    film[at..at + 4].copy_from_slice(b"free");
    let player = Player::new(&folder.film("bare", &film));
    assert_eq!(player.hear(), Event::Over(Why::Said(Reason::Damaged)));
}

/// An edge that goes 2 pixels to the right with each field, two of which make a picture: each is seen by itself, with the edge where it has it in
/// all rows, for half as long.
#[test]
fn pictures_of_two_times_are_seen_as_two_without_teeth() {
    let folder = Folder::new("fields");
    let films = [
        ("upper.ts", include_str!("../films/fields-upper.ts.hex")),
        ("lower.ts", include_str!("../films/fields-lower.ts.hex")),
        #[cfg(feature = "h264")]
        ("upper.mp4", include_str!("../films/fields-upper.mp4.hex")),
        #[cfg(feature = "h264")]
        ("lower.mp4", include_str!("../films/fields-lower.mp4.hex")),
    ];
    for (name, film) in films {
        let player = Player::new(&folder.film(name, &bytes(film)));
        assert!(matches!(player.hear(), Event::Film { .. }), "{name}");
        for number in 0..20_u64 {
            // 25 a second, so 50; and in the middle of each.
            let at = number * 20_000_000 + 10_000_000;
            player.want(number + 1, at, Which::Exact, (64, 48));
            let (pixels, from, until) = player.picture(number + 1, (64, 48));
            let first = from.abs_diff(number * 20_000_000);
            assert!(
                first < 12_000 && until.abs_diff(from).abs_diff(20_000_000) < 12_000,
                "{name}: {number} from {from:?} until {until:?}"
            );
            let edge = usize::try_from(8 + 2 * number).unwrap();
            for (y, row) in pixels.chunks(64 * 4).enumerate() {
                // Green, which has the most of how light it is; and not beside the edge, where colours are between two.
                let is_light = |x: usize| row[x * 4 + 1] > 120;
                assert!(is_light(edge - 1), "{name}: picture {number}, row {y}");
                assert!(!is_light(edge), "{name}: picture {number}, row {y}");
            }
        }
    }
}

/// What is shown of a picture of two times is not taken for the other half of it, whichever way it goes and whatever will do.
#[test]
fn the_half_that_is_shown_is_not_taken_for_the_other() {
    const MS: u64 = 1_000_000;
    let folder = Folder::new("halves");
    let film = bytes(include_str!("../films/fields-upper.ts.hex"));
    let player = Player::new(&folder.film("halves.ts", &film));
    assert!(matches!(player.hear(), Event::Film { .. }));
    let mut shown = None;
    let mut number = 0;
    for (at, which, half) in [
        // In the third picture, from 80 to 120 ms: on, no farther, back, and the same with a drag.
        (90, Which::Exact, Some(4)),
        (110, Which::Exact, Some(5)),
        (101, Which::Exact, None),
        (119, Which::Near, None),
        (99, Which::Exact, Some(4)),
        (81, Which::Near, None),
        // Into the next one and back into the later half.
        (130, Which::Exact, Some(6)),
        (119, Which::Exact, Some(5)),
        // A film that is behind goes on by whole pictures.
        (115, Which::Soon, Some(6)),
        (155, Which::Soon, Some(8)),
        // And this one stays whole, until another comes.
        (199, Which::Exact, None),
        (219, Which::Exact, Some(10)),
        (221, Which::Exact, Some(11)),
    ] {
        number += 1;
        player.keeper.want(Wish {
            number,
            at: Offset::from_nanos(at * MS),
            which,
            buffer: Buffer::new(u8::try_from(number % 4).unwrap()).unwrap(),
            size: Size::new(64, 48).unwrap(),
            turn: Quarters::default(),
            scales: Scales::default(),
            shown,
        });
        let Some(half) = half else {
            assert_eq!(player.hear(), Event::Same { number }, "{at}");
            continue;
        };
        let (pixels, from, until) = player.picture(number, (64, 48));
        assert!(from.abs_diff(half * 20 * MS) < 12_000, "{at}: from {from}");
        let long = if which == Which::Soon { 40 } else { 20 };
        assert!((until - from).abs_diff(long * MS) < 12_000, "{at}: {from} until {until}");
        let edge = usize::try_from(8 + 2 * half).unwrap() * 4 + 1;
        assert!(pixels[edge - 4] > 120 && pixels[edge] <= 120, "{at}");
        shown = Some(Offset::from_nanos(from));
    }
}

/// The greys as `.ogv` files have them, whose times are numbers of pictures.
#[test]
fn films_of_theora_have_their_pictures() {
    let folder = Folder::new("theora");
    has_the_greys(&folder, "theora.ogv", include_str!("../films/theora.ogv.hex"), 0, 1_000_000);
}

/// The greys as the first films of Flash have them, whose times are thousandths of a second.
#[test]
fn films_of_flash_have_their_pictures() {
    let folder = Folder::new("flash");
    has_the_greys(&folder, "flash.flv", include_str!("../films/flash.flv.hex"), 0, 1_000_000);
}

/// The greys as `FFmpeg` writes them for `RealPlayer`, whose times are thousandths of a second.
#[test]
fn films_of_real_have_their_pictures() {
    let folder = Folder::new("real");
    let first = include_str!("../films/rv10.rm.hex");
    let second = include_str!("../films/rv20.rm.hex");
    for (name, film) in [("rv10.rm", first), ("rv20.rm", second)] {
        has_the_greys(&folder, name, film, 0, 1_000_000);
    }
    // As a server has them for lines of several speeds: a track of the same kind before it that has nothing. Its number follows the
    // chunk's name, length and version.
    let own = bytes(first);
    let at = own.windows(4).position(|own| own == b"MDPR").unwrap();
    let long = usize::from(u16::from_be_bytes([own[at + 6], own[at + 7]]));
    let mut empty = own[at..at + long].to_vec();
    empty[11] = 9;
    let film = [&own[..at], &empty, &own[at..]].concat();
    are_the_greys(&folder, "several.rm", &film, 0, 1_000_000);
}

/// 60x42 of 64x48, 2 from the left and from above, are to be seen. The decoder gives no more than those, while the film says where they are: they
/// are not cut once more, so that the four colours meet where they should, and reach the edges.
#[test]
fn what_the_decoder_has_cut_is_not_cut_again() {
    let folder = Folder::new("theora-cut");
    let film = bytes(include_str!("../films/theora-cut.ogv.hex"));
    let player = Player::new(&folder.film("cut.ogv", &film));
    let Event::Film { size, .. } = player.hear() else { panic!("no film") };
    assert_eq!(size, Size::new(60, 42).unwrap());
    player.want(1, 0, Which::Exact, (60, 42));
    let (pixels, ..) = player.picture(1, (60, 42));
    // (The colours meet at 30 and 22. Two to each side of that they may be mixed.)
    for (x, y, wanted) in [
        (0, 0, [0, 0, 255]),
        (27, 19, [0, 0, 255]),
        (33, 19, [0, 255, 0]),
        (59, 0, [0, 255, 0]),
        (27, 25, [255, 0, 0]),
        (0, 41, [255, 0, 0]),
        (33, 25, [255, 255, 255]),
        (59, 41, [255, 255, 255]),
    ] {
        let at = (y * 60 + x) * 4;
        let own = &pixels[at..at + 3];
        assert!(own.iter().zip(&wanted).all(|(a, b)| a.abs_diff(*b) <= 24), "{own:?} at {x}, {y}");
    }
}

/// The codecs of the first films on home computers. Some have five bits for a colour.
#[test]
fn films_of_the_first_codecs_are_as_exact() {
    let folder = Folder::new("old");
    for (name, film) in [
        ("cvid.avi", include_str!("../films/old-cvid.avi.hex")),
        ("cram.avi", include_str!("../films/old-cram.avi.hex")),
        ("rle.mov", include_str!("../films/old-rle.mov.hex")),
        ("rpza.mov", include_str!("../films/old-rpza.mov.hex")),
        ("smc.mov", include_str!("../films/old-smc.mov.hex")),
    ] {
        has_four_fields(name, &folder.film(name, &bytes(film)));
    }
}

/// Captures and archives, with samples of all kinds: red, green and blue of 8 and 16 bits, colours for each two pixels, for four side by side and for sixteen, of 8
/// bits and of 10; and with all of the range used, as the file says.
#[test]
fn films_that_lose_nothing_are_as_exact() {
    let folder = Folder::new("lossless");
    for (name, film) in [
        ("huff-rgb.avi", include_str!("../films/lossless-huff-rgb.avi.hex")),
        ("huff-yuv.avi", include_str!("../films/lossless-huff-yuv.avi.hex")),
        ("huff-410.avi", include_str!("../films/lossless-huff-410.avi.hex")),
        ("huff-10.mkv", include_str!("../films/lossless-huff-10.mkv.hex")),
        ("ffv1-411.avi", include_str!("../films/lossless-ffv1-411.avi.hex")),
        ("ffv1-10.mov", include_str!("../films/lossless-ffv1-10.mov.hex")),
        ("ffv1-rgb.mkv", include_str!("../films/lossless-ffv1-rgb.mkv.hex")),
        ("ffv1-full.mkv", include_str!("../films/lossless-ffv1-full.mkv.hex")),
    ] {
        has_four_fields(name, &folder.film(name, &bytes(film)));
    }
    // Colours for each sixteen pixels, and sides that are odd: the last columns and rows have none of their own.
    let odd = bytes(include_str!("../films/lossless-huff-odd.avi.hex"));
    let fields = [[0, 0, 255], [0, 255, 0], [255, 0, 0], [132; 3]];
    has_fields_of("huff-odd.avi", &folder.film("huff-odd.avi", &odd), (63, 47), fields);
    // Of the same without colours, how light each is; and all of the range is used, though nothing says so.
    let grey = bytes(include_str!("../films/lossless-ffv1-grey.avi.hex"));
    has_fields("grey.avi", &folder.film("grey.avi", &grey), [[76; 3], [150; 3], [29; 3], [132; 3]]);
}

/// Films of screens, in both versions that Flash has. How large they are, their samples say: it is so too where the file does not.
#[test]
fn films_of_screens_are_as_exact() {
    let folder = Folder::new("screen");
    for (name, film) in [
        ("one.flv", include_str!("../films/screen-one.flv.hex")),
        ("two.flv", include_str!("../films/screen-two.flv.hex")),
    ] {
        let film = bytes(film);
        has_four_fields(name, &folder.film(name, &film));
        let at = film.windows(5).position(|own| own == b"width").unwrap();
        let mut untold = film.clone();
        untold[at] = b'W';
        has_four_fields(name, &folder.film(&format!("untold-{name}"), &untold));
        // A wrong one: 32 instead of 64, as a number of 8 bytes after its kind.
        let mut wrong = film;
        assert_eq!(wrong[at + 5..at + 8], [0, 0x40, 0x50]);
        wrong[at + 7] = 0x40;
        let player = Player::new(&folder.film(&format!("wrong-{name}"), &wrong));
        assert!(matches!(player.hear(), Event::Film { .. }), "{name}");
        player.want(1, 0, Which::Exact, (32, 48));
        let (pixels, ..) = player.picture(1, (32, 48));
        is_near(&pixels, 12 * 32 + 24, [0, 255, 0]);
    }
}

/// The film says which pictures others are made of: not the one just before, though that has all in it too.
#[test]
fn screens_are_made_of_the_last_key_picture() {
    /// Blue, green and red.
    const RED: [u8; 3] = [0, 0, 200];
    const GREEN: [u8; 3] = [0, 200, 0];
    const BLUE: [u8; 3] = [200, 0, 0];
    let folder = Folder::new("screen-key");
    let film = folder.film("key.flv", &bytes(include_str!("../films/screen-key.flv.hex")));
    // Near the upper edge, in the middle, and in the other half, which stays as it was before.
    let wanted = [[RED, RED, RED], [BLUE, BLUE, BLUE], [RED, GREEN, BLUE]];
    for order in [[0, 1, 2], [2, 1, 0]] {
        let player = Player::new(&film);
        assert!(matches!(player.hear(), Event::Film { .. }));
        for (number, picture) in (1..).zip(order) {
            let at = u64::try_from(picture).unwrap() * 100_000_000;
            player.want(number, at, Which::Exact, (32, 16));
            let (pixels, ..) = player.picture(number, (32, 16));
            for ((x, y), colour) in [(8, 2), (8, 8), (24, 8)].into_iter().zip(wanted[picture]) {
                is_near(&pixels, y * 32 + x, colour);
            }
        }
    }
}

/// Red, green, blue and grey, as they are painted: blue first.
fn has_four_fields(name: &str, film: &Path) {
    has_fields(name, film, [[0, 0, 255], [0, 255, 0], [255, 0, 0], [132; 3]]);
}

/// Three pictures of four fields of colour, which get darker by a third with each: forth and back.
fn has_fields(name: &str, film: &Path, fields: [[u64; 3]; 4]) {
    has_fields_of(name, film, (64, 48), fields);
}

/// The same of a film of another size, a little smaller.
fn has_fields_of(
    name: &str,
    film: &Path,
    size: (u32, u32),
    [first, second, third, fourth]: [[u64; 3]; 4],
) {
    let player = Player::new(film);
    let Event::Film { size: told, .. } = player.hear() else { panic!("{name}: no film") };
    assert_eq!(told, Size::new(size.0, size.1).unwrap(), "{name}");
    let wide = usize::try_from(size.0).unwrap();
    for (number, picture) in (1..).zip([0, 1, 2, 1, 0, 2]) {
        let at = picture * 100_000_000;
        player.want(number, at, Which::Exact, size);
        let (pixels, from, _) = player.picture(number, size);
        assert_eq!(from, at, "{name}");
        let light = |own: u64| u8::try_from((own * (3 - picture) + 1) / 3).unwrap();
        for (x, y, colour) in [(16, 12, first), (48, 12, second), (16, 36, third), (48, 36, fourth)]
        {
            is_near(&pixels, y * wide + x, colour.map(light));
        }
    }
}

/// Films whose palettes change along them, in AVI by a chunk of some colours before a picture, and in MOV by another description. The files say of all pictures that
/// decoding can begin there, but most are only a part, and what is seen under it is from an earlier one. So each is asked for by itself, and
/// after others.
#[test]
fn palettes_that_change_are_right_from_anywhere() {
    /// Blue, green and red.
    const RED: [u8; 3] = [0, 0, 200];
    const GREEN: [u8; 3] = [0, 200, 0];
    const BLUE: [u8; 3] = [200, 0, 0];
    const YELLOW: [u8; 3] = [0, 200, 200];
    const TEAL: [u8; 3] = [200, 200, 0];
    const GREY: [u8; 3] = [100, 100, 100];
    let folder = Folder::new("painted");
    let avi = bytes(include_str!("../films/old-painted.avi.hex"));
    let mov = bytes(include_str!("../films/old-painted.mov.hex"));
    // Near the upper edge, below the middle, and near the lower edge.
    let films = [
        (
            "painted.avi",
            avi,
            [
                [RED, RED, RED],
                [RED, GREEN, GREEN],
                [BLUE, YELLOW, GREY],
                [BLUE, BLUE, BLUE],
                [BLUE, TEAL, TEAL],
                // This one has nothing in it, and so is the one before, for longer.
                [BLUE, TEAL, TEAL],
            ],
        ),
        (
            "painted.mov",
            mov,
            [
                [RED, RED, RED],
                [RED, GREEN, GREEN],
                [BLUE, YELLOW, TEAL],
                [BLUE, BLUE, BLUE],
                [BLUE, YELLOW, YELLOW],
                [RED, GREEN, GREY],
            ],
        ),
    ];
    for (name, film, wanted) in films {
        let film = folder.film(name, &film);
        let forth: Vec<_> = (0..6).collect();
        let back: Vec<_> = (0..6).rev().collect();
        let alone = (0..6).map(|own| vec![own]);
        for order in alone.chain([forth, back]) {
            let player = Player::new(&film);
            assert!(matches!(player.hear(), Event::Film { .. }), "{name}");
            for (number, picture) in (1..).zip(&order) {
                let at = u64::try_from(*picture).unwrap() * 100_000_000;
                player.want(number, at, Which::Exact, (32, 32));
                let (pixels, from, _) = player.picture(number, (32, 32));
                let is_empty = name == "painted.avi" && *picture == 5;
                assert_eq!(from, if is_empty { at - 100_000_000 } else { at }, "{name}");
                let seen = [2, 18, 29].map(|y| pixels[y * 32 * 4 + 40..][..3].to_vec());
                assert_eq!(
                    seen,
                    wanted[*picture].map(|own| own.to_vec()),
                    "{name}: {picture}, in {order:?}"
                );
            }
        }
    }
}
