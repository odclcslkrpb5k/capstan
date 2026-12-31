//! A file of sound alone, as pictures: what is seen at a time is drawn from what is heard around it. So it plays, is dragged and is stepped through as
//! a film is, by the same player. What is drawn and where is in `capstan-graph`.

use std::collections::VecDeque;
use std::fs::File;
use std::num::NonZeroUsize;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use capstan_graph::{FAINTEST, Layout, Levels, NoMemory, Spectrum, decibels};
use capstan_paint::PIXEL;
use capstan_talk::{BLOCK, Rate, Reason, Scales, Size, Which};
use capstan_time::Offset;

use crate::sound::{Both, Sound};

/// So many pictures are there for a second: as many as most screens show.
const PICTURES: u64 = 60;

/// Times are told in nanoseconds: so many are in a second.
const SECOND: u64 = 1_000_000_000;

/// As a power of two, how many samples tones are told by: 4096, which at 48,000 a second are 85 ms, and tell tones 12 Hz apart.
const BITS: u32 = 12;

/// How large it is if nobody says: as most films are.
const USUAL: (u32, u32) = (1280, 720);

/// So many blocks are looked through at once for the wave of the whole: some ms of work.
const AT_ONCE: u32 = 8;

/// So many columns of tones are made at once by each thread, some 1 ms of work: then it is seen whether they are still wanted.
const COLUMNS: usize = 16;

/// In a drag, no more columns are made for a picture once it has taken so long: half of a refresh, as the rest is for painting it. What is missing
/// stays empty, and is made once the pointer rests.
const HURRY: Duration = Duration::from_millis(8);

/// The loudness of a column is drawn if it has so many samples: 5 ms at 48,000 a second, a wave of 190 Hz. Of fewer it would follow the wave itself, and
/// hide it.
const LOUD: u64 = 256;

type Colour = [u8; PIXEL];

/// Blue, green, red, and nothing.
const BEHIND: Colour = [20, 16, 16, 0];
const WAVE: Colour = [150, 110, 60, 0];
const LOUDNESS: Colour = [235, 195, 130, 0];
const NOW: Colour = [255, 255, 255, 0];

/// So many seconds of sound are held on each side of what is seen, for who goes on or back; or as many as are seen, if those are fewer.
const BESIDE: u64 = 10;

/// From the faintest to the loudest: eight places of matplotlib's "inferno", in which what is louder is lighter all the way, also to who tells no
/// colours apart. As blue, green and red.
const SCALE: [[u8; 3]; 8] = [
    [4, 0, 0],
    [84, 11, 40],
    [110, 21, 101],
    [99, 42, 159],
    [66, 72, 212],
    [21, 125, 245],
    [39, 193, 250],
    [164, 255, 252],
];

/// The tones around a time, as they were drawn: a picture that goes round, so that going on needs only the columns that are new.
#[derive(Default)]
struct Pane {
    size: (usize, usize),
    scales: Scales,
    pixels: Vec<Colour>,
    /// Which column of the sound is in each of the picture.
    has: Vec<Option<i64>>,
    /// Which tones each row stands for.
    rows: Vec<Range<usize>>,
}

/// The wave of the whole, as it was drawn when so many samples were known.
#[derive(Default)]
struct Wave {
    size: Option<Size>,
    known: usize,
    pixels: Vec<Colour>,
}

/// How far a picture came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Drew {
    Whole,
    /// A drag had no time for all of it.
    Part,
    /// It is wanted no more.
    Nothing,
}

/// What is seen to while something takes long.
#[derive(Clone, Copy)]
pub(crate) struct Wait<'w> {
    /// Set when the picture is wanted no more.
    pub(crate) stop: &'w AtomicBool,
    /// Says that there is still work being done.
    pub(crate) busy: &'w dyn Fn(),
}

