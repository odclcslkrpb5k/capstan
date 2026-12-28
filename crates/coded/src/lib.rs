//! A picture of H.264 as a graphics processor takes it: numbers that the helper read, and where the coded blocks lie. The helper writes it,
//! and the one that has the driver reads it: `docs/plan.md`, section 7.
//!
//! What a film says reaches the driver as this and in no other way. So a [`Job`] has only what the format allows: each number has its bounds,
//! a picture that is named exists, and blocks lie within what was sent. [`Job::pass`] names each field and its bounds once, for writing and for
//! reading: neither side can hold for right what the other does not, and what is out of bounds is not even sent.
//! Only what such processors decode can be said: 8 bits, and colour for each four pixels.

mod call;
pub mod hevc;

use std::ops::RangeInclusive;

pub use call::{Call, Codec, Made, Start};

/// Pictures that the processor holds: the 16 that others can be made of at the most, the one that is made, and some that are still copied.
pub const SURFACES: u8 = 20;

/// Macroblocks of 16 by 16 pixels in a row or a column at the most: 4096 pixels, which is what such processors take.
pub const MOST_ACROSS: u16 = 256;

/// Slices of a picture at the most. The format allows one for each macroblock, and encoders make some dozens.
pub const MOST_SLICES: usize = 1024;

/// Frames that a picture can be made of (H.264, A.3.1).
pub const MOST_HELD: usize = 16;

/// The longest list that a slice chooses from: both fields of [`MOST_HELD`] frames.
pub const MOST_CHOICES: usize = 32;

/// Coded blocks of one picture at the most, in bytes: more than the pixels of the largest take as they are.
pub const MOST_BYTES: u32 = 32 << 20;

/// Bytes that a number takes. Each takes the same, so that none says how long it is.
const NUMBER: usize = 4;

/// The largest quantizer (`QP`, 7.4.2.2), for 8 bits.
const COARSEST: i32 = 51;

/// Not a job, or one with a number that is out of bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed;

impl std::fmt::Display for Malformed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not a picture that can be decoded")
    }
}

impl std::error::Error for Malformed {}

/// Numbers that go one way or the other: each is written, or replaced by what is read.
trait Pass {
    fn number(&mut self, own: i32) -> Result<i32, Malformed>;

    /// One that has to be within bounds, whichever way it goes.
    fn within<T>(&mut self, own: &mut T, bounds: RangeInclusive<i32>) -> Result<(), Malformed>
    where
        T: Copy + TryFrom<i32> + TryInto<i32>,
    {
        let given = (*own).try_into().map_err(|_error| Malformed)?;
        let is_right = |own: &i32| bounds.contains(own);
        let sent = Some(given).filter(is_right).or(self.is_reading().then_some(0));
        let come = self.number(sent.ok_or(Malformed)?)?;
        let come = Some(come).filter(is_right).ok_or(Malformed)?;
        *own = T::try_from(come).map_err(|_error| Malformed)?;
        Ok(())
    }

    fn flag(&mut self, own: &mut bool) -> Result<(), Malformed> {
        let mut number = u8::from(*own);
        self.within(&mut number, 0..=1)?;
        *own = number == 1;
        Ok(())
    }

    /// One of some that are known.
    fn one_of<T: Copy + PartialEq>(&mut self, own: &mut T, all: &[T]) -> Result<(), Malformed> {
        let mut at = all.iter().position(|one| one == own).ok_or(Malformed)?;
        self.within(&mut at, 0..=i32::MAX)?;
        *own = *all.get(at).ok_or(Malformed)?;
        Ok(())
    }

    /// How many there are, and then each.
    fn some<T: Default>(
        &mut self,
        own: &mut Vec<T>,
        most: usize,
        mut each: impl FnMut(&mut Self, &mut T) -> Result<(), Malformed>,
    ) -> Result<(), Malformed> {
        let mut count = own.len();
        self.within(&mut count, 0..=i32::try_from(most).unwrap_or(i32::MAX))?;
        // No more room than what has come can fill: `each` fails where nothing is left.
        own.truncate(count);
        for at in 0..count {
            if own.len() == at {
                own.try_reserve(1).map_err(|_error| Malformed)?;
                own.push(T::default());
            }
            each(self, own.get_mut(at).ok_or(Malformed)?)?;
        }
        Ok(())
    }

    fn is_reading(&self) -> bool;
}

