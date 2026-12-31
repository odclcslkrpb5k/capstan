//! The player's side of the helper: starts it, looks whether it is locked in, passes on wishes and
//! answers, and replaces a helper that ends, hangs or talks nonsense: `docs/plan.md`, section 3.
//!
//! All of it happens on a thread of its own. The player's main thread only leaves a wish in a slot,
//! which never waits for the helper, the file or a full socket.

mod about;
mod chip;
mod helper;
mod listener;
mod served;
mod speller;

use std::fs::File;
use std::io::{self, Write as _};
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use capstan_talk::{Answer, Buffer, CHIP, CHIP_LATER, Glimpse, Rate, Reason, Size, Wish};
use capstan_time::Offset;
use rustix::fs::MemfdFlags;

pub use about::{about, list};
use chip::Chip;
use helper::{End, Helper};
pub use listener::Listener;
pub use speller::{Seen, Speller, Texts};

/// Helpers in a row that may break with no picture in between. After that it is the film, or the
/// system, and one more helper would not do better.
const MOST_BROKEN: u32 = 4;

/// Helpers that may break over one wish.
const TRIES: u32 = 2;

/// When the driver of the graphics processor is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// As soon as the film is known.
    AtOnce,
    /// Once the helper is too slow without it, and never if it is not.
    Slow,
}

/// What a [`Keeper`] is to run.
#[derive(Debug)]
pub struct Setup {
    /// The helper's program.
    pub program: PathBuf,
    /// The film. Only the helper opens it.
    pub film: PathBuf,
    /// The program that has the driver of the graphics processor, if that is to decode what it can.
    pub chip: Option<(PathBuf, When)>,
    /// The frame buffers, in the order of their numbers.
    pub buffers: [OwnedFd; 4],
    /// How long a helper that has something to do may be silent.
    pub patience: Duration,
}

/// What the player hears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// What the film is: once, before anything else but [`Event::Over`].
    Film {
        /// The size of its pictures.
        size: Size,
        /// Where it ends.
        length: Offset,
        /// If it has no pictures, and what is seen is drawn from its sound, in any shape: how many samples of that there are a second.
        drawn_of: Option<Rate>,
    },
    /// The picture of the last wish is there, in the buffer and the size that were asked for.
    Shown {
        /// The number of the wish.
        number: u64,
        /// Where it is.
        buffer: Buffer,
        /// How large it is.
        size: Size,
        /// When it begins to be shown.
        from: Offset,
        /// When the next one follows.
        until: Offset,
    },
    /// The graphics processor was to decode, and has no part in it from now on. The film goes on without. It may be said twice.
    Alone,
    /// What is drawn has more to show than when the last picture came: once for each, and only where it is drawn.
    More,
    /// The picture of the last wish is the one that it says is shown.
    Same {
        /// The number of the wish.
        number: u64,
    },
    /// There is no picture for the last wish. The next one may do better.
    None {
        /// The number of the wish.
        number: u64,
        /// Why.
        why: Why,
    },
    /// The last small picture that was asked for, or that there is none.
    Glimpse {
        /// Its number.
        number: u64,
        /// Blue, green, red and an unused byte for each pixel, row by row from the top left: as many as
        /// were asked for.
        pixels: Option<Vec<u8>>,
    },
    /// It ends here: nothing more will come.
    Over(Why),
}

/// Why there is no picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The helper says so.
    Said(Reason),
    /// Every helper that tried broke.
    Broke(Broken),
    /// No helper could be started.
    NotStarted,
}

/// How a helper broke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// It ended.
    Ended,
    /// It was silent for too long.
    Hung,
    /// It said what it should not have.
    Nonsense,
    /// It said something without being locked in, or died as it did. Nothing it said was used.
    NotLockedIn,
}

/// The one place for what the player wants. A new wish replaces the one before.
#[derive(Debug, Default)]
struct Slot {
    wish: Option<Wish>,
    glimpse: Option<Glimpse>,
    end: bool,
}

/// Held only to copy what is in it, by either side.
fn open(slot: &Mutex<Slot>) -> MutexGuard<'_, Slot> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A helper that is kept running for one film, until this is dropped.
#[derive(Debug)]
pub struct Keeper {
    slot: Arc<Mutex<Slot>>,
    bell: UnixStream,
    /// It ends after it has killed its last helper.
    thread: Option<JoinHandle<()>>,
}

impl Keeper {
    /// Starts it. `hear` is called on the thread of this keeper.
    ///
    /// # Errors
    /// Where the system gives no thread or socket. That no helper can be started is an [`Event`].
    pub fn start(setup: Setup, hear: impl FnMut(Event) + Send + 'static) -> io::Result<Self> {
        Self::after(None, setup, hear)
    }

    /// The keeper of another film, which may have the same buffers: nothing is started before the helper of this one is killed,
    /// so that no two ever write to them. This one is over, and says nothing that is of use any more.
    ///
    /// # Errors
    /// As with [`Self::start`].
    pub fn follow(
        &mut self,
        setup: Setup,
        hear: impl FnMut(Event) + Send + 'static,
    ) -> io::Result<Self> {
        self.end();
        Self::after(self.thread.take(), setup, hear)
    }

