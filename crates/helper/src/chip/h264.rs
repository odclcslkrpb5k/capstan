//! What the headers of H.264 say, as the program with the driver takes it.

use std::array;

use capstan_coded::{
    self as coded, Choice, Codec, Held, Job, MOST_HELD, Order, Parameters, Sequence, Slice, Start,
};
use paranoid_h264::{Coded, CodedSlice, Info, Kept, Kind, Lines, Picture, Run};

use super::{Cannot, Part, Room, Work};

/// Pixels of a macroblock in a row.
const SIDE: u32 = 16;

/// So many of the first macroblock's levels let the driver know that blocks of two others are of 8 by 8 at the least: from 3.1 on (A.3.3).
const LARGE_FROM: u8 = 31;

/// What is to be done for the picture of a sample: of its frame, or of both its fields. None if it has none.
pub(super) fn work(
    run: &mut Run,
    sample: usize,
    data: &[u8],
    room: &mut Room<'_>,
) -> Result<Option<Work<Picture>>, Cannot> {
    let all = run.coded(sample, data).map_err(|_error| Cannot)?;
    let Some(first) = all.first() else { return Ok(None) };
    let own = first.sequence;
    let [across, down] = [own.across, own.down].map(|own| own.saturating_mul(SIDE));
    let part = Part::new((across, down), own.crop)?;
    let short = |own: u32| u16::try_from(own).map_err(|_too_large| Cannot);
    let (width, height) = (short(across)?, short(down)?);
    let surface =
        room.take((sample, 0), first.held.iter().filter_map(|own| own.sample), MOST_HELD)?;
    let mut jobs = Vec::new();
    for own in &all {
        let job = job(own, room, surface).ok_or(Cannot)?;
        jobs.push(job.write().map_err(|_malformed| Cannot)?);
    }
    Ok(Some(Work {
        start: Start { codec: Codec::H264, width, height, is_deep: false },
        jobs,
        part,
        frame: picture(&all, part)?,
    }))
}

