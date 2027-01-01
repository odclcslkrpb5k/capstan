//! Making planes smaller and larger.

use std::num::NonZeroUsize;
use std::ops::Range;

use crate::{Error, Fields, Plane, Row, Rows, Samples};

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

/// Where rows of samples of one kind come from.
trait Lines<T>: Sync {
    /// Row `number`, or an empty one if there is none.
    fn line(&self, number: usize) -> &[T];
}

/// Rows that lie one after another.
struct Flat<'a, T> {
    samples: &'a [T],
    width: usize,
}

impl<T: Sync> Lines<T> for Flat<'_, T> {
    fn line(&self, number: usize) -> &[T] {
        let from = number.saturating_mul(self.width);
        self.samples.get(from..from.saturating_add(self.width)).unwrap_or(&[])
    }
}

impl Lines<u8> for &dyn Rows {
    fn line(&self, number: usize) -> &[u8] {
        if let Row::Narrow(own) = self.row(number) { own } else { &[] }
    }
}

impl Lines<u16> for &dyn Rows {
    fn line(&self, number: usize) -> &[u16] {
        if let Row::Wide(own) = self.row(number) { own } else { &[] }
    }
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
    fields: Fields,
}

/// How many samples fall on one pixel, whole ones only.
pub(crate) fn block(from: usize, to: usize) -> NonZeroUsize {
    from.checked_div(to).and_then(NonZeroUsize::new).unwrap_or(NonZeroUsize::MIN)
}

/// The average of each block of samples. What is left over at the right and below is averaged too.
pub(crate) fn smaller<'a>(
    plane: &Plane<'a>,
    block: (NonZeroUsize, NonZeroUsize),
    fields: Fields,
    threads: NonZeroUsize,
) -> Result<Own<'a>, Error> {
    let (width, height) = (plane.width, plane.height);
    let block = (block.0.get(), block.1.get());
    if block == (1, 1) {
        return Ok(Own { width, height, samples: Kept::Theirs(plane.samples), fields });
    }
    let made = match plane.samples {
        Samples::Narrow(samples) => {
            averages::<u8>(&Flat { samples, width }, (width, height), block, threads)
        }
        Samples::Wide(samples) => {
            averages::<u16>(&Flat { samples, width }, (width, height), block, threads)
        }
        Samples::Rows(own) => match own.row(0) {
            Row::Narrow(_) => averages::<u8>(&own, (width, height), block, threads),
            Row::Wide(_) => averages::<u16>(&own, (width, height), block, threads),
        },
    };
    let (width, height) = (width.div_ceil(block.0), height.div_ceil(block.1));
    // Rows of both times are in each average.
    let fields = if block.1 == 1 { fields } else { Fields::One };
    Ok(Own { width, height, samples: Kept::Made(made?), fields })
}

/// Averages of blocks with up to so many samples are had without a division: see [`Average`].
const QUICK: usize = 256;

/// The rounded average of a full block, from the sum of its samples.
///
/// A processor divides one number in some twenty steps, and multiplies four in one. A sum of [`QUICK`] samples of 16 bits, and half of
/// their count for rounding, is below 2^25. With `factor` = 2^40 / count, rounded up, the product is too large by less than sum / 2^40 < 2^-15,
/// and a quotient that is not whole is at least 1 / count >= 2^-8 below the next whole one: so nothing is rounded up that should not be.
struct Average {
    half: u64,
    factor: u64,
}

impl Average {
    /// Bits of `factor` behind the point: enough for the reckoning above, and few enough that a product of up to 2^56 has room in 64 bits.
    const POINT: u32 = 40;

    fn new(count: usize) -> Self {
        let count = u64::try_from(count).unwrap_or(1).max(1);
        Self { half: count / 2, factor: (1_u64 << Self::POINT).div_ceil(count) }
    }

    fn of(&self, sum: u32) -> u16 {
        let own = u64::from(sum).wrapping_add(self.half).wrapping_mul(self.factor);
        u16::try_from(own.wrapping_shr(Self::POINT)).unwrap_or(u16::MAX)
    }
}

