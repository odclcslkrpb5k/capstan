//! What the player and its helper say to each other: `docs/plan.md`, section 3.
//!
//! Every message has the same length, so none says how long it is, and none can lie about it. A
//! message is read whole or refused, and has one way to be written: what is not used must be zero.
//! The player believes nothing: what is read here is well formed, and still has to be compared with
//! what was asked.

mod drawings;
mod handover;
mod sound;
mod texts;

use std::fmt;

use capstan_time::Offset;

pub use drawings::{
    Drawing, LONGEST_DRAWING, LONGEST_FRAME, MOST_COLOURS, MOST_DOTS, MOST_PARTS, Part,
    read_drawing, write_drawing,
};
pub use handover::{hand_over, take_over};
pub use sound::{
    ABOUT, BLOCK, BLOCK_BYTES, CHANNELS, CHIP, CHIP_LATER, LIST, LONGEST_ABOUT, LONGEST_LIST,
    Language, Listen, Rate, SOUND, Told, Track,
};
pub use texts::{
    Cue, Cued, LISTED, LONGEST_CUE, LONGEST_CUES, Listed, Look, MOST_CUES, Place, TEXT, read_cues,
    read_listed, write_cues, write_listed,
};

/// The length of every message, in bytes: the longest, a [`Answer::Shown`], and some room.
pub const LENGTH: usize = 48;

/// A message as it is sent.
pub type Message = [u8; LENGTH];

/// Frame buffers that player and helper share.
pub const BUFFERS: u8 = 4;

/// The longest side of a picture, in pixels: twice that of 8K.
pub const LONGEST_SIDE: u32 = 16_384;

/// The size of a picture in a frame buffer: each side is at least 1 and at most [`LONGEST_SIDE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    width: u32,
    height: u32,
}

impl Size {
    /// None where a side is out of bounds.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Option<Self> {
        let fits = |side| (1..=LONGEST_SIDE).contains(&side);
        (fits(width) && fits(height)).then_some(Self { width, height })
    }

    /// In pixels.
    #[must_use]
    pub fn width(self) -> u32 {
        self.width
    }

    /// In pixels.
    #[must_use]
    pub fn height(self) -> u32 {
        self.height
    }
}

/// The number of a frame buffer, below [`BUFFERS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Buffer(u8);

impl Buffer {
    /// None where there is no such buffer.
    #[must_use]
    pub fn new(number: u8) -> Option<Self> {
        (number < BUFFERS).then_some(Self(number))
    }

    /// Its number, counted from 0.
    #[must_use]
    pub fn number(self) -> u8 {
        self.0
    }
}

/// Quarters of a turn, clockwise, that the user wants a film turned by, beyond how it says itself that it is upright: below 4.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Quarters(u8);

impl Quarters {
    /// None where it is a whole turn or more.
    #[must_use]
    pub fn new(number: u8) -> Option<Self> {
        (number < 4).then_some(Self(number))
    }

    #[must_use]
    pub fn number(self) -> u8 {
        self.0
    }

    /// One further clockwise, or back.
    #[must_use]
    pub fn turned(self, is_back: bool) -> Self {
        Self(self.0.saturating_add(if is_back { 3 } else { 1 }) & 3)
    }

    /// Whether width and height change places.
    #[must_use]
    pub fn is_sideways(self) -> bool {
        self.0 & 1 == 1
    }
}

/// By which scales sound is drawn, where a file has nothing else. For a film they say nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scales {
    /// Whether each Hz has as much height as any other, as tells the harmonics of a tone and where a codec cut them off; and not each octave, as it
    /// is heard.
    pub is_even: bool,
    span: u8,
}

impl Default for Scales {
    fn default() -> Self {
        Self { is_even: false, span: USUAL_SPAN }
    }
}

/// How many seconds can be seen at once of the tones: from where the beats of a drum are apart to where a song's parts are.
const SPANS: [u32; 4] = [2, 5, 10, 30];

/// The place among [`SPANS`] of the one that is there at first: 10 s, in which each pixel of 1920 stands for 6 ms.
const USUAL_SPAN: u8 = 2;

impl Scales {
    /// How many seconds are seen.
    #[must_use]
    pub fn seconds(self) -> u32 {
        SPANS.get(usize::from(self.span)).copied().unwrap_or(10)
    }

