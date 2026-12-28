//! How much of which tone is in some samples: a Fourier transform (Cooley and Tukey's), behind a window.

use std::f64::consts::TAU;

use crate::{NoMemory, sound};

/// What is quieter is told as this, in dB: below all that 24 bits can hold (-144) and what this arithmetic gets wrong.
pub const QUIETEST: f32 = -160.0;

/// The least and the most samples at once, as powers of two: 64 tell tones 750 Hz apart at 48,000 a second, and 32,768 tell 1.5.
const LEAST: u32 = 6;
const MOST: u32 = 15;

/// The mean of Hann's window: so much is left of a tone behind it, and has to be made up for.
const LEFT: f64 = 0.5;

/// A number of two parts.
type Complex = (f64, f64);

/// Finds the tones in so many samples at once.
#[derive(Debug)]
pub struct Spectrum {
    /// Which sample goes where before the first step: by its number with the bits the other way round.
    order: Vec<usize>,
    /// Hann's window: it lets the samples begin and end with nothing. Without it a tone that does not fit would be seen all over.
    window: Vec<f64>,
    /// Half a turn, in as many steps as half the samples.
    turns: Vec<Complex>,
    work: Vec<Complex>,
    /// For each tone, the square of how high its wave is.
    found: Vec<f32>,
}

fn room<T>(count: usize) -> Result<Vec<T>, NoMemory> {
    let mut own = Vec::new();
    own.try_reserve_exact(count).map_err(|_unavailable| NoMemory)?;
    Ok(own)
}

impl Spectrum {
    /// For 2 to the power of `bits` samples, or the nearest that there is: 6 to 15.
    ///
    /// # Errors
    /// Where there is no memory.
    pub fn new(bits: u32) -> Result<Self, NoMemory> {
        let bits = bits.clamp(LEAST, MOST);
        let count = 1_u32.wrapping_shl(bits);
        let all = usize::try_from(count).map_err(|_too_many| NoMemory)?;
        let half = all.div_euclid(2);
        let turn = |own: u32| f64::from(own) / f64::from(count) * TAU;
        let (mut order, mut window, mut turns) = (room(all)?, room(all)?, room(half)?);
        let back = |own: u32| own.reverse_bits().wrapping_shr(u32::BITS.saturating_sub(bits));
        order.extend((0..count).map(|own| usize::try_from(back(own)).unwrap_or(0)));
        window.extend((0..count).map(|own| turn(own).cos().mul_add(-0.5, 0.5)));
        turns.extend((0..count.div_euclid(2)).map(|own| (turn(own).cos(), -turn(own).sin())));
        Ok(Self { order, window, turns, work: room(all)?, found: room(half.saturating_add(1))? })
    }

    /// How many samples it takes.
    #[must_use]
    pub fn count(&self) -> usize {
        self.order.len()
    }

    /// How loud each tone is, on the side where it is louder: the square of how high its wave is, of which [`decibels`] tells more. `sample` has the
    /// samples of both sides by their number. The first is no tone but what the samples are off the middle by, and the last has half as many waves
    /// as there are samples; all are as far apart.
    pub fn of(&mut self, sample: impl Fn(usize) -> [f32; 2]) -> &[f32] {
        let window = &self.window;
        // Two sides are transformed at once, as the two parts of one number.
        let first = |own: &usize| {
            let [left, right] = sample(*own).map(|own| f64::from(sound(own)));
            let window = window.get(*own).copied().unwrap_or(0.0);
            (left * window, right * window)
        };
        self.work.clear();
        self.work.extend(self.order.iter().map(first));
        let mut half = 1_usize;
        while half < self.work.len() {
            let long = half.saturating_mul(2);
            let step = self.turns.len().div_euclid(half).max(1);
            for part in self.work.chunks_exact_mut(long) {
                let (first, second) = part.split_at_mut(half);
                let turns = self.turns.iter().step_by(step);
                for ((one, two), turn) in first.iter_mut().zip(second).zip(turns) {
                    let turned = (two.0 * turn.0 - two.1 * turn.1, two.0 * turn.1 + two.1 * turn.0);
                    *two = (one.0 - turned.0, one.1 - turned.1);
                    *one = (one.0 + turned.0, one.1 + turned.1);
                }
            }
            half = long;
        }
        let last = self.turns.len();
        let count = f64::from(u32::try_from(self.order.len()).unwrap_or(u32::MAX));
        // Each tone is there twice, once as if it went backwards. Of a side alone the two mirror each other, by which the sides are told apart.
        let back = self.work.first().into_iter().chain(self.work.iter().rev());
        let loud = |(at, (own, back)): (usize, (&Complex, &Complex))| {
            let left = (own.0 + back.0, own.1 - back.1);
            let right = (own.1 + back.1, back.0 - own.0);
            let square = |own: Complex| own.0 * own.0 + own.1 * own.1;
            // Both of the first and the last are the same one.
            let twice = if at == 0 || at == last { 0.5 } else { 1.0 };
            let part = twice / count / LEFT;
            #[expect(
                clippy::as_conversions,
                clippy::cast_possible_truncation,
                reason = "a small number, of which fewer digits will do"
            )]
            let own = (square(left).max(square(right)) * part * part) as f32;
            own
        };
        self.found.clear();
        let all = self.work.iter().zip(back).take(last.saturating_add(1));
        self.found.extend(all.enumerate().map(loud));
        &self.found
    }
}

