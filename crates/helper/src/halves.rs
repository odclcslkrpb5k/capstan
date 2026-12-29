//! Sound with more samples a second than a player is given, made slower by halves: that of one bit a sample, as on SACDs, and that of some studios.
//!
//! Each time all that would have no place any more is taken away first, as it would come back as other tones.

use std::f64::consts::PI;

use capstan_talk::{Rate, Reason};

use crate::sound::Both;

/// So many samples to each side of the middle one are used. With them all tones up to 0.85 of the highest that is left stay as they were: up to 75 kHz where
/// 176,400 samples a second are.
const SIDE: usize = 33;
/// Every other one of them counts for nothing, and those on both sides count the same.
const PAIRS: usize = SIDE.div_ceil(2);
/// How many samples there must be for one that comes out.
const SPAN: usize = 2 * SIDE + 1;
/// How soft what is taken away becomes, as Kaiser's window has it: 80 dB less.
const SOFT: f64 = 8.0;
/// So often it is made half as much at the most: 16 times 192,000 is more than the fastest there is, 512 times the rate of CDs in bits, and so an eighth of
/// that in samples.
const MOST: u32 = 4;

/// One time half.
#[derive(Debug, Default)]
struct Half {
    /// The last ones that were given, of which more is to be made.
    past: Vec<Both>,
}

pub(crate) struct Halves {
    /// Samples a second before it.
    from: u32,
    shares: [f32; PAIRS],
    all: Vec<Half>,
}

impl Halves {
    /// For sound of that rate; and which it has after it. None where that is no rate that makes sense.
    pub(crate) fn new(from: u32) -> Option<(Self, Rate)> {
        let (times, rate) = (0..=MOST).find_map(|own| {
            let is_whole = from.trailing_zeros() >= own;
            Some((own, Rate::new(from.wrapping_shr(own)).filter(|_| is_whole)?))
        })?;
        let mut own = Self { from, shares: shares(), all: Vec::new() };
        own.all.resize_with(usize::try_from(times).ok()?, Half::default);
        own.reset();
        Some((own, rate))
    }

    pub(crate) fn from(&self) -> u32 {
        self.from
    }

    /// Forgets all that was given.
    pub(crate) fn reset(&mut self) {
        for own in &mut self.all {
            own.past.clear();
            // The first two that are given make the one that belongs to the first of them, [`Halves::late`] later.
            own.past.resize(SPAN.saturating_sub(2), Both::default());
        }
    }

    /// So many samples, of those that come out, before it is right after a reset.
    pub(crate) fn lead(&self) -> u32 {
        // (Each time is over a time half as long as the next, so that all are less than two of the last.)
        if self.all.is_empty() { 0 } else { u32::try_from(SPAN).unwrap_or(0) }
    }

    /// How many samples later than they belong they come out.
    pub(crate) fn late(&self) -> i64 {
        // Each time it is half of one side, and that again half as much for each time after it.
        let side = PAIRS.saturating_sub(1);
        let late = (0..self.all.len()).map(|own| side.checked_shr(u32::try_from(own).unwrap_or(0)));
        late.flatten().fold(0, |sum, own| sum.saturating_add(i64::try_from(own).unwrap_or(0)))
    }

    /// Makes them fewer. After the last ones come those that are late.
    pub(crate) fn go(&mut self, mut own: Vec<Both>, is_last: bool) -> Result<Vec<Both>, Reason> {
        if is_last {
            let late = usize::try_from(self.late()).unwrap_or(0);
            let more = self.all.iter().fold(late, |sum, _| sum.saturating_mul(2));
            own.try_reserve(more).map_err(|_error| Reason::TooMuch)?;
            own.resize(own.len().saturating_add(more), Both::default());
        }
        for half in &mut self.all {
            own = half.go(&own, &self.shares)?;
        }
        Ok(own)
    }
}

impl Half {
    fn go(&mut self, own: &[Both], shares: &[f32; PAIRS]) -> Result<Vec<Both>, Reason> {
        self.past.try_reserve(own.len()).map_err(|_error| Reason::TooMuch)?;
        self.past.extend_from_slice(own);
        let mut all = Vec::new();
        let most = self.past.len().div_euclid(2);
        all.try_reserve_exact(most).map_err(|_error| Reason::TooMuch)?;
        let spans = self.past.array_windows::<SPAN>().step_by(2);
        all.extend(spans.map(|own| one(own, shares)));
        let done = all.len().saturating_mul(2).min(self.past.len());
        self.past.drain(..done);
        Ok(all)
    }
}

/// The one that comes out for the middle of these.
fn one(own: &[Both; SPAN], shares: &[f32; PAIRS]) -> Both {
    let (before, rest) = own.split_at(SIDE);
    let mut sum = rest.first().copied().unwrap_or_default().map(|own| own * 0.5);
    let pairs = before.iter().rev().step_by(2).zip(rest.iter().skip(1).step_by(2));
    for ((before, after), share) in pairs.zip(shares) {
        for ((sum, before), after) in sum.iter_mut().zip(before).zip(after) {
            *sum += (before + after) * share;
        }
    }
    sum
}

