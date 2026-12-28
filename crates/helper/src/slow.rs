//! Whether pictures take longer to be made than they are shown: judged while a film plays, by how long each was waited for. It needs no
//! clock of the player's, and nothing that this machine was once seen to manage.

use std::time::Duration;

use capstan_talk::Which;
use capstan_time::Offset;

/// Pictures that are judged together: some half a second. In a film with pictures made of later ones most of the work is for one in a few.
const TOGETHER: u32 = 12;

/// So many times in a row they have to be too slow: a hitch of the system is over by then.
const IN_A_ROW: u32 = 2;

/// Too slow is what takes more than so many eighths of the time that there is. The player needs some of it too, to show them.
const EIGHTHS: u128 = 7;

/// Farther on than this is no next picture, but another place that was gone to. A film that is far too slow leaves out many.
const FAR: Duration = Duration::from_secs(2);

/// How far on a picture is from the last, if the film goes on to it. None for the same one, one before, or another place.
pub(crate) fn on(last: Offset, from: Offset) -> Option<Duration> {
    let far = Duration::from_nanos(from.nanos().checked_sub(last.nanos())?);
    Some(far).filter(|own| !own.is_zero() && *own <= FAR)
}

/// What was seen of late.
#[derive(Debug, Default)]
pub(crate) struct Slow {
    /// When the last picture began and ended.
    last: Option<(Offset, Offset)>,
    count: u32,
    waited: Duration,
    film: Duration,
    in_a_row: u32,
}

impl Slow {
    /// Looks at a picture that is shown from when until when, and was waited for so long, and says whether they are too slow by now.
    pub(crate) fn see(&mut self, which: Which, times: (Offset, Offset), waited: Duration) -> bool {
        // In a drag any picture will do, and it is in no hurry.
        let last = self.last.replace(times).filter(|_| which != Which::Near);
        let Some(far) = last.and_then(|own| on(own.0, times.0)) else {
            *self = Self { last: self.last, ..Self::default() };
            return false;
        };
        // Where the helper chose to leave some out, there was no time for them, however quick this one was.
        let left_out = which == Which::Soon && last.is_some_and(|own| own.1 < times.0);
        let waited = if left_out { waited.max(far) } else { waited };
        self.count = self.count.saturating_add(1);
        self.waited = self.waited.saturating_add(waited);
        self.film = self.film.saturating_add(far);
        if self.count < TOGETHER {
            return false;
        }
        let is_slow =
            self.waited.as_nanos().saturating_mul(8) > self.film.as_nanos().saturating_mul(EIGHTHS);
        let in_a_row = if is_slow { self.in_a_row.saturating_add(1) } else { 0 };
        *self = Self { last: self.last, in_a_row, ..Self::default() };
        in_a_row >= IN_A_ROW
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pictures so many times 40 ms from the beginning, each of which was waited for so many ms: they are too slow after that one.
    fn too_slow(which: Which, all: impl Iterator<Item = (u32, u64)>, after: Option<usize>) {
        let mut slow = Slow::default();
        let begin = |number: u32| {
            let own = Duration::from_millis(40).checked_mul(number).unwrap();
            Offset::from_nanos(own.as_nanos().try_into().unwrap())
        };
        let times = |number: u32| (begin(number), begin(number.saturating_add(1)));
        let mut all = all.map(|(number, waited)| (times(number), Duration::from_millis(waited)));
        assert_eq!(all.position(|(times, waited)| slow.see(which, times, waited)), after);
    }

    #[test]
    fn a_film_is_too_slow_that_cannot_be_kept_up_with() {
        // The first has none before it.
        too_slow(Which::Exact, (0..100).map(|own| (own, 41)), Some(24));
        too_slow(Which::Exact, (0..100).map(|own| (own, 34)), None);
        // One in four has all the work, and it is too much, or not.
        let uneven = |most| (0..100).map(move |own| (own, if own % 4 == 0 { most } else { 5 }));
        too_slow(Which::Exact, uneven(150), Some(24));
        too_slow(Which::Exact, uneven(100), None);
        // It leaves out some, and is no quicker for it.
        too_slow(Which::Exact, (0..100).map(|own| (own * 3, 125)), Some(24));
        // Nor if it is quick because of that.
        too_slow(Which::Soon, (0..100).map(|own| (own * 3, 60)), Some(24));
        too_slow(Which::Soon, (0..100).map(|own| (own, 30)), None);
    }

    #[test]
    fn a_hitch_a_drag_and_a_jump_are_not_too_slow() {
        too_slow(Which::Exact, (0..100).map(|own| (own, if own == 30 { 900 } else { 5 })), None);
        too_slow(Which::Near, (0..100).map(|own| (own, 100)), None);
        // One that is left out after a hitch, and small jumps.
        too_slow(Which::Soon, (0..100).map(|own| (if own > 30 { own + 9 } else { own }, 5)), None);
        too_slow(Which::Exact, (0..100).map(|own| (own * 25, 60)), None);
        // Forward by five seconds each time, and back.
        too_slow(Which::Exact, (0..100).map(|own| (own * 125, 6000)), None);
        too_slow(Which::Exact, (0..100).rev().map(|own| (own, 100)), None);
    }
}
