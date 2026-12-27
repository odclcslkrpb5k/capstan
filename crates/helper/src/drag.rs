//! The jitter test: a drag is replayed through the real choice, decoding and keeping of frames, by a clock that is
//! only counted. So its result is the same on any machine, however busy.

#![expect(clippy::arithmetic_side_effects, reason = "small numbers of its own, and it is a test")]

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::Write as _;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use capstan_talk::{Buffer, Size, Which, Wish};
use capstan_time::Offset;

use crate::film::{Film, Found, Room};
use crate::wishes::{Means, Still, Track};

/// What things take, in milliseconds. A pointer speaks each millisecond.
#[derive(Clone, Copy)]
struct Costs {
    frame: u64,
    paint: u64,
}

/// A drag there and back between two times, in milliseconds.
#[derive(Clone, Copy)]
struct Drag {
    low: u64,
    high: u64,
    period: u64,
    long: u64,
}

impl Drag {
    fn at(self, now: u64) -> Offset {
        let half = self.period / 2;
        let into = now % self.period;
        let way = if into < half { into } else { self.period - into };
        Offset::from_nanos((self.low * 1_000_000) + (self.high - self.low) * 1_000_000 * way / half)
    }
}

/// What the user sees of it.
#[derive(Debug, Default)]
struct Seen {
    /// Nanoseconds of film between the pointer and the screen, for each millisecond.
    far: Vec<u64>,
    /// Milliseconds from a wish to its new picture.
    waits: Vec<u64>,
    /// Milliseconds that a picture stayed though the pointer was on another.
    stays: Vec<u64>,
}

struct Replay {
    drag: Drag,
    costs: Costs,
    now: Cell<u64>,
    start: Instant,
    track: Cell<Option<Track>>,
    shown: Cell<(Offset, Offset)>,
    seen: RefCell<Seen>,
}

impl Replay {
    /// A millisecond passes, and the pointer says where it is.
    fn tick(&self) -> Wish {
        self.now.set(self.now.get() + 1);
        let at = self.drag.at(self.now.get());
        let far = at.nanos().abs_diff(self.shown.get().0.nanos());
        self.seen.borrow_mut().far.push(far);
        let now = self.start + Duration::from_millis(self.now.get());
        self.track.set(Some(Track::followed(self.track.get(), at, now)));
        self.wish(at)
    }

    fn wish(&self, at: Offset) -> Wish {
        Wish {
            number: 1,
            at,
            which: Which::Near,
            buffer: Buffer::new(0).unwrap(),
            size: Size::new(8, 8).unwrap(),
            shown: Some(self.shown.get().0),
        }
    }

    /// While a wish is worked on, others wait.
    fn pass(&self, long: u64) {
        for _ in 0..long {
            self.tick();
        }
    }

    /// While a frame is decoded ahead. The first wish that it is not for ends it.
    fn frame(&self, still: &Still, stop: &AtomicBool) {
        for _ in 0..self.costs.frame {
            match still.means(&self.tick()) {
                Means::Same => {}
                Means::Soon => stop.store(true, Ordering::Release),
                Means::Now => return stop.store(true, Ordering::Release),
            }
        }
    }
}