struct Writer(Vec<u8>);

impl Pass for Writer {
    fn number(&mut self, own: i32) -> Result<i32, Malformed> {
        self.0.try_reserve(NUMBER).map_err(|_error| Malformed)?;
        self.0.extend(own.to_le_bytes());
        Ok(own)
    }

    fn is_reading(&self) -> bool {
        false
    }
}

struct Reader<'a>(&'a [u8]);

impl Pass for Reader<'_> {
    fn number(&mut self, _own: i32) -> Result<i32, Malformed> {
        let (own, rest) = self.0.split_first_chunk::<NUMBER>().ok_or(Malformed)?;
        self.0 = rest;
        Ok(i32::from_le_bytes(*own))
    }

    fn is_reading(&self) -> bool {
        true
    }
}

/// Which lines of a frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lines {
    #[default]
    All,
    Upper,
    Lower,
}

const LINES: [Lines; 3] = [Lines::All, Lines::Upper, Lines::Lower];

/// How the order of pictures is told (`pic_order_cnt_type`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Order {
    /// Each tells it.
    #[default]
    Told,
    /// By a count, and what each says besides.
    Counted,
    /// By a count alone.
    Silent,
    /// As they come.
    Same,
}

const ORDERS: [Order; 4] = [Order::Told, Order::Counted, Order::Silent, Order::Same];

/// What a slice is made of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    /// Its own picture (I).
    #[default]
    Own,
    /// One other for each block (P).
    One,
    /// Up to two (B).
    Two,
}

const KINDS: [Kind; 3] = [Kind::Own, Kind::One, Kind::Two];

/// How edges are smoothed (`disable_deblocking_filter_idc`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Smoothing {
    #[default]
    All,
    Not,
    /// Not the edges of the slice.
    Inside,
}

const SMOOTHINGS: [Smoothing; 3] = [Smoothing::All, Smoothing::Not, Smoothing::Inside];

/// A picture that is to be decoded, or one field of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Job {
    pub sequence: Sequence,
    pub parameters: Parameters,
    /// Which of the [`SURFACES`] it is put into.
    pub surface: u8,
    /// Its own number (`frame_num`).
    pub number: u16,
    pub lines: Lines,
    /// When its upper and its lower field are shown.
    pub order: [i32; 2],
    /// Others are made of it.
    pub is_used: bool,
    /// What it can be made of.
    pub held: Vec<Held>,
    pub slices: Vec<Slice>,
}

/// What is the same for many pictures (7.4.2.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each is a flag of the header")]
pub struct Sequence {
    /// In macroblocks.
    pub across: u16,
    pub down: u16,
    /// The most frames that are held.
    pub frames: u8,
    pub has_gaps: bool,
    /// There are only frames, no fields.
    pub is_whole: bool,
    /// Pairs of macroblocks may be of one field each.
    pub is_mixed: bool,
    pub is_coarse: bool,
    /// Blocks made of two others are of 8 by 8 at the least (A.3.3).
    pub is_large: bool,
    /// Bits of a frame's number, and of its order if that is told.
    pub number_bits: u8,
    pub order_bits: u8,
    pub order: Order,
}

/// What some pictures share (7.4.2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each is a flag of the header")]
pub struct Parameters {
    pub is_arithmetic: bool,
    pub has_order: bool,
    pub is_weighted: bool,
    /// Of slices made of two: 0 none, 1 told, 2 by distance.
    pub weighting: u8,
    pub quantizer: i8,
    pub switching: i8,
    /// For each colour.
    pub offsets: [i8; 2],
    pub has_smoothing: bool,
    pub is_strict: bool,
    pub has_spares: bool,
    pub has_large: bool,
    /// Weights of coefficients, row by row.
    pub small: [[u8; 16]; 6],
    pub large: [[u8; 64]; 2],
}

impl Default for Parameters {
    fn default() -> Self {
        Self {
            is_arithmetic: false,
            has_order: false,
            is_weighted: false,
            weighting: 0,
            quantizer: 0,
            switching: 0,
            offsets: [0; 2],
            has_smoothing: false,
            is_strict: false,
            has_spares: false,
            has_large: false,
            small: [[0; 16]; 6],
            large: [[0; 64]; 2],
        }
    }
}

/// A frame that is held, or fields of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub surface: u8,
    /// Its number, or its place if it is held for long.
    pub number: u16,
    /// Of which fields others can be made: `All` for both.
    pub lines: Lines,
    pub is_long: bool,
    pub order: [i32; 2],
}

