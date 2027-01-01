//! Pictures of samples in a row from something that makes them on the way to others, such as a graphics processor: they are kept, so that nobody
//! has to go back for them as long as there is room.

#[cfg(any(feature = "chip", test))]
use std::cmp::Reverse;
use std::collections::BTreeMap;
#[cfg(any(feature = "chip", test))]
use std::collections::BTreeSet;

/// The pictures that are kept, by the numbers of their samples.
#[derive(Debug)]
pub(crate) struct Forward<T> {
    /// With the pixels of each.
    kept: BTreeMap<usize, Option<(T, u64)>>,
    /// Of all of them together: counted as they come and go.
    held: u64,
    most: u64,
}

impl<T> Forward<T> {
    pub(crate) fn new(most: u64) -> Self {
        Self { kept: BTreeMap::new(), held: 0, most }
    }

    /// Whether a sample was gone through, and its picture is there if it shows one.
    pub(crate) fn has(&self, sample: usize) -> bool {
        self.kept.contains_key(&sample)
    }

    /// The picture of a sample, if it is there and shows one.
    pub(crate) fn get(&self, sample: usize) -> Option<&T> {
        self.kept.get(&sample)?.as_ref().map(|own| &own.0)
    }

    /// Keeps one that was made on the way to another, which itself stays whatever it is worth. Gives one back that had to go for it.
    pub(crate) fn keep(
        &mut self,
        sample: usize,
        made: Option<(T, u64)>,
        wanted: usize,
        worth: impl Fn(usize) -> u64,
    ) -> Option<T> {
        let pixels = made.as_ref().map_or(0, |own| own.1);
        let before = self.kept.insert(sample, made).flatten().map_or(0, |own| own.1);
        self.held = self.held.saturating_sub(before).saturating_add(pixels);
        let worth = |own| if own == wanted { u64::MAX } else { worth(own) };
        self.let_go_by(self.most, worth)
    }

    /// Which samples on the way to a picture are worth keeping, and so worth more than being made: those that would still be there at its end,
    /// as each has so many pixels. The wanted one always is.
    #[cfg(any(feature = "chip", test))]
    pub(crate) fn worthy(
        &self,
        way: &BTreeSet<usize>,
        pixels: u64,
        worth: impl Fn(usize) -> u64,
    ) -> BTreeSet<usize> {
        let room = usize::try_from(self.most.div_euclid(pixels.max(1))).unwrap_or(usize::MAX);
        let Some(wanted) = way.last().copied() else { return BTreeSet::new() };
        let held = self.kept.iter().filter(|own| own.1.is_some()).map(|own| *own.0);
        let others = held.filter(|own| !way.contains(own)).chain(way.iter().copied());
        let mut all: Vec<_> = others.filter(|own| *own != wanted).collect();
        all.sort_by_key(|own| Reverse(worth(*own)));
        all.truncate(room.saturating_sub(1));
        all.into_iter().filter(|own| way.contains(own)).chain([wanted]).collect()
    }

    pub(crate) const fn held(&self) -> u64 {
        self.held
    }

    /// Lets go of what is worth least, until no more than so many pixels are held. Gives the last of it back, whose memory is of use for another.
    pub(crate) fn let_go_by(&mut self, pixels: u64, worth: impl Fn(usize) -> u64) -> Option<T> {
        self.let_go(pixels, &worth)
    }

    /// The same, once for all ways to tell the worth, so that each way is no function more whose panics are to be read.
    fn let_go(&mut self, pixels: u64, worth: &dyn Fn(usize) -> u64) -> Option<T> {
        let mut gone = None;
        while self.held() > pixels {
            let there = self.kept.iter().filter(|own| own.1.is_some());
            let Some(least) = there.map(|own| *own.0).min_by_key(|own| worth(*own)) else { break };
            let Some((own, pixels)) = self.kept.remove(&least).flatten() else { break };
            self.held = self.held.saturating_sub(pixels);
            gone = Some(own);
        }
        gone
    }

    pub(crate) const fn most(&self) -> u64 {
        self.most
    }

    pub(crate) fn set_most(&mut self, pixels: u64) {
        self.most = pixels;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_stays_is_worth_having() {
        let mut own = Forward::new(50);
        let near = |at: usize| move |own: usize| !u64::try_from(own.abs_diff(at)).unwrap();
        // On the way to one far away only those near it are, as many as there is room for.
        assert_eq!(
            Vec::from_iter(own.worthy(&(0..=20).collect(), 10, near(20))),
            [16, 17, 18, 19, 20]
        );
        // What is held already and worth more takes the place of some.
        own.keep(23, Some((23, 10)), 23, near(20));
        own.keep(22, Some((22, 10)), 22, near(20));
        assert_eq!(Vec::from_iter(own.worthy(&(0..=20).collect(), 10, near(21))), [18, 19, 20]);
        // The wanted one is, whatever it is worth and however little room there is.
        own.set_most(0);
        assert_eq!(Vec::from_iter(own.worthy(&(0..=3).collect(), 10, near(0))), [3]);
    }

    #[test]
    fn what_is_wanted_stays_and_no_more_than_there_is_room_for() {
        let mut own = Forward::new(5);
        own.keep(7, Some((7, 10)), 7, |_| 0);
        // Not even one has room: it was made for nothing.
        assert_eq!((own.has(7), own.held()), (false, 0));
        own.set_most(20);
        for sample in 0..9 {
            own.keep(sample, Some((sample, 10)), 0, |own| u64::try_from(own).unwrap());
        }
        assert_eq!((own.get(0), own.get(8), own.held()), (Some(&0), Some(&8), 20));
        // What goes comes back.
        assert_eq!(own.let_go_by(10, |own| u64::try_from(own).unwrap()), Some(0));
        own.keep(0, Some((0, 10)), 0, |_| 0);
        // A sample that shows nothing takes no room.
        own.keep(9, None, 9, |_| 0);
        assert_eq!((own.has(9), own.get(9), own.held()), (true, None, 20));
        // One that is kept again counts once.
        own.keep(0, Some((0, 10)), 0, |_| 0);
        assert_eq!(own.held(), 20);
    }
}
