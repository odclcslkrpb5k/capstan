//! A film: which picture is shown when, and decoding it.

use std::collections::VecDeque;
use std::fs::File;
use std::num::NonZeroUsize;
use std::os::unix::fs::FileExt as _;
use std::sync::atomic::AtomicBool;

use capstan_paint::Turn;
use capstan_talk::{Reason, Size, Which, Wish};
use capstan_time::Offset;
use paranoid_av1::{Error, Picture, Run};
use paranoid_film::{Kind, Reader, Sample, Shown, Track};

/// Pixels of the decoded frames that are held of the stretch in use: 24 of 4K, or 96 of 1080p. Each takes
/// some 3 bytes.
const PIXELS: u64 = 200_000_000;

/// The same of all other stretches together, on top of that: 6 frames of 4K, or 24 of 1080p.
const OTHERS: u64 = 50_000_000;

/// The most stretches that are held besides the one in use. More have no room for a frame each, unless
/// frames are small, and each costs a little to look through.
const STRETCHES: usize = 64;

/// How many samples before and after the wanted one are looked through for a held frame: some seconds of
/// film. Each look takes a little work for every frame before it.
const LOOK: usize = 128;

/// The most work for one picture, in about a nanosecond each: ten minutes on one thread. A wish that
/// replaces this one ends it sooner.
const WORK: u64 = 600_000_000_000;

/// The most bytes of samples that are held, of all stretches together.
const HELD: usize = 512 << 20;

/// What is read at once where the index wants less, as it goes through a file from frame to frame.
const AT_ONCE: u64 = 256 << 10;

/// Nanoseconds in a second.
const NANOS: u128 = 1_000_000_000;

/// What was found for a wish.
pub(crate) enum Found {
    /// A picture, and the time it is shown.
    Picture { picture: Picture, from: Offset, until: Offset },
    /// The one that is shown already.
    Same,
}

/// What the file says of how its pictures are to be seen.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Look {
    pub(crate) turn: Turn,
    matrix: Option<u8>,
}

