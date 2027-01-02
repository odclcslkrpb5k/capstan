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

mod made;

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
    has_the_tone_and_then(name, film, (loud, from), 0.0);
}

/// The same, and after it nothing is louder than `rest`.
fn has_the_tone_and_then(name: &str, film: &str, (loud, from): ([f32; 2], usize), rest: f32) {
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
        let after = loudest(&side[from + second / 2 * 3 + 4096..]);
        assert!(after <= rest, "{name}: {after}");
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

/// Sound of old films. Differences grow by steps, so that a tone needs some samples to be as loud as it was. That of telephones is heard at 8000 samples a second there, and is not exact.
#[test]
fn sound_of_old_films_is_where_they_have_it() {
    has_the_tone("ima.mov", OLD[0], [0.25, 0.125], 48_004);
    has_the_tone("ima.avi", OLD[1], [0.25, 0.125], 48_004);
    has_the_tone("ms.wav", OLD[2], [0.25, 0.125], 48_000);
    // One channel, and 8000 samples a second: a tone after one second there too.
    let film = Film::new("gsm.avi", &bytes(include_str!("../films/gsm.avi.hex")));
    let mut listener = film.listen();
    assert_eq!(listener.track().map(|own| own.rate.get()), Ok(8000));
    let left = side(&all(&mut listener), 0);
    assert!(loudest(&left[..7800]) < 0.01);
    let ups = left[8400..11_600].windows(2).filter(|own| own[0] < 0.0 && own[1] >= 0.0).count();
    assert!((397..=403).contains(&ups), "{ups}");
    for (name, film) in [("ima.mov", OLD[0]), ("ima.avi", OLD[1]), ("ms.wav", OLD[2])] {
        is_the_same_from_anywhere(&format!("{name}-from"), film, 1e-3);
    }
}

/// Windows Media Audio. By ffmpeg's times all is heard a frame late, of 2048 samples: its encoder begins with one that it does not tell. The last has times
/// as Windows writes them, a frame earlier but for the first packet, and so the tone is where it was recorded, to a thousandth of a second.
#[cfg(feature = "wma")]
#[test]
fn sound_of_windows_is_where_its_times_have_it() {
    for (name, film, from) in [
        ("one.wma", include_str!("../films/wma-one.wma.hex"), 50_048),
        ("two.wma", include_str!("../films/wma.wma.hex"), 50_048),
        ("windows.wma", include_str!("../films/wma-windows.wma.hex"), 48_048),
    ] {
        // Its encoder leaves some of the tone's end, 100 dB below the loudest.
        has_the_tone_and_then(name, film, ([0.25, 0.125], from), 1e-5);
    }
    // Those have some noise that the decoder makes, which is another after a jump. This one has 44,100 samples a second, and none.
    let film = include_str!("../films/wma-exact.wma.hex");
    is_the_same_but_for_its_clock("exact.wma", film, &[50_000, 55_555, 61_003, 72_500]);
}

/// Professional, with frames that say how long they are and without, and Lossless: from the start, and wherever a jump goes. They have 44,100 samples a second and are
/// silent until the 22,050th. From there to the 66,150th there is a tone, 0.4 as loud as can be: 1000 Hz on the left, 1500 Hz on the right. paranoid-codecs made them.
#[cfg(feature = "wma")]
#[test]
fn sound_of_later_windows_is_where_its_times_have_it() {
    /// Before this one all has a tone in the shortest of them, whose last frames are not told of.
    const TOLD: usize = 65_000;
    let made = |at: usize, side: u16| {
        let since = f32::from(u16::try_from(at.saturating_sub(22_050)).unwrap()) / 44_100.0;
        0.4 * (since * std::f32::consts::TAU * f32::from(1000 + 500 * side)).sin()
    };
    // How far off it is. The file counts in thousandths of a second, 44 samples: it is heard up to so many early or late, which is one number for all.
    let off = |own: &[f32], from: usize| {
        let late = |late: usize| {
            let two = own.chunks(2).enumerate().take(TOLD - from).skip(44);
            let off = two.map(|(at, own)| {
                let at = from + at + 44 - late;
                (own[0] - made(at, 0)).abs().max((own[1] - made(at, 1)).abs())
            });
            off.fold(0.0, f32::max)
        };
        (0..=88).map(late).fold(f32::INFINITY, f32::min)
    };
    // Professional loses some, and Lossless nothing: what is left there is of this sum. It can be begun with in only three of its 15 packets.
    for (name, film, most) in [
        ("pro.wma", include_str!("../films/wma-pro.wma.z.hex"), 0.01),
        ("untold.wma", include_str!("../films/wma-pro-untold.wma.z.hex"), 0.01),
        ("lossless.wma", include_str!("../films/wma-lossless.wma.z.hex"), 0.001),
    ] {
        let film = Film::new(name, &paranoid_inflate::zlib(&bytes(film), 1 << 20).data);
        let mut listener = film.listen();
        assert_eq!(listener.track().map(|own| own.rate.get()), Ok(44_100));
        let whole = off(&all(&mut listener), 0);
        assert!(whole < most, "{name}: off by {whole}");
        for from in (1000..60_000).step_by(2950) {
            let own = off(&listener.block(u64::try_from(from).unwrap()).unwrap(), from);
            assert!(own < most, "{name} from {from}: off by {own}");
        }
    }
}

/// Voice, which has 8,000 samples a second and cannot store a tone: very quiet noise, and a buzz that is first louder than 0.05 at sample 8,210, by paranoid-codecs, which
/// made it. After a jump a voice is not the same to the bit, as it is made from its own past, but it begins where it did.
#[cfg(feature = "wma")]
#[test]
fn a_voice_of_windows_is_where_its_times_have_it() {
    const BEGINS: usize = 8210;
    let film = bytes(include_str!("../films/wma-voice.wma.z.hex"));
    let film = Film::new("voice.wma", &paranoid_inflate::zlib(&film, 1 << 20).data);
    let mut listener = film.listen();
    assert_eq!(listener.track().map(|own| own.rate.get()), Ok(8000));
    let own = side(&all(&mut listener), 0);
    let begins = |own: &[f32]| own.iter().position(|own| own.abs() > 0.05).unwrap();
    // The file counts in thousandths of a second: 8 samples.
    assert!(begins(&own).abs_diff(BEGINS) <= 8, "begins at {}", begins(&own));
    // The noise goes on to the end, which the decoder only hands on once it is told that nothing follows.
    let end = own.iter().rposition(|own| *own != 0.0).unwrap();
    assert!((23_900..24_010).contains(&end), "ends at {end}");
    for from in (4200..8200).step_by(500) {
        let block = listener.block(u64::try_from(from).unwrap()).unwrap();
        let begins = from + begins(&side(&block, 0));
        assert!(begins.abs_diff(BEGINS) <= 8, "from {from}: begins at {begins}");
    }
    let ends = |own: &[f32]| own.iter().rposition(|own| own.abs() > 0.05).unwrap();
    // The same, but from the fourth packet on it is 30 ms later, by its times: that is not taken for their being off.
    let film = bytes(include_str!("../films/wma-voice-gap.wma.z.hex"));
    let film = Film::new("gap.wma", &paranoid_inflate::zlib(&film, 1 << 20).data);
    let late = ends(&side(&all(&mut film.listen()), 0)) - ends(&own);
    assert!(late.abs_diff(240) <= 8, "{late} samples later");
    // It ends where it did, when it was come to from a packet that is not the first.
    for from in (13_500..16_000).step_by(500) {
        let block = listener.block(u64::try_from(from).unwrap()).unwrap();
        let ends = (from + ends(&side(&block, 0)), ends(&own));
        assert!(ends.0.abs_diff(ends.1) <= 8, "from {from}: ends at {ends:?}");
    }
}

/// AMR of phones, narrow and wide: nothing for a second, a buzz for one, and nothing again. Where the buzz is first louder than 200 of 32,768, and from where on there is
/// silence, is told by paranoid-codecs, which made them. After a jump it is as good as the same.
#[cfg(feature = "amr")]
#[test]
fn a_voice_of_phones_is_where_it_was_said() {
    const HEARD: f32 = 200.0 / 32_768.0;
    for (name, film, rate, wanted) in [
        ("narrow.amr", include_str!("../films/narrow.amr.hex"), 8000, 8044),
        ("wide.amr", include_str!("../films/wide.amr.hex"), 16_000, 16_124),
    ] {
        let film = Film::new(name, &bytes(film));
        let mut listener = film.listen();
        assert_eq!(listener.track().map(|own| own.rate.get()), Ok(rate));
        let own = side(&all(&mut listener), 0);
        let begins = |own: &[f32]| own.iter().position(|own| own.abs() > HEARD).unwrap();
        assert_eq!(begins(&own), wanted, "{name}");
        let second = usize::try_from(rate).unwrap();
        assert!(own[second * 12 / 5..].iter().all(|own| *own == 0.0), "{name}: no silence");
        // From before the buzz, and from within it.
        let mut from = |at: usize| side(&listener.block(u64::try_from(at).unwrap()).unwrap(), 0);
        let near = second * 9 / 10;
        assert_eq!(near + begins(&from(near)), wanted, "{name}");
        let within = second * 3 / 2;
        let (long, block) = (second / 4, from(within));
        let there = &own[within..within + long];
        let off: f32 = block.iter().zip(there).map(|(one, two)| (one - two).powi(2)).sum();
        let loud: f32 = there.iter().map(|own| own.powi(2)).sum();
        // 40 dB below it. (With nothing before what is wanted, it is 19.)
        assert!(loud > 0.0 && off < loud / 10_000.0, "{name}: {off} of {loud}");
    }
}

/// Speex, narrow and wide: nothing for a second, a buzz for one that swells three times, half as loud on the right, and nothing again. Where the buzz is
/// first louder than 200 of 32,768 and how loud it is on each side, as the root of the mean square, is what libspeex makes of it, but for one thing:
/// the files say that their first samples, 40 or 143, are heard before the beginning, as the encoder is so late. Without that all is later. (`FFmpeg` has a decoder of its own too, whose wide sound is
/// another: 12 dB below it, where this one is 73.)
#[test]
fn a_voice_of_speex_is_as_loud_as_it_was_said_and_where() {
    const HEARD: f32 = 200.0 / 32_768.0;
    for (name, film, rate, wanted) in [
        (
            "narrow.spx",
            include_str!("../films/speex-narrow.spx.hex"),
            8000,
            [(8080 - 40, 0.091_41), (8080 - 40, 0.043_17)],
        ),
        (
            "wide.spx",
            include_str!("../films/speex-wide.spx.hex"),
            16_000,
            [(16_193 - 143, 0.092_95), (16_207 - 143, 0.043_90)],
        ),
    ] {
        let film = Film::new(name, &bytes(film));
        let mut listener = film.listen();
        assert_eq!(listener.track().map(|own| own.rate.get()), Ok(rate));
        let all = all(&mut listener);
        let second = usize::try_from(rate).unwrap();
        for (own, (from, loud)) in wanted.into_iter().enumerate() {
            let side = side(&all, own);
            let begins = side.iter().position(|own| own.abs() > HEARD).unwrap();
            assert!(begins.abs_diff(from) <= 1, "{name}: begins at {begins}");
            let part = &side[second * 11 / 10..second * 19 / 10];
            let count = f32::from(u16::try_from(part.len()).unwrap());
            let own = (part.iter().map(|own| own * own).sum::<f32>() / count).sqrt();
            assert!((own / loud - 1.0).abs() < 0.01, "{name}: {own} for {loud}");
            assert!(loudest(&side[second * 9 / 4..]) < 1e-4, "{name}: no silence");
        }
        // From within the buzz.
        let at = second * 3 / 2;
        let block = listener.block(u64::try_from(at).unwrap()).unwrap();
        let there = &all[at * 2..at * 2 + second / 2];
        let off: f32 = block.iter().zip(there).map(|(one, two)| (one - two).powi(2)).sum();
        let loud: f32 = there.iter().map(|own| own.powi(2)).sum();
        // The same, as it was silent within what is decoded before. (After the 10 frames that the decoder asks for, it is 27 dB and 4.)
        assert!(off < loud / 10_000.0, "{name}: {off} of {loud}");
    }
}

/// DV has its sound within the pictures: 1000 waves a second, as loud on both sides.
#[test]
fn sound_of_tapes_is_within_their_pictures() {
    for (name, film) in [
        ("pal.dv", include_str!("../films/pal.dv.z.hex")),
        ("ntsc.dv", include_str!("../films/ntsc.dv.z.hex")),
    ] {
        let film = Film::new(name, &paranoid_inflate::zlib(&bytes(film), 1 << 20).data);
        let mut listener = film.listen();
        assert_eq!(listener.track().map(|own| own.rate.get()), Ok(48_000));
        let heard = all(&mut listener);
        for at in [0, 1] {
            let own = side(&heard, at);
            assert!((0.08..0.13).contains(&loudest(&own[..7000])), "{}", loudest(&own));
            let ups = own[..7200].windows(2).filter(|own| own[0] < 0.0 && own[1] >= 0.0).count();
            assert!((149..=150).contains(&ups), "{name}: {ups}");
        }
    }
}

const OLD: [&str; 3] = [
    include_str!("../films/adpcm-ima.mov.hex"),
    include_str!("../films/adpcm-ima.avi.hex"),
    include_str!("../films/adpcm-ms.wav.hex"),
];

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

/// 4800 samples whose values are known: a tone of 1000 Hz from the 960th on, a quarter and an eighth of the loudest.
#[test]
fn sound_without_loss_is_as_it_was_to_the_last_sample() {
    // Half of what its numbers are apart, and what a float is off. (Those of mu-law are 512 apart where they are
    // as high as here: ITU-T G.711.)
    let whole = 0.6 / 32_768.0;
    for (name, film, most) in [
        ("low-first", include_str!("../films/plain-low-first.mov.hex"), whole),
        ("high-first", include_str!("../films/plain-high-first.mov.hex"), whole),
        ("real", include_str!("../films/plain-real.mkv.hex"), 1e-6),
        ("whole", include_str!("../films/plain-whole.mp4.hex"), whole),
        ("law", include_str!("../films/plain-law.mov.hex"), 1.01 / 128.0),
        ("flac", include_str!("../films/flac.mp4.hex"), whole),
        ("alac", include_str!("../films/alac.mp4.hex"), whole),
        ("wavpack", include_str!("../films/wavpack.wv.hex"), whole),
        ("wavpack-mkv", include_str!("../films/wavpack.mkv.hex"), whole),
        ("tta", include_str!("../films/tta.tta.hex"), whole),
        ("tta-mkv", include_str!("../films/tta.mkv.hex"), whole),
        ("monkey", include_str!("../films/monkey.ape.hex"), whole),
    ] {
        let film = Film::new(name, &bytes(film));
        let mut listener = film.listen();
        let all = all(&mut listener);
        let mut wave = [0_f32; 48];
        for (at, own) in wave.iter_mut().enumerate() {
            *own = (f32::from(u8::try_from(at).unwrap()) / 48.0 * std::f32::consts::TAU).sin();
        }
        for (at, both) in all.chunks(2).enumerate() {
            let loud = if (960..4800).contains(&at) { wave[at % 48] } else { 0.0 };
            for (own, wanted) in both.iter().zip([loud / 4.0, loud / 8.0]) {
                assert!((own - wanted).abs() <= most, "{name}: {own}, not {wanted}, at {at}");
            }
        }
        // And from the middle on. Matroska counts in thousandths of a second, of which this is half of one.
        let off = if name == "real" || name.ends_with("-mkv") { 24 } else { 0 };
        for from in [1000, 3001] {
            let own = listener.block(from).unwrap();
            let at = usize::try_from(from).unwrap();
            let is_there = |at: usize| own[..1500] == all[at * 2..at * 2 + 1500];
            assert!((at - off..=at + off).any(is_there), "{name} from {from}");
        }
    }
}

/// Every 16th sample is one louder, so that each place is told by what is heard. There are three frames, and each is decoded in pieces: what is wanted
/// may be in any, right where one begins or ends, or in two at once.
#[test]
fn frames_that_are_decoded_in_pieces_are_the_same_from_anywhere() {
    const LONG: u64 = 160_000;
    const FRAME: u64 = 73_728;
    const PIECE: u64 = 4096;
    let film = Film::new("pieces.ape", &bytes(include_str!("../films/monkey-ramp.ape.hex")));
    let mut listener = film.listen();
    let block = u64::try_from(BLOCK).unwrap();
    let places = [
        0,
        1,
        PIECE - 1,
        PIECE,
        FRAME - block,
        FRAME - 1,
        FRAME,
        FRAME + 1,
        2 * FRAME - 7,
        2 * FRAME,
        30_000,
        FRAME + 5 * PIECE,
        LONG - block,
        LONG - 3,
        LONG,
    ];
    for from in places {
        // Two in a row, the second of which goes on from the first.
        for from in [from, from + block] {
            let own = listener.block(from).unwrap();
            for (at, both) in (from..).zip(own.chunks(2)) {
                let loud = if at < LONG { f32::from(u16::try_from(at / 16).unwrap()) } else { 0.0 };
                let is_right = both.iter().all(|own| (own * 32_768.0 - loud).abs() < 0.6);
                assert!(is_right, "{both:?}, not {loud}, at {at} from {from}");
            }
        }
    }
}

/// ffmpeg hears the tone of Vorbis at 48,145 as well, by the times that the film has: its first packet has nothing to be heard, and the
/// next begins after 3 ms.
#[test]
fn flac_and_vorbis_are_where_the_film_has_them() {
    has_the_tone("flac-long", FLAC[0], [0.25, 0.125], 48_000);
    has_the_tone("flac-six", FLAC[1], [0.25 * SHARE; 2], 48_000);
    has_the_tone("vorbis", VORBIS[0], [0.25, 0.125], 48_145);
    has_the_tone("vorbis-six", VORBIS[1], [0.25 * SHARE; 2], 48_145);
}

/// But for the thousandths of a second that Matroska counts in: the tone goes on as it does in the whole film, and nothing is missing.
fn is_the_same_but_for_its_clock(name: &str, film: &str, places: &[u64]) {
    let film = Film::new(name, &bytes(film));
    let mut listener = film.listen();
    let all = all(&mut listener);
    for &from in places {
        let own = listener.block(from).unwrap();
        let at = usize::try_from(from).unwrap();
        // Half a thousandth of a second, for the place of the packet and for that in the whole film.
        let is_there = |at: usize| own[..1500] == all[at * 2..at * 2 + 1500];
        assert!((at - 48..=at + 48).any(is_there), "{name} from {from}");
    }
}

#[test]
fn vorbis_is_the_same_from_wherever_it_begins() {
    is_the_same_but_for_its_clock(
        "vorbis-from",
        VORBIS[0],
        &[50_000, 61_003, 72_500, 80_000, 99_999],
    );
}

const FLAC: [&str; 2] =
    [include_str!("../films/flac.mkv.hex"), include_str!("../films/flac-six.mkv.hex")];
const VORBIS: [&str; 2] =
    [include_str!("../films/vorbis.webm.hex"), include_str!("../films/vorbis-six.webm.hex")];

/// ffmpeg, whose encoder begins later than it says, hears the tone of DTS at 48,513.
#[cfg(feature = "dts")]
#[test]
fn dts_is_where_the_film_has_it() {
    has_the_tone("dts", DTS[0], [0.25, 0.125], 48_513);
    has_the_tone("dts-six", DTS[1], [0.25 * SHARE; 2], 48_513);
    // The stream does not say that it is of a disc, and nothing else says that it is DTS but its number.
    has_the_tone("dts.ts", include_str!("../films/dts.ts.hex"), [0.25, 0.125], 48_513);
}

#[cfg(feature = "dts")]
#[test]
fn dts_is_the_same_from_wherever_it_begins() {
    // The third is a little before a packet of which the film says that it begins there already, as thousandths of a second are too
    // coarse for it: there, no packet is decoded to spare.
    is_the_same_but_for_its_clock("dts-from", DTS[0], &[50_000, 61_003, 101 * 512 - 8]);
}

/// Two packets of soft noise, 4096 samples each and another on each side. How loud each is there, as the root of the mean square, is what `FFmpeg`
/// makes of them.
#[cfg(feature = "dts")]
#[test]
fn dts_express_is_as_loud_as_it_should_be() {
    let film = Film::new("express.mkv", &bytes(include_str!("../films/dts-express.mkv.hex")));
    let mut listener = film.listen();
    assert_eq!(listener.track().map(|own| u64::from(own.rate.get())), Ok(RATE));
    let all = all(&mut listener);
    for (own, wanted) in [(0, [1.2874e-4, 2.4015e-5]), (1, [1.2793e-4, 4.2643e-5])] {
        let side = side(&all, own);
        for (part, wanted) in side.chunks(4096).zip(wanted) {
            let mean = part.iter().map(|own| own * own).sum::<f32>() / 4096.0;
            let loud: f32 = mean.sqrt();
            assert!((loud / wanted - 1.0_f32).abs() < 0.01, "{own}: {loud} for {wanted}");
        }
        assert!(loudest(&side[2 * 4096..]) <= 0.0);
    }
}

#[cfg(feature = "dts")]
const DTS: [&str; 2] =
    [include_str!("../films/dts.mkv.hex"), include_str!("../films/dts-six.mkv.hex")];

#[cfg(feature = "truehd")]
#[test]
fn truehd_is_where_the_film_has_it() {
    has_the_tone("truehd", TRUEHD[0], [0.25, 0.125], 48_000);
    has_the_tone("truehd-six", TRUEHD[1], [0.25 * SHARE; 2], 48_000);
}

/// It can only be begun at some of its packets, and each has less than a thousandth of a second.
#[cfg(feature = "truehd")]
#[test]
fn truehd_is_the_same_from_wherever_it_begins() {
    is_the_same_but_for_its_clock("truehd-from", TRUEHD[0], &[50_000, 61_003, 72_500]);
}

#[cfg(feature = "truehd")]
const TRUEHD: [&str; 2] =
    [include_str!("../films/truehd.mkv.hex"), include_str!("../films/truehd-six.mkv.hex")];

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

/// Four tracks: a tone in English; one of a kind that nobody knows; silence in German, which is the one that is meant for all; and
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

/// A tape that says it was recorded with its high tones louder has them as they were: this one of 1 kHz by 0.37 dB less, which is what a pole at
/// 50 µs and a zero at 15 make of it.
#[test]
fn a_tape_with_louder_high_tones_is_heard_without() {
    let film = paranoid_inflate::zlib(&bytes(include_str!("../films/ntsc.dv.z.hex")), 1 << 20).data;
    let mut louder = film.clone();
    let mut packs = 0;
    for block in louder.as_chunks_mut::<80>().0 {
        // Blocks of sound, whose pack is what the source was like.
        if block[0] >> 5 == 3 && block[3] == 0x51 {
            block[4] = (block[4] & !3) | 1;
            packs += 1;
        }
    }
    assert!(packs > 0);
    let [plain, less] = [("plain.dv", film), ("louder.dv", louder)].map(|(name, film)| {
        let film = Film::new(name, &film);
        all(&mut film.listen())
    });
    assert_eq!(plain.len(), less.len());
    for at in [0, 1] {
        let part = loudest(&side(&less, at)[100..7000]) / loudest(&side(&plain, at)[100..7000]);
        assert!((0.956..0.961).contains(&part), "{part}");
    }
}

/// Films of Flash have one second of nothing, half a second of the tone, and nothing; and other rates than most. Where the tone begins and how loud it is
/// are what `FFmpeg` hears: its encoder of Nellymoser makes it quiet after its first block, and that of MP3 begins later than it says.
#[test]
fn sound_of_flash_is_where_the_film_has_it() {
    for (name, film, rate, from, loud) in [
        ("adpcm.flv", include_str!("../films/adpcm.flv.hex"), 11_025, 11_028, [0.2657, 0.1338]),
        ("nelly.flv", include_str!("../films/nellymoser.flv.hex"), 16_000, 16_129, [0.0653; 2]),
        ("mp3.flv", include_str!("../films/mp3.flv.hex"), 44_100, 45_208, [0.2375, 0.1189]),
    ] {
        let film = Film::new(name, &bytes(film));
        let mut listener = film.listen();
        assert_eq!(listener.track().map(|own| own.rate.get()), Ok(rate), "{name}");
        let all = all(&mut listener);
        let tenth = usize::try_from(rate / 10).unwrap();
        for (own, (loud, most)) in loud.into_iter().zip([0.25, 0.125]).enumerate() {
            let side = side(&all, own);
            let begins = side.iter().position(|own| own.abs() > most / 3.0).unwrap();
            assert!(begins.abs_diff(from) <= 1, "{name}: begins at {begins}");
            let own = loudest(&side[tenth * 12..tenth * 14]);
            assert!((own / loud - 1.0).abs() < 0.01, "{name}: {own} for {loud}");
            assert!(
                loudest(&side[..tenth * 9]).max(loudest(&side[tenth * 16..])) < 0.001,
                "{name}"
            );
        }
        // In the tone, from the middle on. Its times are thousandths of a second, of which this is one.
        let at = tenth * 12 + 7;
        let own = listener.block(u64::try_from(at).unwrap()).unwrap();
        let off = tenth / 100 + 1;
        let is_there = |at: usize| {
            own[..1500].iter().zip(&all[at * 2..]).all(|(own, all)| (own - all).abs() < 1e-5)
        };
        assert!((at - off..=at + off).any(is_there), "{name} from {at}");
    }
}

/// Intel Music Coder and Indeo Audio in films of Windows: a second of the tone, on both sides the same and as loud as it was made.
#[test]
fn sound_of_intel_is_as_high_and_as_loud_as_it_was() {
    for (name, film, rate) in [
        ("music.avi", include_str!("../films/tone-imc.avi.z.hex"), 11_025),
        ("indeo.avi", include_str!("../films/tone-indeo-audio.avi.z.hex"), 22_050),
    ] {
        let film = Film::new(name, &paranoid_inflate::zlib(&bytes(film), 1 << 20).data);
        let mut listener = film.listen();
        assert_eq!(listener.track().map(|own| own.rate.get()), Ok(rate), "{name}");
        let all = all(&mut listener);
        let tenth = usize::try_from(rate / 10).unwrap();
        for own in [0, 1] {
            let tone = &side(&all, own)[tenth * 2..tenth * 7];
            let ups = tone.windows(2).filter(|own| own[0] < 0.0 && own[1] >= 0.0).count();
            assert!((499..=501).contains(&ups), "{name}: {ups}");
            let most = loudest(tone);
            assert!((most / 0.25 - 1.0).abs() < 0.1, "{name}: {most}");
        }
    }
}

/// An AVI of Indeo Audio with blocks by lot, for one ear, each in a chunk of its own, of which only each `apart`th tells its levels by itself.
fn by_lot(blocks: usize, apart: usize) -> Vec<u8> {
    const RATE: u32 = 22_050;
    let chunk = |name: &[u8], own: &[u8]| {
        [name, &u32::try_from(own.len()).unwrap().to_le_bytes(), own].concat()
    };
    let mut lot = 1u32;
    let mut all = b"movi".to_vec();
    for at in 0..blocks {
        // Two bits of nothing, one for two channels, 34 in six, and whether the levels are its own. Three more choose tables, and the rest is by lot.
        let head: u16 = 34 << 7 | u16::from(at % apart == 0) << 6;
        let mut block = head.to_le_bytes().to_vec();
        for _ in 2..64 {
            // (The numbers of Numerical Recipes, of which the upper bits are good enough.)
            lot = lot.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            block.push(lot.to_be_bytes()[0]);
        }
        all.extend(chunk(b"00wb", &block));
    }
    // What the stream is: 256 samples in a unit of 64 bytes, and so many of them in a second.
    let mut stream = b"auds".to_vec();
    for own in [0, 0, 0, 0, 256, RATE, 0, u32::try_from(blocks).unwrap(), 64, 0, 64, 0, 0] {
        stream.extend(own.to_le_bytes());
    }
    let mut format = Vec::new();
    format.extend([0x0402u16, 1].iter().flat_map(|own| own.to_le_bytes()));
    format.extend([RATE, RATE / 4].iter().flat_map(|own| own.to_le_bytes()));
    format.extend([64u16, 2, 4, 2, 0].iter().flat_map(|own| own.to_le_bytes()));
    let stream = [b"strl".to_vec(), chunk(b"strh", &stream), chunk(b"strf", &format)].concat();
    let heads = [b"hdrl".to_vec(), chunk(b"avih", &[0; 56]), chunk(b"LIST", &stream)].concat();
    let own = [b"AVI ".to_vec(), chunk(b"LIST", &heads), chunk(b"LIST", &all)].concat();
    chunk(b"RIFF", &own)
}

/// Most blocks of Intel's only tell how their levels differ from those before. Whoever jumps hears the same as whoever came there, also where the last one that
/// tells its own is as far back as in the worst of the real films.
#[test]
fn sound_of_intel_is_the_same_from_anywhere() {
    for apart in [52, 346] {
        let film = Film::new(&format!("lot-{apart}.avi"), &by_lot(1000, apart));
        let all = all(&mut film.listen());
        for at in [apart / 2, apart - 1, apart, apart + 1].map(|own| own * 256 + 7) {
            let own = film.listen().block(u64::try_from(at).unwrap()).unwrap();
            assert!(own[..] == all[at * 2..at * 2 + own.len()], "{apart} from {at}");
            assert!(loudest(&own) > 0.0, "{apart} from {at}");
        }
    }
}

/// A film of Flash says nothing of its Speex, which is wide and for one ear. The tone is there for a fifth of a second, and then not.
#[test]
fn a_voice_of_flash_is_where_the_film_has_it() {
    let film = Film::new("speex.flv", &bytes(include_str!("../films/speex.flv.hex")));
    let mut listener = film.listen();
    assert_eq!(listener.track().map(|own| own.rate.get()), Ok(16_000));
    let side = side(&all(&mut listener), 0);
    for part in 0..10 {
        // (Its encoder begins some hundredths of a second later.)
        let at = part * 6400 + 1200;
        let [tone, none] = [at, at + 3200].map(|at| loudest(&side[at..at + 1600]));
        assert!((0.2..0.32).contains(&tone) && none < 0.02, "{part}: {tone} and {none}");
    }
}

/// A packet of Musepack may have minutes of sound, and so more bytes than one of any other kind. Here the first has 3 MB of nothing at its end.
#[test]
fn a_very_long_packet_is_heard() {
    /// So many bytes as a number of four times seven bits has room for, and the first packet some more than it had.
    const MORE: usize = 3 << 20;
    let film = bytes(include_str!("../films/musepack.mpc.hex"));
    let at = film.windows(2).position(|own| own == b"AP").unwrap();
    let digits = film[at + 2..].iter().position(|own| *own < 128).unwrap() + 1;
    let own = film[at + 2..].iter().take(digits);
    let size = own.fold(0, |sum, own| sum << 7 | usize::from(own & 127));
    let new = size - digits + 4 + MORE;
    let mut long = film[..at + 2].to_vec();
    let part = |up: usize, more: u8| u8::try_from(new >> up & 127).unwrap() | more;
    long.extend([part(21, 128), part(14, 128), part(7, 128), part(0, 0)]);
    long.extend(&film[at + 2 + digits..at + size]);
    long.resize(long.len() + MORE, 0);
    long.extend(&film[at + size..]);
    let (long, film) = (Film::new("long.mpc", &long), Film::new("not-long.mpc", &film));
    let (mut own, mut wanted) = (long.listen(), film.listen());
    assert_eq!(own.block(50_000).unwrap(), wanted.block(50_000).unwrap());
    assert!(loudest(&own.block(50_000).unwrap()) > 0.2);
}

/// Samples of three files, as the format's own decoder makes them (`libmpcdec`): noise of version 7, by paranoid-codecs; and the tone, by the format's own
/// encoder, with 64 frames in a packet and with one. The place is told by the file to the sample, and from wherever it begins it is the same to the bit.
#[test]
fn musepack_is_as_its_own_program_has_it() {
    let tone = [
        (43_000, [0.0, 0.0]),
        (44_150, [0.18631, 0.09316]),
        (50_000, [-0.24351, -0.12166]),
        (80_011, [0.0, 0.0]),
    ];
    let noise = [
        (0, [0.00091, 0.07449]),
        (700, [0.00606, -0.01611]),
        (5000, [-0.00057, 0.00043]),
        (20_001, [0.01017, 0.00551]),
        (45_000, [0.00293, -0.02632]),
        (60_500, [0.02277, 0.00725]),
        (68_000, [-0.02722, 0.0063]),
    ];
    for (name, film, places) in [
        ("seven", include_str!("../films/musepack-seven.mpc.hex"), &noise[..]),
        ("eight", include_str!("../films/musepack.mpc.hex"), &tone),
        ("short", include_str!("../films/musepack-short.mpc.hex"), &tone),
    ] {
        let film = Film::new(name, &bytes(film));
        let mut listener = film.listen();
        assert_eq!(listener.track().map(|own| own.rate.get()), Ok(44_100), "{name}");
        let all = all(&mut listener);
        for &(at, wanted) in places {
            let own = &all[at * 2..at * 2 + 2];
            let is_right = own.iter().zip(wanted).all(|(own, wanted)| (own - wanted).abs() < 2e-5);
            assert!(is_right, "{name} at {at}: {own:?}, not {wanted:?}");
            let own = listener.block(u64::try_from(at).unwrap()).unwrap();
            assert!(own[..] == all[at * 2..at * 2 + own.len()], "{name} from {at}");
        }
    }
}

/// Bits a second of an SACD.
const FAST: u32 = 2_822_400;

/// A quarter of a second of nothing, one of the tone, and one of nothing, as an SACD has it: a bit is 1 more often the louder it is.
fn one_bit(loud: f64) -> Vec<u8> {
    let (mut first, mut second, mut last) = (0.0, 0.0, 1.0);
    let bit = |at: u32| {
        let is_there = (FAST / 4..FAST / 2).contains(&at);
        let turn = (f64::from(at) / f64::from(FAST) * 1000.0 * std::f64::consts::TAU).sin();
        first += if is_there { loud * turn } else { 0.0 } - last;
        second += first - last;
        last = if second >= 0.0 { 1.0 } else { -1.0 };
        u8::from(last > 0.0)
    };
    let all: Vec<_> = (0..FAST / 4 * 3).map(bit).collect();
    all.chunks(8).map(|own| own.iter().fold(0, |sum, own| sum << 1 | own)).collect()
}

fn chunk(name: [u8; 4], own: &[u8]) -> Vec<u8> {
    let long = u64::try_from(own.len()).unwrap().to_be_bytes();
    let odd = vec![0; own.len() % 2];
    [&name[..], &long, own, &odd].concat()
}

/// A DSDIFF of two channels, not packed (`DSD `) or packed (`DST `).
fn of_disc(name: [u8; 4], sound: &[u8]) -> Vec<u8> {
    let told = [
        b"SND ".to_vec(),
        chunk(*b"FS  ", &FAST.to_be_bytes()),
        chunk(*b"CHNL", b"\0\x02SLFTSRGT"),
        chunk(*b"CMPR", &[&name[..], b"\0"].concat()),
    ];
    let own = [
        b"DSD ".to_vec(),
        chunk(*b"FVER", &[1, 5, 0, 0]),
        chunk(*b"PROP", &told.concat()),
        chunk(name, sound),
    ];
    chunk(*b"FRM8", &own.concat())
}

/// Sony's file of the same: blocks of 4096 bytes of one channel, each of whose bytes has its first bit last.
fn of_sony(sides: &[Vec<u8>; 2]) -> Vec<u8> {
    let [left, right] = sides;
    let mut sound = Vec::new();
    for (left, right) in left.chunks(4096).zip(right.chunks(4096)) {
        for own in [left, right] {
            sound.extend(own.iter().map(|own| own.reverse_bits()));
            sound.resize(sound.len().next_multiple_of(4096), 0);
        }
    }
    let long = |own: usize| u64::try_from(own).unwrap().to_le_bytes();
    let mut film =
        [b"DSD ", &long(28)[..], &long(92 + sound.len()), &long(0), b"fmt ", &long(52)].concat();
    film.extend([1, 0, 2, 2, FAST, 1].iter().flat_map(|own: &u32| own.to_le_bytes()));
    film.extend(
        [
            &long(left.len() * 8)[..],
            &4096_u32.to_le_bytes(),
            &[0; 4],
            b"data",
            &long(12 + sound.len()),
            &sound,
        ]
        .concat(),
    );
    film
}

/// The same sound as numbers of 16 bits, with more of them than any player is given.
fn very_fast(rate: u32) -> Vec<u8> {
    let mut sound = Vec::new();
    for at in 0..rate / 4 * 3 {
        let is_there = (rate / 4..rate / 2).contains(&at);
        let turn = (f64::from(at) / f64::from(rate) * 1000.0 * std::f64::consts::TAU).sin();
        for loud in [0.25, 0.125] {
            let own = if is_there { loud * turn } else { 0.0 };
            #[expect(clippy::cast_possible_truncation, clippy::as_conversions, reason = "small")]
            sound.push((own * 32_767.0).round() as i16);
        }
    }
    wave(rate, &sound)
}

/// A WAV of two channels.
fn wave(rate: u32, sound: &[i16]) -> Vec<u8> {
    let sound: Vec<_> = sound.iter().flat_map(|own| own.to_le_bytes()).collect();
    let four = |own: usize| u32::try_from(own).unwrap().to_le_bytes();
    let told = [&[1, 0, 2, 0][..], &rate.to_le_bytes(), &(rate * 4).to_le_bytes(), &[4, 0, 16, 0]];
    let (told, all, long) = (told.concat(), four(36 + sound.len()), four(sound.len()));
    [b"RIFF", &all[..], b"WAVEfmt ", &four(16), &told, b"data", &long, &sound].concat()
}

/// SACDs have 2.8 million bits a second and more, from which eight times fewer samples are made, and then half as many until a player is given them.
#[test]
fn sound_with_very_many_samples_is_where_the_film_has_it() {
    let sides = [one_bit(0.25), one_bit(0.125)];
    let both: Vec<_> =
        sides[0].iter().zip(&sides[1]).flat_map(|(left, right)| [*left, *right]).collect();
    // 75 frames a second, each of which says that its bits are as they are.
    let frames = both.chunks(2 * 4704).map(|own| chunk(*b"DSTF", &[&[0], own].concat()));
    let count = u32::try_from(both.len().div_ceil(2 * 4704)).unwrap();
    let head = chunk(*b"FRTE", &[&count.to_be_bytes()[..], &[0, 75]].concat());
    let frames: Vec<_> = std::iter::once(head).chain(frames).flatten().collect();
    for (name, film, rate) in [
        ("tone.dsf", of_sony(&sides), 176_400),
        ("tone.dff", of_disc(*b"DSD ", &both), 176_400),
        ("packed.dff", of_disc(*b"DST ", &frames), 176_400),
        ("fast.wav", very_fast(384_000), 192_000),
        ("faster.wav", very_fast(705_600), 176_400),
    ] {
        let film = Film::new(name, &film);
        let mut listener = film.listen();
        assert_eq!(listener.track().map(|own| own.rate.get()), Ok(rate), "{name}");
        let all = all(&mut listener);
        let tenth = usize::try_from(rate / 10).unwrap();
        for (own, loud) in [0.25_f32, 0.125].into_iter().enumerate() {
            let side = side(&all, own);
            // How much of the tone there is in a tenth of a second, and how much of the one a quarter of a turn later.
            let part = |from: usize| {
                let own = (from..from + tenth).zip(&side[from..]);
                let turn = |at: usize| {
                    f64::from(u32::try_from(at).unwrap()) / f64::from(rate)
                        * 1000.0
                        * std::f64::consts::TAU
                };
                let sums = own.fold([0.0, 0.0], |[one, other], (at, own)| {
                    let (sin, cos) = turn(at).sin_cos();
                    [one + sin * f64::from(*own), other + cos * f64::from(*own)]
                });
                sums.map(|own| own * 2.0 / f64::from(rate / 10))
            };
            // (Making samples of bits takes some millionths of a second, of which the other tone tells: a tenth of it is 16.)
            let [[tone, other], before, after] = [tenth * 3, tenth, tenth * 6].map(part);
            let loud = f64::from(loud);
            assert!((tone / loud - 1.0).abs() < 0.005, "{name}: {tone} for {loud}");
            assert!((other / loud).abs() < 0.06, "{name}: {other} beside {loud}");
            let rest = before.into_iter().chain(after).fold(0.0, |most, own| own.abs().max(most));
            assert!(rest < 1e-4, "{name}: {rest}");
        }
        for from in [tenth + 1, tenth * 3 + 77, tenth * 6] {
            let own = listener.block(u64::try_from(from).unwrap()).unwrap();
            assert!(own[..] == all[from * 2..from * 2 + own.len()], "{name} from {from}");
        }
    }
}

/// What the last samples of all are made of ends with them, and still they are there.
#[test]
fn sound_with_very_many_samples_is_heard_to_its_end() {
    let film = Film::new("end.wav", &wave(384_000, &vec![8192; 2 * 8000]));
    let own = film.listen().block(0).unwrap();
    let own = side(&own, 0);
    assert!((own[3000] - 0.25).abs() < 1e-4, "{}", own[3000]);
    assert!(own[3990..4000].iter().all(|own| *own > 0.1), "{:?}", &own[3990..4000]);
    assert!(loudest(&own[4000..]) <= 0.0);
}

/// Samples as `FFmpeg` has them. Of two films of paranoid-codecs' making, of frames by lot: Cook with two channels together, also in Matroska with four packets woven into each other, and 28.8, of which each part is made
/// from the seconds before. Of two like them with Sipro's sound, of its longest frames and of those with 16,000 samples a second. And of 14.4, which `FFmpeg` made, in a
/// film and in a file as the first `RealAudio` had them: its numbers are whole, and after a jump a loud tone is off by 0.01, however much comes before. (The second is louder than any sound
/// should be, and is cut off at 1: these are places where it is not.)
#[test]
fn sound_of_real_is_where_the_film_has_it() {
    let cook = [
        (3000, [0.00056, -0.0018]),
        (11_111, [0.00098, -0.00279]),
        (25_000, [-0.00283, -0.00444]),
        (44_000, [0.00367, -0.00092]),
    ];
    let second =
        [(509, [-0.3551; 2]), (9018, [0.6009; 2]), (30_005, [-0.5153; 2]), (45_003, [-0.8639; 2])];
    let first =
        [(816, [-0.4423; 2]), (9114, [-0.4419; 2]), (22_727, [-0.3555; 2]), (37_122, [-0.4686; 2])];
    let sipro = [
        (1198, [0.0431; 2]),
        (10_015, [-0.4250; 2]),
        (17_604, [-0.0152; 2]),
        (28_027, [0.0791; 2]),
    ];
    let wide =
        [(1259, [0.0237; 2]), (9641, [0.1641; 2]), (17_304, [-0.0030; 2]), (28_074, [-0.0135; 2])];
    for (name, film, rate, places, off) in [
        ("cook.rm", include_str!("../films/cook.rm.hex"), 44_100, cook, 2e-5),
        ("cook.mkv", include_str!("../films/cook.mkv.hex"), 44_100, cook, 2e-5),
        ("second.rm", include_str!("../films/real-second.rm.hex"), 8000, second, 0.01),
        ("first.rm", include_str!("../films/real-first.rm.hex"), 8000, first, 0.02),
        ("first.ra", include_str!("../films/real-first.ra.hex"), 8000, first, 0.02),
        ("sipro.rm", include_str!("../films/sipro.rm.hex"), 8000, sipro, 1e-3),
        ("wide.rm", include_str!("../films/sipro-wide.rm.hex"), 16_000, wide, 1e-3),
    ] {
        let film = Film::new(name, &bytes(film));
        let mut listener = film.listen();
        assert_eq!(listener.track().map(|own| own.rate.get()), Ok(rate), "{name}");
        let all = all(&mut listener);
        for (at, wanted) in places {
            let own = &all[at * 2..at * 2 + 2];
            let is_right = own.iter().zip(wanted).all(|(own, wanted)| (own - wanted).abs() < off);
            assert!(is_right, "{name} at {at}: {own:?}, not {wanted:?}");
            // From there on. Its times are thousandths of a second, of which this is one.
            let own = listener.block(u64::try_from(at).unwrap()).unwrap();
            let clock = usize::try_from(rate / 1000).unwrap() + 1;
            let is_there = |at: usize| {
                own[..1500].iter().zip(&all[at * 2..]).all(|(own, all)| (own - all).abs() < off)
            };
            assert!((at - clock..=at + clock).any(is_there), "{name} from {at}");
        }
    }
}

/// `FFmpeg`, which made it, hears the tone 259 samples later than it was made.
#[test]
fn what_others_made_is_heard_in_films_of_real() {
    let film = Film::new("ac3.rm", &bytes(include_str!("../films/ac3.rm.hex")));
    let mut listener = film.listen();
    assert_eq!(listener.track().map(|own| own.rate.get()), Ok(44_100));
    let all = all(&mut listener);
    for (own, loud) in [0.25_f32, 0.125].into_iter().enumerate() {
        let side = side(&all, own);
        let begins = side.iter().position(|own| own.abs() > loud / 3.0).unwrap();
        assert!(begins.abs_diff(44_359) <= 1, "begins at {begins}");
        let most = loudest(&side[50_000..60_000]);
        assert!((most / loud - 1.0).abs() < 0.05, "{most} for {loud}");
    }
}

/// Where there is, its sound waits for the first picture.
#[test]
fn it_is_known_whether_there_is_anything_to_see() {
    for (name, film, wanted) in [
        ("seen.mp4", include_str!("../films/ac3.mp4.hex"), false),
        ("alone.mkv", include_str!("../films/cook.mkv.hex"), true),
    ] {
        let film = Film::new(name, &bytes(film));
        assert_eq!(film.listen().track().map(|own| own.is_alone), Ok(wanted), "{name}");
    }
}

/// 415 packets of 768 samples, 16,000 a second. Only the first can be decoded by itself, as a free encoder (Ittiam's) makes them unless it is asked for
/// others. The tone is there from 17 seconds on, for two, and so after more packets than are decoded for a block otherwise.
#[cfg(feature = "aac")]
#[test]
fn xhe_aac_is_the_same_from_wherever_it_begins() {
    /// It has a quarter of a million bytes, once it is not packed.
    const PLAIN: usize = 1 << 19;
    let film = bytes(include_str!("../films/xhe-late.mp4.z.hex"));
    let film = Film::new("xhe.mp4", &paranoid_inflate::zlib(&film, PLAIN).data);
    let mut listener = film.listen();
    assert_eq!(listener.track().map(|own| own.rate.get()), Ok(16_000));
    let blocks = 320_000 / long();
    let all: Vec<_> = (0..blocks).flat_map(|own| listener.block(own * long()).unwrap()).collect();
    for (own, loud) in [0.25, 0.125].into_iter().enumerate() {
        let side = side(&all, own);
        assert!(loudest(&side[..270_000]) < 0.001);
        assert!((loudest(&side[275_000..300_000]) / loud - 1.0).abs() < 0.1);
    }
    for from in [290_000, 2_000, 280_001, 300_000, 272_500] {
        let at = usize::try_from(from * 2).unwrap();
        assert!(listener.block(from).unwrap() == all[at..at + BLOCK * 2], "from {from}");
    }
}

/// Of Sony's Walkmans: eight frames by lot, over and over, with channels that are stored apart and together. How loud they are, and what they are in two
/// places, is what `FFmpeg` has for the same.
#[test]
fn atrac_is_where_the_film_has_it() {
    /// Where the frames begin, and before that how long all of them are.
    const HEAD: usize = 60;
    const TIMES: usize = 20;
    for (name, own, louds, places) in [
        (
            "atrac.wav",
            include_str!("../films/atrac.wav.hex"),
            [0.036_295, 0.054_121],
            [[0.000_36, 0.008_66], [-0.002_27, 0.002_32]],
        ),
        (
            "atrac-pair.wav",
            include_str!("../films/atrac-pair.wav.hex"),
            [0.214_372, 0.138_317],
            [[-0.006_571, -0.001_074], [0.001_420, 0.027_126]],
        ),
    ] {
        let own = bytes(own);
        let mut film = own[..HEAD - 4].to_vec();
        let frames = own[HEAD..].repeat(TIMES);
        film.extend(u32::try_from(frames.len()).unwrap().to_le_bytes());
        film.extend(frames);
        let film = Film::new(name, &film);
        let mut listener = film.listen();
        assert_eq!(listener.track().map(|own| own.rate.get()), Ok(44_100));
        let all = all(&mut listener);
        for (own, loud) in louds.into_iter().enumerate() {
            assert!((loudest(&side(&all, own)) / loud - 1.0).abs() < 0.001, "{name}");
        }
        for (at, both) in [5_000, 100_001].into_iter().zip(places) {
            for (own, all) in both.iter().zip(&all[at * 2..]) {
                assert!((own - all).abs() < 1e-5, "{name} at {at}");
            }
        }
        // Two of these are where a frame of 1024 samples begins, which has most of those before it.
        for from in [60_001, 1_023, 1_024, 40_960, 100_000, 51_200, 47_000] {
            let at = usize::try_from(from * 2).unwrap();
            let own = listener.block(from).unwrap();
            assert!(own == all[at..at + BLOCK * 2], "{name} from {from}");
        }
    }
}

/// Of Sony's later ones: two frames of `ATRAC3plus` by lot, over and over, of one channel. How loud they are, and what they are in two places, is what
/// `FFmpeg` has for the same.
#[test]
fn atrac3plus_is_where_the_film_has_it() {
    /// Where the frames begin.
    const HEAD: usize = 96;
    const TIMES: usize = 40;
    let own = bytes(include_str!("../films/atrac-plus.oma.hex"));
    let mut film = own[..HEAD].to_vec();
    film.extend(own[HEAD..].repeat(TIMES));
    let film = Film::new("atrac-plus.oma", &film);
    let mut listener = film.listen();
    assert_eq!(listener.track().map(|own| own.rate.get()), Ok(44_100));
    let all = all(&mut listener);
    let left = side(&all, 0);
    assert!((loudest(&left) / 0.794_304 - 1.0).abs() < 0.001, "{}", loudest(&left));
    for (at, own) in [(5_000, -0.137_893), (60_000, -0.026_990)] {
        assert!((left[at] - own).abs() < 1e-4, "{} at {at}", left[at]);
    }
    for from in [60_001, 2_047, 2_048, 40_960, 100_000, 43_008, 47_000] {
        let at = usize::try_from(from * 2).unwrap();
        let own = listener.block(from).unwrap();
        assert!(own == all[at..at + BLOCK * 2], "from {from}");
    }
}

/// `QDesign` Music 2, as of an old `QuickTime` film: two packets of tones and noise by lot, over and over, with four in each of the film's samples, and an index that
/// is compressed. How loud it is, and what it is in two places, is what `FFmpeg` has for the same.
#[test]
fn qdesign_music_is_where_the_film_has_it() {
    /// Where the packets begin.
    const HEAD: usize = 317;
    const TIMES: usize = 40;
    let own = bytes(include_str!("../films/qdesign.mov.hex"));
    let mut film = own[..HEAD].to_vec();
    film.extend(own[HEAD..].repeat(TIMES));
    let film = Film::new("qdesign.mov", &film);
    let mut listener = film.listen();
    assert_eq!(listener.track().map(|own| own.rate.get()), Ok(44_100));
    let all = all(&mut listener);
    let left = side(&all, 0);
    assert!((loudest(&left) / 0.559_967 - 1.0).abs() < 0.001, "{}", loudest(&left));
    for (at, own) in [(5_000, -0.354_065), (5_100, -0.071_869)] {
        assert!((left[at] - own).abs() < 1e-3, "{} at {at}", left[at]);
    }
    // (There is noise in it, which is another after a jump: up to 0.015.)
    for from in [60_001, 8_191, 8_192, 100_000, 47_000] {
        let at = usize::try_from(from * 2).unwrap();
        let own = listener.block(from).unwrap();
        let off = own.iter().zip(&all[at..]).map(|(own, all)| own - all).collect::<Vec<_>>();
        assert!(loudest(&off) < 0.03, "from {from}: {}", loudest(&off));
    }
}

/// The size of the tag at its beginning cannot be, for which the reader of paranoid-codecs 4ed77b1 asked for the same bytes for ever.
#[test]
fn a_tag_whose_size_cannot_be_is_said_to_be_damaged() {
    let mut film = b"ea3\x03\0\0\xFF\xFF\xFF\xFF".to_vec();
    film.resize(4096, 0);
    let film = Film::new("tag.oma", &film);
    assert_eq!(film.listen().track(), Err(Why::Said(Reason::Damaged)));
}

/// The first `QDesign` Music, of `QuickTime` 3: three packets of tones and noise by lot, over and over, of two channels. How loud it is, and what it is in two
/// places, is what `FFmpeg` has for the same.
#[test]
fn the_first_qdesign_music_is_where_the_film_has_it() {
    /// Where the packets begin.
    const HEAD: usize = 613;
    const TIMES: usize = 40;
    /// So far the noise is off at the most from one time that the packets come to the next, measured in what `FFmpeg` hears: it is by lot. The loudest is ten times that.
    const NOISE: f32 = 0.002;
    let own = bytes(include_str!("../films/qdesign-first.mov.hex"));
    let mut film = own[..HEAD].to_vec();
    film.extend(own[HEAD..].repeat(TIMES));
    let film = Film::new("qdesign-first.mov", &film);
    let mut listener = film.listen();
    assert_eq!(listener.track().map(|own| own.rate.get()), Ok(44_032));
    let all = all(&mut listener);
    for (own, loud) in [0.020_142, 0.007_477].into_iter().enumerate() {
        let own = loudest(&side(&all, own));
        assert!((own - loud).abs() < NOISE, "{own}");
    }
    for (at, [left, right]) in [(5_000, [0.012_451, -0.001_160]), (60_000, [0.013_092, 0.003_052])]
    {
        assert!(
            (all[at * 2] - left).abs() < NOISE * 2.0
                && (all[at * 2 + 1] - right).abs() < NOISE * 2.0
        );
    }
    // (Both have noise of their own.)
    for from in [60_001, 24_575, 24_576, 100_000, 47_000] {
        let at = usize::try_from(from * 2).unwrap();
        let own = listener.block(from).unwrap();
        let off = own.iter().zip(&all[at..]).map(|(own, all)| own - all).collect::<Vec<_>>();
        assert!(loudest(&off) < NOISE * 2.0, "from {from}: {}", loudest(&off));
    }
}

/// Shorten is one stream without any index: so a jump has to decode all before it, or what comes after the last place that it knows. The first jump
/// goes over more than is decoded for one question, and is silent until it is there.
#[test]
fn shorten_is_exact_after_any_jump() {
    /// 20 minutes.
    const BLOCKS: u32 = 20 * 60 * made::RATE / made::LONG;
    /// Where there is a tone for a second or so: in the first minute, in the eighth, and in the last.
    const LOUD: [u32; 3] = [40 * 187, 7 * 60 * 187, 19 * 60 * 187];
    let film =
        made::shorten(BLOCKS, |own| LOUD.iter().any(|from| (*from..from + 200).contains(&own)));
    let film = Film::new("long.shn", &film);
    let mut listener = film.listen();
    assert_eq!(listener.track().map(|own| own.rate.get()), Ok(made::RATE));
    let place = |loud: usize, more: u32| LOUD[loud] * made::LONG + more;
    let wanted = |from: u32| -> Vec<f32> {
        let long = u32::try_from(BLOCK).unwrap();
        (from..from + long).flat_map(|at| [f32::from(made::tone(at)) / 32_768.0, 0.0]).collect()
    };
    // As often as it takes, which is once for some six minutes.
    let last = place(2, 5_000);
    let blocks = (0..8).map(|_| listener.block(last.into()).unwrap());
    let blocks: Vec<_> = blocks.take_while(|own| loudest(own) == 0.0).collect();
    assert!((1..6).contains(&blocks.len()), "after {} times", blocks.len());
    assert_eq!(listener.block(last.into()).unwrap(), wanted(last));
    // Now all is known, and each jump is there at once.
    for (loud, more) in [(1, 77), (0, 0), (2, 4_096), (1, 30_000), (0, 12_345), (2, 1)] {
        let from = place(loud, more);
        assert!(listener.block(from.into()).unwrap() == wanted(from), "{loud}: {more}");
    }
    // On from there, and where nothing is.
    let from = place(1, 40_000);
    assert_eq!(listener.block(from.into()).unwrap(), wanted(from));
    let next = from + u32::try_from(BLOCK).unwrap();
    assert_eq!(listener.block(next.into()).unwrap(), wanted(next));
    for silent in [0, u64::from(BLOCKS * made::LONG)] {
        assert_eq!(listener.block(silent).unwrap(), vec![0.0; BLOCK * 2]);
    }
    // The end was reached, and there is a way back from it.
    assert_eq!(listener.block(from.into()).unwrap(), wanted(from));
}
