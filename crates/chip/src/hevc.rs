//! What a [`Job`] of HEVC says, in the words of VA-API (`va_dec_hevc.h`).

use std::array;

use capstan_coded::Kind;
use capstan_coded::hevc::{Choice, Held, Job, MOST_CHOICES, MOST_HELD, Slice, Weights};
use cros_libva::{
    BufferType, HevcLongSliceFlags, HevcPicFields, HevcSliceParsingFields, IQMatrix,
    IQMatrixBufferHEVC, PictureHEVC, PictureParameter, PictureParameterBufferHEVC, SliceParameter,
    SliceParameterBufferHEVC, VA_INVALID_SURFACE, VA_PICTURE_HEVC_INVALID,
    VA_PICTURE_HEVC_LONG_TERM_REFERENCE, VA_PICTURE_HEVC_RPS_LT_CURR,
    VA_PICTURE_HEVC_RPS_ST_CURR_AFTER, VA_PICTURE_HEVC_RPS_ST_CURR_BEFORE, VA_SLICE_DATA_FLAG_ALL,
};

use crate::driver::{Driver, Failed, blocks};

/// The first step of a quantizer is told as what it is more than this.
const MIDDLE: i8 = 26;

/// No picture, in lists of them.
const NONE: u8 = 0xFF;

impl Driver {
    pub(crate) fn hevc(&self, job: &Job, coded: &[u8]) -> Result<Vec<BufferType>, Failed> {
        self.fits(job.sequence.width.into(), job.sequence.height.into())?;
        let own = self.parameters(job)?;
        let mut all = vec![BufferType::PictureParameter(PictureParameter::HEVC(own))];
        if let Some(own) = &job.settings.weights {
            all.push(BufferType::IQMatrix(IQMatrix::HEVC(weights(own))));
        }
        let count = job.slices.len();
        for (own, left) in job.slices.iter().zip((0..count).rev()) {
            let told = slice(job, own, left == 0)?;
            all.push(BufferType::SliceParameter(SliceParameter::HEVC(told)));
            all.push(blocks(coded, own.at, own.length)?);
        }
        Ok(all)
    }

    fn listed(&self, own: Held, now: i32) -> Result<PictureHEVC, Failed> {
        let long = if own.is_long { VA_PICTURE_HEVC_LONG_TERM_REFERENCE } else { 0 };
        let used = match (own.is_used, own.is_long) {
            (false, _) => 0,
            (true, true) => VA_PICTURE_HEVC_RPS_LT_CURR,
            (true, false) if own.order < now => VA_PICTURE_HEVC_RPS_ST_CURR_BEFORE,
            (true, false) => VA_PICTURE_HEVC_RPS_ST_CURR_AFTER,
        };
        Ok(PictureHEVC::new(self.surface(own.surface)?.id(), own.order, long | used))
    }

    fn parameters(&self, job: &Job) -> Result<PictureParameterBufferHEVC, Failed> {
        let (all, some) = (&job.sequence, &job.settings);
        let mut held = Vec::new();
        for own in &job.held {
            held.push(self.listed(*own, job.order)?);
        }
        held.resize_with(MOST_HELD, || {
            PictureHEVC::new(VA_INVALID_SURFACE, 0, VA_PICTURE_HEVC_INVALID)
        });
        let held = held.try_into().map_err(|_other| "another number of pictures")?;
        let now = PictureHEVC::new(self.surface(job.surface)?.id(), job.order, 0);
        let over = |own: u8, least: u8| own.saturating_sub(least);
        let more = |own: [u8; 2]| own[1].saturating_sub(own[0]);
        let deep = if all.is_deep { 2 } else { 0 };
        let stored = all.stored;
        let [columns, rows] = &some.tiles;
        let less = |own: usize| u8::try_from(own.saturating_sub(1));
        Ok(PictureParameterBufferHEVC::new(
            now,
            held,
            all.width,
            all.height,
            &flags(job),
            over(all.frames, 1),
            deep,
            deep,
            stored.map_or(0, |own| over(own.depths[0], 1)),
            stored.map_or(0, |own| over(own.depths[1], 1)),
            over(all.blocks[0], 3),
            more(all.blocks),
            over(all.transforms[0], 2),
            more(all.transforms),
            stored.map_or(0, |own| over(own.sizes[0], 3)),
            stored.map_or(0, |own| more(own.sizes)),
            all.splits[1],
            all.splits[0],
            some.step.saturating_sub(MIDDLE),
            some.step_depth.unwrap_or(0),
            some.colour_steps[0],
            some.colour_steps[1],
            over(some.apart, 2),
            less(columns.len())?,
            less(rows.len())?,
            less_one(columns),
            less_one(rows),
            &headers(job),
            over(all.time_bits, 4),
            all.sets,
            all.listed,
            over(some.counts[0], 1),
            over(some.counts[1], 1),
            some.strengths.offsets[0],
            some.strengths.offsets[1],
            some.more_bits,
            job.slices.first().map_or(0, |own| own.near_bits.into()),
        ))
    }
}

