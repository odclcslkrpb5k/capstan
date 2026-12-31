//! Files of sound alone, drawn: what is seen is measured against what is known to be heard.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "in a test, a panic is the report"
)]

mod made;

use std::fs::{self, File};
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use capstan_graph::Layout;
use capstan_keeper::{Event, Keeper, Setup};
use capstan_talk::{Buffer, Quarters, Rate, Scales, Size, Which, Wish};
use capstan_time::Offset;
use rustix::fs::MemfdFlags;

/// Longer than anything here may take.
const LONG: Duration = Duration::from_secs(20);

const RATE: u32 = 48_000;
const SIZE: (u32, u32) = (640, 480);
const MILLISECOND: u64 = 1_000_000;

/// What the helper draws with, of `crates/helper/src/drawn.rs`.
const BEHIND: [u8; 3] = [20, 16, 16];
const NOW: [u8; 3] = [255, 255, 255];

/// So many ms of sound of 16 bits and two channels, as a WAV: each a wave of so many Hz, and so high.
fn wav(long: u32, waves: [(f64, f64); 2]) -> Vec<u8> {
    let samples = (0..long * RATE / 1000).flat_map(|at| {
        waves.map(|(tone, high)| {
            let own = (f64::from(at) * tone / f64::from(RATE) * std::f64::consts::TAU).sin();
            #[expect(clippy::as_conversions, clippy::cast_possible_truncation, reason = "it fits")]
            let own = (own * high * 32_767.0).round() as i16;
            own.to_le_bytes()
        })
    });
    let data: Vec<u8> = samples.flatten().collect();
    let count = u32::try_from(data.len()).unwrap();
    let mut own = Vec::new();
    own.extend(b"RIFF");
    own.extend((count + 36).to_le_bytes());
    own.extend(b"WAVEfmt ");
    own.extend(16_u32.to_le_bytes());
    // Plain samples, two channels.
    own.extend([1, 0, 2, 0]);
    own.extend(RATE.to_le_bytes());
    own.extend((RATE * 4).to_le_bytes());
    own.extend([4, 0, 16, 0]);
    own.extend(b"data");
    own.extend(count.to_le_bytes());
    own.extend(data);
    own
}

struct Player {
    keeper: Keeper,
    heard: Receiver<Event>,
    buffer: File,
    path: PathBuf,
}

impl Drop for Player {
    fn drop(&mut self) {
        fs::remove_file(&self.path).unwrap();
    }
}

/// A picture, by rows: blue, green and red.
struct Seen(Vec<[u8; 3]>);

impl Seen {
    fn at(&self, column: u32, row: u32) -> [u8; 3] {
        self.0[usize::try_from(row * SIZE.0 + column).unwrap()]
    }

    fn is_empty(&self, column: u32, row: u32) -> bool {
        self.at(column, row) == BEHIND
    }
}

impl Player {
    fn new(name: &str, bytes: &[u8], long: u64) -> Self {
        let path = std::env::temp_dir().join(format!("capstan-{}-{name}", std::process::id()));
        fs::write(&path, bytes).unwrap();
        let buffers: Vec<OwnedFd> = (0..4)
            .map(|_| rustix::fs::memfd_create("drawn", MemfdFlags::CLOEXEC).unwrap())
            .collect();
        let buffer = File::from(buffers[0].try_clone().unwrap());
        let (say, heard) = channel();
        let setup = Setup {
            program: env!("CARGO_BIN_EXE_capstan-helper").into(),
            film: path.clone(),
            chip: None,
            buffers: buffers.try_into().unwrap(),
            patience: LONG,
        };
        let keeper = Keeper::start(setup, move |event| say.send(event).unwrap_or(())).unwrap();
        let own = Self { keeper, heard, buffer, path };
        let Event::Film { length, drawn_of, .. } = own.hear() else { panic!("no film") };
        assert_eq!(drawn_of, Rate::new(RATE));
        assert_eq!(length.nanos(), long * MILLISECOND);
        own
    }

