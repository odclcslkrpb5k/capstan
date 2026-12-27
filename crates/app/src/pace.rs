//! When pictures are shown while the film plays. It knows nothing of windows or helpers.
//!
//! - **A line joins the system's clock and the film's.** It begins with the first picture that is there, so
//!   that the time it took to come is not missing from the film.
//! - **A picture that comes late is shown at once, and those that it made late are left out.** So the film
//!   catches up.
//! - **What is too late to catch up moves the line.** Where decoding is slower than the film, leaving out
//!   pictures saves nothing, as others are made of them, and each would come later than the one before: the
//!   film goes slower instead.

use capstan_time::Offset;

/// How late a picture may be, in nanoseconds, before the film waits for it: more than a hitch of the system
/// takes, and little enough to be made up unnoticed.
const TOO_LATE: u64 = 100_000_000;

/// A moment of the film, and when it is seen, in nanoseconds of the system's clock.
#[derive(Debug, Clone, Copy)]
struct Line {
    film: Offset,
    seen: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Pace {
    is_on: bool,
    /// The user has the shuttle in hand.
    is_held: bool,
    /// None until there is a picture to begin with.
    line: Option<Line>,
}

impl Pace {
    pub(crate) fn is_on(&self) -> bool {
        self.is_on
    }

    /// Whether pictures are to follow each other now.
    pub(crate) fn runs(&self) -> bool {
        self.is_on && !self.is_held
    }

    pub(crate) fn set_on(&mut self, is_on: bool) {
        (self.is_on, self.line) = (is_on, None);
    }

    pub(crate) fn set_held(&mut self, is_held: bool) {
        self.is_held = is_held;
    }

    /// The user goes elsewhere: it goes on from the picture that is found there.
    pub(crate) fn begin_anew(&mut self) {
        self.line = None;
    }

    fn line(&mut self, film: Offset, now: u64) -> Line {
        *self.line.get_or_insert(Line { film, seen: now })
    }

    /// When a picture is to be seen that is there now.
    pub(crate) fn due(&mut self, from: Offset, now: u64) -> u64 {
        let line = self.line(from, now);
        let due = line.seen.saturating_add(from.nanos().saturating_sub(line.film.nanos()));
        if now.saturating_sub(due) <= TOO_LATE {
            return due;
        }
        self.line = Some(Line { film: from, seen: now });
        now
    }

    /// The time of the picture to have after one that is seen from `from` to `until`: the one beside it, or
    /// a later one if that is past already.
    pub(crate) fn next(&mut self, (from, until): (Offset, Offset), now: u64) -> Offset {
        let line = self.line(from, now);
        let film = line.film.nanos().saturating_add(now.saturating_sub(line.seen));
        until.max(Offset::from_nanos(film))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn film(ms: u64) -> Offset {
        Offset::from_nanos(ms.saturating_mul(MS))
    }

    fn playing() -> Pace {
        let mut own = Pace::default();
        own.set_on(true);
        own
    }

    #[test]
    fn pictures_are_seen_as_far_apart_as_they_are_in_the_film() {
        let mut own = playing();
        assert_eq!(own.due(film(5000), 70 * MS), 70 * MS);
        assert_eq!(own.next((film(5000), film(5040)), 75 * MS), film(5040));
        // It is there early, late, and early again.
        assert_eq!(own.due(film(5040), 80 * MS), 110 * MS);
        assert_eq!(own.due(film(5080), 170 * MS), 150 * MS);
        assert_eq!(own.due(film(5120), 180 * MS), 190 * MS);
    }

    #[test]
    fn those_that_are_past_are_left_out() {
        let mut own = playing();
        own.due(film(0), 0);
        assert_eq!(own.next((film(0), film(40)), 95 * MS), film(95));
    }

    /// Each takes 50 ms to make, and lasts 40.
    #[test]
    fn a_film_that_is_too_slow_goes_on_slowly() {
        let mut own = playing();
        let (mut now, mut from) = (0, film(0));
        for _ in 0..200 {
            let due = own.due(from, now);
            assert!(now.saturating_sub(due) <= TOO_LATE, "{now} {due}");
            let next = own.next((from, film(from.nanos() / MS + 40)), now).nanos() / MS;
            // All those that are left out are decoded too.
            let steps = next / 40 - from.nanos() / MS / 40;
            assert!((1..=3).contains(&steps), "{steps}");
            (now, from) = (now + steps * 50 * MS, film(next / 40 * 40));
        }
        // At four fifths of its pace.
        let far = from.nanos() * 100 / now;
        assert!((78..=82).contains(&far), "{far}");
    }

    #[test]
    fn it_goes_on_from_where_the_user_went() {
        let mut own = playing();
        own.due(film(0), 0);
        own.begin_anew();
        assert_eq!(own.due(film(9000), 500 * MS), 500 * MS);
        own.set_held(true);
        assert!(!own.runs() && own.is_on());
    }
}