/// A block of sound that is all there, however long that takes. None where it is wanted no more.
fn block(sound: &mut Sound<'_>, from: u64, wait: Wait<'_>) -> Result<Option<Vec<Both>>, Reason> {
    loop {
        if wait.stop.load(Ordering::Acquire) {
            return Ok(None);
        }
        let own = sound.block(from)?;
        if !sound.is_late() {
            return Ok(Some(own));
        }
        (wait.busy)();
    }
}

pub(crate) struct Drawn<'a> {
    near: Sound<'a>,
    rate: u32,
    /// Where it ends, in samples.
    end: u64,
    /// The samples in a row that were decoded last, and the place of the first.
    held: (u64, VecDeque<Both>),
    /// Goes through all of it, for the wave.
    whole: Sound<'a>,
    levels: [Levels; 2],
    wave: Wave,
    /// One for each thread.
    spectra: Vec<Spectrum>,
    pane: Pane,
}

fn no_memory(_: NoMemory) -> Reason {
    Reason::TooMuch
}

fn room<T: Clone>(own: &mut Vec<T>, count: usize, each: T) -> Result<(), Reason> {
    own.clear();
    own.try_reserve_exact(count).map_err(|_unavailable| Reason::TooMuch)?;
    own.resize(count, each);
    Ok(())
}

fn number(own: u32) -> usize {
    usize::try_from(own).unwrap_or(0)
}

/// `own` times `by`, in so many parts.
fn scaled(own: u64, by: u64, over: u64) -> u64 {
    let all = u128::from(own).saturating_mul(by.into()).checked_div(over.into()).unwrap_or(0);
    u64::try_from(all).unwrap_or(u64::MAX)
}

/// How loud, from 0 for [`FAINTEST`] to 1.
fn part(loud: f32) -> f32 {
    (1.0 - loud / FAINTEST).clamp(0.0, 1.0)
}

/// So much of a count of pixels, to the nearest.
fn pixels(part: f32, of: u32) -> usize {
    let own = f64::from(part.clamp(0.0, 1.0)) * f64::from(of) + 0.5;
    #[expect(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is between nothing and a count of 32 bits"
    )]
    let own = own as usize;
    own
}

fn colour(loud: f32) -> Colour {
    // Each step of the scale has 32 parts.
    let own = pixels(part(loud), 7 * 32);
    let (at, on) = (own.div_euclid(32), u16::try_from(own.rem_euclid(32)).unwrap_or(0));
    let one = SCALE.get(at).copied().unwrap_or_default();
    let two = SCALE.get(at.saturating_add(1)).copied().unwrap_or(one);
    let mixed = |own: usize| {
        let of = |all: [u8; 3]| all.get(own).copied().unwrap_or(0);
        let (one, two) = (of(one), of(two));
        let left = u16::from(one).saturating_mul(32_u16.saturating_sub(on));
        let all = left.saturating_add(u16::from(two).saturating_mul(on));
        u8::try_from(all.div_euclid(32)).unwrap_or(u8::MAX)
    };
    [mixed(0), mixed(1), mixed(2), 0]
}

impl<'a> Drawn<'a> {
    pub(crate) fn read(file: &'a File, length: u64, threads: NonZeroUsize) -> Result<Self, Reason> {
        let mut near = Sound::read(file, length, None)?;
        let whole = Sound::read(file, length, None)?;
        near.share(&whole);
        let end = near.end()?;
        let rate = near.track().rate.get();
        let spectra = (0..threads.get()).map(|_| Spectrum::new(BITS));
        let spectra = spectra.collect::<Result<_, _>>().map_err(no_memory)?;
        let levels = || Levels::new(usize::try_from(end).unwrap_or(usize::MAX));
        let (held, levels) = ((0, VecDeque::new()), [levels(), levels()]);
        let (wave, pane) = (Wave::default(), Pane::default());
        Ok(Self { near, rate, end, held, whole, levels, wave, spectra, pane })
    }

    pub(crate) fn size() -> Option<Size> {
        Size::new(USUAL.0, USUAL.1)
    }

    /// Samples a second.
    pub(crate) fn rate(&self) -> Rate {
        self.near.track().rate
    }

    pub(crate) fn length(&self) -> Offset {
        Offset::from_nanos(scaled(self.end, SECOND, self.rate.into()).max(1))
    }

