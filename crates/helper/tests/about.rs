//! The real helper that says what is known of a film, or which files are in a list, behind the real watchdog.
//!
//! ffmpeg gave the films their notes; what they are was told to it, not read from here.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "in a test, a panic is the report"
)]

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use capstan_keeper::{Why, about, list};
use capstan_talk::{LONGEST_LIST, Reason};

/// A film in a file that is gone with the test.
struct Film(PathBuf);

impl Film {
    fn new(name: &str, bytes: &[u8]) -> Self {
        let own = std::env::temp_dir().join(format!("capstan-about-{}-{name}", std::process::id()));
        fs::write(&own, bytes).unwrap();
        Self(own)
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        fs::remove_file(&self.0).unwrap();
    }
}

fn told(name: &str, bytes: &[u8]) -> Result<String, Why> {
    let film = Film::new(name, bytes);
    about(env!("CARGO_BIN_EXE_capstan-helper").as_ref(), &film.0, Duration::from_secs(10))
}

fn bytes(film: &str) -> Vec<u8> {
    let digits: Vec<_> = film.chars().filter_map(|own| own.to_digit(16)).collect();
    digits.chunks(2).map(|two| u8::try_from(two[0] * 16 + two[1]).unwrap()).collect()
}

/// The rows under a heading; those of the file have none.
fn under<'a>(text: &'a str, head: &str) -> Vec<(&'a str, &'a str)> {
    let mut now = "";
    let mut rows = Vec::new();
    for line in text.lines() {
        match line.split_once('\t') {
            Some(row) if now == head => rows.push(row),
            Some(_) => {}
            None => now = line,
        }
    }
    rows
}

fn has(text: &str, head: &str, wanted: &[(&str, &str)]) {
    let rows = under(text, head);
    for row in wanted {
        assert!(rows.contains(row), "{row:?} is not in {rows:?}");
    }
}

#[test]
fn a_film_says_what_was_told_to_it() {
    let text = told("notes.mp4", &bytes(include_str!("../films/notes.mp4.hex"))).unwrap();
    has(&text, "", &[("Type", "MP4"), ("Brands", "isom, av01, dby1, iso2, mp41")]);
    let own = [
        ("Title", "A hill in the morning"),
        ("Created", "2026-07-01 06:30:00 UTC"),
        ("Location", "27.59160° N, 86.56400° E"),
        ("Altitude", "8850.0 m above the sea"),
        ("Comment", "two"),
        ("", "lines"),
    ];
    has(&text, "What it says about itself", &own);
    let picture = [
        ("Format", "AV1 (av01)"),
        ("Size", "64 × 48"),
        ("Pictures", "60"),
        ("Rate", "23.976 a second, all as long"),
        ("Key pictures", "3, at the most 0.834 s apart"),
    ];
    has(&text, "Picture", &picture);
    // 79 packets of 256 bytes, each for 1536 samples.
    let sound = [
        ("Format", "AC-3, Dolby Digital (ac-3)"),
        ("Language", "eng"),
        ("Channels", "2, stereo"),
        ("Sample rate", "48,000 Hz"),
        ("Bit rate", "64.000 kbit/s"),
    ];
    has(&text, "Sound", &sound);
    // A number that means nothing for this codec.
    assert!(under(&text, "Sound").iter().all(|own| own.0 != "Bits of a sample"));
}

#[test]
fn a_film_in_matroska_says_as_much_and_what_nobody_knows_has_its_own_name() {
    let text = told("notes.mkv", &bytes(include_str!("../films/notes.mkv.hex"))).unwrap();
    has(&text, "", &[("Type", "Matroska (MKV)")]);
    let own = [("Title", "A hill"), ("Artist", "Somebody"), ("X_OWN", "kept")];
    has(&text, "What it says about itself", &own);
    has(&text, "Picture", &[("Pictures", "60")]);
}

