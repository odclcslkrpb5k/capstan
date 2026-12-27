//! Sound that is decoded and not yet with the server.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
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

/// Samples of a channel in which the sound goes from silence to all of it, or back: 10 ms at 48,000 a second. At once it would
/// click.
const RAMP: f32 = 480.0;

/// What each sample is to be multiplied by, for whoever sets it and whoever does it.
#[derive(Debug, Clone)]
pub(crate) struct Share(Arc<AtomicU32>);

impl Default for Share {
    fn default() -> Self {
        Self(Arc::new(AtomicU32::new(1.0_f32.to_bits())))
    }
}

impl Share {
    pub(crate) fn set(&self, own: f32) {
        self.0.store(own.to_bits(), Ordering::Relaxed);
    }

    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// Moments for which the limiter sets its course, and as many that it looks ahead: 5 ms at 48,000 a second. A change over so
/// long is not heard as a click.
const SPAN: usize = 256;
/// See [`SPAN`].
const SPAN_LONG: f32 = 256.0;

/// By how much the limiter lets go in each span: from nothing to all in half a second. Faster, and the sound would be
/// heard to pump.
const RISE: f32 = 0.01;

/// Makes softer what would be louder than a sample can be, and that before it comes. To cut it off would crackle.
#[derive(Debug, Default)]
struct Limit {
    /// What the last samples were multiplied by. None before the first.
    now: Option<f32>,
    /// What is added to it for each moment of this span.
    step: f32,
    /// So many moments of the span are left.
    left: usize,
}

impl Limit {
    /// For the first of these moments, which are to be so many times as loud.
    fn next(&mut self, ahead: &VecDeque<[f32; CHANNELS]>, loud: f32) -> f32 {
        let mut now = self.now.unwrap_or(1.0);
        if self.left == 0 {
            // The next span too: by its first moment it has to be soft enough for that.
            let seen = ahead.iter().take(2 * SPAN);
            // What is not there yet may be as loud as a sample can be.
            let least = if seen.len() < 2 * SPAN { 1.0 } else { 0.0 };
            let peak = seen.flatten().fold(least, |most: f32, own| most.max(own.abs()));
            let most = (peak * loud).max(1.0).recip();
            now = self.now.unwrap_or(most);
            self.step = (most.min(now + RISE) - now) / SPAN_LONG;
            self.left = SPAN;
        }
        self.left = self.left.saturating_sub(1);
        now += self.step;
        self.now = Some(now);
        now
    }
}

#[derive(Debug, Default)]
struct Held {
    moments: VecDeque<[f32; CHANNELS]>,
    /// How many went out at the other end.
    given: usize,
    limit: Limit,
    /// What the last samples were multiplied by. None before the first.
    share: Option<f32>,
    /// Who found nothing here, and is to be told when there is.
    waits: Option<Waker>,
}

/// One end is filled by the thread for sound, the other is emptied by the client's own thread.
#[derive(Debug, Clone, Default)]
pub(crate) struct Store(Arc<Mutex<Held>>, Share);

impl Store {
    pub(crate) fn new(share: &Share) -> Self {
        Self(Arc::default(), share.clone())
    }

