//! A film: which picture is shown when, and decoding it.

use std::fs::File;
use std::num::NonZeroUsize;
use std::os::unix::fs::FileExt as _;
use std::sync::atomic::AtomicBool;

use capstan_talk::{Reason, Size, Which, Wish};
use capstan_time::Offset;
use paranoid_av1::{Error, Picture, Run};
use paranoid_film::{Kind, Reader, Sample, Shown, Track};

/// Pixels of all decoded frames that are held: 24 of 4K, or 96 of 1080p. Each takes some 3 bytes.
const PIXELS: u64 = 200_000_000;

/// The most work for one picture, in about a nanosecond each: ten minutes on one thread. A wish that
/// replaces this one ends it sooner.
const WORK: u64 = 600_000_000_000;

/// The most bytes of samples that are held, all of one stretch.
const HELD: usize = 512 << 20;

/// What is read at once where the index wants less, as it goes through a file from frame to frame.
const AT_ONCE: u64 = 256 << 10;

/// Nanoseconds in a second.
const NANOS: u128 = 1_000_000_000;

/// A picture that was found, and the time it is shown.
pub(crate) struct Found {
    pub(crate) picture: Picture,
    pub(crate) from: Offset,
    pub(crate) until: Offset,
}

/// Samples in a row, the first of which needs nothing before it.
struct Stretch {
    first: usize,
    run: Run,
    data: Vec<Vec<u8>>,
    bytes: usize,
}

impl Stretch {
    /// Whether a sample is one of those that were read.
    fn has(&self, number: usize) -> bool {
        number.checked_sub(self.first).is_some_and(|own| own < self.data.len())
    }

    /// The number of the first sample that was not read.
    fn end(&self) -> usize {
        self.first.saturating_add(self.data.len())
    }
}

pub(crate) struct Film<'a> {
    file: &'a File,
    /// Done with reading; it holds the index.
    reader: Reader,
    track: usize,
    /// Units of time in a second, over so many.
    second: (u32, u32),
    size: Size,
    threads: NonZeroUsize,
    stretch: Option<Stretch>,
}

impl<'a> Film<'a> {
    /// Reads the index.
    pub(crate) fn read(file: &'a File, length: u64, threads: NonZeroUsize) -> Result<Self, Reason> {
        let mut reader = Reader::new(length, paranoid_film::Limits::default());
        let mut bytes = Vec::new();
        let mut problem = None;
        while let Some(wanted) = reader.wants() {
            let end = wanted.end.max(wanted.start.saturating_add(AT_ONCE)).min(length);
            read(file, wanted.start, end.saturating_sub(wanted.start), &mut bytes)?;
            problem = reader.give(&bytes).err();
        }
        let index = reader.film();
        let video = |(_, track): &(usize, &Track)| track.kind == Kind::Picture;
        let Some((track, own)) = index.tracks().iter().enumerate().find(video) else {
            return Err(problem.map_or(Reason::NoFilm, why_no_index));
        };
        if own.codec != *b"AV01" && own.codec != *b"av01" {
            return Err(Reason::Unsupported);
        }
        if index.count(track) == 0 {
            return Err(Reason::NoFilm);
        }
        let size = Size::new(own.size.0, own.size.1).ok_or(Reason::TooMuch)?;
        let second = own.second;
        Ok(Self { file, reader, track, second, size, threads, stretch: None })
    }

    pub(crate) fn size(&self) -> Size {
        self.size
    }

    /// When the last picture ends.
    pub(crate) fn length(&self) -> Offset {
        let last = self.reader.film().count(self.track).saturating_sub(1);
        self.sample(last).map_or(Offset::from_nanos(0), |sample| self.times(last, &sample).1)
    }

    fn sample(&self, number: usize) -> Option<Sample> {
        self.reader.film().sample(self.track, number)
    }

    /// A time of the track, rounded up: so that it is not before the picture it belongs to.
    fn offset(&self, units: i64) -> Offset {
        let units = u128::from(u64::try_from(units).unwrap_or(0));
        let over = units.saturating_mul(u128::from(self.second.1)).saturating_mul(NANOS);
        let nanos = over.div_ceil(u128::from(self.second.0.max(1)));
        Offset::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
    }

