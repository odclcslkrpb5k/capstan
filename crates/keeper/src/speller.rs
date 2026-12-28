//! The player's side of the helper for subtitles. They are asked for some seconds ahead, by a thread that may wait.

use std::io;
use std::os::unix::fs::FileExt as _;
use std::path::PathBuf;
use std::time::Duration;

use capstan_talk::{
    Cue, Cued, Language, Look, Malformed, Message, Reason, TEXT, read_cues, read_languages,
};
use capstan_time::Offset;

use crate::served::{Duty, Served};
use crate::{Broken, Why};

/// Which subtitles these are of those that can be read: `number` is below `count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Texts {
    pub number: u8,
    pub count: u8,
    /// If the film says.
    pub language: Option<Language>,
}

#[derive(Debug)]
struct Spelling;

impl Duty for Spelling {
    const WORD: &'static str = TEXT;
    type Its = Texts;

    fn its(message: &Message) -> Result<Result<Texts, Reason>, Malformed> {
        match Cued::read(message)? {
            Cued::Texts { number, count, language } => Ok(Ok(Texts { number, count, language })),
            Cued::Nothing(reason) => Ok(Err(reason)),
            Cued::Cues { .. } => Err(Malformed),
        }
    }
}

/// Reads the subtitles of one film, or of a file that has nothing else, and replaces helpers that break. It stays on the thread that made it,
/// as a helper dies with the thread that started it.
#[derive(Debug)]
pub struct Speller(Served<Spelling>);

impl Speller {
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
        Ok(Self(Served::new(program, film, wanted, patience)?))
    }

    /// Which there are.
    ///
    /// # Errors
    /// Why there are none, for good.
    pub fn texts(&mut self) -> Result<Texts, Why> {
        self.0.its()
    }

    /// The languages of all there are, in the order of their numbers. To be asked before any [`Self::cues`], which take the place where these lie:
    /// after that they are not known.
    ///
    /// # Errors
    /// Why there are none, for good.
    pub fn languages(&mut self) -> Result<Vec<Option<Language>>, Why> {
        let count = usize::from(self.0.its()?.count);
        let own = self.0.shared(count.saturating_mul(3)).map(|own| read_languages(&own));
        // Those that cannot be read have no name, and can be chosen as well.
        Ok(own.unwrap_or_else(|_error| vec![None; count]))
    }

    /// What is to be read at some moment from a time on, and until when that is all: always later than that time. None where helpers break
    /// over it.
    ///
    /// # Errors
    /// Why there will be no more.
    pub fn cues(&mut self, at: Offset) -> Result<Option<(Vec<Cue>, Offset)>, Why> {
        self.0.ask(
            |number| Look { number, at }.write(),
            |asked, told, shared| match Cued::read(told) {
                Ok(Cued::Cues { number, bytes, until }) if number == asked && until > at => {
                    // As many as were read as a number that is not too large. They are copied first: the helper could still change them.
                    let mut own =
                        vec![0; usize::try_from(bytes).map_err(|_too_many| Broken::Nonsense)?];
                    shared.read_exact_at(&mut own, 0).map_err(|_error| Broken::Nonsense)?;
                    let cues = read_cues(&own).map_err(|_malformed| Broken::Nonsense)?;
                    Ok((cues, until))
                }
                _ => Err(Broken::Nonsense),
            },
        )
    }
}
