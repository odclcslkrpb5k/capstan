//! The player's side of the helper for sound. Its blocks are asked for one at a time, by a thread that
//! may wait: it is the player's thread for sound, which has some seconds of it in hand.

use std::io;
use std::os::unix::fs::FileExt as _;
use std::path::PathBuf;
use std::time::Duration;

use capstan_talk::{BLOCK_BYTES, Listen, Malformed, Message, Reason, SOUND, Told, Track};

use crate::served::{Duty, Served};
use crate::{Broken, Why};

#[derive(Debug)]
struct Sound;

impl Duty for Sound {
    const WORD: &'static str = SOUND;
    type Its = Track;

    fn its(message: &Message) -> Result<Result<Track, Reason>, Malformed> {
        match Told::read(message)? {
            Told::Sound(track) => Ok(Ok(track)),
            Told::Nothing(reason) => Ok(Err(reason)),
            Told::Block { .. } | Told::About { .. } | Told::List { .. } => Err(Malformed),
        }
    }
}

/// Reads the sound of one film, and replaces helpers that break. It stays on the thread that made it, as a
/// helper dies with the thread that started it.
#[derive(Debug)]
pub struct Listener {
    served: Served<Sound>,
    is_partial: bool,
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
        let served = Served::new(program, film, wanted, patience)?;
        Ok(Self { served, is_partial: false })
    }

    /// What is heard.
    ///
    /// # Errors
    /// Why there is no sound, for good.
    pub fn track(&mut self) -> Result<Track, Why> {
        self.served.its()
    }

    /// A block of sound from a sample on: [`capstan_talk::BLOCK`] times left and right, each from -1 to 1.
    /// It is silence where helpers break over it, and before and after what the film has.
    ///
    /// # Errors
    /// Why there will be no more sound.
    pub fn block(&mut self, from: u64) -> Result<Vec<f32>, Why> {
        let block = self.served.ask(
            |number| Listen { number, from }.write(),
            |number, told, shared| {
                let is_partial = match Told::read(told) {
                    Ok(Told::Block { number: own, is_partial }) if own == number => is_partial,
                    _ => return Err(Broken::Nonsense),
                };
                // It is copied first: the helper could still change what is there.
                let mut bytes = vec![0; BLOCK_BYTES];
                shared.read_exact_at(&mut bytes, 0).map_err(|_error| Broken::Nonsense)?;
                Ok((bytes, is_partial))
            },
        )?;
        let (bytes, is_partial) = block.unwrap_or_else(|| (vec![0; BLOCK_BYTES], false));
        self.is_partial |= is_partial;
        Ok(samples(&bytes))
    }

    /// Whether some of the sound so far was stored in a way that nobody has published, and was left out.
    #[must_use]
    pub fn is_partial(&self) -> bool {
        self.is_partial
    }
}

/// The numbers of a block. Whatever is none, or would be louder than the loudest, is made harmless.
fn samples(bytes: &[u8]) -> Vec<f32> {
    let (all, _) = bytes.as_chunks::<4>();
    let safe = |own: f32| if own.is_finite() { own.clamp(-1.0, 1.0) } else { 0.0 };
    all.iter().map(|own| safe(f32::from_le_bytes(*own))).collect()
}