/// Adds each `N` samples of a row to a sum, and what is left over to the last one.
fn add<T: Copy + Into<u32>, const N: usize>(row: &[T], sums: &mut [u32]) {
    let (whole, rest) = row.as_chunks::<N>();
    for (sum, own) in sums.iter_mut().zip(whole) {
        *sum = own.iter().fold(*sum, |all, one| all.wrapping_add((*one).into()));
    }
    if let (false, Some(last)) = (rest.is_empty(), sums.last_mut()) {
        *last = rest.iter().fold(*last, |all, one| all.wrapping_add((*one).into()));
    }
}

fn averages<T: Copy + Into<u32>>(
    plane: &dyn Lines<T>,
    size: (usize, usize),
    block: (usize, usize),
    threads: NonZeroUsize,
) -> Result<Vec<u16>, Error> {
    let (width, height) = (size.0.div_ceil(block.0), size.1.div_ceil(block.1));
    let count = width.saturating_mul(height);
    let mut samples = Vec::new();
    samples.try_reserve_exact(count).map_err(|_error| Error::Memory)?;
    samples.resize(count, 0);
    // Each thread has some rows of blocks.
    let each = height.div_ceil(threads.get()).max(1);
    let firsts = (0..size.1).step_by(each.saturating_mul(block.1).max(1));
    let to = firsts.zip(samples.chunks_mut(width.saturating_mul(each).max(1)));
    let band = |(from, to): (usize, &mut [u16])| {
        averages_of(plane, from..size.1, (size.0, width.max(1)), block, to)
    };
    crate::share(to, band)?;
    Ok(samples)
}

/// The averages of some rows of blocks, `width` in each of `across` samples: of as many of `rows` as there is room for.
fn averages_of<T: Copy + Into<u32>>(
    plane: &dyn Lines<T>,
    rows: Range<usize>,
    (across, width): (usize, usize),
    block: (usize, usize),
    to: &mut [u16],
) -> Result<(), Error> {
    if block.0.saturating_mul(block.1) > QUICK {
        return averages_of_many(plane, rows, width, block, to);
    }
    let mut sums = Vec::new();
    sums.try_reserve_exact(width).map_err(|_error| Error::Memory)?;
    // The last of a row may have fewer samples.
    let last = across.checked_rem(block.0).filter(|own| *own > 0).unwrap_or(block.0);
    let firsts = rows.clone().step_by(block.1.max(1));
    for (first, to) in firsts.zip(to.chunks_mut(width)) {
        sums.clear();
        sums.resize(width, 0);
        let mut count = 0_usize;
        for row in (first..rows.end).take(block.1).map(|number| plane.line(number)) {
            count = count.saturating_add(1);
            // What the compiler knows the length of, it does many at once.
            match block.0 {
                1 => add::<T, 1>(row, &mut sums),
                2 => add::<T, 2>(row, &mut sums),
                3 => add::<T, 3>(row, &mut sums),
                4 => add::<T, 4>(row, &mut sums),
                _ => {
                    for (sum, own) in sums.iter_mut().zip(row.chunks(block.0)) {
                        *sum = own.iter().fold(*sum, |all, one| all.wrapping_add((*one).into()));
                    }
                }
            }
        }
        let average = Average::new(count.saturating_mul(block.0));
        for (to, sum) in to.iter_mut().zip(&sums) {
            *to = average.of(*sum);
        }
        if let (Some(to), Some(sum)) = (to.last_mut(), sums.last()) {
            *to = Average::new(count.saturating_mul(last)).of(*sum);
        }
    }
    Ok(())
}

/// The same for blocks of any size, whose sums can be larger.
fn averages_of_many<T: Copy + Into<u32>>(
    plane: &dyn Lines<T>,
    rows: Range<usize>,
    width: usize,
    block: (usize, usize),
    to: &mut [u16],
) -> Result<(), Error> {
    let mut sums: Vec<(u64, u64)> = Vec::new();
    sums.try_reserve_exact(width).map_err(|_error| Error::Memory)?;
    let firsts = rows.clone().step_by(block.1.max(1));
    for (first, to) in firsts.zip(to.chunks_mut(width)) {
        sums.clear();
        sums.resize(width, (0, 0));
        for row in (first..rows.end).take(block.1).map(|number| plane.line(number)) {
            for (sum, own) in sums.iter_mut().zip(row.chunks(block.0)) {
                let all =
                    own.iter().fold(0_u64, |all, one| all.wrapping_add(u64::from((*one).into())));
                sum.0 = sum.0.wrapping_add(all);
                sum.1 = sum.1.wrapping_add(u64::try_from(own.len()).unwrap_or(1));
            }
        }
        let average = |(sum, count): &(u64, u64)| {
            let rounded = sum.wrapping_add(count.wrapping_shr(1));
            u16::try_from(rounded.checked_div(*count).unwrap_or(0)).unwrap_or(u16::MAX)
        };
        for (to, own) in to.iter_mut().zip(sums.iter().map(average)) {
            *to = own;
        }
    }
    Ok(())
}