fn replay(film: &mut Film<'_>, drag: Drag, costs: Costs) -> Seen {
    let own = Replay {
        drag,
        costs,
        now: Cell::new(0),
        start: Instant::now(),
        track: Cell::new(None),
        shown: Cell::new((Offset::from_nanos(u64::MAX), Offset::from_nanos(u64::MAX))),
        seen: RefCell::default(),
    };
    let quiet = AtomicBool::new(false);
    let mut last = 0;
    while own.now.get() < drag.long {
        let wish = own.tick();
        let began = own.now.get();
        let found = film.picture(&wish, &quiet, &|_| own.pass(costs.frame)).unwrap().unwrap();
        match found {
            Found::Same { from, until } => own.shown.set((from, until)),
            Found::Picture { from, until, .. } => {
                own.pass(costs.paint);
                own.shown.set((from, until));
                let mut seen = own.seen.borrow_mut();
                seen.waits.push(own.now.get() - began);
                seen.stays.push(own.now.get() - last);
                last = own.now.get();
            }
        }
        loop {
            let stop = AtomicBool::new(false);
            let still = film.still(own.shown.get(), &stop);
            let count = Cell::new(0);
            let between = |is_enough| {
                if is_enough || stop.load(Ordering::Acquire) {
                    // It is the end of the frame before, which a wish waited for.
                    stop.store(true, Ordering::Release);
                    return;
                }
                count.set(count.get() + 1);
                own.frame(&still, &stop);
            };
            let is_more = film.ahead(own.track.get().unwrap().aim, &stop, &between);
            if !is_more || stop.load(Ordering::Acquire) || own.now.get() >= drag.long {
                break;
            }
        }
    }
    own.seen.into_inner()
}

/// 60 pictures as an IVF; decoding can begin at each 20th.
const GREYS: &str = include_str!("../films/greys.hex");
const GROUP: usize = 20;

/// The median, the 95th percentile and the most.
fn sum_up(mut own: Vec<u64>) -> [u64; 3] {
    own.sort_unstable();
    [50, 95, 100].map(|percent| own[(own.len() - 1) * percent / 100])
}