    /// When the picture of a time begins, and when the next one follows.
    pub(crate) fn times(&self, at: Offset) -> (Offset, Offset) {
        let end = self.length().nanos();
        let at = scaled(at.nanos().min(end.saturating_sub(1)), PICTURES, SECOND);
        // Rounded up, so that it is not before the picture it belongs to.
        let begins = |own: u64| {
            u64::try_from(u128::from(own).saturating_mul(SECOND.into()).div_ceil(PICTURES.into()))
                .unwrap_or(u64::MAX)
        };
        let from = begins(at).min(end.saturating_sub(1));
        let until = begins(at.saturating_add(1)).min(end).max(from.saturating_add(1));
        (Offset::from_nanos(from), Offset::from_nanos(until))
    }

    /// The same of the picture before, if there is one.
    pub(crate) fn before(&self, from: Offset) -> Option<(Offset, Offset)> {
        Some(self.times(Offset::from_nanos(from.nanos().checked_sub(1)?)))
    }

    /// How many samples of the whole were gone through.
    pub(crate) fn known(&self) -> usize {
        self.levels[0].len()
    }

    /// Goes on with the wave of the whole. False once it is all there.
    pub(crate) fn go_on(&mut self) -> Result<bool, Reason> {
        for _ in 0..AT_ONCE {
            let [left, right] = &mut self.levels;
            let from = u64::try_from(left.len()).unwrap_or(u64::MAX);
            if from >= self.end {
                return Ok(false);
            }
            let own = self.whole.block(from)?;
            let count = usize::try_from(self.end.saturating_sub(from)).unwrap_or(usize::MAX);
            let own = own.get(..count.min(BLOCK)).unwrap_or(&own);
            left.push(own.iter().map(|own| own[0])).map_err(no_memory)?;
            right.push(own.iter().map(|own| own[1])).map_err(no_memory)?;
        }
        Ok(true)
    }

    /// Gives up what is held outside of these places.
    fn forget(&mut self, least: u64, most: u64) {
        let (first, all) = &mut self.held;
        let long = u64::try_from(BLOCK).unwrap_or(u64::MAX);
        let before = least.saturating_sub(*first).div_euclid(long).saturating_mul(long);
        let before = usize::try_from(before).unwrap_or(usize::MAX).min(all.len());
        all.drain(..before);
        *first = first.saturating_add(u64::try_from(before).unwrap_or(0));
        // By whole blocks, as they are decoded.
        let count = most.saturating_sub(*first).div_ceil(long).saturating_mul(long);
        all.truncate(usize::try_from(count).unwrap_or(usize::MAX));
    }

    /// Sees to it that the samples from one place to another are held. False where that is wanted no more.
    fn hold(&mut self, from: u64, until: u64, wait: Wait<'_>) -> Result<bool, Reason> {
        let (first, all) = &mut self.held;
        let long = u64::try_from(BLOCK).unwrap_or(u64::MAX);
        let end = |first: u64, all: &VecDeque<Both>| {
            first.saturating_add(u64::try_from(all.len()).unwrap_or(u64::MAX))
        };
        let begins = from.div_euclid(long).saturating_mul(long);
        if until < *first || from > end(*first, all) || all.is_empty() {
            all.clear();
            *first = begins;
        }
        // What is missing before goes in front, and nothing is decoded twice.
        let mut before = Vec::new();
        while begins.saturating_add(u64::try_from(before.len()).unwrap_or(u64::MAX)) < *first {
            let at = begins.saturating_add(u64::try_from(before.len()).unwrap_or(u64::MAX));
            let Some(own) = block(&mut self.near, at, wait)? else { return Ok(false) };
            before.extend(own);
        }
        all.try_reserve(before.len()).map_err(|_unavailable| Reason::TooMuch)?;
        before.into_iter().rev().for_each(|own| all.push_front(own));
        *first = begins.min(*first);
        while end(*first, all) < until {
            let own = block(&mut self.near, end(*first, all), wait)?;
            let Some(own) = own else { return Ok(false) };
            all.try_reserve(own.len()).map_err(|_unavailable| Reason::TooMuch)?;
            all.extend(own);
        }
        all.make_contiguous();
        Ok(true)
    }