/// For each of `to` pixels, where it lies among `count` samples of a plane, each of which is there for `step` of the `light` samples of light.
/// `corner` is `None` for light and for colours that are not halved. For halved ones it says whether each lies at the first of those, and not in
/// the middle of them.
pub(crate) fn taps(
    (light, step): (usize, usize),
    count: usize,
    to: usize,
    corner: Option<bool>,
) -> Result<Vec<Tap>, Error> {
    let number = |own: usize| i64::try_from(own).map_err(|_error| Error::Room);
    let (light, last, to) = (number(light)?, count.saturating_sub(1), number(to)?);
    let step = number(step)?;
    let part = |own: i64| own.checked_div(step).unwrap_or(own);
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
            Some(true) => part(middle.saturating_sub(whole / 2)),
            Some(false) => part(middle).saturating_sub(whole / 2),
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
            Kept::Theirs(Samples::Narrow(own)) => self.any_row(&self.flat(own), tap, out),
            Kept::Theirs(Samples::Wide(own)) => self.any_row(&self.flat(own), tap, out),
            Kept::Theirs(Samples::Rows(own)) => match own.row(0) {
                Row::Narrow(_) => self.any_row::<u8>(own, tap, out),
                Row::Wide(_) => self.any_row::<u16>(own, tap, out),
            },
            Kept::Made(own) => self.any_row(&self.flat(own), tap, out),
        }
    }

    fn flat<'b, T>(&self, samples: &'b [T]) -> Flat<'b, T> {
        Flat { samples, width: self.width }
    }

    fn any_row<T: Copy + Into<i32>>(&self, samples: &dyn Lines<T>, tap: Tap, out: &mut [i32]) {
        let later = match self.fields {
            Fields::One => return row(samples, tap, out),
            Fields::UpperFirst => 1,
            Fields::LowerFirst => 0,
        };
        let is_later = |number: usize| number % 2 == later;
        if is_later(tap.at) {
            self.later_row(samples, tap.at, |to, own| *to = own, out);
        } else {
            row(samples, Tap { weight: 0, ..tap }, out);
        }
        if tap.weight == 0 {
            return;
        }
        let mix = |to: &mut i32, own| *to = between(*to, own, tap.weight);
        if is_later(tap.next) {
            self.later_row(samples, tap.next, mix, out);
        } else {
            for (to, own) in out.iter_mut().zip(samples.line(tap.next)) {
                mix(to, (*own).into());
            }
        }
    }

    /// A row that was taken later than those beside it. Where something moved it sticks out from both of them, and is like the next rows of its
    /// own time: there it is moved towards them. A thin line that stays also sticks out, but is not like those, and is kept.
    fn later_row<T: Copy + Into<i32>>(
        &self,
        samples: &dyn Lines<T>,
        number: usize,
        put: impl Fn(&mut i32, i32),
        out: &mut [i32],
    ) {
        let bottom = self.height.saturating_sub(1);
        let row = |own: Option<usize>, other: Option<usize>| {
            let there = |own: &usize| *own <= bottom;
            let own = own.filter(there).or(other.filter(there)).unwrap_or(number);
            samples.line(own)
        };
        let [above, below] = [number.checked_sub(1), number.checked_add(1)];
        let [far_above, far_below] = [number.checked_sub(2), number.checked_add(2)];
        let beside = row(above, below).iter().zip(row(below, above));
        let alike = row(far_above, far_below).iter().zip(row(far_below, far_above));
        let rows = samples.line(number).iter().zip(beside).zip(alike);
        for (to, ((own, beside), alike)) in out.iter_mut().zip(rows) {
            let own: i32 = (*own).into();
            let [a, b]: [i32; 2] = [(*beside.0).into(), (*beside.1).into()];
            let [c, d]: [i32; 2] = [(*alike.0).into(), (*alike.1).into()];
            // (Samples have 16 bits at the most, so that nothing wraps.)
            let slack = own.wrapping_sub(c).wrapping_abs().min(own.wrapping_sub(d).wrapping_abs());
            let least = a.min(b).wrapping_sub(slack);
            let most = a.max(b).wrapping_add(slack);
            put(to, own.min(most).max(least));
        }
    }
}

