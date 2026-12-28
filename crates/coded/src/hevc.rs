//! A picture of HEVC as a graphics processor takes it: as [`crate::Job`] is for H.264, with the same rule. What a number can be is said once, in
//! `pass`, for the one that writes and the one that reads. Paragraphs are those of ITU-T H.265.
//!
//! Only what such processors decode can be said (profiles Main and Main 10): 8 or 10 bits, and colour for each four pixels.

use std::ops::RangeInclusive;

use crate::{ANY, KINDS, Kind, MOST_BYTES, MOST_SLICES, Malformed, Pass, Reader};
use crate::{Writer, last, surfaces};

/// Pictures that one can be made of, or that are held for later ones (A.4.2): 16 with the one that is made.
pub const MOST_HELD: usize = 15;

/// The longest list that a slice chooses from, as VA-API has room for it. (The format allows 16, with one of them twice.)
pub const MOST_CHOICES: usize = 15;

/// Columns and rows of tiles at the most (A.4.1).
pub const MOST_TILES: [usize; 2] = [20, 22];

/// Pixels in a row or a column at the most: as many as for H.264, whose macroblocks have 16.
pub const MOST_PIXELS: i32 = 4096;

/// The largest step of a quantizer (`QpY`, 7.4.9.14).
const COARSEST: i32 = 51;

/// The finest at 10 bits, which has 12 more below nothing (`QpBdOffset`, 7.4.3.2.1).
const FINEST: i32 = -12;

/// What can be added to a colour's steps (7.4.3.3.1).
const COLOUR_STEPS: RangeInclusive<i32> = -12..=12;

/// A picture that is to be decoded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Job {
    pub sequence: Sequence,
    pub settings: Settings,
    pub surface: u8,
    /// When it is shown (`PicOrderCntVal`).
    pub order: i32,
    /// A film can be entered at it; and all begins anew with it.
    pub is_entry: bool,
    pub is_anew: bool,
    pub held: Vec<Held>,
    pub slices: Vec<Slice>,
}

/// What is the same for many pictures (7.4.3.2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each is a flag of the header")]
pub struct Sequence {
    /// In pixels, with those that are not shown.
    pub width: u16,
    pub height: u16,
    /// Samples have 10 bits, and not 8.
    pub is_deep: bool,
    /// Bits of the lower part of when a picture is shown.
    pub time_bits: u8,
    /// The most pictures that are held, the one that is made among them.
    pub frames: u8,
    /// Pictures come in the order in which they are shown.
    pub is_in_order: bool,
    /// Squares, as powers of two: the least and the largest that are predicted, and that are transformed.
    pub blocks: [u8; 2],
    pub transforms: [u8; 2],
    /// How often a square may be split for its transforms: one made of others, and any other.
    pub splits: [u8; 2],
    pub is_uneven: bool,
    pub has_offsets: bool,
    pub has_old_vectors: bool,
    pub is_smooth: bool,
    pub has_long: bool,
    /// How many sets of pictures, and of those long before, slices can name.
    pub sets: u8,
    pub listed: u8,
    pub stored: Option<Stored>,
}

/// Samples that are stored as they are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stored {
    pub depths: [u8; 2],
    /// The least and the largest square, as powers of two.
    pub sizes: [u8; 2],
    pub is_kept: bool,
}

/// What some pictures share (7.4.3.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each is a flag of the header")]
pub struct Settings {
    pub has_parts: bool,
    pub says_output: bool,
    pub more_bits: u8,
    pub hides_signs: bool,
    pub says_codes: bool,
    pub says_orders: bool,
    pub counts: [u8; 2],
    pub step: i8,
    pub is_alone: bool,
    pub has_skips: bool,
    /// How often a square is split before the parts have steps of their own, if any have.
    pub step_depth: Option<u8>,
    pub colour_steps: [i8; 2],
    pub says_colour_steps: bool,
    /// Of slices of one list, and of two.
    pub is_weighted: [bool; 2],
    pub is_exact: bool,
    pub is_rows_apart: bool,
    pub is_across_slices: bool,
    pub is_across_tiles: bool,
    pub says_strengths: bool,
    pub strengths: Strengths,
    pub has_more: bool,
    pub apart: u8,
    /// How wide tiles are, and how high, in the largest squares: one of each if there are none.
    pub tiles: [Vec<u16>; 2],
    pub weights: Option<Box<Weights>>,
}