    fn hear(&self) -> Event {
        self.heard.recv_timeout(LONG).unwrap()
    }

    /// The picture for a time in ms, and from when until when it is shown.
    fn picture(&self, number: u64, at: u64, which: Which) -> (Seen, u64, u64) {
        self.scaled(number, at, which, Scales::default())
    }

    fn scaled(&self, number: u64, at: u64, which: Which, scales: Scales) -> (Seen, u64, u64) {
        self.keeper.want(Wish {
            number,
            at: Offset::from_nanos(at * MILLISECOND),
            which,
            buffer: Buffer::new(0).unwrap(),
            size: Size::new(SIZE.0, SIZE.1).unwrap(),
            turn: Quarters::default(),
            scales,
            shown: None,
        });
        loop {
            match self.hear() {
                Event::More => {}
                Event::Shown { number: own, from, until, .. } => {
                    assert_eq!(own, number);
                    let mut bytes = vec![0; usize::try_from(SIZE.0 * SIZE.1 * 4).unwrap()];
                    self.buffer.read_exact_at(&mut bytes, 0).unwrap();
                    let all = bytes.as_chunks::<4>().0.iter().map(|own| [own[0], own[1], own[2]]);
                    return (Seen(all.collect()), from.nanos(), until.nanos());
                }
                other @ (Event::Film { .. }
                | Event::Alone
                | Event::Same { .. }
                | Event::None { .. }
                | Event::Glimpse { .. }
                | Event::Over(_)) => panic!("{other:?}"),
            }
        }
    }

    /// Until all of the wave is there.
    fn whole(&self, mut number: u64, at: u64) -> Seen {
        loop {
            let (own, ..) = self.picture(number, at, Which::Exact);
            if !own.is_empty(SIZE.0 - 1, layout().wave / 4) {
                return own;
            }
            assert_eq!(self.hear(), Event::More);
            number += 1;
        }
    }
}

fn layout() -> Layout {
    Layout::new(SIZE.0, SIZE.1)
}

/// Both waves are seen in the rows of their tones, whichever side they are on, at the time and around it.
#[test]
fn tones_are_seen_where_they_are() {
    let player = Player::new("tones.wav", &wav(12_000, [(1000.0, 0.5), (5000.0, 0.25)]), 12_000);
    let (own, from, until) = player.picture(1, 6000, Which::Exact);
    assert!(from <= 6000 * MILLISECOND && until > 6000 * MILLISECOND);
    let layout = layout();
    let bright = |column: u32, row: u32| own.at(column, row).map(u32::from).iter().sum::<u32>();
    let long = |row: u32| (layout.side..SIZE.0).take_while(|at| !own.is_empty(*at, row)).count();
    // In dB, and of 120 of them.
    for (tone, loud) in [(1000.0, -6.02), (5000.0, -12.04)] {
        let wanted = layout.row(tone, f64::from(RATE) / 2.0);
        let rows = || (0..layout.rows()).filter(|own| (f64::from(*own) - wanted).abs() < 20.0);
        let is_there =
            |row: u32| assert!((f64::from(row) + 0.5 - wanted).abs() < 2.0, "{tone}: {row}");
        for column in [5, 200, layout.around - 5] {
            is_there(rows().max_by_key(|own| bright(column, own + layout.top)).unwrap());
        }
        let row = rows().max_by_key(|own| long(own + layout.top)).unwrap();
        is_there(row);
        let high = f64::from(SIZE.0 - layout.side) * (1.0 + loud / 120.0);
        let long = f64::from(u32::try_from(long(row + layout.top)).unwrap());
        // 5000 Hz lies between two tones, and is seen up to 1.4 dB too low.
        assert!((long - high).abs() <= 2.5, "{tone}: {long} for {high}");
    }
}

