//! Making planes smaller and larger.

use std::borrow::Cow;
use std::num::NonZeroUsize;

use crate::{Error, Plane};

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

/// A plane that is borrowed or was made.
pub(crate) struct Own<'a> {
    pub(crate) width: usize,
    pub(crate) height: usize,
    samples: Cow<'a, [u16]>,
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
    let whole =
        Own { width: plane.width, height: plane.height, samples: Cow::Borrowed(plane.samples) };
    let block = (block.0.get(), block.1.get());
    if block == (1, 1) {
        return Ok(whole);
    }
    let (width, height) = (plane.width.div_ceil(block.0), plane.height.div_ceil(block.1));
    let mut samples = Vec::new();
    samples.try_reserve_exact(width.saturating_mul(height)).map_err(|_error| Error::Memory)?;
    let mut sums: Vec<(u64, u64)> = Vec::new();
    sums.try_reserve_exact(width).map_err(|_error| Error::Memory)?;
    for rows in plane.samples.chunks(plane.width.saturating_mul(block.1).max(1)) {
        sums.clear();
        sums.resize(width, (0, 0));
        for row in rows.chunks(plane.width.max(1)) {
            for (sum, own) in sums.iter_mut().zip(row.chunks(block.0)) {
                let all = own.iter().fold(0_u64, |all, one| all.wrapping_add(u64::from(*one)));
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
    Ok(Own { width, height, samples: Cow::Owned(samples) })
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
    fn whole_row(&self, number: usize) -> &[u16] {
        let from = number.saturating_mul(self.width);
        self.samples.get(from..from.saturating_add(self.width)).unwrap_or(&[])
    }

    /// A row between two rows.
    pub(crate) fn row(&self, tap: Tap, out: &mut [i32]) {
        let first = self.whole_row(tap.at);
        if tap.weight == 0 {
            for (to, from) in out.iter_mut().zip(first) {
                *to = i32::from(*from);
            }
            return;
        }
        for ((to, one), other) in out.iter_mut().zip(first).zip(self.whole_row(tap.next)) {
            *to = between(i32::from(*one), i32::from(*other), tap.weight);
        }
    }
}

/// The samples of a row at the places of the pixels.
pub(crate) fn along(row: &[i32], taps: &[Tap], out: &mut [i32]) {
    for (to, tap) in out.iter_mut().zip(taps) {
        let sample = |at: usize| row.get(at).copied().unwrap_or(0);
        *to = between(sample(tap.at), sample(tap.next), tap.weight);
    }
}
