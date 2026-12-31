//! When pictures are shown while the film plays. It knows nothing of windows, helpers or sound servers.
//!
//! - **A line joins the system's clock and the film's.** It begins with the first picture that is there, so
//!   that the time it took to come is not missing from the film. Where there is sound, it is asked to
//!   begin with that picture too, and the line begins as it is heard: a device can take two
//!   seconds. If it is said that nothing is heard, the film goes on without. As long as it is not known whether there
//!   is sound, the film waits with its first picture: else its first sound would be missing, and it would stop for that.
//! - **A picture that comes late is shown at once, and those that it made late are left out.** So the film
//!   catches up.
//! - **A film that is behind lets the helper choose** the next picture: the first that will be there when it is due. Only the helper knows
//!   which others that one needs. For the rest of the time the player names it, as then none is left out.
//! - **What is too late to catch up begins another line.** Where even that is slower than the film, each would come later than the one
//!   before: the film goes slower instead. Its sound begins anew with it, which is heard, and so happens later.

use capstan_sound::{Line, Run};
use capstan_time::Offset;

use crate::seek::Way;

/// How late a picture may be, in nanoseconds, before the film waits for it: more than a hitch of the system
/// takes, and little enough to be made up unnoticed.
const TOO_LATE: u64 = 100_000_000;

/// The same where there is sound. Half a second between what is seen and what is heard is a nuisance; a gap in
/// the sound is a worse one, so it should come seldom.
const TOO_LATE_WITH_SOUND: u64 = 500_000_000;

/// So many nanoseconds after a picture came late the film passes for behind: two seconds, in which any film has its heaviest pictures, as those
/// that decoding begins with are mostly closer together. A film that keeps up is never judged by a guess of the helper's.
const BEHIND: u64 = 2_000_000_000;

/// What is heard may move the line by less than this and does not, or pictures would come early and late by turns.
const CLOSE: u64 = 4_000_000;

/// What there is to hear of the film that plays.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Sound {
    /// It is not known yet whether there is any, and the film waits for that.
    #[default]
    Sought,
    /// Nothing: the film has none.
    None,
    /// It was asked for, and the film waits for it.
    Awaited,
    /// It is not heard, and nobody waits for it: there is no server.
    Unheard,
    /// The line is what is heard, and goes on being told.
    Heard,
}

