//! Where everything is in a picture of sound: the whole of it as a wave above; below, which tones are heard around a time; and beside that, those of the
//! time itself. Whoever draws it and whoever writes the numbers at its sides ask the same functions (Eliminate: they cannot disagree).

use std::ops::Range;

/// The lowest tone that has a place where each octave is as high, in Hz: the lowest that people hear.
pub const LOWEST: f64 = 20.0;

/// The faintest that has a colour, in dB: below what 16 bits hold (-96), as a tone can be told from noise that far down, and more.
pub const FAINTEST: f32 = -120.0;

/// Places in a picture of so many pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub width: u32,
    pub height: u32,
    /// Rows of the wave, at the top.
    pub wave: u32,
    /// The first row of the tones. Between the two is room for the times.
    pub top: u32,
    /// Columns of the tones around the time, at the left. The time is in their middle.
    pub around: u32,
    /// The first column of the tones at the time.
    pub side: u32,
    /// Whether each Hz has as many rows, from none at the bottom; or each octave.
    pub is_even: bool,
}

impl Layout {
    /// A picture of any size has a place for everything, though it may have no pixels.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        // Three tenths for the wave, and a fiftieth between the two.
        let part = |own: u32, tenths: u32, of: u32| {
            own.saturating_mul(tenths).checked_div(of).unwrap_or(0)
        };
        let wave = part(height, 3, 10);
        let top = wave.saturating_add(part(height, 1, 50));
        // A fifth for the tones at the time.
        let around = part(width, 4, 5);
        let side = around.saturating_add(part(width, 1, 100));
        Self { width, height, wave, top, around, side, is_even: false }
    }

    /// The same, with each Hz as high as any other, or each octave.
    #[must_use]
    pub fn even(self, is_even: bool) -> Self {
        Self { is_even, ..self }
    }

    /// Rows of the tones.
    #[must_use]
    pub fn rows(&self) -> u32 {
        self.height.saturating_sub(self.top)
    }

    /// The tone at so many rows below the first of them, in Hz, which may be a part of one.
    /// `highest` is the highest tone there can be: half as many as there are samples a second.
    #[must_use]
    pub fn tone(&self, row: f64, highest: f64) -> f64 {
        let part = row / f64::from(self.rows().max(1));
        if self.is_even { highest * (1.0 - part) } else { highest * (LOWEST / highest).powf(part) }
    }

    /// And back: below the last for what is lower than there is a place for.
    #[must_use]
    pub fn row(&self, tone: f64, highest: f64) -> f64 {
        let part = if self.is_even {
            1.0 - tone / highest
        } else {
            (tone / highest).ln() / (LOWEST / highest).ln()
        };
        part * f64::from(self.rows())
    }

    /// Which tones of a [`crate::Spectrum`] with `count` samples a row stands for: all between it and the next, so that none is missed. Where they
    /// are farther apart than the rows, it is the one that is nearest.
    #[must_use]
    pub fn tones(&self, row: u32, rate: u32, count: usize) -> Range<usize> {
        let highest = f64::from(rate) / 2.0;
        let half = u32::try_from(count.div_euclid(2)).unwrap_or(u32::MAX);
        let all = count.div_euclid(2).saturating_add(1);
        let near = |row: f64| whole(self.tone(row, highest) / highest * f64::from(half) + 0.5);
        // The highest there can be is of the first row, which has none above it.
        let above = if row == 0 { all } else { near(f64::from(row)) };
        let below = near(f64::from(row) + 1.0);
        // The one of the row above is its own, if it has another.
        below..above.max(below.saturating_add(1))
    }
}

/// Without what is behind the point. What is less than nothing is nothing.
fn whole(own: f64) -> usize {
    #[expect(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "`as` takes the nearest there is"
    )]
    let own = own as usize;
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_is_in_the_picture() {
        for (width, height) in [(1920, 1080), (640, 360), (1, 1), (0, 0), (16_384, 16_384)] {
            let own = Layout::new(width, height);
            assert!(own.wave <= own.top && own.top <= own.height, "{own:?}");
            assert!(own.around <= own.side && own.side <= own.width, "{own:?}");
        }
    }

    #[test]
    fn a_tone_has_its_row_and_back() {
        let own = Layout::new(1920, 1080);
        for own in [own, own.even(true)] {
            for tone in [20.0, 100.0, 440.0, 1000.0, 24_000.0] {
                let row = own.row(tone, 24_000.0);
                assert!((0.0..=f64::from(own.rows())).contains(&row), "{tone}: {row}");
                assert!((own.tone(row, 24_000.0) - tone).abs() < 1e-6, "{tone}");
            }
        }
        // The middle of all Hz is in the middle, and none is at the bottom.
        let (even, rows) = (own.even(true), f64::from(own.rows()));
        assert!((even.row(12_000.0, 24_000.0) - rows / 2.0).abs() < 1e-6);
        assert!((even.row(0.0, 24_000.0) - rows).abs() < 1e-6);
        // An octave is as high wherever it is.
        let octave = |tone| own.row(tone, 24_000.0) - own.row(tone * 2.0, 24_000.0);
        assert!((octave(50.0) - octave(5000.0)).abs() < 1e-6);
    }

    /// Whatever the height: a tone that no row stands for would be one that is heard and not seen.
    #[test]
    fn no_tone_is_without_a_row() {
        for (height, is_even) in
            [100, 700, 1080, 2160].map(|own| [(own, false), (own, true)]).concat()
        {
            let own = Layout::new(100, height).even(is_even);
            let mut seen = vec![false; 2049];
            for row in 0..own.rows() {
                for tone in own.tones(row, 48_000, 4096) {
                    seen[tone] = true;
                }
            }
            // The lowest are below the last row, where each octave is as high.
            let below = if is_even { 0 } else { 2 };
            assert_eq!(seen.iter().skip(below).position(|own| !own), None, "{height} {is_even}");
        }
    }

    #[test]
    fn a_tone_is_seen_in_the_row_that_is_named_for_it() {
        let own = Layout::new(1920, 1080);
        // 1000 Hz is the 85th of tones that are 11.7 Hz apart.
        let rows: Vec<u32> =
            (0..own.rows()).filter(|row| own.tones(*row, 48_000, 4096).contains(&85)).collect();
        let named = own.row(996.1, 24_000.0);
        assert!(rows.iter().any(|row| (f64::from(*row) - named).abs() <= 1.5), "{rows:?} {named}");
    }
}
