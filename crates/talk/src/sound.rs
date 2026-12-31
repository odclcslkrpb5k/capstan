//! What the player and its second helper, the one for sound, say to each other: `docs/plan.md`, section 3.
//!
//! The player asks for a block of sound, always of the same length, and the helper puts it where both can
//! see it. So no message about sound has a length or a place in it.

use crate::{Malformed, Message, Reader, Reason, message};

/// What the helper is told after the name of the film, to be the one for sound. The number of a [`Track`] may follow.
pub const SOUND: &str = "sound";

/// What the helper is told after the name of the film, to say what is known of it, in words: [`Told::About`]. It is another that does only this.
pub const ABOUT: &str = "about";

/// What the helper is told after the name of a file that is a list of others, to say which: [`Told::List`]. It is another that does only this.
pub const LIST: &str = "list";

/// What a helper for pictures is told that gets, after the buffers, a socket to the program that has the driver of the graphics processor, and
/// what it shares with that: what is to be done, and the picture that was made.
pub const CHIP: &str = "chip";

/// The same, but that program is only started once the helper says that it is too slow without: `Answer::Slow`.
pub const CHIP_LATER: &str = "chip-later";

/// The most bytes of those words: some thousands of rows, of which nobody reads more.
pub const LONGEST_ABOUT: usize = 256 << 10;

/// The most bytes of a list of files: more than ten thousand of them, with long names.
pub const LONGEST_LIST: usize = 1 << 20;

/// Channels of what is played: left and right. The helper makes two of however many there are.
pub const CHANNELS: usize = 2;

/// What a message with [`Told::List`] begins with. The numbers below are those of others.
const NUMBER_OF_LIST: u8 = 15;

/// How many samples of each channel are in a block. At 48,000 a second that is 85 ms: few questions, and
/// little is thrown away as the user goes elsewhere.
pub const BLOCK: usize = 4096;

/// The bytes of a block: numbers of 32 bits, the lowest byte first, one of each channel and then the next.
pub const BLOCK_BYTES: usize = BLOCK * CHANNELS * 4;

/// The fewest and the most samples a second that make sense: a telephone's, and those of the best studios.
const RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;

/// How many samples a second there are of each channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate(u32);

impl Rate {
    /// None where it is out of bounds.
    #[must_use]
    pub fn new(rate: u32) -> Option<Self> {
        RATES.contains(&rate).then_some(Self(rate))
    }

    /// Samples a second.
    #[must_use]
    pub fn get(self) -> u32 {
        self.0
    }
}

/// A language by the three letters that ISO 639-2 has for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language(pub(crate) [u8; 3]);

impl Language {
    /// None where these are not three small letters, or say that it is not known.
    #[must_use]
    pub fn new(letters: [u8; 3]) -> Option<Self> {
        let is_one = letters.iter().all(u8::is_ascii_lowercase) && letters != *b"und";
        is_one.then_some(Self(letters))
    }

    /// Its letters.
    #[must_use]
    pub fn letters(self) -> [char; 3] {
        self.0.map(char::from)
    }
}

/// What is heard, of all the sound that a film has: one language, or what those who made it say of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Track {
    /// Samples a second.
    pub rate: Rate,
    /// Which it is, of those that can be played: the first is 0.
    pub number: u8,
    /// How many of those there are: more than `number`.
    pub count: u8,
    /// If the film says.
    pub language: Option<Language>,
    /// There is nothing to see in the file, so that its sound waits for no picture.
    pub is_alone: bool,
}

/// Asks for a block of sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listen {
    /// Larger with each. The answer repeats it.
    pub number: u64,
    /// The first sample, counted from the beginning of the film.
    pub from: u64,
}

impl Listen {
    /// As it is sent.
    #[must_use]
    pub fn write(self) -> Message {
        message(&[&[3], &self.number.to_le_bytes(), &self.from.to_le_bytes()])
    }

    /// # Errors
    /// Where it is none, or not written as [`Self::write`] does.
    pub fn read(message: &Message) -> Result<Self, Malformed> {
        let mut rest = Reader(message);
        if rest.byte()? != 3 {
            return Err(Malformed);
        }
        let own = Self { number: rest.u64()?, from: rest.u64()? };
        rest.end()?;
        Ok(own)
    }
}

/// What the helper for sound says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// First of all: that there is sound.
    Sound(Track),
    /// Instead of that: that there is none to be had.
    Nothing(Reason),
    /// A block is where both can see it.
    Block {
        /// The number of the question.
        number: u64,
        /// Some of the sound so far is stored in a way that nobody has published, and is not in it.
        is_partial: bool,
    },
    /// The words about a film are where both can see them, in UTF-8.
    About {
        /// So many bytes, [`LONGEST_ABOUT`] at the most.
        bytes: u32,
    },
    /// The names of the files of a list are where both can see them, as the list has them, with a zero between them.
    List {
        /// So many bytes, [`LONGEST_LIST`] at the most.
        bytes: u32,
    },
}

fn flag(rest: &mut Reader<'_>) -> Result<bool, Malformed> {
    match rest.byte()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Malformed),
    }
}

impl Told {
    /// As it is sent.
    #[must_use]
    pub fn write(self) -> Message {
        match self {
            Self::Sound(own) => message(&[
                &[7],
                &own.rate.0.to_le_bytes(),
                &[own.number, own.count],
                &own.language.map_or([0; 3], |own| own.0),
                &[u8::from(own.is_alone)],
            ]),
            Self::Nothing(reason) => message(&[&[8], &[reason.number()]]),
            Self::Block { number, is_partial } => {
                message(&[&[9], &number.to_le_bytes(), &[u8::from(is_partial)]])
            }
            Self::About { bytes } => message(&[&[10], &bytes.to_le_bytes()]),
            Self::List { bytes } => message(&[&[NUMBER_OF_LIST], &bytes.to_le_bytes()]),
        }
    }

    /// # Errors
    /// Where it is no such thing, or not written as [`Self::write`] does.
    pub fn read(message: &Message) -> Result<Self, Malformed> {
        let mut rest = Reader(message);
        let own = match rest.byte()? {
            7 => {
                let rate = Rate::new(rest.u32()?).ok_or(Malformed)?;
                let (number, count) = (rest.byte()?, rest.byte()?);
                let letters = [rest.byte()?, rest.byte()?, rest.byte()?];
                let language = Language::new(letters);
                if number >= count || (language.is_none() && letters != [0; 3]) {
                    return Err(Malformed);
                }
                let is_alone = flag(&mut rest)?;
                Self::Sound(Track { rate, number, count, language, is_alone })
            }
            8 => Self::Nothing(rest.reason()?),
            9 => {
                let number = rest.u64()?;
                Self::Block { number, is_partial: flag(&mut rest)? }
            }
            10 => {
                let bytes = rest.u32()?;
                if usize::try_from(bytes).map_or(true, |own| own > LONGEST_ABOUT) {
                    return Err(Malformed);
                }
                Self::About { bytes }
            }
            NUMBER_OF_LIST => {
                let bytes = rest.u32()?;
                if !usize::try_from(bytes).is_ok_and(|own| own <= LONGEST_LIST) {
                    return Err(Malformed);
                }
                Self::List { bytes }
            }
            _ => return Err(Malformed),
        };
        rest.end()?;
        Ok(own)
    }
}