/// With each Hz as high as any other a tone is as far up as it is a part of the highest; and with other seconds, where it begins and ends is
/// elsewhere. One picture leaves nothing for the next.
#[test]
fn tones_are_seen_by_the_scales_that_are_wanted() {
    let bytes = wav(40_000, [(6000.0, 0.5), (6000.0, 0.5)]);
    let player = Player::new("scales.wav", &bytes, 40_000);
    let layout = layout();
    let usual = Scales::default();
    let first = player.scaled(1, 1000, Which::Exact, usual).0;
    let zoomed = |is_in| (0..5).fold(usual, |own, _| own.zoomed(is_in));
    assert_eq!((zoomed(true).seconds(), zoomed(false).seconds()), (2, 30));
    for (number, scales) in (2..).zip([usual.other(), zoomed(true), zoomed(false), usual]) {
        let own = player.scaled(number, 1000, Which::Exact, scales).0;
        // The brightest, as the noise of 16 bits is seen as well.
        let bright = |row: &u32| {
            let seen = own.at(layout.around - 5, row + layout.top);
            seen.map(u32::from).iter().sum::<u32>()
        };
        let row = f64::from((0..layout.rows()).max_by_key(bright).unwrap()) + 0.5;
        let wanted = layout.even(scales.is_even).row(6000.0, f64::from(RATE) / 2.0);
        assert!((row - wanted).abs() < 2.0, "{scales:?}: {row} for {wanted}");
        // Before the beginning there is nothing: a second is so many columns from the middle.
        let row = |column| (layout.top..SIZE.1).any(|row| !own.is_empty(column, row));
        let begins = (0..layout.around).find(|column| row(*column)).unwrap();
        let wanted = (layout.around / 2).saturating_sub(layout.around / scales.seconds());
        assert!(begins.abs_diff(wanted) <= 1, "{scales:?}: {begins} for {wanted}");
    }
    let again = player.scaled(9, 1000, Which::Exact, usual).0;
    let below = usize::try_from(layout.top * SIZE.0).unwrap();
    let other = first.0[below..].iter().zip(&again.0[below..]).position(|own| own.0 != own.1);
    assert_eq!(other, None);
}

/// The wave is as high as the sound, on its own side, and the time is where it is in the whole.
#[test]
fn the_wave_is_as_high_as_the_sound() {
    let player = Player::new("wave.wav", &wav(20_000, [(1000.0, 0.5), (1000.0, 0.0)]), 20_000);
    let own = player.whole(1, 5000);
    let layout = layout();
    let each = layout.wave / 2;
    for (first, high) in [(0, 0.5), (each, 0.0)] {
        let rows = (first..first + each).filter(|row| !own.is_empty(300, *row)).count();
        let wanted = f64::from(each) * high;
        assert!((f64::from(u32::try_from(rows).unwrap()) - wanted).abs() <= 2.0, "{rows}");
    }
    let now = (0..SIZE.0).filter(|column| own.at(*column, 1) == NOW).collect::<Vec<_>>();
    assert_eq!(now, [SIZE.0 / 4]);
}

/// In a file so short that its waves are farther apart than the columns, the wave itself is seen: a line that nothing interrupts, where the samples are.
/// In the last two, some samples have several columns, and in the last each is up to 12 rows from the next.
#[test]
fn a_short_sound_is_seen_sample_by_sample() {
    /// So many places are looked at in each column, as a crest may be within it.
    const PARTS: u32 = 16;
    for (long, tone) in [(3000, 10.0), (100, 100.0), (5, 200.0), (10, 5010.0)] {
        let name = format!("short-{long}.wav");
        let player = Player::new(&name, &wav(long, [(tone, 0.5), (tone, 0.25)]), long.into());
        let own = player.whole(1, 0);
        let each = layout().wave / 2;
        for (first, high) in [(0, 0.5), (each, 0.25)] {
            let mut before = None;
            // The first has the line of the time.
            for column in 1..SIZE.0 {
                let is_there = |row: &u32| !own.is_empty(column, *row);
                let rows: Vec<_> = (first..first + each).filter(is_there).collect();
                let (top, bottom) = (rows[0], rows[rows.len() - 1]);
                let row = |part: u32| {
                    let at = f64::from(part) / f64::from(PARTS * SIZE.0) * f64::from(long) / 1000.0;
                    let wave = (at * tone * std::f64::consts::TAU).sin() * high;
                    f64::from(first) + f64::from(each) * (1.0 - wave) / 2.0
                };
                // From where this column begins to where it ends, or a sample more, which has up to three columns.
                let parts = || (column.saturating_sub(3) * PARTS..=(column + 1) * PARTS).map(row);
                let least = parts().fold(f64::INFINITY, f64::min);
                let most = parts().fold(0.0, f64::max);
                // Pixels are whole.
                let is_near = f64::from(top) > least - 2.0 && f64::from(bottom) < most + 1.0;
                assert!(is_near, "{long} ms, {column}: {top} to {bottom} for {least} to {most}");
                if let Some((above, below)) = before {
                    assert!(top <= below + 1 && above <= bottom + 1, "{long} ms, {column}: a gap");
                }
                before = Some((top, bottom));
            }
        }
    }
}