/// One of those that a slice chooses from: which of [`Job::held`], and which lines of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Choice {
    pub held: u8,
    pub lines: Lines,
    /// What it is multiplied with, and what is added: for brightness and the two colours.
    pub weights: [[i16; 2]; 3],
}

/// Some macroblocks in a row (7.4.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Slice {
    /// Where its unit begins among the coded blocks, and how long it is.
    pub at: u32,
    pub length: u32,
    /// Its macroblocks begin after so many bits, the unit's first byte among them.
    pub skip: u16,
    /// Its first macroblock, or pair of them.
    pub first: u16,
    pub kind: Kind,
    pub is_spatial: bool,
    pub lists: [Vec<Choice>; 2],
    /// Weights count, and have so many bits after the point: for brightness and colour.
    pub is_weighted: bool,
    pub bits: [u8; 2],
    /// Which of three tables the likelihood of numbers begins with (`cabac_init_idc`).
    pub table: u8,
    pub quantizer: i8,
    pub smoothing: Smoothing,
    /// Halves of what is added to the quantizer to find how much is smoothed.
    pub smooth: [i8; 2],
}

/// Any time a picture can have.
const ANY: RangeInclusive<i32> = i32::MIN..=i32::MAX;

/// A number of 16 bits.
const SHORT: RangeInclusive<i32> = 0..=0xFFFF;

impl Job {
    /// As it is sent.
    ///
    /// # Errors
    /// Where it has a number that is out of bounds, or there is no memory.
    pub fn write(mut self) -> Result<Vec<u8>, Malformed> {
        let mut to = Writer(Vec::new());
        self.pass(&mut to)?;
        Ok(to.0)
    }

    /// # Errors
    /// Where it is not what [`Job::write`] makes, or its blocks are not all within so many bytes.
    pub fn read(bytes: &[u8], coded: u32) -> Result<Self, Malformed> {
        let mut from = Reader(bytes);
        let mut own = Self::default();
        own.pass(&mut from)?;
        let is_there = |own: &Slice| own.at.checked_add(own.length).is_some_and(|end| end <= coded);
        (from.0.is_empty() && own.slices.iter().all(is_there)).then_some(own).ok_or(Malformed)
    }

    /// Every field, and what it can be.
    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        self.sequence.pass(to)?;
        self.parameters.pass(to)?;
        to.within(&mut self.surface, surfaces())?;
        to.within(&mut self.number, SHORT)?;
        to.one_of(&mut self.lines, &LINES)?;
        for own in &mut self.order {
            to.within(own, ANY)?;
        }
        to.flag(&mut self.is_used)?;
        to.some(&mut self.held, MOST_HELD, |to, own| own.pass(to))?;
        let is_field = self.lines != Lines::All;
        // Only the other field of a frame can be made of the one before.
        let is_itself = self.held.iter().any(|own| own.surface == self.surface);
        if (is_field && self.sequence.is_whole) || (is_itself && !is_field) {
            return Err(Malformed);
        }
        let blocks = u32::from(self.sequence.across).saturating_mul(self.sequence.down.into());
        let among = Among { held: &self.held, is_field };
        to.some(&mut self.slices, MOST_SLICES, |to, own| own.pass(to, blocks, among))?;
        // Nothing to do is no job.
        if self.slices.is_empty() { Err(Malformed) } else { Ok(()) }
    }
}

fn surfaces() -> RangeInclusive<i32> {
    0..=i32::from(SURFACES).saturating_sub(1)
}

impl Sequence {
    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        to.within(&mut self.across, 1..=MOST_ACROSS.into())?;
        to.within(&mut self.down, 1..=MOST_ACROSS.into())?;
        to.within(&mut self.frames, 0..=16)?;
        to.flag(&mut self.has_gaps)?;
        to.flag(&mut self.is_whole)?;
        to.flag(&mut self.is_mixed)?;
        to.flag(&mut self.is_coarse)?;
        to.flag(&mut self.is_large)?;
        // (7.4.2.1.1.) The second counts only where the order is told.
        to.within(&mut self.number_bits, 4..=16)?;
        to.within(&mut self.order_bits, 4..=16)?;
        to.one_of(&mut self.order, &ORDERS)
    }
}

