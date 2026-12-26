//! Which picture to ask for next. It knows nothing of windows or helpers, only what was asked for, what
//! came, and where the user is.
//!
//! - **There is one wanted time.** A new one takes its place.
//! - **While the user moves about, a picture near by comes first,** and the exact one after it as soon as
//!   they stay. One near by that is on its way is never given up for the next: it is quick, and if each
//!   movement replaced it, a fast drag would show nothing at all.
//! - **An exact one is given up at once** when another time is wanted. It may take seconds.

use capstan_talk::Which;
use capstan_time::Offset;

/// How the user came to a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// By dragging or jumping: something near by will do for the moment.
    Jump,
    /// By a step to a picture beside this one, or not at all: anything else would only flicker.
    Step,
}

/// A picture, by when it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    from: Offset,
    until: Offset,
}

#[derive(Debug)]
pub(crate) struct Seeker {
    at: Offset,
    way: Way,
    /// Where the film ends, once that is known.
    length: Option<Offset>,
    /// What is on its way.
    asked: Option<(Offset, Which)>,
    /// What came last.
    shown: Option<Span>,
    /// There is nothing better to be had for the time that is wanted.
    is_done: bool,
}

impl Seeker {
    pub(crate) fn new(at: Offset) -> Self {
        Self { at, way: Way::Step, length: None, asked: None, shown: None, is_done: false }
    }

    /// The wanted time.
    pub(crate) fn at(&self) -> Offset {
        self.at
    }

    pub(crate) fn length(&self) -> Option<Offset> {
        self.length
    }

    /// When the picture begins that is shown.
    pub(crate) fn shown(&self) -> Option<Offset> {
        self.shown.map(|own| own.from)
    }

    pub(crate) fn set_length(&mut self, length: Offset) {
        self.length = Some(length);
        self.at = self.within(self.at);
    }

    /// The last moment of the film at the most.
    fn within(&self, at: Offset) -> Offset {
        let last = self.length.map_or(u64::MAX, |own| own.nanos().saturating_sub(1));
        Offset::from_nanos(at.nanos().min(last))
    }

    pub(crate) fn go(&mut self, at: Offset, way: Way) {
        let at = self.within(at);
        if at != self.at {
            (self.at, self.way) = (at, way);
            self.is_done = self.is_shown();
        }
    }

    /// To the picture after the one that is shown, or before it.
    pub(crate) fn step(&mut self, is_forward: bool) {
        // From where the last step will lead, if it has not come yet.
        let Some(shown) = self.shown.filter(|_| self.is_shown()) else { return };
        let before = Offset::from_nanos(shown.from.nanos().saturating_sub(1));
        self.go(if is_forward { shown.until } else { before }, Way::Step);
    }

    /// The same picture is wanted anew, as for another size.
    pub(crate) fn again(&mut self) {
        (self.asked, self.is_done, self.way) = (None, false, Way::Step);
    }

    fn is_shown(&self) -> bool {
        self.shown.is_some_and(|own| own.from <= self.at && self.at < own.until)
    }

    /// What to ask for now, in place of anything asked before. It counts as asked.
    pub(crate) fn ask(&mut self) -> Option<(Offset, Which)> {
        let wish = match self.asked {
            Some((_, Which::Near)) => None,
            Some((at, Which::Exact)) if at == self.at => None,
            _ if self.is_done => None,
            _ if self.way == Way::Jump => Some((self.at, Which::Near)),
            _ => Some((self.at, Which::Exact)),
        };
        self.asked = wish.or(self.asked);
        wish
    }

    /// A picture came for the last wish.
    pub(crate) fn came(&mut self, from: Offset, until: Offset) {
        let Some((at, which)) = self.asked.take() else { return };
        self.shown = Some(Span { from, until });
        if at == self.at {
            // Before the first picture or past the last, the exact one may not be of that time.
            self.is_done = which == Which::Exact || self.is_shown();
            self.way = Way::Step;
        } else {
            self.is_done = self.is_shown();
        }
    }