/// A picture is the same however one came to it: at once, by playing there, back from later, or out of a drag, whose pictures may leave out what
/// there is no time for.
#[test]
fn the_way_to_a_picture_leaves_no_trace_in_it() {
    let bytes = wav(30_000, [(700.0, 0.5), (9000.0, 0.1)]);
    let fresh = Player::new("fresh.wav", &bytes, 30_000).whole(1, 15_000);
    let player = Player::new("ways.wav", &bytes, 30_000);
    let mut number = 1_000;
    drop(player.whole(1, 100));
    for way in [vec![14_900, 14_950], vec![15_400, 15_100], vec![1_000, 29_000, 22_000, 9_000]] {
        for at in way {
            number += 1;
            player.picture(number, at, Which::Near);
        }
        number += 1;
        let own = player.picture(number, 15_000, Which::Exact).0;
        // (Not told by all of its pixels.)
        let other = own.0.iter().zip(&fresh.0).position(|own| own.0 != own.1);
        assert_eq!(other, None);
    }
}

/// What a drag left out is not taken for the picture of that time, or it would stay so.
#[test]
fn a_picture_with_gaps_passes_for_the_one_before() {
    let player = Player::new("drag.wav", &wav(30_000, [(700.0, 0.5), (9000.0, 0.1)]), 30_000);
    let mut number = 0;
    for at in [2_000, 13_000, 24_000] {
        number += 1;
        let (own, _, until) = player.picture(number, at, Which::Near);
        let rows = layout().top..SIZE.1;
        // (A quick machine may well have time for all of it.)
        let has_gaps = (0..layout().around)
            .any(|own_column| rows.clone().all(|row| own.is_empty(own_column, row)));
        assert!(!has_gaps || until <= at * MILLISECOND, "{at}");
    }
}

/// Shorten has no index, so all before a place has to be decoded for it: here 18 minutes, which is more than is done in one go. The first picture has the
/// sound all the same, from its first column on, and never silence that is not there.
#[test]
fn the_first_picture_has_the_sound_however_far_it_is() {
    /// 20 minutes, and in it a tone for one, which is more than a picture has.
    const BLOCKS: u32 = 20 * MINUTE;
    const MINUTE: u32 = 60 * RATE / made::LONG;
    assert_eq!(made::RATE, RATE);
    let film = made::shorten(BLOCKS, |own| own / MINUTE == 17);
    let player = Player::new("far.shn", &film, 20 * 60_000);
    let (own, ..) = player.picture(1, 17 * 60_000 + 30_000, Which::Exact);
    let layout = layout();
    let wanted = layout.row(480.0, f64::from(RATE) / 2.0);
    // (In the middle is the line of the time.)
    for column in [0, 1, 2, 5, 20, layout.around / 2 - 5, layout.around - 1] {
        let bright = |row: &u32| {
            let seen = own.at(column, row + layout.top);
            seen.map(u32::from).iter().sum::<u32>()
        };
        let row = f64::from((0..layout.rows()).max_by_key(bright).unwrap()) + 0.5;
        assert!((row - wanted).abs() < 2.0, "{column}: {row} for {wanted}");
    }
}
