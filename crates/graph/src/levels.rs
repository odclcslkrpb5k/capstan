//! How loud sound is, over any stretch of it, without going through all of its samples again.

use std::ops::Range;

use crate::{NoMemory, sound};

/// The most samples that are told apart no further: 5 ms at 48,000 a second. A whole song in a window has some thousand for each column of it, and
/// an hour of sound takes 32 MB for each channel.
const MOST: usize = 256;

/// Where that makes no more than so many for the whole, fewer samples are taken together, down to each alone: which is so up to 5 seconds. They take
/// 13 MB for each channel, and where they are more than one sample they are at least 34 for each column of a screen of 3840.
const FINE: usize = 1 << 18;

/// The loudness of some samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    /// The least of them, and the most: what a wave reaches down and up to.
    pub least: f32,
    pub most: f32,
    /// The sum of their squares, and how many they are.
    squares: f64,
    count: u32,
}

impl Level {
    const NONE: Self =
        Self { least: f32::INFINITY, most: f32::NEG_INFINITY, squares: 0.0, count: 0 };

    /// Of samples that are at hand. None where there are none.
    #[must_use]
    pub fn of(samples: &[f32]) -> Option<Self> {
        let own = samples.iter().fold(Self::NONE, |all, own| all.with(sound(*own)));
        (own.count > 0).then_some(own)
    }

    fn with(self, own: f32) -> Self {
        Self {
            least: self.least.min(own),
            most: self.most.max(own),
            squares: f64::from(own).mul_add(f64::from(own), self.squares),
            count: self.count.saturating_add(1),
        }
    }

    fn and(self, other: Self) -> Self {
        Self {
            least: self.least.min(other.least),
            most: self.most.max(other.most),
            squares: self.squares + other.squares,
            count: self.count.saturating_add(other.count),
        }
    }

    /// The root of the mean of their squares, which is how loud they are heard, more or less.
    #[must_use]
    pub fn mean(&self) -> f64 {
        (self.squares / f64::from(self.count.max(1))).sqrt()
    }
}

/// The levels of one channel from its beginning on, as far as it was heard.
#[derive(Debug)]
pub struct Levels {
    /// So many samples are told apart no further.
    together: usize,
    /// Each floor has one for two of the floor below. The lowest has one for so many samples.
    floors: Vec<Vec<Level>>,
    /// Of samples that do not fill one yet.
    open: Option<Level>,
}

impl Levels {
    /// For sound of about so many samples: the shorter it is, the finer.
    #[must_use]
    pub fn new(count: usize) -> Self {
        let together = count.div_ceil(FINE).checked_next_power_of_two().unwrap_or(MOST).min(MOST);
        Self { together, floors: Vec::new(), open: None }
    }

    /// In which of those that are taken together a sample is.
    fn at(&self, sample: usize) -> usize {
        sample.checked_div(self.together).unwrap_or(sample)
    }

    /// Goes on with the next samples.
    ///
    /// # Errors
    /// Where there is no memory. Then what is known ends here.
    pub fn push(&mut self, samples: impl IntoIterator<Item = f32>) -> Result<(), NoMemory> {
        for own in samples {
            let level = self.open.take().unwrap_or(Level::NONE).with(sound(own));
            if usize::try_from(level.count) == Ok(self.together) {
                self.add(level)?;
            } else {
                self.open = Some(level);
            }
        }
        Ok(())
    }

    /// Puts one on the lowest floor, and on each above that has two by it.
    fn add(&mut self, mut own: Level) -> Result<(), NoMemory> {
        let mut floors = self.floors.iter_mut();
        loop {
            let Some(floor) = floors.next() else {
                self.floors.try_reserve(1).map_err(|_unavailable| NoMemory)?;
                self.floors.push(vec![own]);
                return Ok(());
            };
            let before = floor.last().copied().filter(|_| !floor.len().is_multiple_of(2));
            floor.try_reserve(1).map_err(|_unavailable| NoMemory)?;
            floor.push(own);
            let Some(before) = before else { return Ok(()) };
            own = before.and(own);
        }
    }