/// A film with a key picture only every 96 pictures, four seconds: made from the small one by going on with its
/// other pictures again and again. They do not look like anything, but take as much work.
fn long_film() -> File {
    let digits: Vec<_> = GREYS.chars().filter_map(|own| own.to_digit(16)).collect();
    let bytes: Vec<_> =
        digits.chunks(2).map(|two| u8::try_from(two[0] * 16 + two[1]).unwrap()).collect();
    let (head, mut rest) = bytes.split_at(32);
    let mut frames = Vec::new();
    while let Some((own, after)) = rest.split_at_checked(12) {
        let (data, after) = after.split_at(usize::from(u16::from_le_bytes([own[0], own[1]])));
        frames.push(data);
        rest = after;
    }
    let own = rustix::fs::memfd_create("film", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
    let mut file = File::from(own);
    file.write_all(head).unwrap();
    let group = || frames[..1].iter().chain(frames[1..GROUP].iter().cycle().take(95));
    for (time, data) in (0_u64..).zip((0..8).flat_map(|_| group())) {
        file.write_all(&u32::try_from(data.len()).unwrap().to_le_bytes()).unwrap();
        file.write_all(&time.to_le_bytes()).unwrap();
        file.write_all(data).unwrap();
    }
    file
}

/// A drag around the middle of a film, `aside` from it, in milliseconds.
fn drag(film: &Film<'_>, aside: u64, wide: u64, period: u64) -> Drag {
    let middle = film.length().nanos() / 2_000_000 + aside;
    Drag { low: middle - wide, high: middle + wide, period, long: 8_000 }
}

/// How wide a drag is; then how far the picture may be from the pointer, in milliseconds of film, how long one may
/// wait for it, and how long one may stay: half the time, nearly always, and ever.
struct Bounds {
    wide: u64,
    far: [u64; 3],
    waits: [u64; 3],
    stays: [u64; 3],
}

/// Goal 2. Where a frame takes as long as at 720p, and there is room for as many as at 1080p.
/// The first milliseconds are left out, in which the way to the first picture is decoded.
fn is_smooth(name: &str, file: &File, threads: usize, first: usize, bounds: [Bounds; 2]) {
    let costs = Costs { frame: 9, paint: 4 };
    for Bounds { wide, far, waits, stays } in bounds {
        let length = file.metadata().unwrap().len();
        let mut playing = Film::read(file, length, NonZeroUsize::new(threads).unwrap()).unwrap();
        let picture = 64 * 48;
        playing.room = Room { all: 120 * picture, next: 36 * picture, others: 24 * picture };
        // It begins far into a group, where what is near is seconds away.
        let own = drag(&playing, 700, wide, 4_000);
        let mut seen = replay(&mut playing, own, costs);
        seen.far.drain(..first);
        let own =
            [sum_up(seen.far).map(|own| own / 1_000_000), sum_up(seen.waits), sum_up(seen.stays)];
        let is_within = |own: [u64; 3], most: [u64; 3]| own.iter().zip(most).all(|(a, b)| *a <= b);
        assert!(
            is_within(own[0], far) && is_within(own[1], waits) && is_within(own[2], stays),
            "{name}, {wide}: {own:?}"
        );
    }
}

#[test]
fn a_drag_is_smooth() {
    let slow = Bounds { wide: 1_500, far: [22, 50, 60], waits: [4, 4, 13], stays: [30, 30, 60] };
    let fast =
        Bounds { wide: 5_000, far: [150, 450, 650], waits: [4, 13, 13], stays: [11, 80, 150] };
    is_smooth("AV1", &long_film(), 1, 200, [slow, fast]);
}

/// Its pictures are not stored in the order they are shown, and its decoder reads some at once on threads. By its
/// headers, half of the frames in a group may be needed for the last ones of it: 48 here, which take 432 ms.
#[cfg(feature = "h264")]
fn is_smooth_in_h264(threads: usize) {
    const FILM: &str = include_str!("../films/h264-long.mp4.hex");
    let digits: Vec<_> = FILM.chars().filter_map(|own| own.to_digit(16)).collect();
    let bytes: Vec<_> =
        digits.chunks(2).map(|two| u8::try_from(two[0] * 16 + two[1]).unwrap()).collect();
    let own = rustix::fs::memfd_create("film", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
    let mut file = File::from(own);
    file.write_all(&bytes).unwrap();
    let slow = Bounds { wide: 1_500, far: [22, 50, 60], waits: [4, 4, 13], stays: [30, 45, 60] };
    // The most is that of four threads, where frames that are read early count as made. On one it is 760 and 145.
    let fast =
        Bounds { wide: 5_000, far: [150, 450, 1_250], waits: [4, 13, 13], stays: [18, 80, 240] };
    is_smooth(&format!("H.264 on {threads}"), &file, threads, 600, [slow, fast]);
}

#[test]
#[cfg(feature = "h264")]
fn a_drag_through_h264_is_smooth() {
    is_smooth_in_h264(1);
}

#[test]
#[cfg(feature = "h264")]
fn a_drag_through_h264_on_threads_is_smooth() {
    is_smooth_in_h264(4);
}

/// `DRAG_FILM=FILE,FRAME,PAINT cargo test --release drag::measure -- --ignored --nocapture`: what drags in the middle of
/// a film are like, where a frame and a painting take so many milliseconds.
#[test]
#[ignore = "a measurement of a film that is not here"]
#[expect(clippy::print_stdout, reason = "it is what it is for")]
fn measure() {
    let own = std::env::var("DRAG_FILM").unwrap();
    let [path, frame, paint] = own.split(',').collect::<Vec<_>>().try_into().unwrap();
    let costs = Costs { frame: frame.parse().unwrap(), paint: paint.parse().unwrap() };
    let file = File::open(path).unwrap();
    let length = file.metadata().unwrap().len();
    for (what, aside, wide, period) in [
        ("slow", 0, 1_500, 4_000),
        ("slow-", 1_700, 1_500, 4_000),
        ("fast", 0, 5_000, 4_000),
        ("fast-", 1_700, 4_000, 4_000),
        ("wide", 900, 9_000, 6_000),
        ("all", 0, 58_000, 4_000),
    ] {
        let mut playing = Film::read(&file, length, NonZeroUsize::new(4).unwrap()).unwrap();
        let own = drag(&playing, aside, wide, period);
        let mut seen = replay(&mut playing, own, costs);
        seen.far.drain(..200);
        let count = seen.waits.len();
        let far = sum_up(seen.far).map(|own| own / 1_000_000);
        let (waits, stays) = (sum_up(seen.waits), sum_up(seen.stays));
        println!("{what:6} far {far:?} wait {waits:?} stay {stays:?} pictures {count}");
    }
}
