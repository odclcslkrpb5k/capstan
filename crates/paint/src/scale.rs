//! Making planes smaller and larger.

use std::num::NonZeroUsize;

use crate::{Error, Plane, Samples};

/// Bits behind the point of a place between two samples, and so of a weight.
const POINT: u32 = 7;

/// A whole step from one sample to the next.
const WHOLE: i32 = 1 << POINT;

/// A sample, and how much of the next one is in between: 0 to [`WHOLE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tap {
    at: usize,
    next: usize,
    weight: i32,
}

/// Where the pixels of a row lie among its samples. Films are mostly shown at their own size, where the
/// first two take a fraction of the time.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Columns {
    /// Each on its own sample.
    Same(usize),
    /// Two for each sample: on it, and halfway to the next. So lie halved colours.
    Double(usize),
    Any(Vec<Tap>),
}

impl Columns {
    pub(crate) fn new(taps: Vec<Tap>) -> Self {
        let count = taps.len();
        let last = taps.last().map_or(0, |own| own.next);
        let is = |tap: fn(usize, usize) -> Tap| {
            (0..count).zip(&taps).all(|(x, own)| *own == tap(x, last))
        };
        if is(|x, last| Tap { at: x, next: x.saturating_add(1).min(last), weight: 0 }) {
            Self::Same(count)
        } else if is(double) {
            Self::Double(count)
        } else {
            Self::Any(taps)
        }
    }

    /// How many pixels a row has.
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Same(count) | Self::Double(count) => *count,
            Self::Any(taps) => taps.len(),
        }
    }
}

/// The place of a pixel in a row of [`Columns::Double`].
fn double(x: usize, last: usize) -> Tap {
    let at = x / 2;
    let next = at.saturating_add(1).min(last);
    // The last sample has none after it, so its second pixel is on it as well.
    let is_between = x % 2 == 1 && at < last;
    Tap { at, next, weight: if is_between { WHOLE / 2 } else { 0 } }
}

/// Samples that are borrowed, or were made.
enum Kept<'a> {
    Theirs(Samples<'a>),
    Made(Vec<u16>),
}

/// A plane that is borrowed or was made.
pub(crate) struct Own<'a> {
    pub(crate) width: usize,
    pub(crate) height: usize,
    samples: Kept<'a>,
}

/// How many samples fall on one pixel, whole ones only.
pub(crate) fn block(from: usize, to: usize) -> NonZeroUsize {
    from.checked_div(to).and_then(NonZeroUsize::new).unwrap_or(NonZeroUsize::MIN)
}

/// The average of each block of samples. What is left over at the right and below is averaged too.
pub(crate) fn smaller<'a>(
    plane: &Plane<'a>,
    block: (NonZeroUsize, NonZeroUsize),
) -> Result<Own<'a>, Error> {
    let (width, height) = (plane.width, plane.height);
    let block = (block.0.get(), block.1.get());
    if block == (1, 1) {
        return Ok(Own { width, height, samples: Kept::Theirs(plane.samples) });
    }
    let made = match plane.samples {
        Samples::Narrow(own) => averages(own, (width, height), block),
        Samples::Wide(own) => averages(own, (width, height), block),
    };
    let (width, height) = (width.div_ceil(block.0), height.div_ceil(block.1));
    Ok(Own { width, height, samples: Kept::Made(made?) })
}

fn averages<T: Copy + Into<u64>>(
    plane: &[T],
    size: (usize, usize),
    block: (usize, usize),
) -> Result<Vec<u16>, Error> {
    let (width, height) = (size.0.div_ceil(block.0), size.1.div_ceil(block.1));
    let mut samples = Vec::new();
    samples.try_reserve_exact(width.saturating_mul(height)).map_err(|_error| Error::Memory)?;
    let mut sums: Vec<(u64, u64)> = Vec::new();
    sums.try_reserve_exact(width).map_err(|_error| Error::Memory)?;
    for rows in plane.chunks(size.0.saturating_mul(block.1).max(1)) {
        sums.clear();
        sums.resize(width, (0, 0));
        for row in rows.chunks(size.0.max(1)) {
            for (sum, own) in sums.iter_mut().zip(row.chunks(block.0)) {
                let all = own.iter().fold(0_u64, |all, one| all.wrapping_add((*one).into()));
                sum.0 = sum.0.wrapping_add(all);
                sum.1 = sum.1.wrapping_add(u64::try_from(own.len()).unwrap_or(1));
            }
        }
        let average = |(sum, count): &(u64, u64)| {
            let rounded = sum.wrapping_add(count.wrapping_shr(1));
            u16::try_from(rounded.checked_div(*count).unwrap_or(0)).unwrap_or(u16::MAX)
        };
        samples.extend(sums.iter().map(average));
    }
    Ok(samples)
}

