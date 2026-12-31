//! Plays the sound of a film, on a thread of its own, and says which moment of the film is heard when:
//! `docs/plan.md`, section 6.
//!
//! - **What is wanted is a state, not a list of orders:** some place of the film from which it plays, or
//!   silence. A new one replaces the old.
//! - **Each time it begins anew, the server gets a new stream.** So what the server counts begins at 0 with it, and
//!   nothing of an earlier place can be heard or counted.
//! - **One film's sound can go on into the next one's.** Where both are of the same kind, it is one stream for the server, and no sample is
//!   missing between them: [`Voice::offer`].
//! - **Nothing waits for the server for ever:** it has some time for each answer. If it goes away, it is asked
//!   again now and then, and the film goes on in silence.

mod deck;
mod line;
mod server;
mod store;

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{fmt, io, panic, thread};

use capstan_keeper::{Listener, Why};
use capstan_talk::{Rate, Track};
use capstan_time::Offset;

use deck::{Deck, Reel};
pub use line::Line;
use line::{Readings, now};
pub use pulseaudio::socket_path_from_env as users_server;
use server::{Lost, Server};
use store::{LeftOut, Share, Store};

/// How much is decoded before it is played. A helper that hangs is replaced after some seconds, and nobody
/// should hear of it. It is 1.5 MB.
const AHEAD: Duration = Duration::from_secs(4);

/// How long it is until the server is asked where it is again. At first more often, as [`Readings`] says.
const EVERY: Duration = Duration::from_millis(50);
/// See [`EVERY`].
const AT_FIRST: Duration = Duration::from_millis(10);

/// How long a device may take to begin. One that nobody hears, in the tests, takes almost two seconds.
const SLOW: Duration = Duration::from_secs(3);

/// Sound that comes to a film which went on without it may be so far behind. Else some of it is left out, or the
/// pictures would have to stop for it. It takes less than this to begin, once a device is awake.
const BEHIND: Duration = Duration::from_millis(400);

/// How long it is until a server that went away is looked for again.
const AGAIN: Duration = Duration::from_secs(2);

/// Where the sound comes from.
pub trait Source {
    /// What it is, and how many samples a second it has.
    ///
    /// # Errors
    /// Why there is no sound.
    fn track(&mut self) -> Result<Track, Why>;

    /// [`BLOCK`] samples from some place on, left and right in turn, each from -1 to 1.
    ///
    /// # Errors
    /// Why there is no more sound.
    fn block(&mut self, from: u64) -> Result<Vec<f32>, Why>;

    /// Whether some of the sound so far could not be decoded and is missing, though all else is as it should be.
    fn is_partial(&self) -> bool;
}

impl Source for Listener {
    fn track(&mut self) -> Result<Track, Why> {
        Self::track(self)
    }

    fn block(&mut self, from: u64) -> Result<Vec<f32>, Why> {
        Self::block(self, from)
    }

    fn is_partial(&self) -> bool {
        Self::is_partial(self)
    }
}

/// Sound that is to be heard: from a moment of the film on, for as long as nothing else is wanted.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// Another one for each time that it begins.
    pub number: u64,
    /// Where in the film.
    pub from: Offset,
    /// Which film: the first that this voice was given is 0, and each that its sound went on into is one more. That a run has
    /// come to the next one makes no other run of it.
    pub film: u64,
}

/// What the player hears of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// The film has this sound: once, before all else but [`News::Over`].
    Found(Track),
    /// A run is heard, and this moment of the film at that time. It comes again and again.
    Heard {
        /// The number of the run.
        number: u64,
        /// What is heard when.
        line: Line,
    },
    /// A run went on into the film that was offered, and from now on what is said is about that. Whoever wants another run by now stays with
    /// the film before.
    Next {
        /// The number of the run.
        number: u64,
        /// The sound of that film.
        track: Track,
        /// What is heard when.
        line: Line,
    },
    /// Nothing is heard of the run, for now: there is no server, it went away, or its device does not begin. Said once
    /// in a row, and within some seconds, so that nobody has to wait for sound without an end.
    Unheard,
    /// Some of the sound is stored in a way that nobody has published, and is not heard: once, after it was found.
    Partial,
    /// There is no sound, or no more. This is the last.
    Over(Why),
}

/// Makes the source of a film, on the thread that reads it.
type Open<S> = Box<dyn FnOnce() -> io::Result<S> + Send>;

/// The film to go on into.
struct Offer<S> {
    /// The number of the film before it, as in [`Run`].
    film: u64,
    /// Where that one ends.
    end: Offset,
    open: Open<S>,
}