/// How loud what has this square is, in dB: 0 is a wave as high as there can be.
#[must_use]
pub fn decibels(square: f32) -> f32 {
    (10.0 * square.max(f32::MIN_POSITIVE).log10()).max(QUIETEST)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In dB, of one side while the other has something else.
    fn told(own: &mut Spectrum, samples: &[f32]) -> Vec<f32> {
        let sample = |at: usize| samples.get(at).copied().unwrap_or(0.0);
        let left: Vec<f32> = own.of(|at| [sample(at), 0.0]).iter().copied().map(decibels).collect();
        let right = own.of(|at| [0.0, sample(at)]).iter().copied().map(decibels);
        assert!(left.iter().zip(right).all(|own| (own.0 - own.1).abs() < 0.01 || *own.0 < -130.0));
        left
    }

    fn wave(count: u16, turns: f64, high: f64) -> Vec<f32> {
        let own = |at| (f64::from(at) / f64::from(count) * turns * TAU).sin() * high;
        #[expect(clippy::as_conversions, clippy::cast_possible_truncation, reason = "as sound is")]
        let own = (0..count).map(|at| own(at) as f32).collect();
        own
    }

    /// As its definition has it, without anything clever.
    #[test]
    fn it_is_the_transform_of_what_the_window_leaves() {
        let mut state = 7_u32;
        let samples: Vec<f32> = (0..64)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                f32::from(u16::try_from(state >> 16).unwrap()) / 32_768.0 - 1.0
            })
            .collect();
        let mut own = Spectrum::new(6).unwrap();
        let found = told(&mut own, &samples);
        assert_eq!(found.len(), 33);
        for (tone, found) in (0_u32..).zip(found) {
            let mut sum = (0.0, 0.0);
            for (at, sample) in (0_u32..).zip(&samples) {
                let window = (f64::from(at) * TAU / 64.0).cos() * -0.5 + 0.5;
                let turn = f64::from(tone * at) * TAU / 64.0;
                sum.0 += f64::from(*sample) * window * turn.cos();
                sum.1 -= f64::from(*sample) * window * turn.sin();
            }
            let twice = if tone == 0 || tone == 32 { 1.0 } else { 2.0 };
            let wanted = 20.0 * (sum.0.hypot(sum.1) * twice / 32.0).log10();
            assert!((f64::from(found) - wanted).abs() < 1e-3, "{tone}: {found} for {wanted}");
        }
    }

    /// A scale is only worth something if what is on it is right: how high a wave is, and which.
    #[test]
    fn a_wave_is_where_and_as_loud_as_it_is() {
        for bits in [6, 10, 12, 15] {
            let mut own = Spectrum::new(bits).unwrap();
            let count = u16::try_from(own.count()).unwrap();
            for (turns, high, wanted) in [(8, 1.0, 0.0), (11, 0.5, -6.0206), (20, 0.001, -60.0)] {
                let found = told(&mut own, &wave(count, f64::from(turns), high));
                let at = usize::try_from(turns).unwrap();
                assert!((found[at] - wanted).abs() < 0.01, "{bits}: {} for {wanted}", found[at]);
                // Hann's window spreads it over the two beside, at half the height, and no farther.
                assert!((found[at + 1] - wanted + 6.0206).abs() < 0.01);
                assert!(found[at + 2] < wanted - 90.0, "{bits}: {}", found[at + 2]);
            }
        }
    }

    /// One that does not fit is seen less high by 1.42 dB at the most, as is known of this window.
    #[test]
    fn a_wave_between_two_tones_is_told_a_little_too_low() {
        let mut own = Spectrum::new(12).unwrap();
        let found = told(&mut own, &wave(4096, 100.5, 1.0));
        assert!((found[100] + 1.42).abs() < 0.01 && (found[101] + 1.42).abs() < 0.01);
        assert!(found[120] < -80.0);
    }

    /// Two waves at once, one on each side, are told as each alone.
    #[test]
    fn the_sides_do_not_mix() {
        let mut own = Spectrum::new(10).unwrap();
        let (one, two) = (wave(1024, 50.0, 1.0), wave(1024, 200.0, 0.1));
        let found = own.of(|at| [one[at], two[at]]).to_vec();
        for (at, wanted) in [(50, 0.0), (200, -20.0), (824 - 512, QUIETEST)] {
            let own = decibels(found[at]);
            assert!((own - wanted).abs() < 0.01 || own.max(wanted) < -120.0, "{at}: {own}");
        }
    }

    #[test]
    fn silence_and_what_is_no_number_are_nothing() {
        let mut own = Spectrum::new(8).unwrap();
        assert!(told(&mut own, &[]).iter().all(|own| *own == QUIETEST));
        assert!(told(&mut own, &[f32::NAN; 256]).iter().all(|own| *own == QUIETEST));
        // As many samples as there can be, however many are asked for.
        assert_eq!([0, 99].map(|own| Spectrum::new(own).unwrap().count()), [64, 32_768]);
    }
}