    /// Draws what belongs to a time.
    pub(crate) fn draw(
        &mut self,
        (at, which): (Offset, Which),
        (size, scales): (Size, Scales),
        canvas: &mut Vec<u8>,
        wait: Wait<'_>,
    ) -> Result<Drew, Reason> {
        let began = Instant::now();
        let is_enough = || which == Which::Near && began.elapsed() >= HURRY;
        let layout = Layout::new(size.width(), size.height()).even(scales.is_even);
        let count = self.spectra.first().map_or(0, Spectrum::count);
        self.pane.fit((&layout, scales), self.rate, count)?;
        let place = scaled(at.nanos(), self.rate.into(), SECOND);
        let grid = Grid::new(&layout, scales, self.rate, place);
        let width = number(layout.around);
        let missing: Vec<i64> = {
            let mut own: Vec<_> =
                (0..layout.around).map(|own| grid.first.saturating_add(own.into())).collect();
            own.retain(|own| self.pane.has.get(grid.slot(*own)) != Some(&Some(*own)));
            // The nearest to the time first.
            own.sort_by_key(|own| own.abs_diff(grid.now));
            own
        };
        // Those that are gone, and those that a drag has no time for, are empty.
        for own in &missing {
            self.pane.put(grid.slot(*own), None, &[]);
        }
        let mut is_whole = true;
        let more = u64::try_from(count).unwrap_or(0);
        // Some stays on both sides of what is seen, for who goes on or back.
        let beside = grid.over.min(u64::from(self.rate).saturating_mul(BESIDE));
        let right = grid.place(grid.first.saturating_add(layout.around.into()));
        let seen = grid.place(grid.first);
        self.forget(seen.saturating_sub(beside), right.saturating_add(beside));
        // All of it in one go where it is wanted anyway: each way back costs a decoder some time.
        if which != Which::Near && !missing.is_empty() {
            let most = right.min(self.end).saturating_add(more);
            if !self.hold(seen.saturating_sub(more), most, wait)? {
                return Ok(Drew::Nothing);
            }
        }
        for some in missing.chunks(COLUMNS.saturating_mul(self.spectra.len().max(1))) {
            if is_enough() {
                is_whole = false;
                break;
            }
            // Decoded as they are needed: in a drag that is only what is near.
            let places = || some.iter().map(|own| grid.place(*own));
            let least = places().min().unwrap_or(0).saturating_sub(more);
            let most = places().max().unwrap_or(0).min(self.end).saturating_add(more);
            if wait.stop.load(Ordering::Acquire) || !self.hold(least, most, wait)? {
                return Ok(Drew::Nothing);
            }
            for (column, colours) in self.columns(some, &grid) {
                self.pane.put(grid.slot(column), Some(column), &colours);
            }
        }
        if !self.hold(place.saturating_sub(more), place.saturating_add(more), wait)? {
            return Ok(Drew::Nothing);
        }
        let wide = number(layout.width);
        let bytes = wide.saturating_mul(number(layout.height)).saturating_mul(PIXEL);
        canvas
            .try_reserve_exact(bytes.saturating_sub(canvas.len()))
            .map_err(|_unavailable| Reason::TooMuch)?;
        canvas.resize(bytes, 0);
        let (all, _) = canvas.as_chunks_mut::<PIXEL>();
        all.fill(BEHIND);
        self.draw_wave(size, &layout)?;
        for (to, own) in all.iter_mut().zip(&self.wave.pixels) {
            *to = *own;
        }
        let now = usize::try_from(scaled(place, layout.width.into(), self.end.max(1)));
        let now = now.unwrap_or(usize::MAX);
        for to in all.chunks_exact_mut(wide.max(1)).take(number(layout.wave)) {
            to.iter_mut().skip(now).take(1).for_each(|to| *to = NOW);
        }
        let held = (self.held.0, self.held.1.as_slices().0);
        let tones = self.spectra.first_mut().map_or(&[][..], |own| tones(own, held, place));
        let long = layout.width.saturating_sub(layout.side);
        let below = all.chunks_exact_mut(wide.max(1)).skip(number(layout.top));
        let from = grid.slot(grid.first);
        let pane = self.pane.pixels.chunks_exact(width.max(1)).zip(&self.pane.rows);
        for (to, (own, row)) in below.zip(pane) {
            let (one, two) = own.split_at(from.min(own.len()));
            for (to, own) in to.iter_mut().zip(two.iter().chain(one)) {
                *to = *own;
            }
            to.iter_mut().skip(width.div_euclid(2)).take(1).for_each(|to| *to = NOW);
            let loud = loudest(tones, row);
            let own = to.iter_mut().skip(number(layout.side));
            own.take(pixels(part(loud), long)).for_each(|to| *to = colour(loud));
        }
        Ok(if is_whole { Drew::Whole } else { Drew::Part })
    }