fn row<T: Copy + Into<i32>>(samples: &dyn Lines<T>, tap: Tap, out: &mut [i32]) {
    let first = samples.line(tap.at);
    if tap.weight == 0 {
        for (to, from) in out.iter_mut().zip(first) {
            *to = (*from).into();
        }
        return;
    }
    for ((to, one), other) in out.iter_mut().zip(first).zip(samples.line(tap.next)) {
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
                let own = taps((light, 2), count, light, corner).unwrap();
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
            let own = Columns::new(taps((16, 1), 16, to, None).unwrap());
            assert!(matches!(own, Columns::Any(_)), "{to}: {own:?}");
        }
    }

    /// Whatever the block, the size and the threads, each average is the one that a division gives.
    #[test]
    fn averages_are_those_of_a_division() {
        let threads = |own| NonZeroUsize::new(own).unwrap();
        for (width, height) in [(1_usize, 1_usize), (7, 5), (48, 31), (65, 64)] {
            // The largest there are among them, as those have the largest sums.
            let wide: Vec<u16> = (0..width * height)
                .map(|own| {
                    if own % 5 == 0 {
                        u16::MAX
                    } else {
                        u16::try_from(own * 7919 % 65_521).unwrap()
                    }
                })
                .collect();
            let narrow: Vec<u8> = wide.iter().map(|own| own.to_le_bytes()[1]).collect();
            for block in (1..20).flat_map(|across| (1..20).map(move |down| (across, down))) {
                let average = |at: usize| {
                    let (x, y) = (at % width.div_ceil(block.0), at / width.div_ceil(block.0));
                    let rows = y * block.1..((y + 1) * block.1).min(height);
                    let columns = x * block.0..((x + 1) * block.0).min(width);
                    let count = rows.len() * columns.len();
                    let sum = |of: &dyn Fn(usize) -> usize| -> usize {
                        rows.clone()
                            .flat_map(|y| columns.clone().map(move |x| y * width + x))
                            .map(of)
                            .sum()
                    };
                    let own = [sum(&|at| wide[at].into()), sum(&|at| narrow[at].into())];
                    own.map(|sum| u16::try_from((sum + count / 2) / count).unwrap())
                };
                let count = width.div_ceil(block.0) * height.div_ceil(block.1);
                let right: Vec<_> = (0..count).map(average).collect();
                for own in [1, 3] {
                    let one = averages(
                        &Flat { samples: &wide, width },
                        (width, height),
                        block,
                        threads(own),
                    )
                    .unwrap();
                    let other = averages(
                        &Flat { samples: &narrow, width },
                        (width, height),
                        block,
                        threads(own),
                    )
                    .unwrap();
                    let made: Vec<_> =
                        one.into_iter().zip(other).map(|own| [own.0, own.1]).collect();
                    assert_eq!(made, right, "{width}x{height} by {block:?}");
                }
            }
        }
    }

    /// Any sum of so few samples: at each step of the quotient, where rounding could go wrong.
    #[test]
    fn a_quick_average_is_exact() {
        for count in 1..=QUICK {
            let average = Average::new(count);
            let most = usize::from(u16::MAX) * count;
            for sum in (0..=usize::from(u16::MAX)).step_by(37).flat_map(|own| {
                let edge = own * count + count.div_ceil(2);
                [edge.saturating_sub(1), edge, edge + 1]
            }) {
                let sum = sum.min(most);
                let right = u16::try_from((sum + count / 2) / count).unwrap();
                assert_eq!(average.of(u32::try_from(sum).unwrap()), right, "{sum} / {count}");
            }
        }
    }
}
