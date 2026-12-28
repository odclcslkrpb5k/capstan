//! One helper, from its start until it is asked to end or breaks.

use std::ffi::OsStr;
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use capstan_confine::{ENVIRONMENT, is_locked_in};
use capstan_talk::{Answer, Glimpse, LENGTH, Message, Reason, Wish, hand_over};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use crate::When;
use crate::chip::Chip;
use crate::{Broken, Event, Keeping, open};

/// Bytes of a pixel.
const PIXEL: u64 = 4;

/// Why a helper is no longer served.
pub(crate) enum End {
    /// The player wants no more.
    Asked,
    /// It says that there is nothing in this film for anybody.
    Said(Reason),
    /// It broke.
    Broke {
        /// How.
        how: Broken,
        /// The wish it was at.
        over: Option<Wish>,
        /// Whether it had answered one before.
        showed: bool,
    },
}

/// A running helper. Dropping it kills it.
#[derive(Debug)]
pub(crate) struct Helper {
    child: Option<Child>,
    talk: UnixStream,
}

impl Helper {
    /// Starts one with what it is told, and gives it the memory that it shares with the player.
    pub(crate) fn start(
        program: &Path,
        told: &[&OsStr],
        shared: &[BorrowedFd<'_>],
    ) -> io::Result<Self> {
        let (talk, theirs) = UnixStream::pair()?;
        let child = Command::new(program)
            .args(told)
            .env_clear()
            .env(ENVIRONMENT.0, ENVIRONMENT.1)
            .stdin(Stdio::from(OwnedFd::from(theirs)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        // From here on it is killed if anything fails.
        let own = Self { child: Some(child), talk };
        // It fails where the helper has ended already. That is found, and counted, as it is listened to.
        drop(hand_over(&own.talk, shared));
        own.talk.set_nonblocking(true)?;
        Ok(own)
    }

    pub(crate) fn is_locked_in(&self) -> bool {
        self.child.as_ref().is_some_and(|child| is_locked_in(child.id()).unwrap_or(false))
    }

    /// Whether a message was sent. It was not where the helper has not read what was sent before.
    pub(crate) fn send(&self, message: &Message) -> Result<bool, Broken> {
        match (&self.talk).write(message) {
            Ok(LENGTH) => Ok(true),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(false),
            // The system takes so short a message whole or not at all.
            Ok(_) | Err(_) => Err(Broken::Ended),
        }
    }

    /// Reads what has come, a message at most. `part` holds what there is of one that is not whole.
    pub(crate) fn receive(&self, part: &mut Vec<u8>) -> Result<Option<Message>, Broken> {
        let mut bytes = [0; LENGTH];
        let wanted = LENGTH.saturating_sub(part.len());
        let room = bytes.get_mut(..wanted).ok_or(Broken::Nonsense)?;
        let count = match (&self.talk).read(room) {
            Ok(0) => return Err(Broken::Ended),
            Ok(count) => count,
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                return Ok(None);
            }
            Err(_) => return Err(Broken::Ended),
        };
        part.extend(bytes.iter().take(count));
        let whole = Message::try_from(part.as_slice()).ok();
        if whole.is_some() {
            part.clear();
        }
        Ok(whole)
    }

    /// Waits for a whole message.
    pub(crate) fn hear(&self, patience: Duration) -> Result<Message, Broken> {
        let begun = Instant::now();
        let mut part = Vec::new();
        loop {
            if let Some(message) = self.receive(&mut part)? {
                return Ok(message);
            }
            let left = patience.saturating_sub(begun.elapsed());
            if left.is_zero() {
                return Err(Broken::Hung);
            }
            self.wait(left)?;
        }
    }

    /// Until something of it can be read, or the time is over.
    pub(crate) fn wait(&self, most: Duration) -> Result<(), Broken> {
        wait(&mut [PollFd::new(&self.talk, PollFlags::IN)], Some(most))
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else { return };
        // It may have ended already.
        drop(child.kill());
        // One that waits for a dead disk ends only when the disk lets it, so nobody here waits. With
        // no thread to be had, it stays in the list of processes until the player ends.
        drop(thread::Builder::new().spawn(move || child.wait()));
    }
}

/// What a helper has been told and has said so far.
struct Course {
    /// The wish it is at, or would be if it read it.
    wish: Option<Wish>,
    /// That it still has to be sent.
    unsent: bool,
    /// The small picture it is to make when it has the time, and that this still has to be sent.
    glimpse: Option<(Glimpse, bool)>,
    /// Since when it is silent with something to do.
    since: Instant,
    /// Part of a message.
    part: Vec<u8>,
    film: bool,
    showed: bool,
    /// Which driver may be started by now: one for a film that is too slow only once the helper said so.
    due: When,
}

impl<H: FnMut(Event)> Keeping<H> {
    /// Passes on wishes and answers. A wish that is given is one that another helper broke over.
    pub(crate) fn serve(
        &mut self,
        helper: &Helper,
        mut chip: Option<&mut Chip>,
        again: Option<Wish>,
    ) -> End {
        self.is_lent = chip.is_some();
        self.pictured = None;
        let mut course = Course {
            wish: again,
            unsent: again.is_some(),
            glimpse: None,
            since: Instant::now(),
            part: Vec::new(),
            film: false,
            showed: false,
            due: When::AtOnce,
        };
        let how = loop {
            match self.step(helper, &mut course) {
                Ok(None) => {
                    // Not before the film is known, so that this waits for nothing of it.
                    let is_due =
                        |own: &Chip| course.film && (course.due == When::Slow || !own.waits());
                    if let Some(own) = chip.take_if(|own| is_due(own)) {
                        own.start();
                    }
                }
                Ok(Some(end)) => return end,
                Err(how) => break how,
            }
        };
        if let Some((glimpse, unsent)) = course.glimpse {
            self.no_glimpses |= !unsent;
            (self.hear)(Event::Glimpse { number: glimpse.number(), pixels: None });
        }
        End::Broke { how, over: course.wish, showed: course.showed }
    }

    fn step(&mut self, helper: &Helper, course: &mut Course) -> Result<Option<End>, Broken> {
        let mut slot = open(&self.slot);
        let (new, glimpse, end) = (slot.wish.take(), slot.glimpse.take(), slot.end);
        drop(slot);
        if end {
            return Ok(Some(End::Asked));
        }
        if new.is_some() {
            if course.film && course.wish.is_none() {
                course.since = Instant::now();
            }
            (course.wish, course.unsent) = (new, true);
        }
        if let (true, true, Some(wish)) = (course.film, course.unsent, course.wish) {
            course.unsent = !helper.send(&wish.write())?;
        }
        if let Some(own) = glimpse {
            if self.no_glimpses {
                (self.hear)(Event::Glimpse { number: own.number(), pixels: None });
            } else {
                course.glimpse = Some((own, true));
            }
        }
        // A wish goes first.
        if let (true, false, Some((own, unsent @ true))) =
            (course.film, course.unsent, &mut course.glimpse)
        {
            *unsent = !helper.send(&own.write())?;
        }
        let busy = !course.film || course.wish.is_some();
        let left = self.setup.patience.saturating_sub(course.since.elapsed());
        if busy && left.is_zero() {
            return Err(Broken::Hung);
        }
        let unsent = course.unsent || course.glimpse.is_some_and(|own| own.1);
        self.wait(helper, course.film && unsent, busy.then_some(left))?;
        self.listen(helper, course)
    }

    /// Until something can be read, or sent if that is wanted, or the time is over.
    fn wait(&self, helper: &Helper, send: bool, most: Option<Duration>) -> Result<(), Broken> {
        let talk = if send { PollFlags::IN | PollFlags::OUT } else { PollFlags::IN };
        let mut on = [PollFd::new(&helper.talk, talk), PollFd::new(&self.bell, PollFlags::IN)];
        wait(&mut on, most)?;
        // However often it was rung.
        drop((&self.bell).read(&mut [0; 64]));
        Ok(())
    }

    /// Reads what has come, a message at most.
    fn listen(&mut self, helper: &Helper, course: &mut Course) -> Result<Option<End>, Broken> {
        let Some(message) = helper.receive(&mut course.part)? else { return Ok(None) };
        let answer = Answer::read(&message).map_err(|_malformed| Broken::Nonsense)?;
        self.judge(helper, course, answer)
    }

    /// Believes an answer only as far as it fits what was asked.
    fn judge(
        &mut self,
        helper: &Helper,
        course: &mut Course,
        answer: Answer,
    ) -> Result<Option<End>, Broken> {
        if !course.film {
            return self.first(helper, course, answer);
        }
        let number = match answer {
            Answer::Shown { number, .. }
            | Answer::Same { number }
            | Answer::Failed { number, .. }
            | Answer::Busy { number, .. } => number,
            Answer::Glimpse { number, is_there } => {
                return self.glimpsed(course, number, is_there);
            }
            // Only one that has something can lose it, and once. What the film is it says once as well.
            Answer::Alone if std::mem::take(&mut self.is_lent) => {
                (self.hear)(Event::Alone);
                return Ok(None);
            }
            // Once, and only where there is something to be had by it.
            Answer::Slow if self.waits() && course.due == When::AtOnce => {
                course.due = When::Slow;
                return Ok(None);
            }
            Answer::More if matches!(self.film, Some(Answer::Film { drawn_of: Some(_), .. })) => {
                // However often it says so, the player hears it once for each picture.
                if self.pictured.take().is_some() {
                    (self.hear)(Event::More);
                }
                return Ok(None);
            }
            Answer::Film { .. } | Answer::Alone | Answer::Slow | Answer::More => {
                return Err(Broken::Nonsense);
            }
        };
        let Some(wish) = course.wish.filter(|_| !course.unsent) else {
            // Late, for a wish that was replaced or has its answer, and of no use to anybody.
            return Ok(None);
        };
        if number > wish.number {
            return Err(Broken::Nonsense);
        }
        if number < wish.number {
            return Ok(None);
        }
        course.since = Instant::now();
        let event = match answer {
            Answer::Film { .. }
            | Answer::Busy { .. }
            | Answer::Glimpse { .. }
            | Answer::Alone
            | Answer::Slow
            | Answer::More => return Ok(None),
            // The same as what, if nothing is shown?
            Answer::Same { .. } if wish.shown.is_none() => return Err(Broken::Nonsense),
            Answer::Same { .. } => Event::Same { number },
            Answer::Failed { reason, .. } => Event::None { number, why: crate::Why::Said(reason) },
            Answer::Shown { buffer, size, from, until, .. } => {
                if (buffer, size) != (wish.buffer, wish.size) {
                    return Err(Broken::Nonsense);
                }
                self.pictured = Some(number);
                Event::Shown { number, buffer, size, from, until }
            }
        };
        (course.wish, course.showed) = (None, true);
        (self.hear)(event);
        Ok(None)
    }

    /// Takes a small picture out of its buffer, if it is the one that was asked for last.
    fn glimpsed(
        &mut self,
        course: &mut Course,
        number: u64,
        is_there: bool,
    ) -> Result<Option<End>, Broken> {
        let Some(own) = course.glimpse.filter(|own| !own.1).map(|own| own.0) else {
            return Ok(None);
        };
        if number > own.number() {
            return Err(Broken::Nonsense);
        }
        if number < own.number() {
            return Ok(None);
        }
        course.glimpse = None;
        let size = u64::from(own.size().width()).saturating_mul(own.size().height().into());
        // As it was asked for, so that nothing the helper says makes it larger.
        let mut pixels = vec![0; usize::try_from(size.saturating_mul(PIXEL)).unwrap_or(0)];
        let is_whole = is_there && self.glimpses.read_exact_at(&mut pixels, 0).is_ok();
        (self.hear)(Event::Glimpse { number, pixels: is_whole.then_some(pixels) });
        Ok(None)
    }

    /// The first answer, which says what the film is, or that it is none.
    fn first(
        &mut self,
        helper: &Helper,
        course: &mut Course,
        answer: Answer,
    ) -> Result<Option<End>, Broken> {
        if !helper.is_locked_in() {
            return Err(Broken::NotLockedIn);
        }
        let (size, length, drawn_of) = match answer {
            Answer::Film { size, length, drawn_of } => (size, length, drawn_of),
            Answer::Failed { number: 0, reason } => return Ok(Some(End::Said(reason))),
            Answer::Failed { .. }
            | Answer::Shown { .. }
            | Answer::Same { .. }
            | Answer::Glimpse { .. }
            | Answer::Alone
            | Answer::Slow
            | Answer::More
            | Answer::Busy { .. } => {
                return Err(Broken::Nonsense);
            }
        };
        match self.film {
            None => {
                self.film = Some(answer);
                (self.hear)(Event::Film { size, length, drawn_of });
            }
            Some(before) if before == answer => {}
            Some(_) => return Err(Broken::Nonsense),
        }
        (course.film, course.since) = (true, Instant::now());
        Ok(None)
    }
}

/// Until one of these is ready, or the time is over.
fn wait(on: &mut [PollFd<'_>], most: Option<Duration>) -> Result<(), Broken> {
    let most = most.and_then(|own| Timespec::try_from(own).ok());
    match poll(on, most.as_ref()) {
        Ok(_) | Err(rustix::io::Errno::INTR) => Ok(()),
        // Out of memory, at worst. The next helper may do better.
        Err(_) => Err(Broken::Ended),
    }
}