    /// The colours of some columns, from the top. Each thread makes as many of them.
    fn columns(&mut self, some: &[i64], grid: &Grid) -> Vec<(i64, Vec<Colour>)> {
        let held = (self.held.0, self.held.1.as_slices().0);
        let (rows, end) = (&self.pane.rows, self.end);
        let of = |own: i64, spectrum: &mut Spectrum| {
            let place = grid.place(own);
            if own < 0 || place >= end {
                return (own, vec![BEHIND; rows.len()]);
            }
            let tones = tones(spectrum, held, place);
            (own, rows.iter().map(|row| colour(loudest(tones, row))).collect())
        };
        let each = some.len().div_ceil(self.spectra.len().max(1)).max(1);
        let work = |(some, spectrum): (&[i64], &mut Spectrum)| -> Vec<_> {
            some.iter().map(|own| of(*own, spectrum)).collect()
        };
        let work = &work;
        thread::scope(|scope| {
            let mut parts = some.chunks(each).zip(&mut self.spectra);
            let own = parts.next();
            // Where there is no thread, those columns are missing, and are made for the next picture.
            let others: Vec<_> = parts
                .filter_map(|part| {
                    thread::Builder::new().spawn_scoped(scope, move || work(part)).ok()
                })
                .collect();
            let mut all = own.map(work).unwrap_or_default();
            all.extend(others.into_iter().filter_map(|own| own.join().ok()).flatten());
            all
        })
    }

    /// The whole as a wave: from the least to the most of what each column stands for, and in it how loud that is. What is not known yet is left out.
    fn draw_wave(&mut self, size: Size, layout: &Layout) -> Result<(), Reason> {
        let known = self.known();
        if self.wave.size == Some(size) && self.wave.known == known {
            return Ok(());
        }
        let wide = number(layout.width);
        let each = layout.wave.div_euclid(2);
        room(&mut self.wave.pixels, wide.saturating_mul(number(layout.wave)), BEHIND)?;
        (self.wave.size, self.wave.known) = (Some(size), known);
        let begins = |own: u32| {
            let own = scaled(own.into(), self.end, layout.width.into());
            usize::try_from(own).unwrap_or(usize::MAX)
        };
        // Where there are fewer samples than columns, each is in several.
        let ends = |own: u32| begins(own.saturating_add(1)).max(begins(own).saturating_add(1));
        // From the last one of the column before, as a wave goes on from there.
        let from = |own: u32| own.checked_sub(1).map_or(0, |own| ends(own).saturating_sub(1));
        let is_loud = self.end >= LOUD.saturating_mul(layout.width.into());
        // The left above, and the right.
        for (side, levels) in self.levels.iter().enumerate() {
            let of = |own: u32| levels.of(from(own)..ends(own));
            let own: Vec<_> = (0..layout.width)
                .map(|own| of(own).map(|own| [own.least.into(), own.most.into(), own.mean()]))
                .collect();
            let rows = self.wave.pixels.chunks_exact_mut(wide.max(1));
            let rows = rows.skip(side.saturating_mul(number(each))).take(number(each));
            for (row, to) in (0_u32..).zip(rows) {
                // From 1 at the top to -1.
                let high = |row: u32| 1.0 - 2.0 * f64::from(row) / f64::from(each.max(1));
                let (top, bottom) = (high(row), high(row.saturating_add(1)));
                for (to, level) in to.iter_mut().zip(&own) {
                    let Some([least, most, mean]) = *level else { continue };
                    if is_loud && bottom <= mean && top >= -mean {
                        *to = LOUDNESS;
                    } else if bottom <= most && top >= least {
                        *to = WAVE;
                    }
                }
            }
        }
        Ok(())
    }
}