    /// The unit of the track that a time lies in.
    fn units(&self, at: Offset) -> i64 {
        let under = u128::from(self.second.1.max(1)).saturating_mul(NANOS);
        let over = u128::from(at.nanos()).saturating_mul(u128::from(self.second.0));
        i64::try_from(over.checked_div(under).unwrap_or(0)).unwrap_or(i64::MAX)
    }

    /// From when until when a sample is shown. The last one, whose end is not known, for as long as the
    /// one before.
    fn times(&self, number: usize, sample: &Sample) -> (Offset, Offset) {
        let from = self.offset(sample.shown);
        let until = sample.until.unwrap_or_else(|| {
            let before = number.checked_sub(1).and_then(|own| self.sample(own));
            let long = before.map_or(1, |own| sample.shown.saturating_sub(own.shown).max(1));
            sample.shown.saturating_add(long)
        });
        // Even a picture that is shown for no time has some.
        let until = self.offset(until).nanos().max(from.nanos().saturating_add(1));
        (from, Offset::from_nanos(until))
    }

    /// The picture for a wish. None where it is wanted no more.
    pub(crate) fn picture(
        &mut self,
        wish: &Wish,
        stop: &AtomicBool,
        busy: &dyn Fn(u32),
    ) -> Result<Option<Found>, Reason> {
        let wanted = match self.reader.film().at(self.track, self.units(wish.at)) {
            Shown::Sample(number) => number,
            // Before the first one, or not known, where all that will be is read.
            Shown::Nothing | Shown::NotYet => 0,
        };
        let mut stretch = match self.stretch(wanted) {
            Ok(stretch) => stretch,
            Err(None) => return Ok(None),
            Err(Some(reason)) => return Err(reason),
        };
        let number = match wish.which {
            Which::Exact => wanted,
            Which::Near => near(&stretch, wanted),
        };
        let own = number.saturating_sub(stretch.first);
        let left = stretch.run.needs(own).ok().flatten().map_or(0, |needs| needs.frames);
        let count = std::cell::Cell::new(u32::try_from(left).unwrap_or(u32::MAX));
        let Stretch { run, data, .. } = &mut stretch;
        let data = &*data;
        let give = |own: usize| {
            // It asks once for each frame, so this is progress, and not only a sign of life.
            busy(count.get());
            count.set(count.get().saturating_sub(1));
            data.get(own).map_or(&[][..], Vec::as_slice)
        };
        let made = run.picture(own, give, stop);
        self.stretch = Some(stretch);
        match made {
            Ok(Some(picture)) => {
                let sample = self.sample(number).ok_or(Reason::Damaged)?;
                let (from, until) = self.times(number, &sample);
                Ok(Some(Found { picture, from, until }))
            }
            Ok(None) => Err(Reason::Damaged),
            Err(Error::Stopped) => Ok(None),
            Err(error) => Err(why(error)),
        }
    }

    /// The stretch that a sample is in, read as far as that. An error with no reason is a wish that is
    /// wanted no more.
    fn stretch(&mut self, wanted: usize) -> Result<Stretch, Option<Reason>> {
        // It is taken out, and put back by whoever is done with it.
        let held = self.stretch.take().filter(|own| own.first <= wanted);
        if let Some(own) = held {
            if own.has(wanted) {
                return Ok(own);
            }
            // Unless another begins between its end and the sample, it goes on.
            let end = own.end();
            let first = self.begin(wanted, end)?;
            let mut own = if first < end { own } else { self.new_stretch(first) };
            self.go_on(&mut own, wanted)?;
            return Ok(own);
        }
        let first = self.begin(wanted, 0)?;
        let mut own = self.new_stretch(first);
        self.go_on(&mut own, wanted)?;
        Ok(own)
    }

    fn new_stretch(&self, first: usize) -> Stretch {
        Stretch { first, run: Self::new_run().on_threads(self.threads), data: Vec::new(), bytes: 0 }
    }