/// Which tools the picture has.
fn flags(job: &Job) -> HevcPicFields {
    let (all, some) = (&job.sequence, &job.settings);
    let has_tiles = some.tiles.iter().any(|own| own.len() > 1);
    HevcPicFields::new(
        // Colour for each four pixels, in the planes of one picture.
        1,
        0,
        all.stored.is_some().into(),
        some.weights.is_some().into(),
        some.has_skips.into(),
        all.is_uneven.into(),
        all.is_smooth.into(),
        some.hides_signs.into(),
        some.is_alone.into(),
        some.step_depth.is_some().into(),
        some.is_weighted[0].into(),
        some.is_weighted[1].into(),
        some.is_exact.into(),
        has_tiles.into(),
        some.is_rows_apart.into(),
        some.is_across_slices.into(),
        some.is_across_tiles.into(),
        all.stored.is_some_and(|own| own.is_kept).into(),
        all.is_in_order.into(),
        job.slices.iter().all(|own| own.kind != Kind::Two).into(),
    )
}

/// What a driver has to know that reads headers itself.
fn headers(job: &Job) -> HevcSliceParsingFields {
    let (all, some) = (&job.sequence, &job.settings);
    HevcSliceParsingFields::new(
        some.says_orders.into(),
        all.has_long.into(),
        all.has_old_vectors.into(),
        some.says_codes.into(),
        some.says_output.into(),
        some.has_parts.into(),
        some.says_colour_steps.into(),
        all.has_offsets.into(),
        some.says_strengths.into(),
        some.strengths.is_off.into(),
        some.has_more.into(),
        job.is_entry.into(),
        job.is_anew.into(),
        job.slices.iter().all(|own| own.kind == Kind::Own).into(),
    )
}

fn weights(own: &Weights) -> IQMatrixBufferHEVC {
    IQMatrixBufferHEVC::new(
        own.small,
        own.middle,
        own.large,
        own.largest,
        own.large_first,
        own.largest_first,
    )
}

/// What pictures of a list are multiplied with, as what it is more than one, and what is added: of light, and of both colours.
struct Balance {
    light: [[i8; MOST_CHOICES]; 2],
    colours: [[[i8; 2]; MOST_CHOICES]; 2],
}

impl Balance {
    fn new(own: &Slice, list: &[Choice]) -> Self {
        // Bounds hold it to 8 bits.
        let short = |own: i16| i8::try_from(own).unwrap_or(0);
        let of = |at: usize, colour: usize, what: usize| {
            let Some(given) = list.get(at).filter(|_| own.is_weighted) else { return 0 };
            let [light, other] = own.bits;
            let bits = if colour == 0 { light } else { other };
            let one = if what == 0 { 1_i16.checked_shl(bits.into()).unwrap_or(1) } else { 0 };
            let given = given.weights.get(colour).and_then(|own| own.get(what));
            short(given.copied().unwrap_or(one).saturating_sub(one))
        };
        Self {
            light: [0, 1].map(|what| array::from_fn(|at| of(at, 0, what))),
            colours: [0, 1].map(|what| array::from_fn(|at| [of(at, 1, what), of(at, 2, what)])),
        }
    }
}

fn slice(job: &Job, own: &Slice, is_last: bool) -> Result<SliceParameterBufferHEVC, Failed> {
    let [first, second] = own.lists.each_ref().map(Vec::as_slice);
    let list = |own: &[Choice]| array::from_fn(|at| own.get(at).map_or(NONE, |own| own.held));
    let less = |own: &[Choice]| u8::try_from(own.len().saturating_sub(1));
    let kind = match own.kind {
        Kind::Two => 0,
        Kind::One => 1,
        Kind::Own => 2,
    };
    let old = own.old;
    let flags = HevcLongSliceFlags::new(
        is_last.into(),
        own.is_part.into(),
        kind,
        0,
        own.has_offsets[0].into(),
        own.has_offsets[1].into(),
        own.has_no_second.into(),
        own.has_other_codes.into(),
        old.is_some().into(),
        own.strengths.is_off.into(),
        // It is the first list where nothing says which (7.4.7.1).
        old.is_none_or(|own| own[0] == 0).into(),
        own.is_across.into(),
    );
    let (one, two) = (Balance::new(own, first), Balance::new(own, second));
    let [light, colour] = own.bits.map(|own| i8::try_from(own).unwrap_or(0));
    Ok(SliceParameterBufferHEVC::new(
        own.length,
        // Each slice has a buffer of its own.
        0,
        VA_SLICE_DATA_FLAG_ALL,
        // It is counted without the bytes that only guard others, and the driver looks for these again.
        own.skip.saturating_sub(own.guards).into(),
        own.first.into(),
        [list(first), list(second)],
        &flags,
        old.map_or(NONE, |own| own[1]),
        less(first)?,
        less(second)?,
        own.step.saturating_sub(job.settings.step),
        own.colour_steps[0],
        own.colour_steps[1],
        own.strengths.offsets[0],
        own.strengths.offsets[1],
        own.bits[0],
        colour.saturating_sub(light),
        one.light[0],
        one.light[1],
        one.colours[0],
        one.colours[1],
        two.light[0],
        two.light[1],
        two.colours[0],
        two.colours[1],
        5_u8.saturating_sub(own.choices),
        own.parts,
        0,
        own.guards,
    ))
}

/// Numbers less one, and then nothing.
fn less_one<const ROOM: usize>(own: &[u16]) -> [u16; ROOM] {
    array::from_fn(|at| own.get(at).map_or(0, |own| own.saturating_sub(1)))
}
