//! Times the helper as the player would use it: `measure HELPER FILM WIDTH HEIGHT ROUNDS [CHIP [later]]`, where the
//! last is the program with the driver of the graphics processor, if that is to decode. For each
//! round, how long from starting a helper to its first picture, at the beginning and at an offset;
//! then the first five seconds, each picture asked for as the one before comes; then exact and near seeks to places spread over the film. Then drags back and forth, over the whole
//! film and over ten seconds in its middle, by a pointer that moves a thousand times a second: how long
//! each new picture takes, and how far what is shown is from the pointer, for each millisecond.
//! Milliseconds: median, 95th percentile, most.

#![expect(clippy::print_stdout, reason = "an example that prints")]

use std::cell::Cell;
use std::collections::BTreeSet;
use std::error::Error;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use capstan_keeper::{Event, Keeper, Setup, When};
use capstan_talk::{Buffer, Quarters, Scales, Size, Which, Wish};
use capstan_time::Offset;
use rustix::fs::MemfdFlags;

/// How long a drag lasts, and how long it takes to go there and back.
const DRAG: Duration = Duration::from_secs(8);
const PERIOD: Duration = Duration::from_secs(4);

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

/// Drags between two times, each picture asked for where the pointer is as the one before comes.
fn drag(what: &str, player: &Player, (low, high): (u64, u64)) -> Outcome<()> {
    let (mut times, mut far, mut seen) = (Vec::new(), Vec::new(), BTreeSet::new());
    let mut last = player.picture(1, low, Which::Exact)?.0;
    let start = Instant::now();
    let mut number = 1_u64;
    while start.elapsed() < DRAG {
        let began = Instant::now();
        let way = start.elapsed().as_secs_f64() / PERIOD.as_secs_f64();
        // From 0 to 1 and back.
        let place = 1.0 - (way.fract() * 2.0 - 1.0).abs();
        let on = Duration::from_nanos(high.saturating_sub(low)).mul_f64(place);
        let at = low.saturating_add(u64::try_from(on.as_nanos())?);
        number = number.saturating_add(1);
        let (from, _) = player.picture_after(number, at, Which::Near, Some(last))?;
        if from == last {
            // A mouse says no more often where it is.
            std::thread::sleep(Duration::from_millis(1));
        } else {
            times.push(began.elapsed());
        }
        // For each millisecond until now, the picture before was on the screen.
        let long = usize::try_from(began.elapsed().as_millis())?.max(1);
        far.extend(std::iter::repeat_n(Duration::from_nanos(at.abs_diff(last)), long));
        last = from;
        seen.insert(from);
    }
    report(&format!("{what}, a new picture"), times);
    report(&format!("{what}, away from the pointer"), far);
    println!("{what}: {} different pictures", seen.len());
    Ok(())
}

/// Goes through the beginning of a film as fast as it can.
fn play(player: &Player, length: u64) -> Outcome<()> {
    /// How much of it.
    const PART: Duration = Duration::from_secs(5);
    let end = u64::try_from(PART.as_nanos())?.min(length);
    let (mut times, mut number) = (Vec::new(), 1_u64);
    player.picture(number, 0, Which::Exact)?;
    let start = Instant::now();
    while player.until.get() < end {
        let began = Instant::now();
        number = number.saturating_add(1);
        player.picture(number, player.until.get(), Which::Exact)?;
        times.push(began.elapsed());
    }
    let rate = f64::from(u32::try_from(times.len())?) / start.elapsed().as_secs_f64();
    // By this it is seen when the graphics processor takes over, and what that costs.
    for (at, own) in (0_usize..).step_by(30).zip(times.chunks(30)) {
        let most = own.iter().max().map_or(0.0, Duration::as_secs_f64) * 1e3;
        let rate =
            f64::from(u32::try_from(own.len())?) / own.iter().sum::<Duration>().as_secs_f64();
        println!("  from the {at}th: {rate:.1} a second, {most:.1} ms at the most");
    }
    report("the next picture", times);
    println!("the next picture: {rate:.1} a second");
    Ok(())
}

fn main() -> Outcome<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [program, film, width, height, rounds, chip @ ..] = args.as_slice() else {
        return Err("measure HELPER FILM WIDTH HEIGHT ROUNDS [CHIP [later]]".into());
    };
    let when = if chip.len() > 1 { When::Slow } else { When::AtOnce };
    let programs = (PathBuf::from(program), chip.first().map(|own| (own.into(), when)));
    let film = PathBuf::from(film);
    let size = Size::new(width.parse()?, height.parse()?).ok_or("no such size")?;
    let rounds: u64 = rounds.parse()?;
    let length = Player::start(&programs, &film, size)?.picture(1, 0, Which::Exact)?.1.unwrap_or(0);
    // Spread evenly, but not in order: steps of 0.618 of the film.
    let place = |round: u64| {
        let step = u128::from(round).wrapping_mul(618).wrapping_rem(1000);
        u64::try_from(u128::from(length).wrapping_mul(step).wrapping_div(1000)).unwrap_or(0)
    };
    for (what, is_at_offset) in [("start at 0", false), ("start at an offset", true)] {
        let mut times = Vec::new();
        for round in 1..=rounds {
            let began = Instant::now();
            let player = Player::start(&programs, &film, size)?;
            player.picture(1, if is_at_offset { place(round) } else { 0 }, Which::Exact)?;
            times.push(began.elapsed());
        }
        report(what, times);
    }
    play(&Player::start(&programs, &film, size)?, length)?;
    if when == When::Slow {
        return Ok(());
    }
    for (what, which) in [("exact seek", Which::Exact), ("near seek", Which::Near)] {
        let player = Player::start(&programs, &film, size)?;
        player.picture(1, 0, Which::Exact)?;
        let mut times = Vec::new();
        for round in 1..=rounds {
            let began = Instant::now();
            player.picture(round.saturating_add(1), place(round), which)?;
            times.push(began.elapsed());
        }
        report(what, times);
    }
    let half = length / 2;
    let near = Duration::from_secs(5).as_nanos().try_into()?;
    let ways = [
        ("drag over all", (0, length)),
        (
            "drag over ten seconds",
            (half.saturating_sub(near), half.saturating_add(near).min(length)),
        ),
    ];
    for (what, way) in ways {
        drag(what, &Player::start(&programs, &film, size)?, way)?;
    }
    Ok(())
}