    fn new_run() -> Run {
        let side = capstan_talk::LONGEST_SIDE;
        Run::new(paranoid_av1::Limits { max_side: side, max_pixels: PIXELS, max_work: WORK })
    }

    /// The last sample up to one where decoding can begin. One below `least` is not looked for: then
    /// it is the one before `least`, or the first of all.
    fn begin(&self, wanted: usize, least: usize) -> Result<usize, Option<Reason>> {
        let mut bytes = Vec::new();
        for number in (least..=wanted).rev() {
            let sample = self.sample(number).ok_or(Reason::Damaged)?;
            let begins = if let Some(begins) = sample.begins {
                begins
            } else {
                self.load(&sample, &mut bytes)?;
                Self::new_run().push(&bytes).is_ok_and(|said| said.begins)
            };
            if begins {
                return Ok(number);
            }
        }
        Ok(least.saturating_sub(1))
    }

    /// Reads the samples up to one.
    fn go_on(&self, stretch: &mut Stretch, wanted: usize) -> Result<(), Option<Reason>> {
        for number in stretch.end()..=wanted {
            let sample = self.sample(number).ok_or(Reason::Damaged)?;
            let mut bytes = Vec::new();
            self.load(&sample, &mut bytes)?;
            stretch.bytes = stretch.bytes.saturating_add(bytes.len());
            if stretch.bytes > HELD {
                return Err(Some(Reason::TooMuch));
            }
            // What is wrong with one sample may not matter to the one that is wanted. But one that was not
            // counted would give each picture after it another's number.
            let is_read = stretch.run.push(&bytes).is_ok();
            if !is_read && stretch.run.len() != stretch.data.len().saturating_add(1) {
                return Err(Some(Reason::TooMuch));
            }
            stretch.data.try_reserve(1).map_err(|_error| Reason::TooMuch)?;
            stretch.data.push(bytes);
        }
        Ok(())
    }

    fn load(&self, sample: &Sample, bytes: &mut Vec<u8>) -> Result<(), Reason> {
        read(self.file, sample.at, u64::from(sample.size), bytes)
    }
}

/// While the shuttle is dragged: the sample itself if it is quick, or else where its stretch begins.
fn near(stretch: &Stretch, wanted: usize) -> usize {
    let needs = stretch.run.needs(wanted.saturating_sub(stretch.first));
    let quick = needs.ok().flatten().is_some_and(|needs| needs.frames <= 1);
    if quick { wanted } else { stretch.first }
}

/// Reads so many bytes of a file, or as many as there are.
fn read(file: &File, at: u64, length: u64, bytes: &mut Vec<u8>) -> Result<(), Reason> {
    let length = usize::try_from(length).ok().filter(|own| *own <= HELD).ok_or(Reason::TooMuch)?;
    bytes.clear();
    bytes.try_reserve_exact(length).map_err(|_error| Reason::TooMuch)?;
    bytes.resize(length, 0);
    let mut done = 0;
    while let Some(rest) = bytes.get_mut(done..).filter(|rest| !rest.is_empty()) {
        let from = at.saturating_add(u64::try_from(done).unwrap_or(u64::MAX));
        match file.read_at(rest, from) {
            // It has become shorter.
            Ok(0) => break,
            Ok(count) => done = done.saturating_add(count),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Err(Reason::Unreadable),
        }
    }
    bytes.truncate(done);
    Ok(())
}

fn why_no_index(error: paranoid_film::Error) -> Reason {
    match error {
        paranoid_film::Error::Unknown => Reason::NoFilm,
        paranoid_film::Error::Truncated | paranoid_film::Error::Invalid(_) => Reason::Damaged,
        paranoid_film::Error::TooLarge | paranoid_film::Error::OutOfMemory => Reason::TooMuch,
    }
}

fn why(error: Error) -> Reason {
    match error {
        Error::Unsupported(_) => Reason::Unsupported,
        Error::Truncated | Error::Corrupt(_) | Error::Stopped => Reason::Damaged,
        Error::TooLarge { .. } | Error::WorkLimit | Error::OutOfMemory => Reason::TooMuch,
    }
}
