//! The user's sound server: what is asked of it, and for how long it is waited for.

use std::fs;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use capstan_talk::{CHANNELS, Rate};
use pulseaudio::protocol::stream::{BufferAttr, StreamFlags};
use pulseaudio::protocol::{
    ChannelMap, ChannelVolume, DEFAULT_SINK, PlaybackStreamParams, SampleFormat, SampleSpec,
};
use pulseaudio::{Client, ClientError, PlaybackStream, cookie_path_from_env};

use crate::line::now;
use crate::store::Store;

/// How much the server has in hand. On a busy machine it wakes late, and then takes all at once that it missed: what it
/// has not got by then is lost. With 120 ms that was a quarter of the sound in the worst case, with this a fiftieth, and
/// with twice as much no less (docs/trials.md). What waits there is thrown away as the user goes elsewhere, so it costs nothing then.
pub(crate) const BUFFER: Duration = Duration::from_millis(400);

/// How long the server may take for an answer. It takes a millisecond (`docs/trials.md`).
const PATIENCE: Duration = Duration::from_secs(2);

/// The bytes that a user is known to the server by, who has not to be known where there is no file with them.
/// `PulseAudio` hangs up if they are fewer.
const COOKIE: usize = 256;

/// The server is not there, went away, or does not answer.
#[derive(Debug)]
pub(crate) struct Lost;

impl From<ClientError> for Lost {
    fn from(_: ClientError) -> Self {
        Self
    }
}

impl From<std::io::Error> for Lost {
    fn from(_: std::io::Error) -> Self {
        Self
    }
}

/// Wakes the thread that waits in [`within`].
struct Rouse(Thread);

impl Wake for Rouse {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Waits for an answer, and not for ever.
fn within<T>(answer: impl Future<Output = Result<T, ClientError>>) -> Result<T, Lost> {
    let begun = Instant::now();
    let waker = Waker::from(Arc::new(Rouse(thread::current())));
    let mut answer = pin!(answer);
    loop {
        if let Poll::Ready(own) = answer.as_mut().poll(&mut Context::from_waker(&waker)) {
            return Ok(own?);
        }
        let left = PATIENCE.saturating_sub(begun.elapsed());
        if left.is_zero() {
            return Err(Lost);
        }
        thread::park_timeout(left);
    }
}

/// How much of a stream was heard at some time.
pub(crate) struct Reading {
    /// In nanoseconds of sound.
    pub(crate) heard: u64,
    /// In nanoseconds of the monotonic clock.
    pub(crate) at: u64,
}

pub(crate) struct Server(Client);

impl Server {
    pub(crate) fn connect(socket: &Path) -> Result<Self, Lost> {
        let socket = UnixStream::connect(socket)?;
        // For what is said as they meet. After that the client never waits in the socket.
        socket.set_read_timeout(Some(PATIENCE))?;
        socket.set_write_timeout(Some(PATIENCE))?;
        let cookie = cookie_path_from_env().and_then(|own| fs::read(own).ok());
        let cookie = cookie.unwrap_or_else(|| vec![0; COOKIE]);
        Ok(Self(Client::new_unix(c"capstan", socket, Some(cookie))?))
    }

    /// Plays what is in a store, and what comes into it.
    pub(crate) fn play(&self, store: &Store, rate: Rate) -> Result<Stream, Lost> {
        let format =
            SampleSpec { format: SampleFormat::Float32Le, channels: 2, sample_rate: rate.get() };
        let params = PlaybackStreamParams {
            sample_spec: format,
            channel_map: ChannelMap::stereo(),
            cvolume: Some(ChannelVolume::norm(2)),
            sink_name: Some(DEFAULT_SINK.to_owned()),
            buffer_attr: BufferAttr { target_length: bytes(BUFFER, rate), ..BufferAttr::default() },
            // Not `adjust_latency`: the server would keep 80 ms of that for other ends.
            flags: StreamFlags::default(),
            ..PlaybackStreamParams::default()
        };
        within(self.0.create_playback_stream(params, store.clone())).map(Stream)
    }
}

/// The bytes of a second of sound at one sample a second.
const MOMENT: u32 = 8;
const _: () = assert!(CHANNELS == 2, "all of this file is for two channels of 4 bytes");

/// How many bytes last so long.
fn bytes(long: Duration, rate: Rate) -> u32 {
    let nanos = u64::try_from(long.as_nanos()).unwrap_or(u64::MAX);
    let moments = crate::scaled(nanos, rate.get().into(), crate::NANOS);
    u32::try_from(moments).unwrap_or(u32::MAX).saturating_mul(MOMENT)
}

/// How much was heard, in nanoseconds of sound, if the server took so many bytes, and the device holds so many
/// microseconds: what it holds is not heard yet. None as long as that is nothing.
fn heard(taken: i64, held: u64, rate: Rate) -> Option<u64> {
    let moments = u64::try_from(taken).ok()?.checked_div(MOMENT.into())?;
    let heard = crate::offset(moments, rate).nanos().checked_sub(held.saturating_mul(1000))?;
    (heard > 0).then_some(heard)
}

/// Sound that the server plays. It ends when this is dropped.
pub(crate) struct Stream(PlaybackStream);

impl Stream {
    /// What is heard now. None as long as that is nothing.
    pub(crate) fn reading(&self, rate: Rate) -> Result<Option<Reading>, Lost> {
        let before = now();
        let own = within(self.0.timing_info())?;
        let after = now();
        let at = before.midpoint(after);
        Ok(heard(own.read_offset, own.sink_usec, rate).map(|heard| Reading { heard, at }))
    }

    /// Ends it, with all that waits to be heard.
    pub(crate) fn end(self) -> Result<(), Lost> {
        within(self.0.delete())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests with a server do not show this: a recorder gets the sound before the device holds it back.
    #[test]
    fn what_the_device_holds_is_not_heard_yet() {
        let rate = Rate::new(48_000).unwrap();
        // A second was taken.
        let taken = 48_000 * 8;
        assert_eq!(heard(taken, 0, rate), Some(1_000_000_000));
        assert_eq!(heard(taken, 200_000, rate), Some(800_000_000));
        assert_eq!(heard(taken, 1_000_000, rate), None);
        assert_eq!(heard(taken, 1_800_000, rate), None);
        assert_eq!(heard(taken, u64::MAX, rate), None);
        assert_eq!(heard(0, 0, rate), None);
        assert_eq!(heard(-8, 0, rate), None);
    }
}