/// How much those beside the middle count, the nearest first: a filter that lets through the lower half of all tones, in Kaiser's window. (Oppenheim and
/// Schafer, Discrete-Time Signal Processing, 7.5.3.)
fn shares() -> [f32; PAIRS] {
    let mut all = [0.0_f64; PAIRS];
    let side = f64::from(u32::try_from(SIDE).unwrap_or(u32::MAX));
    let mut sum = 0.0;
    for (own, at) in all.iter_mut().zip((1..u32::MAX).step_by(2)) {
        let at = f64::from(at);
        let near = at / side;
        *own = (PI * at / 2.0).sin() / (PI * at) * bessel(SOFT * (1.0 - near * near).sqrt());
        sum += *own;
    }
    // Together with the middle one they are 1, so that nothing gets louder.
    all.map(|own| single(own / sum / 4.0))
}

/// The modified Bessel function of the first kind and order 0, but for a factor that is the same for all.
fn bessel(own: f64) -> f64 {
    // (So many parts of the sum are exact for all up to [`SOFT`].)
    let (mut sum, mut part) = (1.0, 1.0);
    for at in 1..40_u32 {
        let by = own / 2.0 / f64::from(at);
        part *= by * by;
        sum += part;
    }
    sum
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::as_conversions,
    reason = "to the nearest is what is wanted"
)]
fn single(own: f64) -> f32 {
    own as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone of so many Hz, as loud as can be on the left, and half of that on the right.
    fn tone(hertz: f64, rate: u32, count: u32) -> Vec<Both> {
        let turn = |at: u32| (2.0 * PI * hertz * f64::from(at) / f64::from(rate)).sin();
        (0..count).map(turn).map(|own| [single(own), single(own / 2.0)]).collect()
    }

    fn most(own: &[Both]) -> f32 {
        own.iter().fold(0.0, |most, own| own[0].abs().max(most))
    }

    #[test]
    fn a_tone_is_the_same_with_fewer_samples_and_at_its_place() {
        for (from, wanted) in [
            (192_000, 192_000),
            (352_800, 176_400),
            (384_000, 192_000),
            (705_600, 176_400),
            (1_411_200, 176_400),
            (2_822_400, 176_400),
        ] {
            let (mut halves, rate) = Halves::new(from).unwrap();
            assert_eq!(rate.get(), wanted);
            let count = 3000;
            for hertz in [0.0, 1000.0, 20_000.0, 74_000.0] {
                halves.reset();
                let all = tone(hertz, from, count * (from / wanted));
                // In parts of any length, also of an odd one.
                let mut own = Vec::new();
                for (at, part) in all.chunks(1001).enumerate() {
                    let is_last = (at + 1) * 1001 >= all.len();
                    own.extend(halves.go(part.to_vec(), is_last).unwrap());
                }
                let late = usize::try_from(halves.late()).unwrap();
                assert_eq!(own.len(), usize::try_from(count).unwrap() + late);
                let wanted = tone(hertz, wanted, count);
                // (Where it begins and ends, what is before and after counts too.)
                let off: Vec<_> = own[late..]
                    .iter()
                    .zip(&wanted)
                    .skip(70)
                    .take(2860)
                    .map(|(own, wanted)| [own[0] - wanted[0], own[1] - wanted[1]])
                    .collect();
                assert!(most(&off) < 5e-4, "{hertz} Hz of {from}: {} off", most(&off));
            }
        }
    }

    #[test]
    fn tones_that_have_no_place_any_more_are_gone() {
        for hertz in [103_000.0, 150_000.0, 175_000.0, 250_000.0, 351_000.0, 700_000.0, 1_410_000.0]
        {
            let (mut halves, _) = Halves::new(2_822_400).unwrap();
            let own = halves.go(tone(hertz, 2_822_400, 48_000), false).unwrap();
            assert!(most(&own[70..]) < 2e-4, "{hertz} Hz: {}", most(&own[70..]));
        }
    }

    #[test]
    fn rates_that_make_no_sense_are_none() {
        for own in [0, 7999, 192_001, 352_801, 200_002 * 3 + 1, 6_144_001, 12_288_000] {
            assert!(Halves::new(own).is_none(), "{own}");
        }
        assert_eq!(Halves::new(3_072_000).unwrap().1.get(), 192_000);
        // Those that need nothing are left as they are.
        let (mut own, _) = Halves::new(48_000).unwrap();
        assert_eq!((own.late(), own.lead()), (0, 0));
        assert_eq!(own.go(vec![[0.5, 0.25]; 3], true).unwrap(), [[0.5, 0.25]; 3]);
    }
}
