//! What is the same for each helper that is asked one question at a time, by a thread that may wait: it is started, looked at, replaced when it
//! breaks, and given up when that is of no use.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::marker::PhantomData;
use std::os::fd::AsFd as _;
use std::os::unix::fs::FileExt as _;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use capstan_talk::{Malformed, Message, Reason};
use rustix::fs::MemfdFlags;

use crate::helper::Helper;
use crate::{Broken, MOST_BROKEN, TRIES, Why};

/// What a helper is for.
pub(crate) trait Duty {
    /// The word by which it is told so.
    const WORD: &'static str;
    /// What it says of what it has, first of all.
    type Its: Copy + PartialEq;

    /// That, or why it has none.
    fn its(message: &Message) -> Result<Result<Self::Its, Reason>, Malformed>;
}

/// One film, or what belongs to it, as such helpers read it. It stays on the thread that made it, as a helper dies with the thread that
/// started it.
#[derive(Debug)]
pub(crate) struct Served<D: Duty> {
    program: PathBuf,
    film: PathBuf,
    /// How long a helper may be silent.
    patience: Duration,
    /// Where the helper puts what it was asked for.
    shared: File,
    helper: Option<Helper>,
    /// Which of the film's tracks is wanted, if not the one that is meant for all.
    wanted: Option<u8>,
    /// What the first helper said. Every later one must say the same.
    its: Option<D::Its>,
    number: u64,
    /// Helpers in a row that broke with no answer in between.
    broken: u32,
    here: PhantomData<Rc<()>>,
}

impl<D: Duty> Served<D> {
    /// Starts nothing yet.
    ///
    /// # Errors
    /// Where the system gives no memory to share.
    pub(crate) fn new(
        program: PathBuf,
        film: PathBuf,
        wanted: Option<u8>,
        patience: Duration,
    ) -> io::Result<Self> {
        Ok(Self {
            program,
            film,
            patience,
            shared: File::from(rustix::fs::memfd_create(D::WORD, MemfdFlags::CLOEXEC)?),
            helper: None,
            wanted,
            its: None,
            number: 0,
            broken: 0,
            here: PhantomData,
        })
    }

    /// What there is.
    ///
    /// # Errors
    /// Why there is nothing, for good.
    pub(crate) fn its(&mut self) -> Result<D::Its, Why> {
        loop {
            match self.started() {
                Ok(own) => return Ok(own),
                Err(Lost::Over(why)) => return Err(why),
                Err(Lost::Helper(how)) => self.lose(how)?,
            }
        }
    }

    /// Reads so much of what the helper put there, beside what it said.
    pub(crate) fn shared(&self, length: usize) -> io::Result<Vec<u8>> {
        let mut own = vec![0; length];
        self.shared.read_exact_at(&mut own, 0)?;
        Ok(own)
    }

    /// Asks something, and has the answer read. Both get the question's number. None where helpers break over it.
    ///
    /// # Errors
    /// Why there will be no more answers.
    pub(crate) fn ask<T>(
        &mut self,
        question: impl Fn(u64) -> Message,
        read: impl Fn(u64, &Message, &File) -> Result<T, Broken>,
    ) -> Result<Option<T>, Why> {
        for _ in 0..TRIES {
            match self.started().and_then(|_| Ok(self.ask_once(&question, &read)?)) {
                Ok(own) => {
                    self.broken = 0;
                    return Ok(Some(own));
                }
                Err(Lost::Over(why)) => return Err(why),
                Err(Lost::Helper(how)) => self.lose(how)?,
            }
        }
        Ok(None)
    }

    /// The one that is there is done with. An error if that were too many.
    fn lose(&mut self, how: Broken) -> Result<(), Why> {
        self.helper = None;
        self.broken = self.broken.saturating_add(1);
        if self.broken < MOST_BROKEN { Ok(()) } else { Err(Why::Broke(how)) }
    }

    /// There is a helper after this, that said what it has.
    fn started(&mut self) -> Result<D::Its, Lost> {
        if let (Some(_), Some(its)) = (&self.helper, self.its) {
            return Ok(its);
        }
        let wanted = self.wanted.map(|own| OsString::from(own.to_string()));
        let mut told = vec![self.film.as_os_str(), OsStr::new(D::WORD)];
        told.extend(wanted.as_deref());
        let helper = Helper::start(&self.program, &told, &[self.shared.as_fd()])
            .map_err(|_error| Lost::Over(Why::NotStarted))?;
        let told = helper.hear(self.patience)?;
        if !helper.is_locked_in() {
            return Err(Lost::Helper(Broken::NotLockedIn));
        }
        let its = match D::its(&told).map_err(|_malformed| Broken::Nonsense)? {
            Ok(own) => own,
            Err(reason) if self.its.is_none() => return Err(Lost::Over(Why::Said(reason))),
            Err(_) => return Err(Broken::Nonsense.into()),
        };
        if self.its.is_some_and(|own| own != its) {
            return Err(Broken::Nonsense.into());
        }
        (self.helper, self.its) = (Some(helper), Some(its));
        Ok(its)
    }

    fn ask_once<T>(
        &mut self,
        question: impl Fn(u64) -> Message,
        read: impl Fn(u64, &Message, &File) -> Result<T, Broken>,
    ) -> Result<T, Broken> {
        let helper = self.helper.as_ref().ok_or(Broken::Ended)?;
        self.number = self.number.saturating_add(1);
        // One question at a time always has room.
        if !helper.send(&question(self.number))? {
            return Err(Broken::Hung);
        }
        // A second answer to the last question would be taken here, and has another number.
        read(self.number, &helper.hear(self.patience)?, &self.shared)
    }
}

/// Why there is no answer.
enum Lost {
    /// This helper broke.
    Helper(Broken),
    /// There will be none.
    Over(Why),
}

impl From<Broken> for Lost {
    fn from(how: Broken) -> Self {
        Self::Helper(how)
    }
}
