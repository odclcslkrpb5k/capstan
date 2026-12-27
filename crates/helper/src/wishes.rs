//! What the player wants last. A thread listens for it, so that a wish that comes while another is
//! worked on stops that at once. Between wishes the helper works ahead, and then most wishes of a drag are
//! for the picture that is shown already: those are answered here, and the work goes on.

use std::io::{self, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use capstan_talk::{Answer, Ask, Glimpse, LENGTH, Which, Wish};
use capstan_time::Offset;

/// How long a picture is on the screen at least: a refresh at 60 a second. A drag passes over what would
/// come sooner after the one before. A quicker screen only gets fewer pictures than it could show.
const REFRESH: Duration = Duration::from_micros(16_667);

/// Where the wishes go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Aim {
    /// The time that was wanted last.
    pub(crate) at: Offset,
    /// How many nanoseconds of film they go on in a refresh.
    pub(crate) step: u64,
    /// Whether they go back.
    pub(crate) is_back: bool,
}

/// The aim, and since when it is measured from where: a refresh or longer, as wishes may come so often
/// that one is hardly away from the next.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Track {
    pub(crate) aim: Aim,
    since: Instant,
    from: Offset,
}

impl Track {
    pub(crate) fn followed(before: Option<Self>, at: Offset, now: Instant) -> Self {
        let Some(own) = before else {
            return Self { aim: Aim { at, step: 0, is_back: false }, since: now, from: at };
        };
        let is_back = if at == own.from { own.aim.is_back } else { at < own.from };
        let long = now.saturating_duration_since(own.since);
        if long < REFRESH {
            return Self { aim: Aim { at, is_back, ..own.aim }, ..own };
        }
        let far = u128::from(at.nanos().abs_diff(own.from.nanos()));
        let step = far.saturating_mul(REFRESH.as_nanos()).checked_div(long.as_nanos());
        let step = step.and_then(|own| u64::try_from(own).ok()).unwrap_or(0);
        Self { aim: Aim { at, step, is_back }, since: now, from: at }
    }
}

/// What can be said of a wish without the film, while that is worked on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Still {
    /// When the picture begins that was the last answer, and when the next one follows.
    pub(crate) shown: (Offset, Offset),
    /// From here on it is nearer than the last decoded one before.
    pub(crate) since: Offset,
    /// From its end until here no picture is decoded.
    pub(crate) open: Offset,
    /// So it will do for all times between the two, but for those of the pictures that are quickly made: when each begins and ends.
    pub(crate) quick: Vec<(Offset, Offset)>,
}

/// What a wish means to the work that is done ahead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Means {
    /// Nothing: its answer is the picture that is shown.
    Same,
    /// The frame that is being decoded is likely of use to it, and is finished first.
    Soon,
    /// Something else is wanted, at once.
    Now,
}

impl Still {
    pub(crate) fn means(&self, wish: &Wish) -> Means {
        let (from, until) = self.shown;
        let is_quick = || self.quick.iter().any(|own| (own.0..own.1).contains(&wish.at));
        if wish.shown == Some(from) && (from..until).contains(&wish.at) {
            Means::Same
        } else if !(self.since..self.open).contains(&wish.at) {
            Means::Now
        } else if wish.shown == Some(from) && wish.which == Which::Near && !is_quick() {
            Means::Same
        } else {
            Means::Soon
        }
    }
}

#[derive(Debug, Default)]
struct Slot {
    wish: Option<Wish>,
    glimpse: Option<Glimpse>,
    end: bool,
    track: Option<Track>,
    /// Only while the helper works ahead: so it never says anything at the same time as the listener.
    still: Option<Still>,
}

/// The one place for a wish: a new one replaces the one before.
#[derive(Debug, Default)]
pub(crate) struct Wishes {
    slot: Mutex<Slot>,
    came: Condvar,
    stop: AtomicBool,
}

