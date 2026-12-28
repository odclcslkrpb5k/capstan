//! What the headers of HEVC say, as the program with the driver takes it.

use capstan_coded::hevc::{
    Choice, Held, Job, MOST_HELD, Sequence, Settings, Slice, Stored, Strengths, Weights,
};
use capstan_coded::{self as coded, Codec, Start};
use paranoid_hevc::{Coded, CodedSlice, Kind, Picture, Run, Scaling};

use super::{Cannot, Part, Room, Work};

/// Units at which a film can be entered, and those of them at which all begins anew (`nal_unit_type`, Table 7-1).
const ENTRIES: std::ops::RangeInclusive<u8> = 16..=21;
const ANEW: std::ops::RangeInclusive<u8> = 19..=20;

/// Bits of a sample that weights are told for, whatever a sample has.
const USUAL: u8 = 8;

/// The largest square without a transform that is no extension, as a power of two.
const USUAL_SKIP: u32 = 2;

/// Reads the headers of a sample, and gives its picture a surface.
pub(super) fn work(
    run: &mut Run,
    sample: usize,
    data: &[u8],
    room: &mut Room<'_>,
) -> Result<Option<Work<Picture>>, Cannot> {
    let complete = run.said(sample).sound;
    let uses: Vec<_> = run.uses(sample).collect();
    let Some(own) = run.coded(sample, data).map_err(|_error| Cannot)? else {
        return Ok(None);
    };
    let one = own.sequence;
    let part = Part::new(one.size, one.hidden)?;
    let surface = room.take((sample, [own.order; 2]), uses.into_iter(), MOST_HELD)?;
    let job = job(&own, room, (sample, surface)).ok_or(Cannot)?;
    let start = Start {
        codec: Codec::Hevc,
        width: job.sequence.width,
        height: job.sequence.height,
        is_deep: job.sequence.is_deep,
    };
    let side = |own: usize| u32::try_from(own).map_err(|_too_large| Cannot);
    let frame = Picture {
        width: side(part.width)?,
        height: side(part.height)?,
        format: one.format,
        planes: Vec::new(),
        complete,
    };
    let jobs = vec![job.write().map_err(|_malformed| Cannot)?];
    Ok(Some(Work { start, jobs, part, frame }))
}

/// None where a film has what such processors do not take, or what cannot be.
fn job(own: &Coded<'_>, room: &Room<'_>, (sample, surface): (usize, u8)) -> Option<Job> {
    let one = own.sequence;
    let format = one.format;
    let is_usual = own.is_whole && !format.grey && format.halved == (true, true);
    if !is_usual || !matches!((format.depth, format.colour_depth), (8, 8) | (10, 10)) {
        return None;
    }
    // All that lie somewhere are told, whether this one or its film has a use for them now or not.
    let there: Vec<_> = room.others(sample).collect();
    let held = |(sample, surface, order): &(Option<usize>, u8, [i32; 2])| {
        let said = own.held.iter().find(|own| sample.is_some() && own.sample == *sample);
        Held {
            surface: *surface,
            order: order[0],
            is_long: said.is_some_and(|own| own.is_long),
            is_used: said.is_some_and(|own| own.is_used),
        }
    };
    let up = format.depth.saturating_sub(USUAL);
    let steps = own.settings.colour_steps;
    let slices = own.slices.iter().map(|own| slice(own, &there, (up, steps)));
    Some(Job {
        sequence: sequence(own)?,
        settings: settings(own)?,
        surface,
        order: own.order,
        is_entry: ENTRIES.contains(&own.unit),
        is_anew: ANEW.contains(&own.unit),
        held: there.iter().map(held).collect(),
        slices: slices.collect::<Option<_>>()?,
    })
}

/// Numbers that are small wherever they are right.
fn short<T: TryFrom<u32>>((one, two): (u32, u32)) -> Option<[T; 2]> {
    Some([one.try_into().ok()?, two.try_into().ok()?])
}