/// The numbers are those that were told to the encoder, x265.
#[test]
fn how_pictures_are_coded_and_how_light_they_are_is_told() {
    let text = told("light.mp4", &bytes(include_str!("../films/light.mp4.hex"))).unwrap();
    let own = [
        ("Profile", "Main 10"),
        ("Bits of a sample", "10"),
        ("Samples of colour", "4:2:0, one for each four pixels"),
        ("Lightest pixel (MaxCLL)", "1,000 cd/m²"),
        ("Lightest picture (MaxFALL)", "400 cd/m²"),
        ("Made on a screen of", "0.0050 to 1000.0000 cd/m²"),
        ("Its red", "x 0.6800, y 0.3200"),
        ("Its white", "x 0.3127, y 0.3290"),
    ];
    has(&text, "Picture", &own);
    let rows = under(&text, "Picture");
    let encoder = rows.iter().find(|own| own.0 == "Encoder's settings").unwrap();
    assert!(encoder.1.contains("x265") && encoder.1.contains(" cll=1000,400"), "{encoder:?}");
}

/// Either may say it alone. If they differ, it is as it is painted: as the codec has it.
#[test]
fn colours_are_told_by_the_codec_or_else_by_the_file() {
    const PQ: &str =
        "PQ, as HDR10 and Dolby Vision have it: HDR, shown here in the ordinary range (16)";
    let own = [
        ("Colours", "BT.2020, a wide range (9)"),
        ("Brightness curve", PQ),
        ("Colour matrix", "BT.2020 (9)"),
    ];
    // Here only the codec says it.
    let alone = bytes(include_str!("../films/light.mp4.hex"));
    assert!(!alone.windows(4).any(|own| own == b"colr"));
    // And here the file says BT.709 of each of the three, which the codec contradicts.
    let mut other = bytes(include_str!("../films/pq-hevc.mp4.hex"));
    let at = other.windows(8).position(|own| own == b"colrnclx").unwrap() + 8;
    other[at..at + 6].copy_from_slice(&[0, 1, 0, 1, 0, 1]);
    for (name, film) in [("alone.mp4", alone), ("other.mp4", other)] {
        has(&told(name, &film).unwrap(), "Picture", &own);
    }
    // Of what the codec leaves open, here the curve, it is as the file says: 4 bytes of a version, 4 of others, and the curve after the primaries.
    let mut open = bytes(include_str!("../films/hlg-vp9.mp4.hex"));
    let curve = open.windows(4).position(|own| own == b"vpcC").unwrap() + 12;
    assert_eq!(open[curve], 18);
    open[curve] = 2;
    let text = told("open.mp4", &open).unwrap();
    has(
        &text,
        "Picture",
        &[("Brightness curve", "HLG: HDR, shown here in the ordinary range (18)")],
    );
}

/// A tape has no head of its own: its first picture says all.
#[test]
fn a_tape_says_what_its_pictures_say() {
    let film = paranoid_inflate::zlib(&bytes(include_str!("../films/ntsc.dv.z.hex")), 1 << 20).data;
    let text = told("ntsc.dv", &film).unwrap();
    has(&text, "", &[("Type", "DV, as it comes from a tape")]);
    let own = [
        ("Format", "DV (dvc)"),
        ("Size", "720 × 480"),
        ("Samples of colour", "4:1:1, one for each four pixels side by side"),
        ("Shape of the picture", "16:9"),
        ("Time code at the beginning", "00:00:00:00"),
    ];
    has(&text, "Picture", &own);
}

/// What editors work with is called by its name, and what holds it too.
#[test]
fn films_of_studios_have_their_names() {
    let of = |name: &str, film: &str| {
        told(name, &paranoid_inflate::zlib(&bytes(film), 1 << 22).data).unwrap()
    };
    let text = of("film.mxf", include_str!("../films/dnxhd.mxf.z.hex"));
    has(&text, "", &[("Type", "MXF, of cameras and studios")]);
    has(&text, "Picture", &[("Size", "1920 × 1080"), ("Profile", "DNxHD")]);
    let text = of("film.mov", include_str!("../films/cineform-rgb.mov.z.hex"));
    has(&text, "Picture", &[("Format", "CineForm, of GoPro (CFHD)"), ("Profile", "444")]);
}

#[test]
fn old_films_have_their_names() {
    for (film, name) in [
        (include_str!("../films/indeo3.avi.z.hex"), "Indeo 3.2 (IV32)"),
        (include_str!("../films/indeo4.avi.z.hex"), "Indeo 4 (IV41)"),
        (include_str!("../films/indeo5.avi.z.hex"), "Indeo 5 (IV50)"),
        (include_str!("../films/svq3.mov.z.hex"), "Sorenson Video 3 (SVQ3)"),
        (include_str!("../films/svq1-after-a-still.mov.z.hex"), "Sorenson Video 1 (SVQ1)"),
    ] {
        let film = paranoid_inflate::zlib(&bytes(film), 1 << 22).data;
        has(&told("film.mov", &film).unwrap(), "Picture", &[("Format", name)]);
    }
}