/// What is wanted: a run, or silence, or that it ends.
struct Slot<S> {
    run: Option<Run>,
    offer: Option<Offer<S>>,
    /// The film whose sound is with the server already, or on its way there, after that of the one before.
    joined: Option<u64>,
    end: bool,
}

struct Want<S> {
    slot: Mutex<Slot<S>>,
    bell: Condvar,
}

impl<S> Want<S> {
    fn new() -> Self {
        let slot = Slot { run: None, offer: None, joined: None, end: false };
        Self { slot: Mutex::new(slot), bell: Condvar::new() }
    }

    /// Held only to copy what is in it, by either side.
    fn open(&self) -> MutexGuard<'_, Slot<S>> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, change: impl FnOnce(&mut Slot<S>)) {
        change(&mut self.open());
        self.bell.notify_all();
    }

    /// Waits until something else is wanted than this, or for some time at the most. Whether it is.
    fn differs(&self, run: Run, most: Duration) -> bool {
        let is_same =
            |own: &Slot<S>| !own.end && own.run.is_some_and(|own| own.number == run.number);
        let slot = self.open();
        let (slot, _) = self
            .bell
            .wait_timeout_while(slot, most, |own| is_same(own))
            .unwrap_or_else(PoisonError::into_inner);
        !is_same(&slot)
    }

    /// Waits until some sound is wanted. None is that it ends.
    fn run(&self) -> Option<Run> {
        let slot = self.open();
        let slot = self
            .bell
            .wait_while(slot, |own| !own.end && own.run.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        slot.run.filter(|_| !slot.end)
    }
}

/// The sound of one film, and of those that it goes on into, until this is dropped.
pub struct Voice<S = Listener> {
    want: Arc<Want<S>>,
    share: Share,
}

impl<S> fmt::Debug for Voice<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Voice").field("share", &self.share).finish_non_exhaustive()
    }
}

impl<S: Source + 'static> Voice<S> {
    /// Starts its thread, on which `open` makes the source and `hear` is called. `find` says where the server's
    /// socket is, each time that one is looked for: [`users_server`].
    ///
    /// # Errors
    /// Where the system gives no thread.
    pub fn start(
        open: impl FnOnce() -> io::Result<S> + Send + 'static,
        find: impl Fn() -> Option<PathBuf> + Send + 'static,
        hear: impl FnMut(News) + Send + 'static,
    ) -> io::Result<Self> {
        let want = Arc::new(Want::new());
        let own = Arc::clone(&want);
        let share = Share::default();
        let loud = share.clone();
        thread::Builder::new().name("sound".into()).spawn(move || {
            let mut hear = hear;
            match open() {
                Ok(source) => {
                    if let Err(why) = work(source, &own, &loud, &find, &mut hear) {
                        hear(News::Over(why));
                    }
                }
                Err(_) => hear(News::Over(Why::NotStarted)),
            }
        })?;
        Ok(Self { want, share })
    }

    /// What each sample is multiplied by from now on: 1 for as loud as the film is. It is heard once what the server has in
    /// hand is over, less than half a second later.
    pub fn set_share(&self, share: f32) {
        self.share.set(share);
    }

    /// Plays from some place on, instead of whatever is heard now, or is silent. The same run again changes
    /// nothing.
    pub fn want(&self, run: Option<Run>) {
        self.want.set(|own| own.run = run);
    }

    /// Goes on into another film once this one, whose number is that of its runs, has come to its end: [`News::Next`]. It does so if there is
    /// nothing to see in either and both have as many samples a second, and if this comes before the end is with the server. `open` is called
    /// shortly before it is needed.
    pub fn offer(
        &self,
        film: u64,
        end: Offset,
        open: impl FnOnce() -> io::Result<S> + Send + 'static,
    ) {
        self.want.set(|own| own.offer = Some(Offer { film, end, open: Box::new(open) }));
    }

    /// Whether the run that is wanted goes on into the next film for certain, so that [`News::Next`] will come.
    #[must_use]
    pub fn goes_on(&self) -> bool {
        let slot = self.want.open();
        slot.joined.zip(slot.run).is_some_and(|(next, own)| own.film < next)
    }
}

impl<S> Drop for Voice<S> {
    /// Does not wait.
    fn drop(&mut self) {
        self.want.set(|own| own.end = true);
    }
}

/// What a run has come to: where the film is, and what was said of it.
struct Course {
    run: Run,
    /// What is heard, or where the film is by the clock as long as it goes on without its sound.
    line: Line,
    /// The film began: its sound was heard, or it was said that nothing is.
    is_begun: bool,
    is_unheard: bool,
    has_skipped: bool,
}