    /// How many samples it knows.
    #[must_use]
    pub fn len(&self) -> usize {
        let whole = self.floors.first().map_or(0, Vec::len).saturating_mul(self.together);
        let open = self.open.map_or(0, |own| usize::try_from(own.count).unwrap_or(0));
        whole.saturating_add(open)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Of a stretch, by samples: of all that are taken together and that it touches. None where nothing of it is known.
    #[must_use]
    pub fn of(&self, stretch: Range<usize>) -> Option<Level> {
        if stretch.is_empty() {
            return None;
        }
        let known = self.floors.first().map_or(0, Vec::len);
        let end = self.at(stretch.end.saturating_sub(1)).saturating_add(1);
        let mut at = self.at(stretch.start);
        let has_open = (at..end).contains(&known);
        let mut all = self.open.filter(|_| has_open);
        while at < end.min(known) {
            // The highest floor that has one that begins here and does not go beyond the end.
            let fits = |floor: usize| {
                let long = 1_usize.checked_shl(u32::try_from(floor).ok()?)?;
                let own = self.floors.get(floor)?.get(at.checked_div(long)?)?;
                let is_in = at.is_multiple_of(long) && at.checked_add(long)? <= end;
                is_in.then_some((*own, long))
            };
            let Some((own, long)) = (0..self.floors.len()).map_while(fits).last() else { break };
            all = Some(all.map_or(own, |all| all.and(own)));
            at = at.saturating_add(long);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise that is the same each time.
    fn noise(count: usize) -> Vec<f32> {
        let mut state = 1_u32;
        let next = |_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f32::from(u16::try_from(state >> 16).unwrap()) / 32_768.0 - 1.0
        };
        (0..count).map(next).collect()
    }

    /// Whatever the stretch, it is as if all of its samples had been gone through.
    #[test]
    fn any_stretch_has_the_level_of_its_samples() {
        any_stretch_of(MOST, FINE * MOST);
        any_stretch_of(8, FINE * 8);
        any_stretch_of(8, FINE * 4 + 1);
        any_stretch_of(1, FINE);
    }

    #[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
    fn any_stretch_of(together: usize, count: usize) {
        let all = noise(together * 77 + together / 2);
        let mut own = Levels::new(count);
        assert_eq!(own.together, together);
        // In pieces of any length, as decoders give them.
        for piece in all.chunks(1_000) {
            own.push(piece.iter().copied()).unwrap();
        }
        assert_eq!(own.len(), all.len());
        let end = all.len().div_ceil(together);
        for from in 0..end {
            for to in from + 1..=end {
                let stretch = from * together..(to * together).min(all.len());
                let wanted = Level::of(&all[stretch.clone()]).unwrap();
                let level = own.of(stretch.clone()).unwrap();
                assert_eq!((level.least, level.most), (wanted.least, wanted.most), "{stretch:?}");
                assert_eq!(level.count, wanted.count, "{stretch:?}");
                assert!((level.mean() - wanted.mean()).abs() < 1e-9, "{stretch:?}");
            }
        }
    }

    #[test]
    fn what_is_not_known_is_not_guessed() {
        let mut own = Levels::new(usize::MAX);
        assert_eq!((own.of(0..10), own.is_empty()), (None, true));
        own.push(noise(1000)).unwrap();
        assert_eq!(own.of(1024..5000), None);
        assert_eq!(own.of(300..300), None);
        assert!(own.of(900..5000).is_some());
        assert_eq!(Level::of(&[]), None);
    }

    /// A full wave is 3 dB less loud than it is high.
    #[test]
    fn a_wave_has_its_mean_and_a_file_without_numbers_has_none() {
        let wave = (0..48_000_u16).map(|own| (f32::from(own) * std::f32::consts::TAU / 48.0).sin());
        let mut own = Levels::new(48_000);
        own.push(wave).unwrap();
        let level = own.of(0..48_000).unwrap();
        assert!((level.mean() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-4, "{level:?}");
        assert!((level.most - 1.0).abs() < 1e-5 && (level.least + 1.0).abs() < 1e-5);
        let odd = Level::of(&[f32::NAN, f32::INFINITY, 0.25]).unwrap();
        assert_eq!((odd.least, odd.most, odd.count), (0.0, 0.25, 3));
    }
}