#[test]
fn old_sound_of_films_has_its_name() {
    for (film, name) in [
        (include_str!("../films/tone-imc.avi.z.hex"), "Intel Music Coder"),
        (include_str!("../films/tone-indeo-audio.avi.z.hex"), "Indeo Audio"),
    ] {
        let film = paranoid_inflate::zlib(&bytes(film), 1 << 20).data;
        let text = told("film.avi", &film).unwrap();
        assert!(text.contains(name), "{text}");
    }
}

/// Its pictures say which of its kinds it is.
#[test]
fn a_film_of_dnxhr_says_which_kind_it_is() {
    let film = bytes(include_str!("../films/dnxhr-hqx.mov.z.hex"));
    let text = told("hqx.mov", &paranoid_inflate::zlib(&film, 1 << 20).data).unwrap();
    let own = [
        ("Format", "DNxHD or DNxHR, of Avid (AVdh)"),
        ("Profile", "DNxHR HQX"),
        ("Samples of colour", "4:2:2, one for each two pixels side by side"),
    ];
    has(&text, "Picture", &own);
}

#[test]
fn what_is_no_film_or_not_there_has_a_reason() {
    assert_eq!(told("nothing", b"nothing at all"), Err(Why::Said(Reason::NoFilm)));
    let own = about(
        env!("CARGO_BIN_EXE_capstan-helper").as_ref(),
        "/nowhere/at/all".as_ref(),
        Duration::from_secs(10),
    );
    assert_eq!(own, Err(Why::Said(Reason::Unreadable)));
}

/// Sold films and music are mostly locked. That is no damage, and no codec that is missing here.
#[test]
fn what_is_encrypted_is_called_so() {
    let mut film = bytes(include_str!("../films/eac3.mp4.hex"));
    let at = film.windows(4).position(|own| own == b"ec-3").unwrap();
    for name in [b"enca", b"drms"] {
        film[at..at + 4].copy_from_slice(name);
        let text = told("locked.mp4", &film).unwrap();
        assert!(text.contains("encrypted, and cannot be played"), "{text}");
    }
}

#[test]
fn a_list_says_which_files_it_has() {
    let read = |name: &str, bytes: &[u8]| {
        let file = Film::new(name, bytes);
        list(env!("CARGO_BIN_EXE_capstan-helper").as_ref(), &file.0, Duration::from_secs(10))
    };
    let own = read("two.m3u", b"#EXTM3U\n#EXTINF:1,One\none.mp3\nfile:///two%21.mp3\n");
    assert_eq!(own, Ok(vec!["one.mp3".into(), "/two!.mp3".into()]));
    assert_eq!(read("none.m3u", b""), Ok(Vec::new()));
    // As long as it may be, and one more.
    let mut long = vec![b'a'; LONGEST_LIST];
    assert_eq!(read("long.m3u", &long).map(|own| own.len()), Ok(1));
    long.push(b'a');
    assert_eq!(read("longer.m3u", &long), Err(Why::Said(Reason::TooMuch)));
}

/// Whether a film can be shown while it is fetched, how its rows were taken, and which loudspeakers its sound is for.
#[test]
fn how_a_film_is_laid_out_and_meant_to_be_heard_is_told() {
    let first = told("first.mp4", &bytes(include_str!("../films/eac3.mp4.hex"))).unwrap();
    let index = "at the beginning, so that it can be shown while it is still fetched";
    assert!(first.contains(&format!("Index\t{index}\n")), "{first}");
    has(&first, "Picture", &[("Rows of a picture", "all taken at once (progressive)")]);
    let six = "front left, front right, middle, low sounds, left side, right side";
    let said = ("Bit rate, as it is said", "96.000 kbit/s");
    has(&first, "Sound", &[("Loudspeakers", six), said]);
    let fields = told("fields.ts", &bytes(include_str!("../films/fields-upper.ts.hex"))).unwrap();
    let rows = "may be taken at two times by turns (interlaced)";
    has(&fields, "Picture", &[("Rows of a picture", rows)]);
}