/// How strong the filters of edges are (7.4.7.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Strengths {
    pub is_off: bool,
    pub offsets: [i8; 2],
}

/// Weights of coefficients, row by row (7.4.5): of light and both colours, and of the same in blocks made of others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weights {
    pub small: [[u8; 16]; 6],
    pub middle: [[u8; 64]; 6],
    pub large: [[u8; 64]; 6],
    /// Of light alone.
    pub largest: [[u8; 64]; 2],
    /// The first ones of the two sizes before.
    pub large_first: [u8; 6],
    pub largest_first: [u8; 2],
}

/// A weight that changes nothing (7.4.5).
const EVEN: u8 = 16;

impl Default for Weights {
    fn default() -> Self {
        Self {
            small: [[EVEN; 16]; 6],
            middle: [[EVEN; 64]; 6],
            large: [[EVEN; 64]; 6],
            largest: [[EVEN; 64]; 2],
            large_first: [EVEN; 6],
            largest_first: [EVEN; 2],
        }
    }
}

/// A picture that is held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub surface: u8,
    pub order: i32,
    pub is_long: bool,
    /// This one can be made of it: others are only held for later ones.
    pub is_used: bool,
}

/// One of those that a slice chooses from: which of [`Job::held`]; what it is multiplied with, and what is added in steps of 8 bits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Choice {
    pub held: u8,
    pub weights: [[i16; 2]; 3],
}

/// Some squares in a row (7.4.7.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each is a flag of the header")]
pub struct Slice {
    /// Where its unit begins among the coded blocks, and how long it is.
    pub at: u32,
    pub length: u32,
    /// Its squares begin after so many bytes, of which so many only guard others.
    pub skip: u16,
    pub guards: u16,
    pub first: u16,
    /// It depends on the one before.
    pub is_part: bool,
    /// How many parts it has after the first, for tiles or rows.
    pub parts: u16,
    pub kind: Kind,
    pub lists: [Vec<Choice>; 2],
    pub is_weighted: bool,
    /// Bits after the point of weights: of light, and of colours.
    pub bits: [u8; 2],
    /// Bits of its header that name the pictures near to it.
    pub near_bits: u16,
    pub has_offsets: [bool; 2],
    pub step: i8,
    pub colour_steps: [i8; 2],
    pub strengths: Strengths,
    pub is_across: bool,
    pub has_no_second: bool,
    pub has_other_codes: bool,
    /// Whose vectors are used again: a list, and a place in it.
    pub old: Option<[u8; 2]>,
    /// Vectors to choose from: none if it is made of its own picture alone.
    pub choices: u8,
}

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

    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        self.sequence.pass(to)?;
        let squares = self.sequence.squares();
        self.settings.pass(to, squares)?;
        to.within(&mut self.surface, surfaces())?;
        to.within(&mut self.order, ANY)?;
        to.flag(&mut self.is_entry)?;
        to.flag(&mut self.is_anew)?;
        to.some(&mut self.held, MOST_HELD, |to, own| own.pass(to))?;
        if self.held.iter().any(|own| own.surface == self.surface) {
            return Err(Malformed);
        }
        let count = u32::from(squares[0]).saturating_mul(squares[1].into());
        let held = &self.held;
        to.some(&mut self.slices, MOST_SLICES, |to, own| own.pass(to, count, held))?;
        // The first is of no other, and nothing to do is no job.
        let is_right = self.slices.first().is_some_and(|own| !own.is_part);
        is_right.then_some(()).ok_or(Malformed)
    }
}

/// Something that may be missing: whether it is there, and then what it is.
fn maybe<P: Pass, T: Default>(
    to: &mut P,
    own: &mut Option<T>,
    mut each: impl FnMut(&mut P, &mut T) -> Result<(), Malformed>,
) -> Result<(), Malformed> {
    let mut is_there = own.is_some();
    to.flag(&mut is_there)?;
    *own = if is_there { Some(own.take().unwrap_or_default()) } else { None };
    own.as_mut().map_or(Ok(()), |own| each(to, own))
}

/// Two powers of two, the second not less than the first.
fn sizes(to: &mut impl Pass, own: &mut [u8; 2], least: i32, most: i32) -> Result<(), Malformed> {
    let [small, large] = own;
    to.within(small, least..=most)?;
    to.within(large, i32::from(*small)..=most)
}

