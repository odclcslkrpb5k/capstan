//! Sound that is decoded and not yet with the server.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use capstan_talk::{CHANNELS, Rate};
use capstan_time::Offset;
use pulseaudio::PlaybackSource;

/// The bytes of a sample, and those of all channels at one moment.
const SAMPLE: usize = 4;
/// See [`SAMPLE`].
const MOMENT: usize = SAMPLE * CHANNELS;

#[derive(Debug, Default)]
struct Held {
    bytes: VecDeque<u8>,
    /// How many went out at the other end.
    given: usize,
    /// Who found nothing here, and is to be told when there is.
    waits: Option<Waker>,
}

/// One end is filled by the thread for sound, the other is emptied by the client's own thread.
#[derive(Debug, Clone, Default)]
pub(crate) struct Store(Arc<Mutex<Held>>);

impl Store {
    /// Held only to copy what goes in or out, by either side.
    fn open(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn put(&self, samples: &[f32]) {
        let mut held = self.open();
        held.bytes.extend(samples.iter().flat_map(|own| own.to_le_bytes()));
        let waits = held.waits.take();
        drop(held);
        if let Some(own) = waits {
            own.wake();
        }
    }

    /// How long it lasts.
    pub(crate) fn holds(&self, rate: Rate) -> Duration {
        Duration::from_nanos(nanos(self.open().bytes.len(), rate))
    }

    /// Leaves out so much of what comes next, or all that there is.
    pub(crate) fn leave_out(&self, long: Duration, rate: Rate) -> LeftOut {
        let long = u64::try_from(long.as_nanos()).unwrap_or(u64::MAX);
        let moments = crate::sample(Offset::from_nanos(long), rate);
        let bytes = usize::try_from(moments).unwrap_or(usize::MAX).saturating_mul(MOMENT);
        let mut held = self.open();
        let bytes = bytes.min(held.bytes.len());
        held.bytes.drain(..bytes);
        LeftOut { after: nanos(held.given, rate), long: nanos(bytes, rate) }
    }
}

/// Sound that the server never got, in nanoseconds of it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LeftOut {
    /// What the server had got by then.
    pub(crate) after: u64,
    pub(crate) long: u64,
}

impl LeftOut {
    /// How far into the sound something is that is heard after so much. None for what the server got before
    /// anything was left out: that is heard first, and tells nothing of the rest.
    pub(crate) fn place(self, heard: u64) -> Option<u64> {
        (heard >= self.after).then(|| heard.saturating_add(self.long))
    }
}

/// How long so many bytes last.
fn nanos(bytes: usize, rate: Rate) -> u64 {
    let moments = bytes.checked_div(MOMENT).unwrap_or(0);
    crate::offset(u64::try_from(moments).unwrap_or(u64::MAX), rate).nanos()
}

impl PlaybackSource for Store {
    /// As much as there is and is wanted, in whole moments. Where nothing is there it waits: to give nothing would
    /// be the end.
    fn poll_read(self: Pin<&mut Self>, context: &mut Context<'_>, to: &mut [u8]) -> Poll<usize> {
        let mut held = self.open();
        let count = to.len().min(held.bytes.len());
        let count = count.saturating_sub(count.checked_rem(MOMENT).unwrap_or(0));
        if count == 0 {
            held.waits = Some(context.waker().clone());
            return Poll::Pending;
        }
        for (to, own) in to.iter_mut().zip(held.bytes.drain(..count)) {
            *to = own;
        }
        held.given = held.given.saturating_add(count);
        Poll::Ready(count)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::Wake;

    use super::*;

    #[derive(Default)]
    struct Woken(AtomicBool);

    impl Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    #[test]
    fn what_goes_in_comes_out_in_whole_moments() {
        let woken = Arc::new(Woken::default());
        let waker = Waker::from(Arc::clone(&woken));
        let mut context = Context::from_waker(&waker);
        let mut own = Store::default();
        let mut take = |own: &mut Store, most| {
            let mut to = vec![0; most];
            match Pin::new(own).poll_read(&mut context, &mut to) {
                Poll::Ready(count) => Some(to.iter().take(count).copied().collect::<Vec<_>>()),
                Poll::Pending => None,
            }
        };
        // Nothing is there: it waits, and is told.
        assert_eq!(take(&mut own, 100), None);
        assert!(!woken.0.load(Ordering::Relaxed));
        let samples = [0.5, -0.5, 0.25, -0.25, 1.0, -1.0_f32];
        own.put(&samples);
        assert!(woken.0.load(Ordering::Relaxed));
        let all: Vec<u8> = samples.iter().flat_map(|own| own.to_le_bytes()).collect();
        let (first, rest) = all.split_at(16);
        assert_eq!(take(&mut own, 23).as_deref(), Some(first));
        assert_eq!(take(&mut own, 100).as_deref(), Some(rest));
        assert_eq!(take(&mut own, 100), None);
    }

    #[test]
    fn it_lasts_as_long_as_its_samples() {
        let own = Store::default();
        own.put(&[0.0; 960]);
        assert_eq!(own.holds(Rate::new(48_000).unwrap()), Duration::from_millis(10));
    }

    #[test]
    fn what_is_left_out_is_told_exactly() {
        let own = Store::default();
        let rate = Rate::new(48_000).unwrap();
        own.put(&[0.0; 960]);
        let mut context = Context::from_waker(Waker::noop());
        let mut to = [1; 48 * MOMENT];
        assert_eq!(Pin::new(&mut own.clone()).poll_read(&mut context, &mut to), Poll::Ready(384));
        let ms = |own| u64::from(own) * 1_000_000_u64;
        let left_out = own.leave_out(Duration::from_millis(3), rate);
        assert_eq!(left_out, LeftOut { after: ms(1_u8), long: ms(3) });
        assert_eq!(own.holds(rate), Duration::from_millis(6));
        assert_eq!(left_out.place(ms(1) - 1), None);
        assert_eq!(left_out.place(ms(2)), Some(ms(5)));
        assert_eq!(LeftOut::default().place(ms(2)), Some(ms(2)));
        // No more than there is.
        assert_eq!(own.leave_out(Duration::from_secs(9), rate).long, ms(6));
    }
}
