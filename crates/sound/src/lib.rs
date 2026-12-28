//! Plays the sound of a film, on a thread of its own, and says which moment of the film is heard when:
//! `docs/plan.md`, section 6.
//!
//! - **What is wanted is a state, not a list of orders:** some place of the film from which it plays, or
//!   silence. A new one replaces the old.
//! - **Each time it begins anew, the server gets a new stream.** So what the server counts begins at 0 with it, and
//!   nothing of an earlier place can be heard or counted.
//! - **Nothing waits for the server for ever:** it has some time for each answer. If it goes away, it is asked
//!   again now and then, and the film goes on in silence.

mod line;
mod server;
mod store;

use std::cell::Cell;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{io, panic, thread};

use capstan_keeper::{Listener, Why};
use capstan_talk::{BLOCK, Rate, Track};
use capstan_time::Offset;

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

/// Another source, of which it is seen from elsewhere whether it is partial, while it is read.
struct Watched<'p, S> {
    own: S,
    is_partial: &'p Cell<bool>,
}

impl<S: Source> Source for Watched<'_, S> {
    fn track(&mut self) -> Result<Track, Why> {
        self.own.track()
    }

    fn block(&mut self, from: u64) -> Result<Vec<f32>, Why> {
        let block = self.own.block(from);
        self.is_partial.set(self.own.is_partial());
        block
    }

    fn is_partial(&self) -> bool {
        self.is_partial.get()
    }
}

/// Sound that is to be heard: from a moment of the film on, for as long as nothing else is wanted.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// Another one for each time that it begins.
    pub number: u64,
    /// Where in the film.
    pub from: Offset,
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
    /// Nothing is heard of the run, for now: there is no server, it went away, or its device does not begin. Said once
    /// in a row, and within some seconds, so that nobody has to wait for sound without an end.
    Unheard,
    /// Some of the sound is stored in a way that nobody has published, and is not heard: once, after it was found.
    Partial,
    /// There is no sound, or no more. This is the last.
    Over(Why),
}

/// What is wanted: a run, or silence, or that it ends.
#[derive(Debug, Default)]
struct Slot {
    run: Option<Run>,
    end: bool,
}

#[derive(Debug, Default)]
struct Want {
    slot: Mutex<Slot>,
    bell: Condvar,
}

impl Want {
    /// Held only to copy what is in it, by either side.
    fn open(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, change: impl FnOnce(&mut Slot)) {
        change(&mut self.open());
        self.bell.notify_all();
    }

    /// Waits until something else is wanted than this, or for some time at the most. Whether it is.
    fn differs(&self, run: Option<Run>, most: Duration) -> bool {
        let slot = self.open();
        let (slot, _) = self
            .bell
            .wait_timeout_while(slot, most, |own| !own.end && own.run == run)
            .unwrap_or_else(PoisonError::into_inner);
        slot.end || slot.run != run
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

/// The sound of one film, until this is dropped.
#[derive(Debug)]
pub struct Voice {
    want: Arc<Want>,
    share: Share,
}

impl Voice {
    /// Starts its thread, on which `open` makes the source and `hear` is called. `find` says where the server's
    /// socket is, each time that one is looked for: [`users_server`].
    ///
    /// # Errors
    /// Where the system gives no thread.
    pub fn start<S: Source>(
        open: impl FnOnce() -> io::Result<S> + Send + 'static,
        find: impl Fn() -> Option<PathBuf> + Send + 'static,
        hear: impl FnMut(News) + Send + 'static,
    ) -> io::Result<Self> {
        let want = Arc::new(Want::default());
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
}

impl Drop for Voice {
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
    want: &Want,
    share: &Share,
    find: &impl Fn() -> Option<PathBuf>,
    hear: &mut impl FnMut(News),
) -> Result<(), Why> {
    let (is_partial, mut is_told) = (Cell::new(false), false);
    let mut source = Watched { own: source, is_partial: &is_partial };
    let track = source.track()?;
    let rate = track.rate;
    hear(News::Found(track));
    let mut server = None;
    while let Some(run) = want.run() {
        let mut course = Course::new(run);
        let mut from = run.from;
        loop {
            // A panic in the client for the server is as good as a server that went away.
            let played = panic::catch_unwind(AssertUnwindSafe(|| {
                let server = match &mut server {
                    Some(own) => own,
                    none => none.insert(Server::connect(&find().ok_or(End::Lost)?)?),
                };
                let mut heard = |own: Option<Line>| {
                    let Some(line) = own else {
                        course.unheard(hear);
                        return None;
                    };
                    if is_partial.get() && !std::mem::replace(&mut is_told, true) {
                        hear(News::Partial);
                    }
                    course.heard(line, hear)
                };
                play(server, share, &mut source, rate, sample(from, rate), &mut heard, &|most| {
                    want.differs(Some(run), most)
                })
            }));
            match played.unwrap_or(Err(End::Lost)) {
                Ok(()) => break,
                Err(End::Over(why)) => return Err(why),
                Err(End::Lost) => {
                    server = None;
                    course.unheard(hear);
                    if want.differs(Some(run), AGAIN) {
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

/// Plays from a sample on, until something else is wanted, which `ends` waits for. `hear` is told what is heard, or
/// that nothing is, and says how much is to be left out, if anything.
fn play(
    server: &Server,
    share: &Share,
    source: &mut impl Source,
    rate: Rate,
    from: u64,
    hear: &mut impl FnMut(Option<Line>) -> Option<Duration>,
    ends: &impl Fn(Duration) -> bool,
) -> Result<(), End> {
    let store = Store::new(share);
    let block = u64::try_from(BLOCK).unwrap_or(u64::MAX);
    let mut next = from;
    let mut fill = |store: &Store| -> Result<(), End> {
        store.put(&source.block(next).map_err(End::Over)?);
        next = next.saturating_add(block);
        Ok(())
    };
    // The server begins once it has so much.
    while store.holds(rate) < server::BUFFER {
        fill(&store)?;
    }
    let stream = server.play(&store, rate)?;
    let mut readings = Readings::default();
    let mut left_out = LeftOut::default();
    // None once something was heard, or it was said that nothing is.
    let mut begun = Some(Instant::now());
    loop {
        let is_short = store.holds(rate) < AHEAD;
        if is_short {
            fill(&store)?;
        }
        if let Some(reading) = stream.reading(rate)?
            && let Some(heard) = left_out.place(reading.heard)
        {
            let heard = offset(from, rate).nanos().saturating_add(heard);
            if let Some(line) = readings.add(Offset::from_nanos(heard), reading.at) {
                begun = None;
                if let Some(behind) = hear(Some(line)) {
                    while store.holds(rate) < behind {
                        fill(&store)?;
                    }
                    left_out = store.leave_out(behind, rate);
                    readings = Readings::default();
                }
            }
        }
        if begun.take_if(|own| own.elapsed() > SLOW).is_some() {
            hear(None);
        }
        let rest = match (is_short, readings.is_enough()) {
            (true, _) => Duration::ZERO,
            (false, false) => AT_FIRST,
            (false, true) => EVERY,
        };
        if ends(rest) {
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
        let run = Run { number: 7, from: Offset::from_nanos(5 * NANOS) };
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
        let run = Run { number: 1, from: Offset::from_nanos(NANOS) };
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