fn sequence(own: &Coded<'_>) -> Option<Sequence> {
    let one = own.sequence;
    let range = one.range;
    // Tools of the profiles for more colours or bits.
    if range.rotate
        || range.skip_codes
        || range.differences
        || range.said_differences
        || range.rough
        || range.fine_weights
        || range.sizes_kept
        || one.hard_edges
    {
        return None;
    }
    let [width, height] = short(one.size)?;
    let stored = match &one.stored {
        Some(own) => {
            Some(Stored { depths: own.depths.into(), sizes: short(own.sizes)?, is_kept: own.kept })
        }
        None => None,
    };
    Some(Sequence {
        width,
        height,
        is_deep: one.format.depth > USUAL,
        time_bits: one.time_bits.try_into().ok()?,
        frames: one.kept,
        is_in_order: one.late == 0,
        blocks: short(one.blocks)?,
        transforms: short(one.transforms)?,
        splits: short(one.splits)?,
        is_uneven: one.uneven,
        has_offsets: one.offsets,
        has_old_vectors: one.old_vectors,
        is_smooth: one.smooth,
        has_long: one.long_before.is_some(),
        sets: one.others.len().try_into().ok()?,
        listed: one.long_before.unwrap_or(0).try_into().ok()?,
        stored,
    })
}

fn settings(own: &Coded<'_>) -> Option<Settings> {
    let some = own.settings;
    if some.from_light
        || some.some_colour_steps.is_some()
        || some.offset_shifts != (0, 0)
        || some.largest_skip != USUAL_SKIP
    {
        return None;
    }
    let step_depth = match some.step_depth {
        Some(own) => Some(own.try_into().ok()?),
        None => None,
    };
    let sizes = |own: &[u32]| -> Option<Vec<u16>> {
        own.iter().map(|own| u16::try_from(*own).ok()).collect()
    };
    let [columns, rows] = &own.tiles;
    // The picture's own take the place of the film's, but only in a film that has any.
    let scaling = own.sequence.scaling.as_ref().map(|all| some.scaling.as_ref().unwrap_or(all));
    let others = some.others;
    Some(Settings {
        has_parts: some.dependent,
        says_output: some.said_output,
        more_bits: some.more_bits.try_into().ok()?,
        hides_signs: some.signs_hidden,
        says_codes: others.said_codes,
        says_orders: others.said_orders,
        counts: others.counts,
        step: some.step.try_into().ok()?,
        is_alone: others.own_alone,
        has_skips: some.skips,
        step_depth,
        colour_steps: some.colour_steps.into(),
        says_colour_steps: some.slice_colour_steps,
        is_weighted: others.weighted,
        is_exact: some.exact,
        is_rows_apart: some.rows_apart,
        is_across_slices: some.across_slices,
        is_across_tiles: some.tiles.as_ref().is_none_or(|own| own.across),
        says_strengths: some.own_strengths,
        strengths: strengths(some.strengths),
        has_more: some.header_more,
        apart: others.apart.try_into().ok()?,
        tiles: [sizes(columns)?, sizes(rows)?],
        weights: scaling.map(|own| Box::new(weights(own))),
    })
}

const fn strengths(own: paranoid_hevc::Strengths) -> Strengths {
    Strengths { is_off: own.off, offsets: [own.flat, own.change] }
}

fn weights(own: &Scaling) -> Weights {
    /// The lists of the largest size, which has none of its own for colours.
    const LIGHT: [usize; 2] = [0, 3];
    const EACH: [usize; 6] = [0, 1, 2, 3, 4, 5];
    // The sizes, from 4 by 4 on. Each has up to 8 by 8 weights.
    let list = |size: usize, which: usize| in_rows(&own.of(size, which).0, 8);
    let first = |size: usize, which: usize| own.of(size, which).1.unwrap_or(1);
    Weights {
        small: EACH.map(|which| {
            let (all, _) = own.of(0, which);
            in_rows(all.first_chunk::<16>().unwrap_or(&[0; 16]), 4)
        }),
        middle: EACH.map(|which| list(1, which)),
        large: EACH.map(|which| list(2, which)),
        largest: LIGHT.map(|which| list(3, which)),
        large_first: EACH.map(|which| first(2, which)),
        largest_first: LIGHT.map(|which| first(3, which)),
    }
}