    /// The next that shows fewer seconds, or more. The same where there is none.
    #[must_use]
    pub fn zoomed(self, is_in: bool) -> Self {
        let span = if is_in { self.span.saturating_sub(1) } else { self.span.saturating_add(1) };
        if usize::from(span) < SPANS.len() { Self { span, ..self } } else { self }
    }

    /// With the other kind of heights.
    #[must_use]
    pub fn other(self) -> Self {
        Self { is_even: !self.is_even, ..self }
    }
}

/// Which picture will do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The one that is shown at that time.
    Exact,
    /// One near it that is there soon, while the shuttle is dragged.
    Near,
    /// While a film plays, which is at that time by now: the first of those after the one that is `shown` that will be there when it is due. Where the
    /// film is too heavy for this machine that need not be the next one.
    Soon,
}

/// What the player asks for. A new wish replaces the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wish {
    /// Larger with each wish. The answer repeats it.
    pub number: u64,
    /// The time in the film.
    pub at: Offset,
    /// Which picture will do.
    pub which: Which,
    /// Where to put it.
    pub buffer: Buffer,
    /// How large to make it, once it is turned.
    pub size: Size,
    pub turn: Quarters,
    pub scales: Scales,
    /// When the picture begins that is on the screen in that size, turned so and with these scales, if one is. The same is not made again.
    pub shown: Option<Offset>,
}

/// The longest side of a small picture for the film strip, in pixels: far more than a strip is high.
pub const LONGEST_GLIMPSE: u32 = 512;

/// A small picture for the film strip, of about some time. It is made when there is nothing else to do, and
/// goes into a buffer of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glimpse {
    number: u64,
    at: Offset,
    size: Size,
    turn: Quarters,
}

impl Glimpse {
    /// None where a side is longer than [`LONGEST_GLIMPSE`].
    #[must_use]
    pub fn new(number: u64, at: Offset, size: Size) -> Option<Self> {
        (size.width.max(size.height) <= LONGEST_GLIMPSE).then_some(Self {
            number,
            at,
            size,
            turn: Quarters::default(),
        })
    }

    /// Larger with each. The answer repeats it.
    #[must_use]
    pub fn number(self) -> u64 {
        self.number
    }

    /// The time in the film.
    #[must_use]
    pub fn at(self) -> Offset {
        self.at
    }

    /// How large to make it, once it is turned.
    #[must_use]
    pub fn size(self) -> Size {
        self.size
    }

    /// The same, turned.
    #[must_use]
    pub fn with(self, turn: Quarters) -> Self {
        Self { turn, ..self }
    }

    #[must_use]
    pub fn turn(self) -> Quarters {
        self.turn
    }

    /// As it is sent.
    #[must_use]
    pub fn write(self) -> Message {
        let (number, at) = (self.number.to_le_bytes(), self.at.nanos().to_le_bytes());
        message(&[&[2], &number, &at, &size_bytes(self.size), &[self.turn.0]])
    }
}

/// Whatever the player asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// A picture to be shown.
    Wish(Wish),
    /// One for the film strip.
    Glimpse(Glimpse),
}

impl Ask {
    /// # Errors
    /// Where it is neither, or not written as [`Wish::write`] and [`Glimpse::write`] do.
    pub fn read(message: &Message) -> Result<Self, Malformed> {
        let mut rest = Reader(message);
        let own = match rest.byte()? {
            1 => Self::Wish(Wish::read(&mut rest)?),
            2 => {
                let (number, at, size) = (rest.u64()?, rest.time()?, rest.size()?);
                Self::Glimpse(
                    Glimpse::new(number, at, size).ok_or(Malformed)?.with(rest.quarters()?),
                )
            }
            _ => return Err(Malformed),
        };
        rest.end()?;
        Ok(own)
    }
}

/// Why there is no picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The file could not be read.
    Unreadable,
    /// It is of no kind that is known, or has no pictures.
    NoFilm,
    /// It is a film, of a kind that cannot be decoded.
    Unsupported,
    /// It is damaged there.
    Damaged,
    /// It needs more memory or work than is allowed.
    TooMuch,
}