impl Course {
    fn new(run: Run) -> Self {
        let line = Line { film: run.from, seen: now() };
        Self { run, line, is_begun: false, is_unheard: false, has_skipped: false }
    }

    /// The film does not wait any longer.
    fn unheard(&mut self, hear: &mut impl FnMut(News)) {
        if !self.is_begun {
            self.line.seen = now();
        }
        self.is_begun = true;
        if !self.is_unheard {
            (self.is_unheard, self.has_skipped) = (true, false);
            hear(News::Unheard);
        }
    }

    /// It is the next film from now on.
    fn next(&mut self, track: Track, line: Line, hear: &mut impl FnMut(News)) {
        self.line = line;
        hear(News::Next { number: self.run.number, track, line });
    }

    /// Tells what is heard, unless that is far behind the film. Then it is how much of the sound to leave out.
    fn heard(&mut self, line: Line, hear: &mut impl FnMut(News)) -> Option<Duration> {
        let behind = self.line.at(line.seen).nanos().saturating_sub(line.film.nanos());
        let behind = Duration::from_nanos(behind);
        // Once: whatever is wrong after that is not made better by it.
        if self.is_unheard && !self.has_skipped && behind > BEHIND {
            self.has_skipped = true;
            return Some(behind);
        }
        (self.line, self.is_begun, self.is_unheard) = (line, true, false);
        hear(News::Heard { number: self.run.number, line });
        None
    }
}

/// Until it is to end. An error is that there is no more sound.
fn work<S: Source>(
    source: S,
    want: &Want<S>,
    share: &Share,
    find: &impl Fn() -> Option<PathBuf>,
    hear: &mut impl FnMut(News),
) -> Result<(), Why> {
    let mut deck = Deck::new(source)?;
    let mut is_told = false;
    hear(News::Found(deck.track()));
    let mut server = None;
    while let Some(run) = want.run() {
        let mut course = Course::new(run);
        let mut from = run.from;
        deck.turn_to(run.film);
        loop {
            // A panic in the client for the server is as good as a server that went away.
            let played = panic::catch_unwind(AssertUnwindSafe(|| {
                let server = match &mut server {
                    Some(own) => own,
                    none => none.insert(Server::connect(&find().ok_or(End::Lost)?)?),
                };
                let mut heard = |own: Heard| match own {
                    Heard::Nothing => {
                        course.unheard(hear);
                        None
                    }
                    Heard::Next(track, line) => {
                        is_told = false;
                        course.next(track, line, hear);
                        None
                    }
                    Heard::Line(line, is_partial) => {
                        if is_partial && !std::mem::replace(&mut is_told, true) {
                            hear(News::Partial);
                        }
                        course.heard(line, hear)
                    }
                };
                play(server, share, &mut deck, want, (run, from), &mut heard)
            }));
            want.set(|own| own.joined = None);
            match played.unwrap_or(Err(End::Lost)) {
                Ok(()) => break,
                Err(End::Over(why)) => return Err(why),
                Err(End::Lost) => {
                    server = None;
                    course.unheard(hear);
                    if want.differs(run, AGAIN) {
                        break;
                    }
                    from = course.line.at(now());
                }
            }
        }
    }
    Ok(())
}

/// Why it does not play on, though that is wanted.
enum End {
    /// The server went away.
    Lost,
    /// There is no more sound.
    Over(Why),
}

impl From<Lost> for End {
    fn from(_: Lost) -> Self {
        Self::Lost
    }
}

/// What [`play`] tells.
enum Heard {
    Nothing,
    /// And whether some of that film's sound is missing so far.
    Line(Line, bool),
    /// The next film is heard.
    Next(Track, Line),
}

