//! Times the helper as the player would use it: `measure HELPER FILM WIDTH HEIGHT ROUNDS`. For each
//! round, how long from starting a helper to its first picture, at the beginning and at an offset;
//! then exact and near seeks to places spread over the film. Milliseconds: median, 95th percentile, most.

#![expect(clippy::print_stdout, reason = "an example that prints")]

use std::error::Error;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use capstan_keeper::{Event, Keeper, Setup};
use capstan_talk::{Buffer, Size, Which, Wish};
use capstan_time::Offset;
use rustix::fs::MemfdFlags;

type Outcome<T> = Result<T, Box<dyn Error>>;

struct Player {
    keeper: Keeper,
    heard: Receiver<Event>,
    size: Size,
}

impl Player {
    fn start(program: &Path, film: &Path, size: Size) -> Outcome<Self> {
        let mut buffers = Vec::new();
        for _ in 0..4 {
            buffers.push(rustix::fs::memfd_create("measure", MemfdFlags::CLOEXEC)?);
        }
        let buffers: [OwnedFd; 4] = buffers.try_into().map_err(|_all| "not four")?;
        let (say, heard) = channel();
        let patience = Duration::from_secs(20);
        let setup = Setup { program: program.into(), film: film.into(), buffers, patience };
        let keeper = Keeper::start(setup, move |event| say.send(event).unwrap_or(()))?;
        Ok(Self { keeper, heard, size })
    }

    /// Waits for a picture; how long the film is, if that is said first.
    fn picture(&self, number: u64, at: u64, which: Which) -> Outcome<Option<u64>> {
        let buffer = Buffer::new(0).ok_or("no buffer")?;
        self.keeper.want(Wish {
            number,
            at: Offset::from_nanos(at),
            which,
            buffer,
            size: self.size,
        });
        let mut length = None;
        loop {
            match self.heard.recv_timeout(Duration::from_secs(60))? {
                Event::Film { length: own, .. } => length = Some(own.nanos()),
                Event::Shown { .. } => return Ok(length),
                other @ (Event::None { .. } | Event::Over(_)) => {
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

fn main() -> Outcome<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [program, film, width, height, rounds] = args.as_slice() else {
        return Err("measure HELPER FILM WIDTH HEIGHT ROUNDS".into());
    };
    let (program, film) = (PathBuf::from(program), PathBuf::from(film));
    let size = Size::new(width.parse()?, height.parse()?).ok_or("no such size")?;
    let rounds: u64 = rounds.parse()?;
    let length = Player::start(&program, &film, size)?.picture(1, 0, Which::Exact)?.unwrap_or(0);
    // Spread evenly, but not in order: steps of 0.618 of the film.
    let place = |round: u64| {
        let step = u128::from(round).wrapping_mul(618).wrapping_rem(1000);
        u64::try_from(u128::from(length).wrapping_mul(step).wrapping_div(1000)).unwrap_or(0)
    };
    for (what, is_at_offset) in [("start at 0", false), ("start at an offset", true)] {
        let mut times = Vec::new();
        for round in 1..=rounds {
            let began = Instant::now();
            let player = Player::start(&program, &film, size)?;
            player.picture(1, if is_at_offset { place(round) } else { 0 }, Which::Exact)?;
            times.push(began.elapsed());
        }
        report(what, times);
    }
    for (what, which) in [("exact seek", Which::Exact), ("near seek", Which::Near)] {
        let player = Player::start(&program, &film, size)?;
        player.picture(1, 0, Which::Exact)?;
        let mut times = Vec::new();
        for round in 1..=rounds {
            let began = Instant::now();
            player.picture(round.saturating_add(1), place(round), which)?;
            times.push(began.elapsed());
        }
        report(what, times);
    }
    Ok(())
}