impl Sequence {
    /// The largest squares in a row and in a column.
    fn squares(&self) -> [u16; 2] {
        let side = 1_u16.checked_shl(self.blocks[1].into()).unwrap_or(u16::MAX);
        [self.width, self.height].map(|own| own.div_ceil(side))
    }

    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        to.within(&mut self.width, 8..=MOST_PIXELS)?;
        to.within(&mut self.height, 8..=MOST_PIXELS)?;
        to.flag(&mut self.is_deep)?;
        to.within(&mut self.time_bits, 4..=16)?;
        to.within(&mut self.frames, 1..=16)?;
        to.flag(&mut self.is_in_order)?;
        // (7.4.3.2.1.) The largest are of 16 to 64 pixels, and transforms of 32 at the most, and less than the least square at the least.
        sizes(to, &mut self.blocks, 3, 6)?;
        sizes(to, &mut self.transforms, 2, 5)?;
        let [least, largest] = self.blocks;
        let is_whole = |own: u16| own.is_multiple_of(1_u16.checked_shl(least.into()).unwrap_or(0));
        if largest < 4
            || self.transforms[0] >= least
            || self.transforms[1] > largest
            || !is_whole(self.width)
            || !is_whole(self.height)
        {
            return Err(Malformed);
        }
        let deep = i32::from(largest.saturating_sub(self.transforms[0]));
        for own in &mut self.splits {
            to.within(own, 0..=deep)?;
        }
        to.flag(&mut self.is_uneven)?;
        to.flag(&mut self.has_offsets)?;
        to.flag(&mut self.has_old_vectors)?;
        to.flag(&mut self.is_smooth)?;
        to.flag(&mut self.has_long)?;
        to.within(&mut self.sets, 0..=64)?;
        to.within(&mut self.listed, 0..=32)?;
        let depth = if self.is_deep { 10 } else { 8 };
        maybe(to, &mut self.stored, |to, own| {
            for bits in &mut own.depths {
                to.within(bits, 1..=depth)?;
            }
            sizes(to, &mut own.sizes, i32::from(least).min(5), i32::from(largest).min(5))?;
            to.flag(&mut own.is_kept)
        })
    }
}

impl Strengths {
    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        to.flag(&mut self.is_off)?;
        for own in &mut self.offsets {
            to.within(own, -6..=6)?;
        }
        Ok(())
    }
}

impl Settings {
    fn pass(&mut self, to: &mut impl Pass, squares: [u16; 2]) -> Result<(), Malformed> {
        to.flag(&mut self.has_parts)?;
        to.flag(&mut self.says_output)?;
        to.within(&mut self.more_bits, 0..=7)?;
        to.flag(&mut self.hides_signs)?;
        to.flag(&mut self.says_codes)?;
        to.flag(&mut self.says_orders)?;
        for own in &mut self.counts {
            to.within(own, 1..=15)?;
        }
        to.within(&mut self.step, FINEST..=COARSEST)?;
        to.flag(&mut self.is_alone)?;
        to.flag(&mut self.has_skips)?;
        maybe(to, &mut self.step_depth, |to, own| to.within(own, 0..=3))?;
        for own in &mut self.colour_steps {
            to.within(own, COLOUR_STEPS)?;
        }
        to.flag(&mut self.says_colour_steps)?;
        for own in &mut self.is_weighted {
            to.flag(own)?;
        }
        to.flag(&mut self.is_exact)?;
        to.flag(&mut self.is_rows_apart)?;
        to.flag(&mut self.is_across_slices)?;
        to.flag(&mut self.is_across_tiles)?;
        to.flag(&mut self.says_strengths)?;
        self.strengths.pass(to)?;
        to.flag(&mut self.has_more)?;
        to.within(&mut self.apart, 2..=6)?;
        for ((own, most), all) in self.tiles.iter_mut().zip(MOST_TILES).zip(squares) {
            to.some(own, most, |to, own| to.within(own, 1..=all.into()))?;
            // They are the picture, no more and no less.
            if own.iter().try_fold(0_u16, |sum, own| sum.checked_add(*own)) != Some(all) {
                return Err(Malformed);
            }
        }
        maybe(to, &mut self.weights, |to, own| own.pass(to))
    }
}