impl Parameters {
    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        to.flag(&mut self.is_arithmetic)?;
        to.flag(&mut self.has_order)?;
        to.flag(&mut self.is_weighted)?;
        to.within(&mut self.weighting, 0..=2)?;
        to.within(&mut self.quantizer, 0..=COARSEST)?;
        to.within(&mut self.switching, 0..=COARSEST)?;
        for own in &mut self.offsets {
            to.within(own, -12..=12)?;
        }
        to.flag(&mut self.has_smoothing)?;
        to.flag(&mut self.is_strict)?;
        to.flag(&mut self.has_spares)?;
        to.flag(&mut self.has_large)?;
        // A weight of nothing cannot be written in a film.
        for own in self.small.iter_mut().flatten().chain(self.large.iter_mut().flatten()) {
            to.within(own, 1..=255)?;
        }
        Ok(())
    }
}

impl Held {
    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        to.within(&mut self.surface, surfaces())?;
        to.within(&mut self.number, SHORT)?;
        to.one_of(&mut self.lines, &LINES)?;
        to.flag(&mut self.is_long)?;
        for own in &mut self.order {
            to.within(own, ANY)?;
        }
        Ok(())
    }
}

impl Slice {
    /// `blocks` macroblocks has the frame.
    fn pass(&mut self, to: &mut impl Pass, blocks: u32, among: Among<'_>) -> Result<(), Malformed> {
        let most = i32::try_from(MOST_BYTES).unwrap_or(i32::MAX);
        to.within(&mut self.at, 0..=most)?;
        to.within(&mut self.length, 1..=most)?;
        to.within(&mut self.skip, 8..=0xFFFF)?;
        if u32::from(self.skip) >= self.length.saturating_mul(8) {
            return Err(Malformed);
        }
        to.within(&mut self.first, 0..=last(blocks))?;
        to.one_of(&mut self.kind, &KINDS)?;
        to.flag(&mut self.is_spatial)?;
        to.flag(&mut self.is_weighted)?;
        for own in &mut self.bits {
            to.within(own, 0..=7)?;
        }
        let is_weighted = self.is_weighted;
        let lists = match self.kind {
            Kind::Own => 0,
            Kind::One => 1,
            Kind::Two => 2,
        };
        for (at, list) in self.lists.iter_mut().enumerate() {
            let most = if at < lists { MOST_CHOICES } else { 0 };
            to.some(list, most, |to, own| own.pass(to, among, is_weighted))?;
            // It has to be made of something.
            if at < lists && list.is_empty() {
                return Err(Malformed);
            }
        }
        to.within(&mut self.table, 0..=2)?;
        to.within(&mut self.quantizer, 0..=COARSEST)?;
        to.one_of(&mut self.smoothing, &SMOOTHINGS)?;
        for own in &mut self.smooth {
            to.within(own, -6..=6)?;
        }
        Ok(())
    }
}

/// The number of the last of so many. Below nothing if there are none.
fn last(count: u32) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX).saturating_sub(1)
}

/// What a slice can choose from: a field from fields, and a frame from frames.
#[derive(Clone, Copy)]
struct Among<'a> {
    held: &'a [Held],
    is_field: bool,
}

impl Choice {
    fn pass(
        &mut self,
        to: &mut impl Pass,
        among: Among<'_>,
        is_weighted: bool,
    ) -> Result<(), Malformed> {
        to.within(&mut self.held, 0..=i32::from(u8::MAX))?;
        to.one_of(&mut self.lines, &LINES)?;
        let held = among.held.get(usize::from(self.held)).ok_or(Malformed)?.lines;
        let is_there = held == Lines::All || held == self.lines;
        if !is_there || among.is_field != (self.lines != Lines::All) {
            return Err(Malformed);
        }
        if is_weighted {
            for [times, more] in &mut self.weights {
                // 128 is one, where that is not said and has 7 bits after the point (7.4.3.2).
                to.within(times, -128..=128)?;
                to.within(more, -128..=127)?;
            }
        } else if self.weights != [[0; 2]; 3] {
            return Err(Malformed);
        }
        Ok(())
    }
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// How many bytes the slices of [`job`] are within.
    const CODED: u32 = 300;