    /// None came, and none will for that time.
    pub(crate) fn failed(&mut self) {
        let Some((at, which)) = self.asked.take() else { return };
        if at == self.at {
            self.is_done = which == Which::Exact;
            self.way = Way::Step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENGTH: u64 = 1000;

    fn time(own: u64) -> Offset {
        Offset::from_nanos(own)
    }

    fn near(at: u64) -> (Offset, Which) {
        (time(at), Which::Near)
    }

    fn exact(at: u64) -> (Offset, Which) {
        (time(at), Which::Exact)
    }

    /// Pictures of 10 each; it shows the one from 0 to 10.
    fn begun() -> Seeker {
        let mut own = Seeker::new(time(0));
        own.set_length(time(LENGTH));
        assert_eq!(own.ask(), Some(exact(0)));
        own.came(time(0), time(10));
        assert_eq!(own.ask(), None);
        own
    }

    #[test]
    fn a_near_picture_comes_first_and_then_the_exact_one() {
        let mut own = begun();
        own.go(time(555), Way::Jump);
        assert_eq!(own.ask(), Some(near(555)));
        assert_eq!(own.ask(), None);
        own.came(time(500), time(510));
        assert_eq!(own.ask(), Some(exact(555)));
        own.came(time(550), time(560));
        assert_eq!(own.ask(), None);
        assert_eq!(own.shown(), Some(time(550)));
    }

    #[test]
    fn a_near_picture_that_is_the_right_one_is_enough() {
        let mut own = begun();
        own.go(time(505), Way::Jump);
        assert_eq!(own.ask(), Some(near(505)));
        own.came(time(500), time(510));
        assert_eq!(own.ask(), None);
        // And so is one that is there already.
        own.go(time(509), Way::Jump);
        assert_eq!(own.ask(), None);
    }

    /// The pointer moves more often than pictures come: each takes as long as five movements, and a new
    /// wish in its place starts over.
    #[test]
    fn a_fast_drag_shows_pictures_all_the_way() {
        let mut own = begun();
        let mut work = None;
        let mut count = 0;
        for at in 1..=90 {
            own.go(time(at * 10 + 5), Way::Jump);
            if let Some((wanted, which)) = own.ask() {
                assert_eq!(which, Which::Near);
                work = Some((wanted, at + 4));
            }
            if let Some((wanted, _)) = work.take_if(|(_, done)| *done == at) {
                own.came(wanted, time(wanted.nanos() + 1));
                assert_eq!(own.shown(), Some(wanted));
                count += 1;
            }
        }
        assert_eq!(count, 18);
    }

    #[test]
    fn an_exact_picture_is_given_up_for_another_time() {
        let mut own = begun();
        own.go(time(555), Way::Jump);
        assert_eq!(own.ask(), Some(near(555)));
        own.came(time(500), time(510));
        assert_eq!(own.ask(), Some(exact(555)));
        own.go(time(755), Way::Jump);
        assert_eq!(own.ask(), Some(near(755)));
    }

    #[test]
    fn a_step_goes_to_the_picture_beside_and_asks_for_nothing_else() {
        let mut own = begun();
        own.step(true);
        assert_eq!(own.ask(), Some(exact(10)));
        own.came(time(10), time(20));
        own.step(true);
        assert_eq!(own.ask(), Some(exact(20)));
        // One that is not there yet cannot be stepped from.
        own.step(true);
        assert_eq!(own.ask(), None);
        own.came(time(20), time(30));
        own.step(false);
        assert_eq!(own.ask(), Some(exact(19)));
        own.came(time(10), time(20));
        own.step(false);
        own.ask();
        own.came(time(0), time(10));
        own.step(false);
        assert_eq!(own.ask(), None);
    }

    #[test]
    fn nothing_is_wanted_past_the_end() {
        let mut own = begun();
        own.go(time(5000), Way::Jump);
        assert_eq!(own.ask(), Some(near(LENGTH - 1)));
        own.came(time(990), time(LENGTH));
        assert_eq!(own.ask(), None);
        own.step(true);
        assert_eq!(own.ask(), None);
    }

    /// Before the first picture of a film whose sound begins earlier.
    #[test]
    fn what_cannot_be_better_is_not_asked_for_again() {
        let mut own = Seeker::new(time(5));
        assert_eq!(own.ask(), Some(exact(5)));
        own.came(time(100), time(110));
        assert_eq!(own.ask(), None);
        own.go(time(50), Way::Jump);
        assert_eq!(own.ask(), Some(near(50)));
        own.failed();
        assert_eq!(own.ask(), Some(exact(50)));
        own.failed();
        assert_eq!(own.ask(), None);
    }

    #[test]
    fn another_size_asks_for_the_same_picture() {
        let mut own = begun();
        own.go(time(555), Way::Jump);
        own.ask();
        own.again();
        assert_eq!(own.ask(), Some(exact(555)));
        own.came(time(550), time(560));
        own.again();
        assert_eq!(own.ask(), Some(exact(555)));
    }
}