impl Weights {
    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        let all = self.small.iter_mut().flatten();
        let all = all.chain(self.middle.iter_mut().flatten());
        let all = all.chain(self.large.iter_mut().flatten());
        let all = all.chain(self.largest.iter_mut().flatten());
        for own in all.chain(&mut self.large_first).chain(&mut self.largest_first) {
            // Nothing is no weight (7.4.5).
            to.within(own, 1..=255)?;
        }
        Ok(())
    }
}

impl Held {
    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        to.within(&mut self.surface, surfaces())?;
        to.within(&mut self.order, ANY)?;
        to.flag(&mut self.is_long)?;
        to.flag(&mut self.is_used)
    }
}

impl Slice {
    /// `count` squares has the picture.
    fn pass(&mut self, to: &mut impl Pass, count: u32, held: &[Held]) -> Result<(), Malformed> {
        let most = i32::try_from(MOST_BYTES).unwrap_or(i32::MAX);
        to.within(&mut self.at, 0..=most)?;
        to.within(&mut self.length, 1..=most)?;
        // The two bytes of its kind are among them, and as many guards as there can be: one after each two bytes.
        to.within(&mut self.skip, 3..=0xFFFF)?;
        to.within(&mut self.guards, 0..=i32::from(self.skip / 3))?;
        if u32::from(self.skip) >= self.length {
            return Err(Malformed);
        }
        to.within(&mut self.first, 0..=last(count))?;
        to.flag(&mut self.is_part)?;
        to.within(&mut self.parts, 0..=last(count))?;
        to.one_of(&mut self.kind, &KINDS)?;
        to.flag(&mut self.is_weighted)?;
        for own in &mut self.bits {
            to.within(own, 0..=7)?;
        }
        let (is_weighted, bits) = (self.is_weighted, self.bits);
        let lists = match self.kind {
            Kind::Own => 0,
            Kind::One => 1,
            Kind::Two => 2,
        };
        for (at, list) in self.lists.iter_mut().enumerate() {
            let most = if at < lists { MOST_CHOICES } else { 0 };
            to.some(list, most, |to, own| own.pass(to, held, is_weighted.then_some(bits)))?;
            if at < lists && list.is_empty() {
                return Err(Malformed);
            }
        }
        to.within(&mut self.near_bits, 0..=0xFFFF)?;
        for own in &mut self.has_offsets {
            to.flag(own)?;
        }
        to.within(&mut self.step, FINEST..=COARSEST)?;
        for own in &mut self.colour_steps {
            to.within(own, COLOUR_STEPS)?;
        }
        self.strengths.pass(to)?;
        to.flag(&mut self.is_across)?;
        to.flag(&mut self.has_no_second)?;
        to.flag(&mut self.has_other_codes)?;
        let counts = self.lists.each_ref().map(Vec::len);
        maybe(to, &mut self.old, |to, [list, place]| {
            to.within(list, 0..=1)?;
            let count = counts.get(usize::from(*list)).copied().unwrap_or(0);
            to.within(place, 0..=last(u32::try_from(count).unwrap_or(0)))
        })?;
        to.within(&mut self.choices, if lists == 0 { 0..=0 } else { 1..=5 })
    }
}

