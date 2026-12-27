//! The player's side of the helper for sound. Its blocks are asked for one at a time, by a thread that
//! may wait: it is the player's thread for sound, which has some seconds of it in hand.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::marker::PhantomData;
use std::os::fd::AsFd as _;
use std::os::unix::fs::FileExt as _;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use capstan_talk::{BLOCK_BYTES, Listen, Message, SOUND, Told, Track};
use rustix::fs::MemfdFlags;

use crate::helper::Helper;
use crate::{Broken, MOST_BROKEN, TRIES, Why};

/// Reads the sound of one film, and replaces helpers that break. It stays on the thread that made it, as a
/// helper dies with the thread that started it.
#[derive(Debug)]
pub struct Listener {
    program: PathBuf,
    film: PathBuf,
    /// How long a helper may be silent.
    patience: Duration,
    /// Where the helper puts a block.
    shared: File,
    helper: Option<Helper>,
    /// Which sound is wanted, if not the one that is meant for all.
    wanted: Option<u8>,
    /// What the first helper said. Every later one must say the same.
    track: Option<Track>,
    number: u64,
    /// Helpers in a row that broke with no block in between.
    broken: u32,
    here: PhantomData<Rc<()>>,
}

impl Listener {
    /// Starts nothing yet. `wanted` is the number of a track, or none for the one that is meant for all.
    ///
    /// # Errors
    /// Where the system gives no memory to share.
    pub fn new(
        program: PathBuf,
        film: PathBuf,
        wanted: Option<u8>,
        patience: Duration,
    ) -> io::Result<Self> {
        let shared = File::from(rustix::fs::memfd_create("sound", MemfdFlags::CLOEXEC)?);
        Ok(Self {
            program,
            film,
            patience,
            shared,
            helper: None,
            wanted,
            track: None,
            number: 0,
            broken: 0,
            here: PhantomData,
        })
    }

    /// What is heard.
    ///
    /// # Errors
    /// Why there is no sound, for good.
    pub fn track(&mut self) -> Result<Track, Why> {
        loop {
            match self.started() {
                Ok(track) => return Ok(track),
                Err(Lost::Over(why)) => return Err(why),
                Err(Lost::Helper(how)) => self.lose(how)?,
            }
        }
    }

    /// A block of sound from a sample on: [`capstan_talk::BLOCK`] times left and right, each from -1 to 1.
    /// It is silence where helpers break over it, and before and after what the film has.
    ///
    /// # Errors
    /// Why there will be no more sound.
    pub fn block(&mut self, from: u64) -> Result<Vec<f32>, Why> {
        let mut bytes = vec![0; BLOCK_BYTES];
        for _ in 0..TRIES {
            match self.started().and_then(|_| Ok(self.ask(from, &mut bytes)?)) {
                Ok(()) => {
                    self.broken = 0;
                    return Ok(samples(&bytes));
                }
                Err(Lost::Over(why)) => return Err(why),
                Err(Lost::Helper(how)) => self.lose(how)?,
            }
        }
        Ok(samples(&vec![0; BLOCK_BYTES]))
    }

    /// The one that is there is done with. An error if that were too many.
    fn lose(&mut self, how: Broken) -> Result<(), Why> {
        self.helper = None;
        self.broken = self.broken.saturating_add(1);
        if self.broken < MOST_BROKEN { Ok(()) } else { Err(Why::Broke(how)) }
    }

    /// There is a helper after this, that said what sound there is.
    fn started(&mut self) -> Result<Track, Lost> {
        if let (Some(_), Some(track)) = (&self.helper, self.track) {
            return Ok(track);
        }
        let wanted = self.wanted.map(|own| OsString::from(own.to_string()));
        let mut told = vec![self.film.as_os_str(), OsStr::new(SOUND)];
        told.extend(wanted.as_deref());
        let helper = Helper::start(&self.program, &told, &[self.shared.as_fd()])
            .map_err(|_error| Lost::Over(Why::NotStarted))?;
        let told = hear(&helper, self.patience)?;
        if !helper.is_locked_in() {
            return Err(Lost::Helper(Broken::NotLockedIn));
        }
        let track = match Told::read(&told).map_err(|_malformed| Broken::Nonsense)? {
            Told::Sound(track) => track,
            Told::Nothing(reason) if self.track.is_none() => {
                return Err(Lost::Over(Why::Said(reason)));
            }
            Told::Nothing(_) | Told::Block { .. } => return Err(Broken::Nonsense.into()),
        };
        if self.track.is_some_and(|own| own != track) {
            return Err(Broken::Nonsense.into());
        }
        (self.helper, self.track) = (Some(helper), Some(track));
        Ok(track)
    }

    fn ask(&mut self, from: u64, bytes: &mut [u8]) -> Result<(), Broken> {
        let helper = self.helper.as_ref().ok_or(Broken::Ended)?;
        self.number = self.number.saturating_add(1);
        let number = self.number;
        // One question at a time always has room.
        if !helper.send(&Listen { number, from }.write())? {
            return Err(Broken::Hung);
        }
        // A second answer to the last question would be taken here, and is wrong.
        if Told::read(&hear(helper, self.patience)?) != Ok(Told::Block { number }) {
            return Err(Broken::Nonsense);
        }
        // It is copied first: the helper could still change what is there.
        self.shared.read_exact_at(bytes, 0).map_err(|_error| Broken::Nonsense)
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

/// Waits for a whole message.
fn hear(helper: &Helper, patience: Duration) -> Result<Message, Broken> {
    let begun = Instant::now();
    let mut part = Vec::new();
    loop {
        if let Some(message) = helper.receive(&mut part)? {
            return Ok(message);
        }
        let left = patience.saturating_sub(begun.elapsed());
        if left.is_zero() {
            return Err(Broken::Hung);
        }
        helper.wait(left)?;
    }
}

/// The numbers of a block. Whatever is none, or would be louder than the loudest, is made harmless.
fn samples(bytes: &[u8]) -> Vec<f32> {
    let (all, _) = bytes.as_chunks::<4>();
    let safe = |own: f32| if own.is_finite() { own.clamp(-1.0, 1.0) } else { 0.0 };
    all.iter().map(|own| safe(f32::from_le_bytes(*own))).collect()
}
