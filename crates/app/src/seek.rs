//! Which picture to ask for next. It knows nothing of windows or helpers, only what was asked for, what
//! came, and where the user is.
//!
//! - **There is one wanted time.** A new one takes its place.
//! - **While the user moves about, a picture near by comes first,** and the exact one after it as soon as
//!   they stay. One near by that is on its way is never given up for the next: it is quick, and if each
//!   movement replaced it, a fast drag would show nothing at all.
//! - **One near by that goes against the drag is not shown.** The picture would jump back and forth.
//! - **Each wish has a number, and so has its answer.** One that comes late is known by it and left out.
//! - **A wish says which picture is shown,** so that the same one is not made again.
//! - **A wish is for a time and a view,** which is a size and a turn. Only another of either is worth starting over for.
//! - **An exact one is given up at once** when another time is wanted. It may take seconds.

use capstan_talk::{Quarters, Scales, Size, Which};
use capstan_time::Offset;

/// How the user came to a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// By dragging or jumping: something near by will do for the moment.
    Jump,
    /// By a step to a picture beside this one, or not at all: anything else would only flicker.
    Step,
    /// By playing on, in a film that is behind, which is at this time by now: whichever picture after this one will be there when it is due.
    Behind(Offset),
}

/// What to do with a picture that came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Came {
    /// Show it.
    Wanted,
    /// It goes against the drag. Its buffer is free.
    Against,
    /// It answers an earlier wish. The buffer belongs to the one that took its place.
    Late,
}

/// How a picture is to be made. One that was made otherwise is another picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct View {
    pub(crate) size: Size,
    pub(crate) turn: Quarters,
    pub(crate) scales: Scales,
}

/// A wish that has no answer yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) number: u64,
    pub(crate) at: Offset,
    pub(crate) which: Which,
    pub(crate) view: View,
    /// When the picture begins that is shown in this view.
    pub(crate) shown: Option<Offset>,
}

/// A picture, by when it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    from: Offset,
    until: Offset,
    view: View,
}

#[derive(Debug)]
pub(crate) struct Seeker {
    at: Offset,
    way: Way,
    /// The last movement was towards the start.
    is_back: bool,
    /// Where the film ends, once that is known.
    length: Option<Offset>,
    /// What is on its way.
    asked: Option<Asked>,
    /// The number of the last wish.
    number: u64,
    /// What came last.
    shown: Option<Span>,
    /// The view of the last answer, if only that there is no picture.
    view: Option<View>,
    /// There is nothing better to be had for the time that is wanted.
    is_done: bool,
}

impl Seeker {
    pub(crate) fn new(at: Offset) -> Self {
        Self {
            at,
            way: Way::Step,
            is_back: false,
            length: None,
            asked: None,
            number: 0,
            shown: None,
            view: None,
            is_done: false,
        }
    }

    /// The wanted time.
    pub(crate) fn at(&self) -> Offset {
        self.at
    }

    pub(crate) fn length(&self) -> Option<Offset> {
        self.length
    }