/// Plays a run from some place on, until another is wanted. `hear` is told what is heard, or
/// that nothing is, and says how much is to be left out, if anything.
fn play<S: Source>(
    server: &Server,
    share: &Share,
    deck: &mut Deck<S>,
    want: &Want<S>,
    (run, from): (Run, Offset),
    hear: &mut impl FnMut(Heard) -> Option<Duration>,
) -> Result<(), End> {
    let (store, rate) = (Store::new(share), deck.track().rate);
    let mut reel = Reel::new(deck, want, &store, sample(from, rate));
    // The server begins once it has so much.
    while store.holds(rate) < server::BUFFER {
        reel.fill()?;
    }
    let stream = server.play(&store, rate)?;
    let mut readings = Readings::default();
    let mut left_out = LeftOut::default();
    // None once something was heard, or it was said that nothing is.
    let mut begun = Some(Instant::now());
    // The films that are over since, in nanoseconds: the server knows of no films.
    let (from, mut over) = (offset(sample(from, rate), rate).nanos(), 0);
    loop {
        let is_short = store.holds(rate) < AHEAD;
        if is_short {
            reel.fill()?;
        }
        if let Some(reading) = stream.reading(rate)?
            && let Some(heard) = left_out.place(reading.heard)
        {
            let heard = Offset::from_nanos(from.saturating_add(heard));
            if let Some(line) = readings.add(heard, reading.at) {
                begun = None;
                let since = |over| {
                    let film = line.film.nanos().checked_sub(over)?;
                    Some(Line { film: Offset::from_nanos(film), ..line })
                };
                if let Some(end) = reel.joint().map(|own| offset(own, rate).nanos())
                    && let Some(line) = since(end.saturating_add(over))
                {
                    over = end.saturating_add(over);
                    hear(Heard::Next(reel.turn(), line));
                }
                // One that was just turned may seem to be a little before its beginning.
                let line = since(over).unwrap_or(Line { film: Offset::default(), ..line });
                if let Some(behind) = hear(Heard::Line(line, reel.is_partial())) {
                    while store.holds(rate) < behind {
                        reel.fill()?;
                    }
                    left_out = store.leave_out(behind, rate);
                    readings = Readings::default();
                }
            }
        }
        if begun.take_if(|own| own.elapsed() > SLOW).is_some() {
            hear(Heard::Nothing);
        }
        let rest = match (is_short, readings.is_enough()) {
            (true, _) => Duration::ZERO,
            (false, false) => AT_FIRST,
            (false, true) => EVERY,
        };
        if want.differs(run, rest) {
            stream.end()?;
            return Ok(());
        }
    }
}

/// The sample that is heard at a moment of the film.
fn sample(at: Offset, rate: Rate) -> u64 {
    scaled(at.nanos(), rate.get().into(), NANOS)
}

/// And back.
fn offset(sample: u64, rate: Rate) -> Offset {
    Offset::from_nanos(scaled(sample, NANOS, rate.get().into()))
}

/// The first sample after all that is heard before some moment.
fn sample_after(at: Offset, rate: Rate) -> u64 {
    let own = sample(at, rate);
    own.saturating_add(u64::from(offset(own, rate) < at))
}

/// Nanoseconds in a second.
const NANOS: u64 = 1_000_000_000;

fn scaled(own: u64, by: u64, over: u64) -> u64 {
    let all = u128::from(own).saturating_mul(by.into());
    all.checked_div(over.into()).and_then(|own| u64::try_from(own).ok()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(film: u64, seen: u64) -> Line {
        Line { film: Offset::from_nanos(film), seen }
    }

    #[test]
    fn sound_that_was_missed_is_left_out_once() {
        let run = Run { number: 7, from: Offset::from_nanos(5 * NANOS), film: 0 };
        let mut course = Course::new(run);
        let mut news = Vec::new();
        let mut hear = |own| news.push(own);
        // However late the first sound is, the film waited for it.
        let begun = course.line.seen;
        assert_eq!(course.heard(at(5 * NANOS, begun + 2 * NANOS), &mut hear), None);
        course.unheard(&mut hear);
        course.unheard(&mut hear);
        // Two seconds behind, and once more, as a device may always take so long.
        let late = at(8 * NANOS, begun + 7 * NANOS);
        assert_eq!(course.heard(late, &mut hear), Some(Duration::from_secs(2)));
        assert_eq!(course.line.at(late.seen), Offset::from_nanos(10 * NANOS));
        assert_eq!(course.heard(late, &mut hear), None);
        let heard = |line| News::Heard { number: 7, line };
        let first = heard(at(5 * NANOS, begun + 2 * NANOS));
        assert_eq!(news, [first, News::Unheard, heard(late)]);
    }

    #[test]
    fn a_film_without_sound_begins_as_that_is_said() {
        let run = Run { number: 1, from: Offset::from_nanos(NANOS), film: 0 };
        let mut course = Course::new(run);
        course.line.seen -= 3 * NANOS;
        let before = now();
        course.unheard(&mut |_| {});
        assert!(course.line.at(before) <= run.from && course.line.at(now()) >= run.from);
        // And only once.
        let line = course.line;
        course.unheard(&mut |_| {});
        assert_eq!(course.line, line);
    }
}