impl Choice {
    fn pass(
        &mut self,
        to: &mut impl Pass,
        held: &[Held],
        bits: Option<[u8; 2]>,
    ) -> Result<(), Malformed> {
        to.within(&mut self.held, 0..=i32::from(u8::MAX))?;
        if !held.get(usize::from(self.held)).is_some_and(|own| own.is_used) {
            return Err(Malformed);
        }
        let Some([light, colour]) = bits else {
            return (self.weights == [[0; 2]; 3]).then_some(()).ok_or(Malformed);
        };
        for ([times, more], bits) in self.weights.iter_mut().zip([light, colour, colour]) {
            // They are told as what they differ from one, by 8 bits (7.4.7.3).
            let one = 1_i32.checked_shl(bits.into()).unwrap_or(1);
            to.within(times, one.saturating_sub(128)..=one.saturating_add(127))?;
            to.within(more, -128..=127)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::{NUMBER, SURFACES};

    const CODED: u32 = 300;

    /// A picture of 1920 by 1080 with 10 bits, in four tiles, made of two others while a third is held.
    fn job() -> Job {
        let choice = |held| Choice { held, weights: [[64, -3], [-64, 127], [191, -128]] };
        let held = |surface, is_used| Held { surface, order: -4, is_long: false, is_used };
        let slice = |at, first, is_part| Slice {
            at,
            length: 100,
            skip: 40,
            guards: 2,
            first,
            is_part,
            kind: Kind::Two,
            is_weighted: true,
            bits: [6, 6],
            lists: [vec![choice(0), choice(1)], vec![choice(1)]],
            step: -12,
            colour_steps: [-12, 12],
            old: Some([0, 1]),
            choices: 5,
            ..Slice::default()
        };
        Job {
            sequence: Sequence {
                width: 1920,
                height: 1088,
                is_deep: true,
                time_bits: 8,
                frames: 5,
                blocks: [3, 6],
                transforms: [2, 5],
                splits: [4, 0],
                stored: Some(Stored { depths: [8, 10], sizes: [3, 5], is_kept: true }),
                ..Sequence::default()
            },
            settings: Settings {
                counts: [2, 1],
                step: 26,
                step_depth: Some(3),
                apart: 2,
                tiles: [vec![15, 15], vec![8, 9]],
                weights: Some(Box::default()),
                ..Settings::default()
            },
            surface: 2,
            held: vec![held(0, true), held(19, true), held(7, false)],
            slices: vec![slice(0, 0, false), slice(200, 509, true)],
            ..Job::default()
        }
    }

    #[test]
    fn each_that_is_held_has_a_surface() {
        assert!(usize::from(SURFACES) > MOST_HELD);
    }

    #[test]
    fn a_job_arrives_as_it_was_sent() {
        let own = job();
        assert_eq!(Job::read(&own.clone().write().unwrap(), CODED), Ok(own));
        // What is not there is not there on the other side either.
        let mut own = job();
        (own.sequence.stored, own.settings.weights, own.settings.step_depth) = (None, None, None);
        own.slices[0].old = None;
        assert_eq!(Job::read(&own.clone().write().unwrap(), CODED), Ok(own));
    }

    #[test]
    fn what_the_format_does_not_allow_cannot_be_sent() {
        type Change = fn(&mut Job);
        let wrong: [(&str, Change); 26] = [
            ("no width", |own| own.sequence.width = 0),
            ("too wide", |own| own.sequence.width = 4104),
            ("a part of a block", |own| own.sequence.height = 1084),
            ("blocks too large", |own| own.sequence.blocks[1] = 7),
            ("transforms as large as blocks", |own| own.sequence.transforms[0] = 3),
            ("split too often", |own| own.sequence.splits[0] = 5),
            ("stored with more bits", |own| own.sequence.stored.as_mut().unwrap().depths[0] = 11),
            ("tiles that leave something out", |own| own.settings.tiles[0][1] = 14),
            ("tiles of nothing", |own| own.settings.tiles[1] = vec![0, 17]),
            ("too many tiles", |own| own.settings.tiles[1] = vec![1; 23]),
            ("no tile", |own| own.settings.tiles[0].clear()),
            ("no weight", |own| own.settings.weights.as_mut().unwrap().largest_first[1] = 0),
            ("no such surface", |own| own.surface = SURFACES),
            ("made of itself", |own| own.surface = 19),
            ("too many held", |own| own.held = vec![own.held[0]; MOST_HELD + 1]),
            ("no slices", |own| own.slices.clear()),
            ("a part of nothing", |own| own.slices[0].is_part = true),
            ("a slice behind the picture", |own| own.slices[1].first = 510),
            ("a slice that is all header", |own| own.slices[0].skip = 100),
            ("more guards than bytes", |own| own.slices[0].guards = 14),
            ("made of one that is only held", |own| own.slices[0].lists[0][1].held = 2),
            ("made of nothing", |own| own.slices[0].lists[1].clear()),
            ("made of others and not", |own| own.slices[0].kind = Kind::Own),
            ("a weight too far off", |own| own.slices[0].lists[0][0].weights[0][0] = 192),
            ("vectors of none", |own| own.slices[0].old = Some([1, 1])),
            ("no vectors", |own| own.slices[0].choices = 0),
        ];
        for (name, change) in wrong {
            let mut own = job();
            change(&mut own);
            assert_eq!(own.write(), Err(Malformed), "{name}");
        }
    }

    #[test]
    fn a_job_that_is_cut_or_too_long_is_none() {
        let mut bytes = job().write().unwrap();
        assert_eq!(Job::read(&bytes, CODED - 1), Err(Malformed));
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