    fn after(
        before: Option<JoinHandle<()>>,
        setup: Setup,
        hear: impl FnMut(Event) + Send + 'static,
    ) -> io::Result<Self> {
        let (bell, heard) = UnixStream::pair()?;
        bell.set_nonblocking(true)?;
        heard.set_nonblocking(true)?;
        let slot = Arc::new(Mutex::new(Slot::default()));
        let glimpses = File::from(rustix::fs::memfd_create("glimpses", MemfdFlags::CLOEXEC)?);
        let own = Keeping {
            setup,
            slot: Arc::clone(&slot),
            bell: heard,
            film: None,
            glimpses,
            no_glimpses: false,
            no_chip: false,
            is_lent: false,
            pictured: None,
            hear,
        };
        let work = move || {
            // If it panicked, its helper was killed all the same.
            drop(before.map(JoinHandle::join));
            own.run();
        };
        let thread = thread::Builder::new().name("keeper".into()).spawn(work)?;
        Ok(Self { slot, bell, thread: Some(thread) })
    }

    /// Wants a picture, instead of any that was wanted before. Its number must be larger than those.
    pub fn want(&self, wish: Wish) {
        open(&self.slot).wish = Some(wish);
        self.ring();
    }

    /// Wants a small picture, instead of any that was wanted before, when there is nothing else to do. Its
    /// number must be larger than those.
    pub fn glimpse(&self, glimpse: Glimpse) {
        open(&self.slot).glimpse = Some(glimpse);
        self.ring();
    }

    fn end(&self) {
        open(&self.slot).end = true;
        self.ring();
    }

    fn ring(&self) {
        // If it is full, it has been rung and not yet heard: that is as good.
        drop((&self.bell).write(&[1]));
    }
}

impl Drop for Keeper {
    /// Does not wait: a helper that reads from a dead disk ends when the disk lets it.
    fn drop(&mut self) {
        self.end();
    }
}

struct Keeping<H> {
    setup: Setup,
    slot: Arc<Mutex<Slot>>,
    bell: UnixStream,
    /// What the first helper said of the film. Every later one must say the same.
    film: Option<Answer>,
    /// Where the helper puts small pictures.
    glimpses: File,
    /// A helper broke over one. They are not worth another: the film matters more.
    no_glimpses: bool,
    /// A helper broke that had the graphics processor. Later ones do without: it may be what the driver does, or does not do.
    no_chip: bool,
    /// The helper that runs has the graphics processor, and has not said that it does without.
    is_lent: bool,
    /// The wish whose picture came last, if the helper has not said since that there is more to show.
    pictured: Option<u64>,
    hear: H,
}

impl<H: FnMut(Event)> Keeping<H> {
    /// Starts a helper, and prepares the program with the driver for it, if it is to have that.
    fn start(&self) -> io::Result<(Helper, Option<Chip>)> {
        let [first, second, third, fourth] = self.setup.buffers.each_ref().map(|own| own.as_fd());
        let shared = [first, second, third, fourth, self.glimpses.as_fd()];
        let film = self.setup.film.as_os_str();
        let program = self.setup.chip.as_ref().filter(|_| !self.no_chip);
        // It goes on without, if there is no memory or socket for it.
        let made = program.and_then(|own| Some((Chip::new(own.0.clone(), own.1).ok()?, own.1)));
        if let Some(((chip, lent), when)) = made {
            let told = match when {
                When::AtOnce => CHIP,
                When::Slow => CHIP_LATER,
            };
            let [talk, work, picture] = lent.each_ref().map(|own| own.as_fd());
            let shared = [first, second, third, fourth, self.glimpses.as_fd(), talk, work, picture];
            let helper = Helper::start(&self.setup.program, &[film, told.as_ref()], &shared)?;
            return Ok((helper, Some(chip)));
        }
        Ok((Helper::start(&self.setup.program, &[film], &shared)?, None))
    }

    /// Whether the helper that runs was lent the graphics processor for when it is too slow.
    fn waits(&self) -> bool {
        self.is_lent && self.setup.chip.as_ref().is_some_and(|own| own.1 == When::Slow)
    }

    fn run(mut self) {
        let mut broken = 0_u32;
        // The wish that helpers broke over, and how many.
        let mut tried: Option<(Wish, u32)> = None;
        loop {
            let again = tried.map(|(wish, _)| wish);
            let Ok((helper, mut chip)) = self.start() else {
                return (self.hear)(Event::Over(Why::NotStarted));
            };
            let (how, over, showed) = match self.serve(&helper, chip.as_mut(), again) {
                End::Asked => return,
                End::Said(reason) => return (self.hear)(Event::Over(Why::Said(reason))),
                End::Broke { how, over, showed } => (how, over, showed),
            };
            // Before anybody hears of it.
            drop(helper);
            // One that was never started had no part in it.
            if chip.as_ref().is_some_and(Chip::is_started) {
                self.no_chip = true;
                (self.hear)(Event::Alone);
            }
            drop(chip);
            broken = if showed { 1 } else { broken.saturating_add(1) };
            if broken >= MOST_BROKEN {
                return (self.hear)(Event::Over(Why::Broke(how)));
            }
            tried = over.and_then(|wish| {
                let times =
                    tried.filter(|own| own.0 == wish).map_or(1, |own| own.1.saturating_add(1));
                if times < TRIES {
                    return Some((wish, times));
                }
                (self.hear)(Event::None { number: wish.number, why: Why::Broke(how) });
                None
            });
        }
    }
}