/// Weights as they are stored put into rows of so many.
fn in_rows<const COUNT: usize>(stored: &[u8; COUNT], side: usize) -> [u8; COUNT] {
    let mut all = [0; COUNT];
    for (place, own) in upwards(side).zip(stored) {
        if let Some(to) = all.get_mut(place) {
            *to = *own;
        }
    }
    all
}

/// The places of a square, by rows, in the order of its diagonals, each from below at the left to above at the right (6.5.3).
fn upwards(side: usize) -> impl Iterator<Item = usize> {
    (0..side.saturating_mul(2)).flat_map(move |sum| {
        (0..side).filter_map(move |column| {
            let row = sum.checked_sub(column).filter(|own| *own < side)?;
            Some(row.saturating_mul(side).saturating_add(column))
        })
    })
}

/// `up`: how many bits samples have more than usual; and what the picture's settings add to the steps of colours.
fn slice(
    own: &CodedSlice,
    there: &[(Option<usize>, u8, [i32; 2])],
    (up, steps): (u8, (i8, i8)),
) -> Option<Slice> {
    let header = &own.header;
    // Our decoder has both together, and the driver adds them itself.
    let (blue, red) = header.colour_steps;
    let colour_steps = [blue.checked_sub(steps.0)?, red.checked_sub(steps.1)?];
    let list = |which: usize| -> Option<Vec<Choice>> {
        let list = own.lists.get(which)?.iter().enumerate();
        list.map(|(place, from)| {
            let sample = Some(from.sample?);
            let held = there.iter().position(|own| own.0 == sample)?;
            let weights = match &header.weights {
                Some(own) => {
                    let own = own.all.get(which)?.get(place)?;
                    own.map(|own| [own.by, own.more.checked_shr(up.into()).unwrap_or(0)])
                }
                None => [[0; 2]; 3],
            };
            Some(Choice { held: held.try_into().ok()?, weights })
        })
        .collect()
    };
    let bits = match &header.weights {
        Some(own) => short((own.shifts[0], own.shifts[1]))?,
        None => [0; 2],
    };
    let old = match header.old {
        Some((list, place)) => Some([list.try_into().ok()?, place.try_into().ok()?]),
        None => None,
    };
    Some(Slice {
        at: own.at.start.try_into().ok()?,
        length: own.at.len().try_into().ok()?,
        skip: own.skip.try_into().ok()?,
        guards: own.guards.try_into().ok()?,
        first: own.first.try_into().ok()?,
        is_part: own.is_part,
        parts: own.parts.len().try_into().ok()?,
        kind: match header.kind {
            Kind::Own => coded::Kind::Own,
            Kind::One => coded::Kind::One,
            Kind::Two => coded::Kind::Two,
        },
        lists: [list(0)?, list(1)?],
        is_weighted: header.weights.is_some(),
        bits,
        near_bits: header.near_bits.try_into().ok()?,
        has_offsets: header.offsets.into(),
        step: header.step.try_into().ok()?,
        colour_steps,
        strengths: strengths(header.strengths),
        is_across: header.across,
        has_no_second: header.no_second,
        has_other_codes: header.other_codes,
        old,
        choices: header.choices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Figure 6-5 of the standard has them.
    #[test]
    fn weights_go_from_below_upwards() {
        let own: Vec<_> = upwards(4).collect();
        assert_eq!(own, [0, 4, 1, 8, 5, 2, 12, 9, 6, 3, 13, 10, 7, 14, 11, 15]);
        let mut own: Vec<_> = upwards(8).collect();
        assert_eq!(own[..10], [0, 8, 1, 16, 9, 2, 24, 17, 10, 3]);
        own.sort_unstable();
        assert_eq!(own, (0..64).collect::<Vec<_>>());
    }
}
