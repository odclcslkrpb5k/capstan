//! Which moment of a film is heard when, from what the server says.
//!
//! One answer of the server is off by up to 20 ms, as it counts in the pieces that the device takes. So a line is
//! laid through many: `docs/trials.md`.

use std::collections::VecDeque;

use capstan_time::Offset;
use rustix::time::{ClockId, clock_gettime};

/// The most readings that the line goes by: some three seconds of them, in which the clocks of the machine and
/// of the sound card part by less than a millisecond.
const MOST: usize = 64;

/// With fewer there is no line yet. It is good to some 20 ms, and soon there: the film waits for it.
const FEW: usize = 3;

/// So many are asked for one after the other: at 10 ms each they go over two or three pieces of the device.
const ENOUGH: usize = 12;

/// So many nanoseconds off, a reading is of another line: the sound stood still, or something was left out.
const JUMP: u64 = 100_000_000;

/// The monotonic clock, in nanoseconds: the one that the X server tells the times of pictures by.
pub(crate) fn now() -> u64 {
    let now = clock_gettime(ClockId::Monotonic);
    let part = |own| u64::try_from(own).unwrap_or(0);
    part(now.tv_sec).saturating_mul(crate::NANOS).saturating_add(part(now.tv_nsec))
}

/// A moment of the film, and when it is heard, in nanoseconds of the monotonic clock. From there both go on
/// alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// The moment of the film.
    pub film: Offset,
    /// When it is heard.
    pub seen: u64,
}

impl Line {
    /// The moment of the film at some time.
    #[must_use]
    pub fn at(&self, time: u64) -> Offset {
        let film = self.film.nanos();
        Offset::from_nanos(match time.checked_sub(self.seen) {
            Some(after) => film.saturating_add(after),
            None => film.saturating_sub(self.seen.saturating_sub(time)),
        })
    }
}

/// What the server said last, as how far the film is ahead of the clock. (Mostly it is behind: below 0.)
#[derive(Debug, Default)]
pub(crate) struct Readings(VecDeque<i128>);

impl Readings {
    pub(crate) fn is_enough(&self) -> bool {
        self.0.len() >= ENOUGH
    }

    /// The line after one more reading, once there are enough.
    pub(crate) fn add(&mut self, film: Offset, seen: u64) -> Option<Line> {
        let own = i128::from(film.nanos()).saturating_sub(seen.into());
        if self.mean().is_some_and(|mean| mean.abs_diff(own) > JUMP.into()) {
            self.0.clear();
        }
        self.0.push_back(own);
        if self.0.len() > MOST {
            self.0.pop_front();
        }
        let mean = self.mean().filter(|_| self.0.len() >= FEW)?;
        let film = u64::try_from(mean.saturating_add(seen.into())).unwrap_or(0);
        Some(Line { film: Offset::from_nanos(film), seen })
    }

    fn mean(&self) -> Option<i128> {
        let count = i128::try_from(self.0.len()).ok()?;
        self.0.iter().sum::<i128>().checked_div(count)
    }
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// The film is heard from 5 s on, 70 ms after the clock's 100 s.
    fn heard(ms: u64) -> Offset {
        // As a device says it that takes 40 ms at once.
        Offset::from_nanos((5_000 + ms / 40 * 40) * MS)
    }

    #[test]
    fn a_line_lies_in_the_middle_of_its_readings() {
        let mut own = Readings::default();
        let mut last = None;
        for ms in (0..1_000).step_by(10) {
            let line = own.add(heard(ms), (100_070 + ms) * MS);
            assert_eq!(line.is_some(), ms >= 20);
            // The device's steps are gone: what is left is less than the half of one.
            if let Some(line) = line {
                let true_one = 5_000 + ms - 15;
                let off = line.film.nanos().abs_diff(true_one * MS);
                let most = if ms < 150 { 20 } else { 8 };
                assert!(off <= most * MS, "at {ms}: {off}");
            }
            last = line.or(last);
        }
        let line = last.unwrap();
        assert_eq!(line.at(line.seen + 7), Offset::from_nanos(line.film.nanos() + 7));
        assert_eq!(line.at(line.seen - 7), Offset::from_nanos(line.film.nanos() - 7));
    }

    #[test]
    fn sound_that_stood_still_begins_another_line() {
        let mut own = Readings::default();
        for ms in 0..100 {
            own.add(Offset::from_nanos(ms * MS), ms * MS);
        }
        // Half a second of nothing.
        assert_eq!(own.add(Offset::from_nanos(100 * MS), 600 * MS), None);
        let line =
            (1..20).find_map(|ms| own.add(Offset::from_nanos((100 + ms) * MS), (600 + ms) * MS));
        assert_eq!(line.unwrap().at(1_000 * MS), Offset::from_nanos(500 * MS));
    }
}