    /// Held only to copy what goes in or out, by either side.
    fn open(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn put(&self, samples: &[f32]) {
        let mut held = self.open();
        held.moments.extend(samples.as_chunks::<CHANNELS>().0);
        let waits = held.waits.take();
        drop(held);
        if let Some(own) = waits {
            own.wake();
        }
    }

    /// How long it lasts.
    pub(crate) fn holds(&self, rate: Rate) -> Duration {
        Duration::from_nanos(nanos(self.open().moments.len(), rate))
    }

    /// Leaves out so much of what comes next, or all that there is.
    pub(crate) fn leave_out(&self, long: Duration, rate: Rate) -> LeftOut {
        let long = u64::try_from(long.as_nanos()).unwrap_or(u64::MAX);
        let moments = crate::sample(Offset::from_nanos(long), rate);
        let mut held = self.open();
        let count = usize::try_from(moments).unwrap_or(usize::MAX).min(held.moments.len());
        held.moments.drain(..count);
        LeftOut { after: nanos(held.given, rate), long: nanos(count, rate) }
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

/// How long so many moments last.
fn nanos(moments: usize, rate: Rate) -> u64 {
    crate::offset(u64::try_from(moments).unwrap_or(u64::MAX), rate).nanos()
}

impl PlaybackSource for Store {
    /// As much as there is and is wanted, in whole moments. Where nothing is there it waits: to give nothing would
    /// be the end.
    fn poll_read(self: Pin<&mut Self>, context: &mut Context<'_>, to: &mut [u8]) -> Poll<usize> {
        let mut held = self.open();
        let held = &mut *held;
        let to = to.as_chunks_mut::<MOMENT>().0;
        let count = to.len().min(held.moments.len());
        if count == 0 {
            held.waits = Some(context.waker().clone());
            return Poll::Pending;
        }
        let wanted = self.1.get();
        let mut share = held.share.unwrap_or(wanted);
        for to in to.iter_mut().take(count) {
            share = wanted.max(share - RAMP.recip()).min(share + RAMP.recip());
            let limit = held.limit.next(&held.moments, wanted.max(share));
            let own = held.moments.pop_front().unwrap_or_default();
            for (to, own) in to.as_chunks_mut::<SAMPLE>().0.iter_mut().zip(own) {
                // The limiter does not know yet of a volume that was just turned up.
                *to = (own * share * limit).clamp(-1.0, 1.0).to_le_bytes();
            }
        }
        held.share = Some(share);
        held.given = held.given.saturating_add(count);
        Poll::Ready(count.saturating_mul(MOMENT))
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

    #[test]
    fn it_gets_softer_without_a_jump() {
        let share = Share::default();
        let own = Store::new(&share);
        let heard = |count: usize| {
            own.put(&vec![0.5; count * CHANNELS]);
            let mut to = vec![0; count * MOMENT];
            let mut context = Context::from_waker(Waker::noop());
            let read = Pin::new(&mut own.clone()).poll_read(&mut context, &mut to);
            assert_eq!(read, Poll::Ready(to.len()));
            let all = to.as_chunks::<SAMPLE>().0.iter().map(|own| f32::from_le_bytes(*own));
            all.collect::<Vec<_>>()
        };
        assert!(heard(100).iter().all(|own| own.to_bits() == 0.5_f32.to_bits()));
        share.set(0.25);
        let all = heard(1000);
        // Nor from what was heard before.
        assert!((all[0] - 0.5).abs() < 0.0011, "{}", all[0]);
        assert!(all.windows(CHANNELS + 1).all(|own| (own[0] - own[CHANNELS]).abs() < 0.0011));
        assert_eq!(
            (all[0].to_bits(), all.last().unwrap().to_bits()),
            (all[1].to_bits(), 0.125_f32.to_bits())
        );
        share.set(0.0);
        assert_eq!(heard(1000).last().unwrap().to_bits(), 0);
        // Another run is as loud as is wanted from its first sample on.
        share.set(0.5);
        let next = Store::new(&share);
        next.put(&[0.5; CHANNELS]);
        let mut to = [0; MOMENT];
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(
            Pin::new(&mut next.clone()).poll_read(&mut context, &mut to),
            Poll::Ready(MOMENT)
        );
        assert_eq!(to[..SAMPLE], 0.25_f32.to_le_bytes());
    }

    /// Cut off, the louder side would come nearer to the softer one.
    #[test]
    fn what_is_soft_gets_louder_and_what_is_loud_is_not_cut_off() {
        let share = Share::default();
        share.set(3.0);
        let own = Store::new(&share);
        let (soft, loud) = ([0.1, 0.05], [0.8, 0.4]);
        for part in [soft, loud, soft] {
            own.put(&part.repeat(48_000));
        }
        let mut to = vec![0; 3 * 48_000 * MOMENT];
        let mut context = Context::from_waker(Waker::noop());
        // As a server takes it, and not in whole spans.
        let mut heard = Vec::new();
        for part in to.chunks_mut(1000 * MOMENT) {
            assert_eq!(
                Pin::new(&mut own.clone()).poll_read(&mut context, part),
                Poll::Ready(part.len())
            );
            let samples = part.as_chunks::<SAMPLE>().0.iter().map(|own| f32::from_le_bytes(*own));
            heard.extend(samples);
        }
        let heard = heard.as_chunks::<CHANNELS>().0;
        for (at, [left, right]) in heard.iter().enumerate() {
            assert!(*left <= 1.0 && (left - right * 2.0).abs() < 1e-5, "{at}: {left} {right}");
        }
        let near = |at: usize, wanted: f32| (heard[at][0] - wanted).abs() < 1e-3;
        // The last is a while after the loud part: it comes back slowly.
        assert!(near(10_000, 0.3) && near(60_000, 1.0) && near(130_000, 0.3));
    }
}