impl Pane {
    /// Makes it as large as it should be. What was drawn in another size, or with other scales, is gone.
    fn fit(
        &mut self,
        (layout, scales): (&Layout, Scales),
        rate: u32,
        count: usize,
    ) -> Result<(), Reason> {
        let size = (number(layout.around), number(layout.rows()));
        if self.size != size || self.scales != scales {
            room(&mut self.pixels, size.0.saturating_mul(size.1), BEHIND)?;
            room(&mut self.has, size.0, None)?;
            self.rows = (0..layout.rows()).map(|own| layout.tones(own, rate, count)).collect();
            (self.size, self.scales) = (size, scales);
        }
        Ok(())
    }

    /// Puts a column where it belongs. Where there are no colours for it, it is empty.
    fn put(&mut self, slot: usize, column: Option<i64>, colours: &[Colour]) {
        let to = self.pixels.iter_mut().skip(slot).step_by(self.size.0.max(1));
        for (to, own) in to.zip(colours.iter().chain(std::iter::repeat(&BEHIND))) {
            *to = *own;
        }
        if let Some(has) = self.has.get_mut(slot) {
            *has = column;
        }
    }
}

/// Which place in the sound a column of tones stands for. That does not depend on the time, so that a column is the same in the next picture.
struct Grid {
    /// All columns have so many samples, and there are so many of them.
    over: u64,
    columns: u32,
    /// The column of the time, and the first that is seen.
    now: i64,
    first: i64,
}

impl Grid {
    fn new(layout: &Layout, scales: Scales, rate: u32, place: u64) -> Self {
        let over = u64::from(rate).saturating_mul(scales.seconds().into());
        let columns = layout.around.max(1);
        let now = i64::try_from(scaled(place, columns.into(), over)).unwrap_or(0);
        Self { over, columns, now, first: now.saturating_sub(columns.div_euclid(2).into()) }
    }

    /// Of one before the beginning: the beginning.
    fn place(&self, column: i64) -> u64 {
        scaled(u64::try_from(column).unwrap_or(0), self.over, self.columns.into())
    }

    /// Where it is in the picture that goes round.
    fn slot(&self, column: i64) -> usize {
        let own = column.checked_rem_euclid(self.columns.into());
        own.and_then(|own| usize::try_from(own).ok()).unwrap_or(0)
    }
}

/// How loud each tone is around a place: of the samples that are held, and silence where there are none.
fn tones<'s>(spectrum: &'s mut Spectrum, held: (u64, &[Both]), place: u64) -> &'s [f32] {
    let half = u64::try_from(spectrum.count().div_euclid(2)).unwrap_or(0);
    spectrum.of(|own| {
        let own = place.saturating_add(u64::try_from(own).unwrap_or(u64::MAX));
        let own = own.checked_sub(half).and_then(|own| own.checked_sub(held.0));
        let own = own.and_then(|own| held.1.get(usize::try_from(own).ok()?));
        own.copied().unwrap_or_default()
    })
}

/// How loud the loudest of some tones is, in dB.
fn loudest(tones: &[f32], own: &Range<usize>) -> f32 {
    let own = tones.get(own.start..own.end.min(tones.len())).unwrap_or(&[]);
    decibels(own.iter().copied().fold(0.0, f32::max))
}