impl Wishes {
    fn open(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Listens until the player goes away or says what is no wish.
    pub(crate) fn listen(&self, mut talk: &UnixStream) {
        loop {
            let mut message = [0; LENGTH];
            let heard = talk.read_exact(&mut message);
            let ask = heard.and_then(|()| Ask::read(&message).map_err(io::Error::other)).ok();
            let mut slot = self.open();
            let wish = match ask {
                Some(Ask::Wish(wish)) => Some(wish),
                Some(Ask::Glimpse(own)) => {
                    // It stops nothing: it is made when there is time.
                    slot.glimpse = Some(own);
                    self.came.notify_one();
                    continue;
                }
                None => None,
            };
            let now = Instant::now();
            slot.track = wish.map(|own| Track::followed(slot.track, own.at, now)).or(slot.track);
            let means = wish.zip(slot.still.as_ref()).map(|(own, still)| (own, still.means(&own)));
            if let Some((Wish { number, .. }, Means::Same)) = means {
                // One that waited is wanted no more.
                slot.wish = None;
                // If the player is gone, the next thing heard says so.
                drop(talk.write_all(&Answer::Same { number }.write()));
                continue;
            }
            // Set while the slot is held: so `next` cannot take the wish and then be stopped by it.
            if !matches!(means, Some((_, Means::Soon))) {
                self.stop.store(true, Ordering::Release);
            }
            slot.end = wish.is_none();
            slot.wish = wish;
            self.came.notify_one();
            if slot.end {
                return;
            }
        }
    }

    /// Waits for the next wish, or something for the film strip where there is none. None where there will be
    /// no more.
    pub(crate) fn next(&self) -> Option<Ask> {
        let mut slot = self.open();
        slot.still = None;
        let none = |slot: &mut Slot| slot.wish.is_none() && slot.glimpse.is_none() && !slot.end;
        let mut slot = self.came.wait_while(slot, none).unwrap_or_else(PoisonError::into_inner);
        self.stop.store(false, Ordering::Release);
        if slot.end {
            return None;
        }
        slot.wish.take().map(Ask::Wish).or_else(|| slot.glimpse.take().map(Ask::Glimpse))
    }

    /// For later, as a wish came in between. Unless there is a newer one.
    pub(crate) fn put_back(&self, own: Glimpse) {
        let mut slot = self.open();
        slot.glimpse = slot.glimpse.or(Some(own));
    }

    /// Before work that nobody waits for: where the wishes go. None where one is there already.
    pub(crate) fn meanwhile(&self, still: Still) -> Option<Aim> {
        let mut slot = self.open();
        if slot.wish.is_some() || slot.end {
            return None;
        }
        self.stop.store(false, Ordering::Release);
        slot.still = Some(still);
        slot.track.map(|own| own.aim)
    }

    /// Between two frames of such work: ends it if a wish waits, or if it `is_enough`.
    pub(crate) fn between(&self, is_enough: bool) {
        // Held while it is set, as above.
        let slot = self.open();
        if is_enough || slot.wish.is_some() {
            self.stop.store(true, Ordering::Release);
        }
    }

    /// Set as soon as what [`Self::next`] gave last is wanted no more.
    pub(crate) fn stop(&self) -> &AtomicBool {
        &self.stop
    }
}

#[cfg(test)]
mod tests {
    use capstan_talk::{Buffer, Size};

    use super::*;

    fn wish(at: u64, which: Which, shown: Option<u64>) -> Wish {
        let (buffer, size) = (Buffer::new(0).unwrap(), Size::new(8, 8).unwrap());
        let at = Offset::from_nanos(at);
        Wish { number: 1, at, which, buffer, size, shown: shown.map(Offset::from_nanos) }
    }

    /// Pictures of 10 each: the one at 20 is shown, that at 40 is quick, and those at 0 and 60 are there.
    #[test]
    fn only_a_wish_for_something_else_stops_the_work() {
        let time = Offset::from_nanos;
        let still = Still {
            shown: (time(20), time(30)),
            since: time(10),
            open: time(60),
            quick: vec![(time(40), time(50))],
        };
        for (at, near, exact) in [
            (9, Means::Now, Means::Now),
            (10, Means::Same, Means::Soon),
            (20, Means::Same, Means::Same),
            (29, Means::Same, Means::Same),
            (30, Means::Same, Means::Soon),
            (40, Means::Soon, Means::Soon),
            (50, Means::Same, Means::Soon),
            (60, Means::Now, Means::Now),
        ] {
            assert_eq!(still.means(&wish(at, Which::Near, Some(20))), near, "near {at}");
            assert_eq!(still.means(&wish(at, Which::Exact, Some(20))), exact, "exact {at}");
            // The player shows something else, or nothing in that size.
            for shown in [None, Some(10)] {
                assert_ne!(still.means(&wish(at, Which::Near, shown)), Means::Same, "{at}");
            }
        }
    }

    /// However often a wish comes, a step is what is passed in a refresh.
    #[test]
    fn a_step_is_as_far_as_a_refresh() {
        let start = Instant::now();
        let mut track = None;
        let mut at = 5_000_000_000;
        let mut follow = |long: u32, by: i64| {
            let own = track.map_or(start, |own: (Track, Instant)| own.1);
            let now = own.checked_add(REFRESH.checked_mul(long).unwrap() / 10).unwrap();
            at = u64::checked_add_signed(at, by).unwrap();
            let before = track.map(|own: (Track, Instant)| own.0);
            let followed = Track::followed(before, Offset::from_nanos(at), now);
            track = Some((followed, now));
            assert_eq!(followed.aim.at.nanos(), at);
            (followed.aim.step, followed.aim.is_back)
        };
        assert_eq!(follow(0, 0), (0, false));
        for _ in 0..9 {
            assert_eq!(follow(1, 100), (0, false));
        }
        assert_eq!(follow(1, 100), (1000, false));
        // It turns round, which is known at once, and rests.
        assert_eq!(follow(5, -50), (1000, true));
        assert_eq!(follow(15, -950), (500, true));
        assert_eq!(follow(5, 0), (500, true));
    }
}