    /// A picture of 720 by 576, made of two others.
    fn job() -> Job {
        let choice = |held| Choice { held, lines: Lines::All, weights: [[32, -3]; 3] };
        let held = |surface| Held { surface, number: 7, order: [-4, i32::MAX], ..Held::default() };
        let slice = |at, first| Slice {
            at,
            length: 100,
            skip: 40,
            first,
            kind: Kind::Two,
            is_weighted: true,
            bits: [5, 5],
            lists: [vec![choice(0), choice(1)], vec![choice(1)]],
            quantizer: 30,
            smooth: [-6, 6],
            ..Slice::default()
        };
        Job {
            sequence: Sequence {
                across: 45,
                down: 36,
                frames: 4,
                is_whole: true,
                number_bits: 4,
                order_bits: 16,
                ..Sequence::default()
            },
            parameters: Parameters {
                quantizer: 26,
                small: [[16; 16]; 6],
                large: [[16; 64]; 2],
                ..Parameters::default()
            },
            surface: 2,
            held: vec![held(0), held(19)],
            slices: vec![slice(0, 0), slice(200, 1619)],
            ..Job::default()
        }
    }

    #[test]
    fn a_job_arrives_as_it_was_sent() {
        let own = job();
        assert_eq!(Job::read(&own.clone().write().unwrap(), CODED), Ok(own));
    }

    /// Neither is it sent, nor would it be believed if somebody else sent it: the bounds are the same ones.
    #[test]
    fn what_the_format_does_not_allow_cannot_be_sent() {
        type Change = fn(&mut Job);
        let wrong: [(&str, Change); 18] = [
            ("no width", |own| own.sequence.across = 0),
            ("too wide", |own| own.sequence.across = MOST_ACROSS + 1),
            ("no such surface", |own| own.surface = SURFACES),
            ("held where nothing is", |own| own.held[1].surface = SURFACES),
            ("too many held", |own| own.held = vec![own.held[0]; MOST_HELD + 1]),
            ("made of itself", |own| own.surface = 19),
            ("a field where are none", |own| own.lines = Lines::Upper),
            ("no slices", |own| own.slices.clear()),
            ("a slice behind the picture", |own| own.slices[1].first = 45 * 36),
            ("an empty slice", |own| own.slices[0].length = 0),
            ("a slice that is all header", |own| own.slices[0].skip = 800),
            ("made of one that is not held", |own| own.slices[0].lists[0][1].held = 2),
            ("a field of a frame", |own| own.slices[0].lists[0][1].lines = Lines::Upper),
            ("made of a field that is gone", |own| own.held[0].lines = Lines::Lower),
            ("made of nothing", |own| own.slices[0].lists[1].clear()),
            ("made of others and not", |own| own.slices[0].kind = Kind::Own),
            ("weights that do not count", |own| own.slices[0].is_weighted = false),
            ("coefficients that weigh nothing", |own| own.parameters.small[5][15] = 0),
        ];
        for (name, change) in wrong {
            let mut own = job();
            change(&mut own);
            assert_eq!(own.write(), Err(Malformed), "{name}");
        }
    }

    #[test]
    fn blocks_lie_within_what_was_sent() {
        let bytes = job().write().unwrap();
        assert!(Job::read(&bytes, CODED).is_ok());
        assert_eq!(Job::read(&bytes, CODED - 1), Err(Malformed));
    }

    #[test]
    fn a_job_that_is_cut_or_too_long_is_none() {
        let mut bytes = job().write().unwrap();
        for end in 0..bytes.len() {
            assert_eq!(Job::read(&bytes[..end], CODED), Err(Malformed), "{end}");
        }
        bytes.push(0);
        assert_eq!(Job::read(&bytes, CODED), Err(Malformed));
    }

    proptest! {
        /// With any number replaced it is refused, or is a job that can be sent, and is the same then.
        #[test]
        fn whatever_is_read_can_be_sent(
            changes in prop::collection::vec((any::<prop::sample::Index>(), -3..300_i32), 1..4),
        ) {
            let mut bytes = job().write().unwrap();
            for (at, own) in changes {
                let at = at.index(bytes.len() / NUMBER) * NUMBER;
                bytes[at..at + NUMBER].copy_from_slice(&own.to_le_bytes());
            }
            if let Ok(own) = Job::read(&bytes, CODED) {
                prop_assert_eq!(own.write(), Ok(bytes));
            }
        }

        #[test]
        fn any_bytes_are_read_or_refused(bytes in prop::collection::vec(any::<u8>(), 0..3000)) {
            drop(Job::read(&bytes, CODED));
        }
    }
}
