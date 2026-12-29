//! Undoes what some tapes were recorded with: high tones louder, so that the noise of the way back is made less with them.

use crate::sound::Both;

/// A filter with one step back in what goes in, and one in what comes out.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Curve {
    /// How much of what came out last goes on.
    pole: f32,
    /// How much of what went in last is taken away.
    zero: f32,
}

impl Curve {
    /// Of 50 and 15 µs: from some 3 kHz on tones are made less, by up to 10.5 dB. The numbers were fitted to that curve, up to 20 kHz
    /// and at 32 kHz up to 15: they are within 0.05 dB of it at 48 kHz, 0.08 at 44.1 and 0.12 at 32. (What is usual, to make them from the two
    /// times by the bilinear way, is off by 0.85, 0.97 and 1.59.) None for other rates, which tapes do not have.
    const fn of(rate: u32) -> Option<Self> {
        match rate {
            48_000 => Some(Self { pole: 0.6539, zero: 0.2284 }),
            44_100 => Some(Self { pole: 0.6268, zero: 0.1897 }),
            32_000 => Some(Self { pole: 0.5171, zero: 0.0657 }),
            _ => None,
        }
    }
}

/// Where it is in the sound: the last of what went in and of what came out.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Emphasis(Option<(Both, Both)>);

impl Emphasis {
    /// The next part of a sound, which goes on from the one before.
    ///
    /// The first is taken to go on from a sound that was as its first sample for long. What that makes wrong is below the last of 16 bits
    /// after 26 samples, half a millisecond, so that nothing before a place has to be read to hear it from there.
    pub(crate) fn undo(&mut self, all: &mut [Both], rate: u32) {
        let Some(Curve { pole, zero }) = Curve::of(rate) else { return };
        let Some(first) = all.first() else { return };
        // So that what does not change stays as loud as it is.
        let whole = (1.0 - pole) / (1.0 - zero);
        let (mut before, mut last) = self.0.unwrap_or((*first, *first));
        for own in all {
            let out = [0, 1].map(|side: usize| {
                let of = |both: &Both| both.get(side).copied().unwrap_or(0.0);
                let new = zero.mul_add(-of(&before), of(own));
                whole.mul_add(new, pole * of(&last))
            });
            (before, last) = (*own, out);
            *own = out;
        }
        self.0 = Some((before, last));
    }

    /// What comes next does not go on from this.
    pub(crate) const fn reset(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    /// What the curve makes of a tone, by its definition: the lines of a pole at 50 µs and a zero at 15.
    fn wanted(tone: f64) -> f64 {
        let part = |time: f64| (TAU * tone * time).hypot(1.0);
        part(15e-6) / part(50e-6)
    }

    fn tone(tone: f64, rate: u32) -> Vec<Both> {
        let of = |at: u32| {
            #[expect(clippy::cast_possible_truncation, reason = "samples have 32 bits")]
            #[expect(
                clippy::as_conversions,
                reason = "there is no other way to make fewer bits of a float"
            )]
            let own = (TAU * tone * f64::from(at) / f64::from(rate)).sin() as f32;
            [own, -own / 2.0]
        };
        (0..rate).map(of).collect()
    }

    /// The root of the mean square.
    fn loud(all: &[Both], side: usize) -> f64 {
        let sum: f64 = all.iter().map(|own| f64::from(own[side]).powi(2)).sum();
        (sum / f64::from(u32::try_from(all.len()).unwrap())).sqrt()
    }

    #[test]
    fn tones_are_as_loud_as_they_were_before_the_tape() {
        for (rate, off) in [(48_000, 0.05), (44_100, 0.08), (32_000, 0.12)] {
            for own in [100.0, 1_000.0, 3_000.0, 6_000.0, 10_000.0, 15_000.0] {
                let before = tone(own, rate);
                let mut all = before.clone();
                Emphasis::default().undo(&mut all, rate);
                for side in [0, 1] {
                    let made = loud(&all[100..], side) / loud(&before[100..], side);
                    let decibels = 20.0 * (made / wanted(own)).log10();
                    assert!(decibels.abs() < off + 0.01, "{own} at {rate}: {decibels}");
                }
            }
        }
    }

    #[test]
    fn parts_go_on_from_each_other_and_a_start_is_soon_right() {
        let mut whole = tone(5_000.0, 32_000);
        let mut parts = whole.clone();
        let mut later = whole[1_003..].to_vec();
        Emphasis::default().undo(&mut whole, 32_000);
        let mut own = Emphasis::default();
        for part in parts.chunks_mut(1_067) {
            own.undo(part, 32_000);
        }
        assert_eq!(parts, whole);
        own.reset();
        own.undo(&mut later, 32_000);
        for (one, other) in later.iter().zip(&whole[1_003..]).skip(26) {
            assert!((one[0] - other[0]).abs() < 1.0 / 32_768.0, "{one:?} {other:?}");
        }
    }

    #[test]
    fn what_does_not_change_stays() {
        let mut all = [[0.5, -0.25]; 50];
        Emphasis::default().undo(&mut all, 48_000);
        assert!(all.iter().all(|own| (own[0] - 0.5).abs() < 1e-5 && (own[1] + 0.25).abs() < 1e-5));
        let mut all = [[0.5, -0.25], [0.1, 0.2]];
        Emphasis::default().undo(&mut all, 22_050);
        assert_eq!(all, [[0.5, -0.25], [0.1, 0.2]]);
    }
}
