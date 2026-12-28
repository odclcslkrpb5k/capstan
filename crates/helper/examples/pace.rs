//! Plays a film as the player would, with no window: `pace HELPER FILM WIDTH HEIGHT now|soon [CHIP [slow]]`. Each picture is asked for by the clock, and
//! late ones make others be left out. Then: how many pictures were seen, how evenly, how late, and how often the film had to stop for them (its
//! sound would have a gap there). `now` always asks for the picture that is due, and `soon` leaves the choice to the helper while the film is
//! behind, as the player does. With `slow`, the graphics processor is used only once the helper is too slow without it.

#![expect(clippy::print_stdout, reason = "an example that prints")]

use std::cell::Cell;
use std::collections::VecDeque;
use std::error::Error;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use capstan_keeper::{Event, Keeper, Setup, When};
use capstan_talk::{Buffer, Quarters, Scales, Size, Which, Wish};
use capstan_time::Offset;
use rustix::fs::MemfdFlags;

/// As in `crates/app/src/pace.rs`: how late a picture may be where there is sound.
const TOO_LATE: Duration = Duration::from_millis(500);

/// As there: so long after a late picture the film passes for behind.
const BEHIND: Duration = Duration::from_secs(2);

/// Pictures that are made before they are due: one in the window, one that waits for that.
const READY: usize = 2;

type Outcome<T> = Result<T, Box<dyn Error>>;

/// The helper, and the program with the driver, and when that is started.
type Programs = (PathBuf, Option<(PathBuf, When)>);

struct Player {
    keeper: Keeper,
    heard: Receiver<Event>,
    size: Size,
    /// When the last picture ends.
    until: Cell<u64>,
}

impl Player {
    fn start((program, chip): &Programs, film: &Path, size: Size) -> Outcome<Self> {
        let mut buffers = Vec::new();
        for _ in 0..4 {
            buffers.push(rustix::fs::memfd_create("measure", MemfdFlags::CLOEXEC)?);
        }
        let buffers: [OwnedFd; 4] = buffers.try_into().map_err(|_all| "not four")?;
        let (say, heard) = channel();
        let patience = Duration::from_secs(20);
        let setup = Setup {
            program: program.into(),
            film: film.into(),
            chip: chip.clone(),
            buffers,
            patience,
        };
        let keeper = Keeper::start(setup, move |event| say.send(event).unwrap_or(()))?;
        Ok(Self { keeper, heard, size, until: Cell::new(0) })
    }

    /// Waits for a picture: when it begins, and how long the film is, if that is said first.
    fn picture(&self, number: u64, at: u64, which: Which) -> Outcome<(u64, Option<u64>)> {
        self.picture_after(number, at, which, None)
    }

    /// The same, where one is shown.
    fn picture_after(
        &self,
        number: u64,
        at: u64,
        which: Which,
        shown: Option<u64>,
    ) -> Outcome<(u64, Option<u64>)> {
        let buffer = Buffer::new(0).ok_or("no buffer")?;
        self.keeper.want(Wish {
            number,
            at: Offset::from_nanos(at),
            which,
            buffer,
            size: self.size,
            turn: Quarters::default(),
            scales: Scales::default(),
            shown: shown.map(Offset::from_nanos),
        });
        let mut length = None;
        loop {
            match self.heard.recv_timeout(Duration::from_secs(60))? {
                Event::Film { length: own, .. } => length = Some(own.nanos()),
                Event::Shown { from, until, .. } => {
                    self.until.set(until.nanos());
                    return Ok((from.nanos(), length));
                }
                // What comes after this is not what was to be measured.
                Event::Alone => println!("WITHOUT THE CHIP from here on"),
                Event::More => {}
                Event::Same { .. } => return Ok((shown.ok_or("the same as none")?, length)),
                other @ (Event::None { .. } | Event::Glimpse { .. } | Event::Over(_)) => {
                    return Err(format!("{other:?}").into());
                }
            }
        }
    }
}

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let at = |percent: usize| {
        let place = times.len().saturating_sub(1).saturating_mul(percent).div_ceil(100);
        times.get(place).map_or(0.0, |own| own.as_secs_f64() * 1e3)
    };
    let count = times.len();
    println!("{what}: {count} times, {:.1} median, {:.1} p95, {:.1} most", at(50), at(95), at(100));
}

fn nanos(own: Duration) -> u64 {
    u64::try_from(own.as_nanos()).unwrap_or(u64::MAX)
}

fn main() -> Outcome<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [program, film, width, height, way, chip @ ..] = args.as_slice() else {
        return Err("pace HELPER FILM WIDTH HEIGHT now|soon [CHIP [slow]]".into());
    };
    let programs = (
        PathBuf::from(program),
        chip.first()
            .map(|own| (own.into(), if chip.len() > 1 { When::Slow } else { When::AtOnce })),
    );
    let size = Size::new(width.parse()?, height.parse()?).ok_or("no such size")?;
    let player = Player::start(&programs, Path::new(film), size)?;
    let length = player.picture(1, 0, Which::Exact)?.1.ok_or("no length")?;
    // The driver's program is there by then.
    std::thread::sleep(Duration::from_secs(1));
    let start = Instant::now();
    // When time 0 of the film is, counted from the start.
    let mut line = Duration::ZERO;
    let (mut number, mut stops) = (1_u64, Vec::new());
    let (mut seen, mut late, mut takes) = (vec![line], Vec::new(), Vec::new());
    let mut ready: VecDeque<Duration> = VecDeque::new();
    let mut behind = None;
    let mut last = 0;
    while player.until.get() < length {
        while ready.len() >= READY {
            let first = ready.pop_front().ok_or("none")?;
            std::thread::sleep(first.saturating_sub(start.elapsed()));
        }
        let began = start.elapsed();
        let now = nanos(began.saturating_sub(line));
        if now > player.until.get() {
            behind = Some(began);
        }
        let is_behind = behind.is_some_and(|own| began.saturating_sub(own) < BEHIND);
        number = number.saturating_add(1);
        let (from, _) = if way == "soon" && is_behind {
            player.picture_after(number, now, Which::Soon, Some(last))?
        } else {
            let at = now.max(player.until.get()).min(length.saturating_sub(1));
            player.picture(number, at, Which::Exact)?
        };
        if from <= last {
            return Err(format!("{from} after {last}: not a later picture").into());
        }
        last = from;
        let there = start.elapsed();
        let took = there.saturating_sub(began);
        takes.push(took);
        let from = Duration::from_nanos(from);
        if there.saturating_sub(line.saturating_add(from)) > TOO_LATE {
            stops.push(from);
            line = there.saturating_sub(from);
        }
        let due = line.saturating_add(from);
        late.push(there.saturating_sub(due));
        seen.push(due.max(there));
        ready.push_back(due.max(there));
    }
    let end = start.elapsed().as_secs_f64();
    println!("{way}: {} seen in {end:.2} s, stopped {} times", seen.len(), stops.len());
    let gaps = seen.iter().zip(seen.iter().skip(1)).map(|own| own.1.saturating_sub(*own.0));
    report("  between two", gaps.collect());
    report("  late", late);
    report("  made in", takes);
    Ok(())
}