/// What our decoder says of the picture, still without its samples.
fn picture(all: &[Coded<'_>], part: Part) -> Result<Picture, Cannot> {
    let first = all.first().ok_or(Cannot)?;
    let own = first.sequence;
    let side = |own: usize| u32::try_from(own).map_err(|_too_large| Cannot);
    let (width, height) = (side(part.width)?, side(part.height)?);
    // Of a field only its own time counts.
    let mut order = first.order;
    if let Some(second) = all.get(1) {
        match second.lines {
            Lines::Upper => order[0] = second.order[0],
            Lines::Lower => order[1] = second.order[1],
            Lines::All => {}
        }
    }
    let is_apart = first.lines != Lines::All || order[0] != order[1];
    let earlier = if order[0] <= order[1] { Lines::Upper } else { Lines::Lower };
    Ok(Picture {
        info: Info {
            width,
            height,
            chroma: own.chroma,
            depths: own.depths,
            pixel: own.pixel,
            rate: own.rate,
            colour: own.colour,
            is_full_range: own.is_full_range,
            chroma_place: own.chroma_place,
        },
        planes: Vec::new(),
        fields: (is_apart && !own.is_whole).then_some(earlier),
        complete: true,
    })
}

/// None where a film has what such processors do not take, or what cannot be.
fn job(own: &Coded<'_>, surfaces: &Room<'_>, surface: u8) -> Option<Job> {
    let first = own.slices.first().filter(|_| own.is_whole)?;
    let one = own.sequence;
    // Pictures of 8 bits, with a colour for each four pixels.
    if one.chroma != 1 || one.is_apart || one.depths != [8; 2] {
        return None;
    }
    // Of those that are missing, or were made elsewhere, the driver has none.
    let there = own.held.iter().filter_map(|own| Some((own, surfaces.of(own.sample?)?)));
    let there: Vec<_> = there.collect();
    let held = there.iter().map(|(own, surface)| held(own, *surface)).collect::<Option<_>>()?;
    let slices = own.slices.iter().map(|own| slice(own, &there)).collect::<Option<_>>()?;
    let (order, order_bits) = match one.order {
        paranoid_h264::Order::Told { bits } => (Order::Told, bits),
        paranoid_h264::Order::Counted { is_silent: true, .. } => (Order::Silent, LEAST_BITS),
        paranoid_h264::Order::Counted { .. } => (Order::Counted, LEAST_BITS),
        paranoid_h264::Order::Same => (Order::Same, LEAST_BITS),
    };
    let sequence = Sequence {
        across: one.across.try_into().ok()?,
        down: one.down.try_into().ok()?,
        frames: one.frames,
        has_gaps: one.has_gaps,
        is_whole: one.is_whole,
        is_mixed: one.is_mixed,
        is_coarse: one.is_coarse,
        is_large: one.level >= LARGE_FROM,
        number_bits: one.number_bits.try_into().ok()?,
        order_bits: order_bits.try_into().ok()?,
        order,
    };
    let some = first.parameters;
    let [own_large, others_large, ..] = some.weights.large;
    let parameters = Parameters {
        is_arithmetic: some.is_arithmetic,
        has_order: some.has_order,
        is_weighted: some.is_weighted,
        weighting: some.weighting,
        quantizer: some.quantizer,
        switching: some.switching,
        offsets: some.offsets,
        has_smoothing: some.has_smoothing,
        is_strict: some.is_strict,
        has_spares: some.has_spares,
        has_large: some.has_large,
        small: some.weights.small.map(|own| in_rows(&own, 4)),
        large: [own_large, others_large].map(|own| in_rows(&own, 8)),
    };
    Some(Job {
        sequence,
        parameters,
        surface,
        number: own.number.try_into().ok()?,
        lines: lines(own.lines),
        order: own.order,
        is_used: first.header.is_used,
        held,
        slices,
    })
}

/// What is said of bits that a film does not have: the fewest there can be.
const LEAST_BITS: u32 = 4;

/// Weights as they are stored, the lowest frequencies first from corner to corner (6.4.1), put into rows of so many.
fn in_rows<const COUNT: usize>(stored: &[u8; COUNT], side: usize) -> [u8; COUNT] {
    let mut all = [0; COUNT];
    for (place, own) in crosswise(side).zip(stored) {
        if let Some(to) = all.get_mut(place) {
            *to = *own;
        }
    }
    all
}

/// The places of a square, by rows, in the order in which its diagonals go to and fro (Figure 6-8).
fn crosswise(side: usize) -> impl Iterator<Item = usize> {
    (0..side.saturating_mul(2)).flat_map(move |sum| {
        let place = move |step: usize| {
            // Every other one goes up.
            let (a, b) = (step, sum.checked_sub(step)?);
            let (row, column) = if sum.is_multiple_of(2) { (b, a) } else { (a, b) };
            (a < side && b < side).then_some(row.saturating_mul(side).saturating_add(column))
        };
        (0..side).filter_map(place)
    })
}

fn lines(own: Lines) -> coded::Lines {
    match own {
        Lines::All => coded::Lines::All,
        Lines::Upper => coded::Lines::Upper,
        Lines::Lower => coded::Lines::Lower,
    }
}

fn held(own: &Kept, surface: u8) -> Option<Held> {
    let is_long = own.long != 0;
    let number = if is_long { own.place } else { own.number };
    let lines = match own.short | own.long {
        1 => coded::Lines::Upper,
        2 => coded::Lines::Lower,
        _ => coded::Lines::All,
    };
    Some(Held { surface, number: number.try_into().ok()?, lines, is_long, order: own.order })
}

fn slice(own: &CodedSlice<'_>, there: &[(&Kept, u8)]) -> Option<Slice> {
    /// Bits of the byte that says what a unit is.
    const KIND: usize = 8;
    let header = &own.header;
    let kind = match header.kind {
        Kind::One => coded::Kind::One,
        Kind::Two => coded::Kind::Two,
        Kind::Own => coded::Kind::Own,
        // Those that switch between streams, which no film has.
        Kind::SwitchOne | Kind::SwitchOwn => return None,
    };
    let [first, second] = array::from_fn(|which| {
        let list = own.lists.get(which)?.iter().enumerate();
        list.map(|(place, from)| {
            let held = there.iter().position(|own| own.0.sample == Some(from.sample))?;
            let weights = match &header.balance {
                Some(own) => own.all.get(which)?.get(place)?.map(|(by, more)| [by, more]),
                None => [[0; 2]; 3],
            };
            Some(Choice { held: held.try_into().ok()?, lines: lines(from.lines), weights })
        })
        .collect::<Option<Vec<_>>>()
    });
    let smoothing = if !header.smoothing.is_on {
        coded::Smoothing::Not
    } else if header.smoothing.is_inside {
        coded::Smoothing::Inside
    } else {
        coded::Smoothing::All
    };
    Some(Slice {
        at: own.at.start.try_into().ok()?,
        length: own.at.len().try_into().ok()?,
        skip: own.skip.checked_add(KIND)?.try_into().ok()?,
        first: header.first.try_into().ok()?,
        kind,
        is_spatial: header.is_spatial,
        lists: [first?, second?],
        is_weighted: header.balance.is_some(),
        bits: header.balance.map_or([0; 2], |own| own.bits),
        table: header.table.saturating_sub(1),
        quantizer: header.quantizer,
        smoothing,
        smooth: header.smoothing.offsets.map(|own| own / 2),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_go_from_corner_to_corner() {
        let own: Vec<_> = crosswise(4).collect();
        assert_eq!(own, [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15]);
        let mut own: Vec<_> = crosswise(8).collect();
        assert_eq!(own[..10], [0, 1, 8, 16, 9, 2, 3, 10, 17, 24]);
        own.sort_unstable();
        assert_eq!(own, (0..64).collect::<Vec<_>>());
    }
}