#[derive(Debug, Default)]
pub(crate) struct Pace {
    is_on: bool,
    /// The user has the shuttle in hand.
    is_held: bool,
    /// None until there is a picture to begin with.
    line: Option<Line>,
    sound: Sound,
    /// When it was last behind.
    behind: Option<u64>,
    /// The sound that goes with the line. Its number stays when it is over, for the next.
    run: Run,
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
        self.is_on = is_on;
        self.begin_anew();
    }

    pub(crate) fn set_held(&mut self, is_held: bool) {
        self.is_held = is_held;
    }

    /// The user goes elsewhere: it goes on from the picture that is found there.
    pub(crate) fn begin_anew(&mut self) {
        (self.line, self.behind) = (None, None);
    }

    /// The film has sound. If its first picture is there already, the sound begins with that.
    pub(crate) fn find_sound(&mut self) {
        self.sound = Sound::Unheard;
        if let Some(line) = self.line {
            self.begin(line.film, line.seen);
        }
    }

    /// Other sound is looked for, and the film waits for it at the next picture.
    pub(crate) fn seek_sound(&mut self) {
        self.sound = Sound::Sought;
        self.begin_anew();
    }

    /// There is no more sound.
    pub(crate) fn end_sound(&mut self, now: u64) {
        self.go_on(now);
        self.sound = Sound::None;
    }

    /// The sound that is to be heard now.
    pub(crate) fn sound(&self) -> Option<Run> {
        (self.has_sound() && self.runs() && self.line.is_some()).then_some(self.run)
    }

    /// What is heard of a run.
    pub(crate) fn hear(&mut self, number: u64, heard: Line) {
        if number != self.run.number || self.sound().is_none() {
            return;
        }
        self.sound = Sound::Heard;
        let is_close = |own: Line| own.at(heard.seen).nanos().abs_diff(heard.film.nanos()) < CLOSE;
        if !self.line.is_some_and(is_close) {
            self.line = Some(heard);
        }
    }

    /// The next film, whose sound went on where this one's ended: it is heard already. None if that is not the run that is wanted.
    pub(crate) fn follow(&self, number: u64, line: Line) -> Option<Self> {
        let own = self.sound().filter(|own| own.number == number)?;
        let run = Run { film: own.film.saturating_add(1), from: line.film, ..own };
        let (is_on, sound) = (self.is_on, Sound::Heard);
        Some(Self { is_on, is_held: false, line: Some(line), sound, behind: None, run })
    }

    /// The number of the film, for the voice.
    pub(crate) fn film(&self) -> u64 {
        self.run.film
    }

    /// Nothing is heard. The film goes on by the system's clock.
    pub(crate) fn hear_nothing(&mut self, now: u64) {
        self.go_on(now);
        if self.has_sound() {
            self.sound = Sound::Unheard;
        }
    }

    /// Whether the film stands at its first picture for the sake of its sound.
    fn waits(&self) -> bool {
        matches!(self.sound, Sound::Sought | Sound::Awaited)
    }

    /// If it waited, it did so until now.
    fn go_on(&mut self, now: u64) {
        if self.waits() {
            self.line = self.line.map(|own| Line { seen: now, ..own });
        }
    }

    fn has_sound(&self) -> bool {
        !matches!(self.sound, Sound::Sought | Sound::None)
    }

    fn begin(&mut self, film: Offset, now: u64) -> Line {
        let line = Line { film, seen: now };
        self.line = Some(line);
        if self.has_sound() {
            self.sound = Sound::Awaited;
            self.run = Run { number: self.run.number.saturating_add(1), from: film, ..self.run };
        }
        line
    }

    fn line(&mut self, film: Offset, now: u64) -> Line {
        self.line.unwrap_or_else(|| self.begin(film, now))
    }

    /// When a picture is to be seen that is there now. None as long as the film waits for its sound.
    pub(crate) fn due(&mut self, from: Offset, now: u64) -> Option<u64> {
        let line = self.line(from, now);
        if self.waits() {
            // The one that it begins with is seen meanwhile.
            return (from <= line.film).then_some(now);
        }
        let due = match from.nanos().checked_sub(line.film.nanos()) {
            Some(after) => line.seen.saturating_add(after),
            None => line.seen.saturating_sub(line.film.nanos().saturating_sub(from.nanos())),
        };
        let most = if self.has_sound() { TOO_LATE_WITH_SOUND } else { TOO_LATE };
        Some(if now.saturating_sub(due) <= most { due } else { self.begin(from, now).seen })
    }

    /// The time of the picture to have after one that is seen from `from` to `until`, and how to ask for it: the one beside it, or a later
    /// one if that is past already.
    pub(crate) fn next(&mut self, (from, until): (Offset, Offset), now: u64) -> (Offset, Way) {
        let line = self.line(from, now);
        if self.sound == Sound::Awaited {
            return (until, Way::Step);
        }
        let at = line.at(now);
        if at > until {
            self.behind = Some(now);
        }
        let is_behind = self.behind.is_some_and(|own| now.saturating_sub(own) < BEHIND);
        (until.max(at), if is_behind { Way::Behind(at) } else { Way::Step })
    }

    /// Whether the film is over, whose last picture is there. What is heard is heard to its end.
    pub(crate) fn is_over(&self, length: Offset, now: u64) -> bool {
        self.sound != Sound::Heard || self.line.is_none_or(|own| own.at(now) >= length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn film(ms: u64) -> Offset {
        Offset::from_nanos(ms.saturating_mul(MS))
    }

    fn due(own: &mut Pace, at: u64, now: u64) -> u64 {
        own.due(film(at), now.saturating_mul(MS)).unwrap() / MS
    }

    fn playing() -> Pace {
        let mut own = Pace::default();
        own.end_sound(0);
        own.set_on(true);
        own
    }

    #[test]
    fn a_film_waits_until_it_is_known_whether_it_has_sound() {
        let mut own = Pace::default();
        own.set_on(true);
        // Its first picture is seen at once.
        assert_eq!(due(&mut own, 5000, 70), 70);
        assert_eq!(own.due(film(5040), 200 * MS), None);
        assert_eq!(own.sound(), None);
        let mut silent = own;
        // If it has, that begins with the first picture as well, and not with the next.
        let mut own = Pace::default();
        own.set_on(true);
        due(&mut own, 5000, 70);
        own.find_sound();
        assert_eq!(own.sound().unwrap().from, film(5000));
        assert_eq!(own.due(film(5040), 210 * MS), None);
        heard(&mut own, 5000, 300);
        assert_eq!(due(&mut own, 5040, 310), 340);
        // If not, it goes on from there.
        silent.end_sound(250 * MS);
        assert_eq!(due(&mut silent, 5040, 260), 290);
    }

    #[test]
    fn pictures_are_seen_as_far_apart_as_they_are_in_the_film() {
        let mut own = playing();
        assert_eq!(due(&mut own, 5000, 70), 70);
        assert_eq!(own.next((film(5000), film(5040)), 75 * MS), (film(5040), Way::Step));
        // It is there early, late, and early again.
        assert_eq!(due(&mut own, 5040, 80), 110);
        assert_eq!(due(&mut own, 5080, 170), 150);
        assert_eq!(due(&mut own, 5120, 180), 190);
    }

    #[test]
    fn those_that_are_past_are_left_out() {
        let mut own = playing();
        own.due(film(0), 0);
        assert_eq!(own.next((film(0), film(40)), 95 * MS), (film(95), Way::Behind(film(95))));
    }

    #[test]
    fn a_film_is_behind_for_a_while_after_a_late_picture() {
        let mut own = playing();
        own.due(film(0), 0);
        let next =
            |own: &mut Pace, at: u64, now: u64| own.next((film(at), film(at + 40)), now * MS).1;
        assert_eq!(next(&mut own, 0, 40), Way::Step);
        assert_eq!(next(&mut own, 0, 41), Way::Behind(film(41)));
        // The time is that of the film, though the next picture is only due later.
        assert_eq!(next(&mut own, 2000, 2000), Way::Behind(film(2000)));
        assert_eq!(next(&mut own, 2040, 2041), Way::Step);
        next(&mut own, 2040, 2200);
        own.begin_anew();
        assert_eq!(next(&mut own, 9000, 2210), Way::Step);
    }

    /// Each takes 50 ms to make, and lasts 40.
    #[test]
    fn a_film_that_is_too_slow_goes_on_slowly() {
        let mut own = playing();
        let (mut now, mut from) = (0, film(0));
        for _ in 0..200 {
            let due = own.due(from, now).unwrap();
            assert!(now.saturating_sub(due) <= TOO_LATE, "{now} {due}");
            let next = own.next((from, film(from.nanos() / MS + 40)), now).0.nanos() / MS;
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
        assert_eq!(due(&mut own, 9000, 500), 500);
        own.set_held(true);
        assert!(!own.runs() && own.is_on());
    }

    fn heard(own: &mut Pace, at: u64, seen: u64) {
        let number = own.sound().unwrap().number;
        own.hear(number, Line { film: film(at), seen: seen.saturating_mul(MS) });
    }

    #[test]
    fn a_film_begins_as_its_sound_is_heard() {
        let mut own = playing();
        own.find_sound();
        // Nothing is asked for before there is a picture to begin with, which is seen at once.
        assert_eq!(own.sound(), None);
        assert_eq!(due(&mut own, 5000, 70), 70);
        assert_eq!(own.sound().unwrap().from, film(5000));
        // The next is had, and waits. None is left out for that.
        assert_eq!(own.next((film(5000), film(5040)), 900 * MS), (film(5040), Way::Step));
        assert_eq!(own.due(film(5040), 950 * MS), None);
        heard(&mut own, 5000, 1070);
        assert_eq!(due(&mut own, 5040, 1080), 1110);
        assert_eq!(own.next((film(5040), film(5080)), 1200 * MS).0, film(5130));
    }

    #[test]
    fn a_film_whose_sound_is_not_heard_goes_on() {
        let mut own = playing();
        own.find_sound();
        due(&mut own, 5000, 0);
        own.hear_nothing(3000 * MS);
        assert_eq!(due(&mut own, 5040, 3010), 3040);
        // The server is found again.
        assert!(own.sound().is_some());
        heard(&mut own, 5500, 3600);
        assert_eq!(due(&mut own, 5520, 3610), 3620);
        // And no more is to be had.
        own.end_sound(3700 * MS);
        assert_eq!(own.sound(), None);
        assert_eq!(due(&mut own, 5640, 3710), 3740);
    }

    #[test]
    fn what_is_heard_moves_the_line_only_if_it_is_off() {
        let mut own = playing();
        own.find_sound();
        due(&mut own, 5000, 0);
        heard(&mut own, 5000, 200);
        heard(&mut own, 5043, 240);
        assert_eq!(due(&mut own, 5080, 250), 280);
        heard(&mut own, 5143, 300);
        assert_eq!(due(&mut own, 5160, 310), 317);
        // What is said of a run before is of no use.
        let number = own.sound().unwrap().number;
        own.hear(number - 1, Line { film: film(0), seen: 0 });
        assert_eq!(due(&mut own, 5160, 310), 317);
    }

    #[test]
    fn other_sound_begins_where_the_film_is() {
        let mut own = playing();
        own.find_sound();
        due(&mut own, 0, 1000);
        heard(&mut own, 0, 1500);
        due(&mut own, 40, 1540);
        own.seek_sound();
        // What was heard before is over, and the film waits at its next picture.
        assert_eq!(own.sound(), None);
        assert_eq!(due(&mut own, 80, 1580), 1580);
        assert_eq!(own.due(film(120), 1620 * MS), None);
        own.find_sound();
        assert_eq!(own.sound().map(|own| own.from), Some(film(80)));
    }

    #[test]
    fn sound_begins_anew_only_where_pictures_are_far_too_late() {
        let mut own = playing();
        own.find_sound();
        due(&mut own, 0, 0);
        heard(&mut own, 0, 100);
        let run = own.sound();
        assert_eq!(due(&mut own, 1000, 1500), 1100);
        assert_eq!(own.sound(), run);
        assert_eq!(due(&mut own, 1000, 1601), 1601);
        let next = own.sound().unwrap();
        assert!(next.number > run.unwrap().number && next.from == film(1000));
        assert_eq!(own.due(film(1040), 1610 * MS), None);
    }

    #[test]
    fn the_next_film_goes_on_with_the_sound_that_is_wanted() {
        let mut own = playing();
        own.find_sound();
        due(&mut own, 0, 0);
        heard(&mut own, 0, 100);
        let run = own.sound().unwrap();
        let line = Line { film: film(20), seen: 5_000 * MS };
        let mut next = own.follow(run.number, line).unwrap();
        let wanted = Run { film: run.film + 1, from: film(20), ..run };
        assert_eq!((next.sound(), next.film()), (Some(wanted), run.film + 1));
        // Its pictures go with what is heard, and nobody waits.
        assert_eq!(due(&mut next, 40, 5_001), 5_020);
        // Somebody went elsewhere, or stopped it.
        own.begin_anew();
        due(&mut own, 1_000, 5_000);
        assert!(own.follow(run.number, line).is_none());
        assert!(own.follow(run.number + 1, line).is_some());
        own.set_on(false);
        assert!(own.follow(run.number + 1, line).is_none());
    }

    #[test]
    fn it_is_silent_unless_the_film_plays() {
        let mut own = playing();
        own.find_sound();
        due(&mut own, 0, 0);
        own.set_held(true);
        assert_eq!(own.sound(), None);
        own.set_held(false);
        own.begin_anew();
        assert_eq!(own.sound(), None);
        due(&mut own, 0, 0);
        own.set_on(false);
        assert_eq!(own.sound(), None);
    }

    #[test]
    fn a_film_with_sound_is_heard_to_its_end() {
        let mut own = playing();
        assert!(own.is_over(film(2000), 0));
        own.find_sound();
        due(&mut own, 0, 0);
        heard(&mut own, 0, 100);
        assert!(!own.is_over(film(2000), 2099 * MS));
        assert!(own.is_over(film(2000), 2100 * MS));
        // Without a server there is nothing to wait for.
        own.hear_nothing(0);
        assert!(own.is_over(film(2000), 1900 * MS));
    }
}