/// What the helper says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// First of all: what the film is.
    Film {
        /// The size of its pictures as they should be seen.
        size: Size,
        /// Where it ends.
        length: Offset,
        /// If it has no pictures, and what is seen is drawn from its sound: how many samples of that there are a second. It is drawn in any
        /// shape, and `size` is only how large it is if nobody says.
        drawn_of: Option<Rate>,
    },
    /// The picture of a wish is in its buffer.
    Shown {
        /// The number of the wish.
        number: u64,
        /// Where it was put.
        buffer: Buffer,
        /// How large it is there.
        size: Size,
        /// When the picture begins to be shown.
        from: Offset,
        /// When the next one follows: later than `from`.
        until: Offset,
    },
    /// The picture of a wish is the one that it says is shown. Its buffer was not touched.
    Same {
        /// The number of the wish.
        number: u64,
    },
    /// There is no picture for a wish, or, with number 0, for any.
    Failed {
        /// The number of the wish.
        number: u64,
        /// Why.
        reason: Reason,
    },
    /// It still works on a wish: sent now and then, so that a helper that hangs is told from one
    /// that is busy.
    Busy {
        /// The number of the wish.
        number: u64,
        /// Frames still to be decoded for it.
        left: u32,
    },
    /// A small picture is in its buffer, or there is none for that time.
    Glimpse {
        /// Its number.
        number: u64,
        /// Whether it is there.
        is_there: bool,
    },
    /// The graphics processor was lent, and has no part in what comes from now on: it cannot, or it failed. Said once.
    Alone,
    /// It takes longer to make the pictures than they are shown, and the graphics processor could help. Said once, and only to a player that
    /// keeps that back until then.
    Slow,
    /// What is drawn has more to show than when the last picture was made. Only of a film that is drawn.
    More,
}

/// A message that the other side should not have sent. It is not to be trusted any further.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed;

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a malformed message")
    }
}

impl std::error::Error for Malformed {}

/// Bytes of a message that are still to be read, from the front.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    /// So many bytes, if they are there.
    fn part(&mut self, length: usize) -> Result<&'a [u8], Malformed> {
        let (own, rest) = self.0.split_at_checked(length).ok_or(Malformed)?;
        self.0 = rest;
        Ok(own)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], Malformed> {
        let (own, rest) = self.0.split_first_chunk::<N>().ok_or(Malformed)?;
        self.0 = rest;
        Ok(*own)
    }

    fn byte(&mut self) -> Result<u8, Malformed> {
        self.take::<1>().map(|[own]| own)
    }

    fn flag(&mut self) -> Result<bool, Malformed> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Malformed),
        }
    }

    fn u16(&mut self) -> Result<u16, Malformed> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, Malformed> {
        self.take().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, Malformed> {
        self.take().map(u64::from_le_bytes)
    }

    fn time(&mut self) -> Result<Offset, Malformed> {
        self.u64().map(Offset::from_nanos)
    }

    fn size(&mut self) -> Result<Size, Malformed> {
        Size::new(self.u32()?, self.u32()?).ok_or(Malformed)
    }

    fn buffer(&mut self) -> Result<Buffer, Malformed> {
        Buffer::new(self.byte()?).ok_or(Malformed)
    }

    fn quarters(&mut self) -> Result<Quarters, Malformed> {
        Quarters::new(self.byte()?).ok_or(Malformed)
    }

    fn reason(&mut self) -> Result<Reason, Malformed> {
        Reason::ALL.get(usize::from(self.byte()?)).copied().ok_or(Malformed)
    }

    /// The rest is not used, and must be zero.
    fn end(&self) -> Result<(), Malformed> {
        if self.0.iter().all(|byte| *byte == 0) { Ok(()) } else { Err(Malformed) }
    }
}

/// Puts the parts of a message one after the other. What does not fit is left out: the test of every
/// kind of message would find it missing.
fn message(parts: &[&[u8]]) -> Message {
    let mut own = [0; LENGTH];
    for (to, from) in own.iter_mut().zip(parts.iter().copied().flatten()) {
        *to = *from;
    }
    own
}

fn size_bytes(size: Size) -> [u8; 8] {
    // The width is the lower half, so it comes first.
    (u64::from(size.height) << 32 | u64::from(size.width)).to_le_bytes()
}

impl Wish {
    /// As it is sent.
    #[must_use]
    pub fn write(&self) -> Message {
        let which = match self.which {
            Which::Exact => 0,
            Which::Near => 1,
            Which::Soon => 2,
        };
        let shown = self.shown.map(|own| own.nanos().to_le_bytes());
        message(&[
            &[1],
            &self.number.to_le_bytes(),
            &self.at.nanos().to_le_bytes(),
            &size_bytes(self.size),
            &[self.buffer.0, which, self.turn.0, u8::from(self.scales.is_even), self.scales.span],
            &[u8::from(shown.is_some())],
            &shown.unwrap_or_default(),
        ])
    }