/// For each of `to` pixels, where it lies among `count` samples of a plane, whose light has `light` of
/// them. `corner` is `None` for light and for colours that are not halved. For halved ones it says
/// whether each lies at the first of its two, and not between them.
pub(crate) fn taps(
    light: usize,
    count: usize,
    to: usize,
    corner: Option<bool>,
) -> Result<Vec<Tap>, Error> {
    let number = |own: usize| i64::try_from(own).map_err(|_error| Error::Room);
    let (light, last, to) = (number(light)?, count.saturating_sub(1), number(to)?);
    let whole = i64::from(WHOLE);
    let most = number(last)?.saturating_mul(whole);
    let mut own = Vec::new();
    own.try_reserve_exact(usize::try_from(to).unwrap_or(0)).map_err(|_error| Error::Memory)?;
    for x in 0..to {
        // The middle of the pixel, from the edge of the picture, in samples of light.
        let middle = x.saturating_mul(2).saturating_add(1).saturating_mul(light);
        let middle = middle.saturating_mul(whole).checked_div(to.saturating_mul(2)).unwrap_or(0);
        let place = match corner {
            None => middle.saturating_sub(whole / 2),
            Some(true) => middle.saturating_sub(whole / 2) / 2,
            Some(false) => (middle / 2).saturating_sub(whole / 2),
        };
        let place = place.clamp(0, most);
        let at = usize::try_from(place.wrapping_shr(POINT)).unwrap_or(0);
        let weight = i32::try_from(place & (whole.wrapping_sub(1))).unwrap_or(0);
        own.push(Tap { at, next: at.saturating_add(1).min(last), weight });
    }
    Ok(own)
}

/// Between two numbers, rounded.
fn between(first: i32, second: i32, weight: i32) -> i32 {
    let sum = first
        .wrapping_mul(WHOLE.wrapping_sub(weight))
        .wrapping_add(second.wrapping_mul(weight))
        .wrapping_add(WHOLE / 2);
    sum.wrapping_shr(POINT)
}

impl Own<'_> {
    /// A row between two rows.
    pub(crate) fn row(&self, tap: Tap, out: &mut [i32]) {
        match &self.samples {
            Kept::Theirs(Samples::Narrow(own)) => row(own, self.width, tap, out),
            Kept::Theirs(Samples::Wide(own)) => row(own, self.width, tap, out),
            Kept::Made(own) => row(own, self.width, tap, out),
        }
    }
}

fn row<T: Copy + Into<i32>>(samples: &[T], width: usize, tap: Tap, out: &mut [i32]) {
    let whole = |number: usize| {
        let from = number.saturating_mul(width);
        samples.get(from..from.saturating_add(width)).unwrap_or(&[])
    };
    let first = whole(tap.at);
    if tap.weight == 0 {
        for (to, from) in out.iter_mut().zip(first) {
            *to = (*from).into();
        }
        return;
    }
    for ((to, one), other) in out.iter_mut().zip(first).zip(whole(tap.next)) {
        *to = between((*one).into(), (*other).into(), tap.weight);
    }
}

/// The samples of a row at the places of the pixels.
pub(crate) fn along(row: &[i32], columns: &Columns, out: &mut [i32]) {
    match columns {
        Columns::Same(_) => {
            for (to, from) in out.iter_mut().zip(row) {
                *to = *from;
            }
        }
        Columns::Double(_) => {
            let (pairs, rest) = out.as_chunks_mut::<2>();
            let nexts = row.get(1..).unwrap_or(&[]);
            for ((pair, one), next) in pairs.iter_mut().zip(row).zip(nexts) {
                *pair = [*one, between(*one, *next, WHOLE / 2)];
            }
            // The last sample has none after it.
            let last = row.last().copied().unwrap_or(0);
            for to in pairs.iter_mut().skip(nexts.len()).flatten().chain(rest) {
                *to = last;
            }
        }
        Columns::Any(taps) => {
            for (to, tap) in out.iter_mut().zip(taps) {
                let sample = |at: usize| row.get(at).copied().unwrap_or(0);
                *to = between(sample(tap.at), sample(tap.next), tap.weight);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quick ways give what the general one gives, sample for sample.
    #[test]
    fn quick_rows_are_the_same_as_any() {
        for light in 1..40_usize {
            let small = light.div_ceil(2);
            let cases = [(light, None, false), (small, Some(true), true)];
            for (count, corner, is_double) in cases {
                let row: Vec<i32> = (0..40).map(|own| own * 7919 % 1021).take(count).collect();
                let own = taps(light, count, light, corner).unwrap();
                let columns = Columns::new(own.clone());
                // A single sample can be either.
                let is_quick = matches!(
                    (&columns, is_double || light == 1),
                    (Columns::Double(_), true) | (Columns::Same(_), false)
                ) || light <= 2;
                assert!(is_quick, "{light}: {columns:?}");
                let (mut quick, mut any) = (vec![-1; light], vec![-1; light]);
                along(&row, &columns, &mut quick);
                along(&row, &Columns::Any(own), &mut any);
                assert_eq!(quick, any, "{light} from {count}");
            }
        }
    }

    #[test]
    fn other_sizes_are_not_quick() {
        for to in [7, 9, 15, 17, 32] {
            let own = Columns::new(taps(16, 16, to, None).unwrap());
            assert!(matches!(own, Columns::Any(_)), "{to}: {own:?}");
        }
    }
}