impl Look {
    /// How colours are mixed where the codec says `own`: 2 is that it does not know.
    pub(crate) fn matrix(self, own: u8) -> u8 {
        if own == 2 { self.matrix.unwrap_or(own) } else { own }
    }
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
    /// The first moment that is shown, and the first after the film if the file says.
    shown: (i64, Option<i64>),
    /// As it is to be seen: turned, and with square pixels.
    size: Size,
    look: Look,
    length: u64,
    threads: NonZeroUsize,
    /// The one used last is at the back.
    stretches: VecDeque<Stretch>,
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
        let (track, own) = match chosen(index.tracks()) {
            Ok(own) => own,
            // Why there are no tracks says more than that there are none.
            Err(reason) => {
                return Err(problem
                    .filter(|_| index.tracks().is_empty())
                    .map_or(reason, why_no_index));
            }
        };
        if index.count(track) == 0 {
            return Err(Reason::NoFilm);
        }
        let turn = Turn { quarters: own.turn, is_mirrored: own.is_mirrored };
        let size = seen(own.size, own.pixel, turn).ok_or(Reason::TooMuch)?;
        let matrix = own.colour.and_then(|own| u8::try_from(own.matrix).ok());
        let look = Look { turn, matrix };
        let (second, shown) = (own.second, (own.starts, own.ends));
        let stretches = VecDeque::new();
        Ok(Self { file, reader, track, second, shown, size, look, length, threads, stretches })
    }

    pub(crate) fn size(&self) -> Size {
        self.size
    }

    pub(crate) fn look(&self) -> Look {
        self.look
    }

    /// When the last picture ends.
    pub(crate) fn length(&self) -> Offset {
        // The last in the order of decoding need not be the last that is shown.
        let last = self.shown_at(i64::MAX);
        self.sample(last).map_or(Offset::from_nanos(0), |sample| self.times(last, &sample).1)
    }

    /// The sample that is shown at a time, or at the nearest that the film has.
    fn shown_at(&self, time: i64) -> usize {
        let (starts, ends) = self.shown;
        let last = ends.map_or(i64::MAX, |ends| ends.saturating_sub(1)).max(starts);
        match self.reader.film().at(self.track, time.clamp(starts, last)) {
            Shown::Sample(number) => number,
            // Before the first one, or not known, where all that will be is read.
            Shown::Nothing | Shown::NotYet => 0,
        }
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
        let (starts, ends) = self.shown;
        let from = self.offset(sample.shown.max(starts));
        let until = sample.until.unwrap_or_else(|| {
            let before = number.checked_sub(1).and_then(|own| self.sample(own));
            let long = before.map_or(1, |own| sample.shown.saturating_sub(own.shown).max(1));
            sample.shown.saturating_add(long)
        });
        // Even a picture that is shown for no time has some.
        let until = self
            .offset(ends.map_or(until, |ends| until.min(ends)))
            .nanos()
            .max(from.nanos().saturating_add(1));
        (from, Offset::from_nanos(until))
    }

    /// The picture for a wish. None where it is wanted no more.
    pub(crate) fn picture(
        &mut self,
        wish: &Wish,
        stop: &AtomicBool,
        busy: &dyn Fn(u32),
    ) -> Result<Option<Found>, Reason> {
        let wanted = self.shown_at(self.units(wish.at));
        let mut stretch = match self.stretch(wanted) {
            Ok(stretch) => stretch,
            Err(None) => return Ok(None),
            Err(Some(reason)) => return Err(reason),
        };
        let number = match wish.which {
            Which::Exact => wanted,
            Which::Near => self.near(&stretch, wanted),
        };
        let sample = self.sample(number).ok_or(Reason::Damaged)?;
        let (from, until) = self.times(number, &sample);
        if wish.shown == Some(from) {
            self.keep(stretch);
            return Ok(Some(Found::Same));
        }
        self.make_room();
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
        self.keep(stretch);
        match made {
            Ok(Some(picture)) => Ok(Some(Found::Picture { picture, from, until })),
            Ok(None) => Err(Reason::Damaged),
            Err(Error::Stopped) => Ok(None),
            Err(error) => Err(why(error)),
        }
    }

    /// The stretch that a sample is in, read as far as that. An error with no reason is a wish that is
    /// wanted no more.
    fn stretch(&mut self, wanted: usize) -> Result<Stretch, Option<Reason>> {
        let begun = (0..usize::MAX).zip(&self.stretches).filter(|(_, own)| own.first <= wanted);
        let nearest = begun.max_by_key(|(_, own)| own.first).map(|(at, _)| at);
        // It is taken out, and put back by whoever is done with it.
        let mut own = match nearest.and_then(|at| self.stretches.remove(at)) {
            Some(own) if own.has(wanted) => return Ok(own),
            Some(own) => {
                // Unless another begins between its end and the sample, it goes on.
                let end = own.end();
                match self.begin(wanted, end) {
                    Ok(first) if first < end => own,
                    first => {
                        self.keep(own);
                        self.new_stretch(first?)
                    }
                }
            }
            None => self.new_stretch(self.begin(wanted, 0)?),
        };
        self.go_on(&mut own, wanted)?;
        Ok(own)
    }

    /// Puts a stretch with the others, as the one that was used last.
    fn keep(&mut self, own: Stretch) {
        self.stretches.push_back(own);
        if self.stretches.len() > STRETCHES {
            self.stretches.pop_front();
        }
    }

    /// Lets the stretches that are not in use have their share of frames and no more. None gets more than
    /// half of it, so that a long one leaves room for the first frames of others.
    fn make_room(&mut self) {
        let mut room = OTHERS;
        for own in self.stretches.iter_mut().rev() {
            own.run.let_go(room.min(OTHERS / 2));
            room = room.saturating_sub(own.run.held());
        }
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
        if let Some(first) = self.reader.film().begin(self.track, wanted) {
            return Ok(if first < least { least.saturating_sub(1) } else { first });
        }
        // The file does not say, but the codec does.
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

    /// Reads the samples up to one. Where there is no room for them, stretches that were not used for
    /// longest go.
    fn go_on(&mut self, stretch: &mut Stretch, wanted: usize) -> Result<(), Option<Reason>> {
        for number in stretch.end()..=wanted {
            let sample = self.sample(number).ok_or(Reason::Damaged)?;
            let mut bytes = Vec::new();
            self.load(&sample, &mut bytes)?;
            stretch.bytes = stretch.bytes.saturating_add(bytes.len());
            let with = |sum: usize, own: &Stretch| sum.saturating_add(own.bytes);
            while self.stretches.iter().fold(stretch.bytes, with) > HELD {
                self.stretches.pop_front().ok_or(Reason::TooMuch)?;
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

    /// While the shuttle is dragged: the sample itself if it is quick, or else the last one before it that is
    /// decoded, or where its stretch begins. Never a later one: so the pictures of a drag follow each
    /// other as the times do. Those that are only there to decode others are left out.
    fn near(&self, stretch: &Stretch, wanted: usize) -> usize {
        let left = |number: usize| {
            let needs = stretch.run.needs(number.saturating_sub(stretch.first));
            needs.ok().flatten().map(|needs| needs.frames)
        };
        let Some(latest) = self.sample(wanted).map(|own| own.shown) else { return wanted };
        if left(wanted).is_some_and(|frames| frames <= 1) {
            return wanted;
        }
        let from = wanted.saturating_sub(LOOK).max(stretch.first);
        let until = wanted.saturating_add(LOOK).min(stretch.end());
        let held = (from..until).filter(|own| left(*own) == Some(0));
        let all = std::iter::once(stretch.first).chain(held);
        let timed = all.filter_map(|own| Some((self.sample(own)?.shown, own)));
        let seen = timed.filter(|(shown, _)| (self.shown.0..=latest).contains(shown));
        seen.max().map_or(wanted, |(_, own)| own)
    }

    fn load(&self, sample: &Sample, bytes: &mut Vec<u8>) -> Result<(), Reason> {
        // It may lie past the end of a file that is cut off, and is then as long as there is of it.
        let there = self.length.saturating_sub(sample.at).min(u64::from(sample.size));
        read(self.file, sample.at, there, bytes)
    }
}

/// The track to be shown: one that is meant to be before others, of those that can be.
fn chosen(tracks: &[Track]) -> Result<(usize, &Track), Reason> {
    let pictures = || tracks.iter().enumerate().filter(|(_, own)| own.kind == Kind::Picture);
    let known = || pictures().filter(|(_, own)| own.codec.eq_ignore_ascii_case(b"AV01"));
    let nothing = if pictures().next().is_some() { Reason::Unsupported } else { Reason::NoFilm };
    known().find(|(_, own)| own.is_default).or_else(|| known().next()).ok_or(nothing)
}

/// How large pictures are to be seen: with square pixels, and turned.
fn seen(size: (u32, u32), pixel: (u32, u32), turn: Turn) -> Option<Size> {
    let wide = u64::from(size.0).saturating_mul(u64::from(pixel.0));
    let wide = wide.checked_div(u64::from(pixel.1)).and_then(|own| u32::try_from(own).ok());
    // A pixel of a shape that cannot be is taken for a square.
    let wide = wide.filter(|own| (1..=capstan_talk::LONGEST_SIDE).contains(own)).unwrap_or(size.0);
    if turn.is_sideways() { Size::new(size.1, wide) } else { Size::new(wide, size.1) }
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