    fn read(rest: &mut Reader<'_>) -> Result<Self, Malformed> {
        let (number, at, size) = (rest.u64()?, rest.time()?, rest.size()?);
        let buffer = rest.buffer()?;
        let which = match rest.byte()? {
            0 => Which::Exact,
            1 => Which::Near,
            2 => Which::Soon,
            _ => return Err(Malformed),
        };
        let turn = rest.quarters()?;
        let is_even = match rest.byte()? {
            0 => false,
            1 => true,
            _ => return Err(Malformed),
        };
        let span = rest.byte()?;
        if usize::from(span) >= SPANS.len() {
            return Err(Malformed);
        }
        let scales = Scales { is_even, span };
        let shown = match rest.byte()? {
            0 => None,
            1 => Some(rest.time()?),
            _ => return Err(Malformed),
        };
        Ok(Self { number, at, which, buffer, size, turn, scales, shown })
    }
}

impl Reason {
    /// Every reason; its place is its number in a message.
    const ALL: [Self; 5] =
        [Self::Unreadable, Self::NoFilm, Self::Unsupported, Self::Damaged, Self::TooMuch];

    fn number(self) -> u8 {
        match self {
            Self::Unreadable => 0,
            Self::NoFilm => 1,
            Self::Unsupported => 2,
            Self::Damaged => 3,
            Self::TooMuch => 4,
        }
    }
}

impl Answer {
    /// As it is sent.
    #[must_use]
    pub fn write(&self) -> Message {
        match self {
            Self::Film { size, length, drawn_of } => message(&[
                &[1],
                &size_bytes(*size),
                &length.nanos().to_le_bytes(),
                &drawn_of.map_or(0, Rate::get).to_le_bytes(),
            ]),
            Self::Shown { number, buffer, size, from, until } => message(&[
                &[2],
                &number.to_le_bytes(),
                &[buffer.0],
                &size_bytes(*size),
                &from.nanos().to_le_bytes(),
                &until.nanos().to_le_bytes(),
            ]),
            Self::Failed { number, reason } => {
                message(&[&[3], &number.to_le_bytes(), &[reason.number()]])
            }
            Self::Busy { number, left } => {
                message(&[&[4], &number.to_le_bytes(), &left.to_le_bytes()])
            }
            Self::Same { number } => message(&[&[5], &number.to_le_bytes()]),
            Self::Glimpse { number, is_there } => {
                message(&[&[6], &number.to_le_bytes(), &[u8::from(*is_there)]])
            }
            Self::Alone => message(&[&[7]]),
            Self::Slow => message(&[&[13]]),
            Self::More => message(&[&[14]]),
        }
    }

    /// # Errors
    /// Where it is no answer, or not written as [`Self::write`] does.
    pub fn read(message: &Message) -> Result<Self, Malformed> {
        let mut rest = Reader(message);
        let own = match rest.byte()? {
            1 => {
                let (size, length) = (rest.size()?, rest.time()?);
                let drawn_of = match rest.u32()? {
                    0 => None,
                    own => Some(Rate::new(own).ok_or(Malformed)?),
                };
                Self::Film { size, length, drawn_of }
            }
            2 => {
                let (number, buffer, size) = (rest.u64()?, rest.buffer()?, rest.size()?);
                let (from, until) = (rest.time()?, rest.time()?);
                if until <= from {
                    return Err(Malformed);
                }
                Self::Shown { number, buffer, size, from, until }
            }
            3 => {
                let number = rest.u64()?;
                Self::Failed { number, reason: rest.reason()? }
            }
            4 => Self::Busy { number: rest.u64()?, left: rest.u32()? },
            5 => Self::Same { number: rest.u64()? },
            6 => {
                let number = rest.u64()?;
                let is_there = match rest.byte()? {
                    0 => false,
                    1 => true,
                    _ => return Err(Malformed),
                };
                Self::Glimpse { number, is_there }
            }
            7 => Self::Alone,
            13 => Self::Slow,
            14 => Self::More,
            _ => return Err(Malformed),
        };
        rest.end()?;
        Ok(own)
    }
}
