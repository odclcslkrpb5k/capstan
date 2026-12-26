//! What the player wants last. A thread listens for it, so that a wish that comes while another is
//! worked on stops that at once.

use std::io::{self, Read as _};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use capstan_talk::{LENGTH, Wish};

#[derive(Debug, Default)]
struct Slot {
    wish: Option<Wish>,
    end: bool,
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
            let wish = heard.and_then(|()| Wish::read(&message).map_err(io::Error::other)).ok();
            let mut slot = self.open();
            // Set while the slot is held: so `next` cannot take the wish and then be stopped by it.
            self.stop.store(true, Ordering::Release);
            slot.end = wish.is_none();
            slot.wish = wish;
            self.came.notify_one();
            if slot.end {
                return;
            }
        }
    }

    /// Waits for the next wish. None where there will be no more.
    pub(crate) fn next(&self) -> Option<Wish> {
        let slot = self.open();
        let none = |slot: &mut Slot| slot.wish.is_none() && !slot.end;
        let mut slot = self.came.wait_while(slot, none).unwrap_or_else(PoisonError::into_inner);
        self.stop.store(false, Ordering::Release);
        slot.wish.take()
    }

    /// Set as soon as what [`Self::next`] gave last is wanted no more.
    pub(crate) fn stop(&self) -> &AtomicBool {
        &self.stop
    }
}