    /// When the picture begins and ends that came last, if there is nothing better to be had.
    pub(crate) fn settled(&self) -> Option<(Offset, Offset)> {
        let is_settled = self.is_done && self.asked.is_none();
        self.shown.filter(|_| is_settled).map(|own| (own.from, own.until))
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
            (self.is_back, self.at, self.way) = (at < self.at, at, way);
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

    fn is_shown(&self) -> bool {
        self.shown.is_some_and(|own| own.from <= self.at && self.at < own.until)
    }

    /// What to ask for now, in place of anything asked before. It counts as asked.
    pub(crate) fn ask(&mut self, view: View) -> Option<Asked> {
        let shown = self.shown.filter(|own| own.view == view).map(|own| own.from);
        let which = match self.asked.filter(|own| own.view == view) {
            Some(Asked { which: Which::Near, .. }) => return None,
            Some(Asked { at, .. }) if at == self.at => return None,
            _ if self.is_done && self.view == Some(view) => return None,
            _ if self.way == Way::Jump => Which::Near,
            _ if matches!(self.way, Way::Behind(_)) && shown.is_some() => Which::Soon,
            _ => Which::Exact,
        };
        self.number = self.number.saturating_add(1);
        self.asked = Some(Asked { number: self.number, at: self.at, which, view, shown });
        self.asked
    }

    /// The time that the helper is told with a wish.
    pub(crate) fn told(&self, own: Asked) -> Offset {
        match self.way {
            Way::Behind(now) if own.which == Which::Soon => now,
            Way::Jump | Way::Step | Way::Behind(_) => own.at,
        }
    }

    /// Takes the last wish, if this is its number.
    fn answered(&mut self, number: u64) -> Option<Asked> {
        let own = self.asked.take_if(|own| own.number == number)?;
        self.view = Some(own.view);
        Some(own)
    }

    /// A picture came.
    pub(crate) fn came(&mut self, number: u64, from: Offset, until: Offset) -> Came {
        let Some(Asked { at, which, view, .. }) = self.answered(number) else { return Came::Late };
        let is_against = |own: Span| if self.is_back { from > own.from } else { from < own.from };
        let is_wanted = which != Which::Near || !self.shown.is_some_and(is_against);
        if is_wanted {
            self.shown = Some(Span { from, until, view });
        }
        if at == self.at {
            // Before the first picture or past the last, the exact one may not be of that time.
            self.is_done = which != Which::Near || self.is_shown();
            self.way = Way::Step;
            // The helper chose it, and a step goes on from there.
            if which == Which::Soon && !self.is_shown() {
                self.at = from;
            }
        } else {
            self.is_done = self.is_shown();
        }
        if is_wanted { Came::Wanted } else { Came::Against }
    }

    /// The picture for a wish is the one that is shown. False if that was an earlier wish.
    pub(crate) fn is_same(&mut self, number: u64) -> bool {
        let Some(Span { from, until, .. }) = self.shown else { return false };
        self.came(number, from, until) != Came::Late
    }

    /// The last picture that came is not shown after all.
    pub(crate) fn lost(&mut self) {
        (self.shown, self.is_done) = (None, false);
    }

    /// None came, and none will for that time. False if that was an earlier wish.
    pub(crate) fn failed(&mut self, number: u64) -> bool {
        let Some(Asked { at, which, .. }) = self.answered(number) else { return false };
        if at == self.at {
            self.is_done = which != Which::Near;
            self.way = Way::Step;
        }
        true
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

    fn size(width: u32) -> View {
        View {
            size: Size::new(width, 100).unwrap(),
            turn: Quarters::default(),
            scales: Scales::default(),
        }
    }

    /// What is asked for, without its number and size.
    fn ask(own: &mut Seeker) -> Option<(Offset, Which)> {
        own.ask(size(100)).map(|own| (own.at, own.which))
    }

    /// The answer to the last wish.
    fn came(own: &mut Seeker, from: Offset, until: Offset) -> Came {
        own.came(own.number, from, until)
    }

    /// Pictures of 10 each; it shows the one from 0 to 10.
    fn begun() -> Seeker {
        let mut own = Seeker::new(time(0));
        own.set_length(time(LENGTH));
        assert_eq!(ask(&mut own), Some(exact(0)));
        came(&mut own, time(0), time(10));
        assert_eq!(ask(&mut own), None);
        own
    }

    #[test]
    fn a_film_that_is_behind_goes_on_from_what_the_helper_chose() {
        let mut own = begun();
        own.go(time(30), Way::Behind(time(27)));
        let asked = own.ask(size(100)).unwrap();
        assert_eq!((asked.which, asked.shown), (Which::Soon, Some(time(0))));
        assert_eq!(own.told(asked), time(27));
        // A later one than was thought, or an earlier one.
        for from in [50, 80] {
            assert_eq!(came(&mut own, time(from), time(from + 10)), Came::Wanted);
            assert_eq!(own.settled(), Some((time(from), time(from + 10))));
            assert_eq!((own.at(), ask(&mut own)), (time(from), None));
            own.go(time(100), Way::Behind(time(100)));
            ask(&mut own);
        }
        came(&mut own, time(90), time(100));
        // It is stopped, and steps on.
        own.step(true);
        assert_eq!(ask(&mut own), Some(exact(100)));
    }

    #[test]
    fn a_film_that_is_behind_makes_the_picture_of_a_new_view_as_ever() {
        let mut own = begun();
        own.go(time(30), Way::Behind(time(27)));
        let asked = own.ask(size(200)).unwrap();
        assert_eq!((asked.which, own.told(asked)), (Which::Exact, time(30)));
    }

    #[test]
    fn a_near_picture_comes_first_and_then_the_exact_one() {
        let mut own = begun();
        own.go(time(555), Way::Jump);
        assert_eq!(ask(&mut own), Some(near(555)));
        assert_eq!(ask(&mut own), None);
        came(&mut own, time(500), time(510));
        assert_eq!(ask(&mut own), Some(exact(555)));
        came(&mut own, time(550), time(560));
        assert_eq!(ask(&mut own), None);
        assert_eq!(own.shown(), Some(time(550)));
    }

    #[test]
    fn a_near_picture_that_is_the_right_one_is_enough() {
        let mut own = begun();
        own.go(time(505), Way::Jump);
        assert_eq!(ask(&mut own), Some(near(505)));
        came(&mut own, time(500), time(510));
        assert_eq!(ask(&mut own), None);
        // And so is one that is there already.
        own.go(time(509), Way::Jump);
        assert_eq!(ask(&mut own), None);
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
            if let Some((wanted, which)) = ask(&mut own) {
                assert_eq!(which, Which::Near);
                work = Some((wanted, at + 4));
            }
            if let Some((wanted, _)) = work.take_if(|(_, done)| *done == at) {
                came(&mut own, wanted, time(wanted.nanos() + 1));
                assert_eq!(own.shown(), Some(wanted));
                count += 1;
            }
        }
        assert_eq!(count, 18);
    }

    #[test]
    fn no_picture_goes_against_the_drag() {
        let mut own = begun();
        own.go(time(500), Way::Jump);
        ask(&mut own);
        assert_eq!(came(&mut own, time(500), time(510)), Came::Wanted);
        // Forwards, but what is near by lies before what is shown.
        own.go(time(600), Way::Jump);
        assert_eq!(ask(&mut own), Some(near(600)));
        assert_eq!(came(&mut own, time(400), time(410)), Came::Against);
        assert_eq!(own.shown(), Some(time(500)));
        // At rest the exact one comes all the same.
        assert_eq!(ask(&mut own), Some(exact(600)));
        assert_eq!(came(&mut own, time(600), time(610)), Came::Wanted);
        // Back, past the key picture and again.
        own.go(time(590), Way::Jump);
        ask(&mut own);
        assert_eq!(came(&mut own, time(400), time(410)), Came::Wanted);
        own.go(time(580), Way::Jump);
        assert_eq!(ask(&mut own), Some(near(580)));
        assert_eq!(came(&mut own, time(570), time(580)), Came::Against);
        assert_eq!(ask(&mut own), Some(exact(580)));
        assert_eq!(came(&mut own, time(580), time(590)), Came::Wanted);
    }

    #[test]
    fn an_exact_picture_is_given_up_for_another_time() {
        let mut own = begun();
        own.go(time(555), Way::Jump);
        assert_eq!(ask(&mut own), Some(near(555)));
        came(&mut own, time(500), time(510));
        assert_eq!(ask(&mut own), Some(exact(555)));
        own.go(time(755), Way::Jump);
        assert_eq!(ask(&mut own), Some(near(755)));
    }

    #[test]
    fn a_step_goes_to_the_picture_beside_and_asks_for_nothing_else() {
        let mut own = begun();
        own.step(true);
        assert_eq!(ask(&mut own), Some(exact(10)));
        came(&mut own, time(10), time(20));
        own.step(true);
        assert_eq!(ask(&mut own), Some(exact(20)));
        // One that is not there yet cannot be stepped from.
        own.step(true);
        assert_eq!(ask(&mut own), None);
        came(&mut own, time(20), time(30));
        own.step(false);
        assert_eq!(ask(&mut own), Some(exact(19)));
        came(&mut own, time(10), time(20));
        own.step(false);
        ask(&mut own);
        came(&mut own, time(0), time(10));
        own.step(false);
        assert_eq!(ask(&mut own), None);
    }

    #[test]
    fn nothing_is_wanted_past_the_end() {
        let mut own = begun();
        own.go(time(5000), Way::Jump);
        assert_eq!(ask(&mut own), Some(near(LENGTH - 1)));
        came(&mut own, time(990), time(LENGTH));
        assert_eq!(ask(&mut own), None);
        own.step(true);
        assert_eq!(ask(&mut own), None);
    }

    /// Before the first picture of a film whose sound begins earlier.
    #[test]
    fn what_cannot_be_better_is_not_asked_for_again() {
        let mut own = Seeker::new(time(5));
        assert_eq!(ask(&mut own), Some(exact(5)));
        came(&mut own, time(100), time(110));
        assert_eq!(ask(&mut own), None);
        own.go(time(50), Way::Jump);
        assert_eq!(ask(&mut own), Some(near(50)));
        assert!(own.failed(own.number));
        assert_eq!(ask(&mut own), Some(exact(50)));
        assert!(own.failed(own.number));
        assert_eq!(ask(&mut own), None);
    }

    /// As when the window changes its size while an answer is on its way.
    #[test]
    fn a_late_answer_is_left_out() {
        let mut own = begun();
        own.go(time(555), Way::Step);
        let first = own.ask(size(100)).unwrap().number;
        let second = own.ask(size(200)).unwrap().number;
        assert_eq!(own.came(first, time(550), time(560)), Came::Late);
        assert!(!own.failed(first));
        assert_eq!(own.shown(), Some(time(0)));
        assert_eq!(own.came(second, time(550), time(560)), Came::Wanted);
        assert_eq!(own.came(second, time(550), time(560)), Came::Late);
        assert_eq!(own.ask(size(200)), None);
    }

    #[test]
    fn a_wish_says_what_is_shown() {
        let mut own = begun();
        own.go(time(505), Way::Jump);
        assert_eq!(own.ask(size(100)).unwrap().shown, Some(time(0)));
        came(&mut own, time(500), time(504));
        // The same comes again as the exact one, and that is the end of it.
        let last = own.ask(size(100)).unwrap();
        assert_eq!((last.which, last.shown), (Which::Exact, Some(time(500))));
        assert!(!own.is_same(last.number - 1));
        assert!(own.is_same(last.number));
        assert_eq!((own.ask(size(100)), own.shown()), (None, Some(time(500))));
        // In another size it is not shown.
        assert_eq!(own.ask(size(200)).unwrap().shown, None);
    }

    /// As one that came in a size that is not wanted any more, though it is wanted again later.
    #[test]
    fn a_picture_that_was_not_shown_is_asked_for_again() {
        let mut own = begun();
        own.go(time(555), Way::Step);
        own.ask(size(100)).unwrap();
        came(&mut own, time(550), time(560));
        own.lost();
        let again = own.ask(size(100)).unwrap();
        assert_eq!((again.at, again.shown), (time(555), None));
    }

    #[test]
    fn only_another_size_asks_for_the_same_picture() {
        let mut own = begun();
        own.go(time(555), Way::Step);
        assert!(own.ask(size(100)).is_some());
        // A window that says how large it is does not start it over.
        assert_eq!(own.ask(size(100)), None);
        let larger = own.ask(size(200)).unwrap();
        assert_eq!((larger.at, larger.which, larger.view), (time(555), Which::Exact, size(200)));
        own.came(larger.number, time(550), time(560));
        assert_eq!(own.ask(size(200)), None);
        let last = own.ask(size(300)).unwrap();
        own.came(last.number, time(550), time(560));
        assert_eq!(own.ask(size(300)), None);
        // As does another turn, which can be as large.
        let turned = |own: View| View { turn: own.turn.turned(false), ..own };
        let again = own.ask(turned(size(300))).unwrap();
        assert_eq!((again.at, again.shown), (time(555), None));
    }
}
