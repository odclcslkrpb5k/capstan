//! A film: which picture is shown when, and decoding it.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::num::NonZeroUsize;
use std::ops::RangeInclusive;
use std::os::unix::fs::FileExt as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use capstan_paint::{Colour, Part, Turn};
use capstan_talk::{Quarters, Reason, Size, Which, Wish};
use capstan_time::Offset;
use paranoid_film::{Kind, Sample, Shown, Track};

use crate::alone::{self, Spare};
#[cfg(feature = "chip")]
use crate::chip::{Lent, Shared};
#[cfg(feature = "chip")]
use crate::codec::FAR;
use crate::codec::{Codec, Picture, Run};
use crate::index::{Index, Most};
use crate::old::{HELD_FOR_ONE, Repainted};
use crate::order::Order;
use crate::wishes::{Aim, Still};

/// How many pixels of decoded frames are held. Each takes some 3 bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Room {
    /// Of all stretches together. The one in use has what the others leave.
    pub(crate) all: u64,
    /// What one other may have.
    pub(crate) next: u64,
    /// What the others may have on top of that, together.
    pub(crate) others: u64,
}

/// At 1080p: 120 frames, 36 and 24. At 4K: 30, 9 and 6. It is some 750 MB, and for a
/// moment a third more while a neighbour is decoded ahead.
const ROOM: Room = Room { all: 250_000_000, next: 75_000_000, others: 50_000_000 };

/// The most pictures that are decoded before they are wanted: about a second of a slow drag. No more than
/// half of [`Room::all`], or they would drive each other out.
const AHEAD: u64 = 32;

/// The most stretches of which the first picture is decoded ahead, for a drag that goes from stretch to
/// stretch. No more than half of [`Room::others`], for the same reason.
const FIRSTS: u64 = 8;

/// How many pictures beside the wanted one come before those that are spread over the way: some 50 ms of a
/// slow drag, which is a few frames' work.
const SOON: usize = 3;

/// How far those are apart that are spread. Films are mostly made in groups of 16 or 32 pictures, each half
/// as far apart as the ones it is made of: so one in 8 can be had without most of the others.
const APART: usize = 8;

/// How many frames are decoded ahead before it is looked again what is of use now.
const AT_A_TIME: usize = 4;

/// The most stretches that are held besides the one in use. More have no room for a frame each, unless
/// frames are small, and each costs a little to look through.
const STRETCHES: usize = 64;

/// More threads than this gain nothing for what is made while one drags or plays, and a drag gets worse: `docs/trials.md`. Not so with [`Codec::is_in_parts`].
const USUAL_THREADS: NonZeroUsize = NonZeroUsize::new(4).unwrap();

/// While a film plays, so many pictures after the wanted one are begun with it: as many as there are threads besides the one that makes it.
const BEGUN: usize = 3;

/// How many samples before and after the wanted one are looked through for a held frame: twice the 250 that
/// encoders commonly put between key pictures. A drag that begins farther from one than this reaches would
/// stop the work ahead with every wish. Each look takes a little work for every frame before it.
const LOOK: usize = 512;

/// The most bytes of samples that are held, of all stretches together.
const HELD: usize = 512 << 20;

/// So many seconds of a long film are to be known beyond the picture that is shown, while nobody waits: the group of pictures after
/// the one in use begins within that in most films.
const KNOWN: u64 = 3;

/// Nanoseconds in a second.
const NANOS: u128 = 1_000_000_000;

/// What was found for a wish.
pub(crate) enum Found {
    /// A picture, the time it is shown, and whether that is the later of the two times that its rows were taken at.
    Picture { picture: Picture, from: Offset, until: Offset, is_later: bool },
    /// The one that is shown already, and its times.
    Same { from: Offset, until: Offset },
}

/// So many of the pictures that are not due yet may be the next one in a film that is too heavy: at 60 a second, those of a fifteenth of a second.
const FEW: usize = 4;

/// A film that plays asks for its next picture sooner than this after the last. If it did not, it stands, and its time does not go on: half a second,
/// which is as late as the player lets a picture be.
const LIVELY: Duration = Duration::from_millis(500);

/// Among so many samples before and after one in the file are those that are shown soon after it: twice the longest order that H.264 and HEVC allow.
const STORED: usize = 32;

/// Files say what a screen can do in so many parts of a candela per square metre.
const SCREEN_UNITS: u32 = 10_000;

/// The number of ITU-T H.273 for what is not said.
const NOT_SAID: u8 = 2;

/// What the file says of how its pictures are to be seen.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Look {
    pub(crate) turn: Turn,
    /// Not all of it is to be seen.
    pub(crate) part: Option<Part>,
    /// Of a picture whose rows were taken at two times, the later one is to be seen.
    pub(crate) is_later: bool,
    colour: Colour,
}

impl Look {
    /// The same, at the later of two times or not.
    pub(crate) fn at_time(self, is_later: bool) -> Self {
        Self { is_later, ..self }
    }

    /// The same, and then turned further.
    pub(crate) fn turned(self, own: Quarters) -> Self {
        let quarters = self.turn.quarters.wrapping_add(own.number()) & 3;
        Self { turn: Turn { quarters, ..self.turn }, ..self }
    }

    /// What the numbers of colours mean where the codec says `own`: of what it does not know, what the file says.
    pub(crate) fn colour(self, own: Colour) -> Colour {
        let either = |own, file| if own == NOT_SAID { file } else { own };
        Colour {
            transfer: either(own.transfer, self.colour.transfer),
            matrix: either(own.matrix, self.colour.matrix),
            brightest: self.colour.brightest,
        }
    }
}

/// The lightest pixel that a film has, in candela per square metre, or else what the screen that it was made on can do; 0 where neither is said.
fn brightest(own: paranoid_film::Light) -> u16 {
    let screen = own.screen.map_or(0, |own| own.most / SCREEN_UNITS);
    u16::try_from(own.most.filter(|own| *own > 0).unwrap_or(screen)).unwrap_or(u16::MAX)
}

/// In nanoseconds.
fn nanos(own: Duration) -> u64 {
    u64::try_from(own.as_nanos()).unwrap_or(u64::MAX)
}

/// By which it is decided what frames to keep: those that the pointer is nearest to. Whether a drag has passed
/// them makes no difference that could be measured, as most turn round.
struct Worth<'a> {
    film: &'a paranoid_film::Film,
    track: usize,
    at: i64,
}

impl Worth<'_> {
    /// Of a sample, counted from the first one of its stretch.
    fn of(&self, first: usize, own: usize) -> u64 {
        let Some(sample) = self.film.sample(self.track, first.saturating_add(own)) else {
            return 0;
        };
        u64::MAX.saturating_sub(sample.shown.abs_diff(self.at))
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

    /// How many frames are still to be decoded for the picture of a sample. None if it has none.
    fn left(&self, number: usize) -> Option<usize> {
        self.run.needs(number.saturating_sub(self.first)).map(|needs| needs.frames)
    }

    /// The picture of a sample, counted from the first one here. `each` is called before each
    /// frame, with how many are left.
    fn picture(
        &mut self,
        own: usize,
        stop: &AtomicBool,
        worth: impl Fn(usize) -> u64,
        each: impl Fn(usize),
    ) -> Result<Picture, Option<Reason>> {
        let Self { run, data, .. } = self;
        let data = &*data;
        run.picture(own, |own| data.get(own).map_or(&[][..], Vec::as_slice), stop, worth, each)
    }
}

pub(crate) struct Film<'a> {
    /// So many pictures are begun with the one that is wanted.
    begun: usize,
    /// How long a frame took to decode lately.
    takes: Duration,
    /// Where a film that plays was, and when, and the picture that was given then.
    clock: Option<(Offset, Instant, Offset)>,
    index: Index<'a>,
    track: usize,
    codec: Codec,
    /// Whether decoding can begin at samples that were read to find that out: see [`Self::begin_read`].
    starts: RefCell<BTreeMap<usize, bool>>,
    /// What its stretches leave to each other, where each picture stands alone.
    spare: Spare,
    /// Units of time in a second, over so many.
    second: (u32, u32),
    /// The first moment that is shown, and the first after the film if the file says.
    shown: (i64, Option<i64>),
    /// As it is to be seen: turned, and with square pixels.
    size: Size,
    /// The last picture that was made, if its rows were taken at two times.
    two_times: Option<usize>,
    /// As it is decoded, which may be more.
    stored: (u32, u32),
    look: Look,
    /// When its last picture ends.
    end: Offset,
    threads: NonZeroUsize,
    /// The one used last is at the back.
    stretches: VecDeque<Stretch>,
    /// Where the film tells no times: in which order its pictures are seen.
    order: Option<RefCell<Order>>,
    pub(crate) room: Room,
    /// The time that was wanted last, by which it is decided what to keep.
    at: Offset,
    /// The graphics processor, and how many runs were told of it.
    #[cfg(feature = "chip")]
    chip: (Shared, Cell<u64>),
}

impl<'a> Film<'a> {
    /// Reads the index.
    pub(crate) fn read(file: &'a File, length: u64, threads: NonZeroUsize) -> Result<Self, Reason> {
        Self::read_most(file, length, threads, Most::default())
    }

    /// The same, but it says how much of a film in packets is read.
    fn read_most(
        file: &'a File,
        length: u64,
        threads: NonZeroUsize,
        most: Most,
    ) -> Result<Self, Reason> {
        let (index, problem) = Index::open(file, length, most)?;
        let known = index.film();
        let (track, codec, own) = match chosen(known) {
            Ok(own) => own,
            // Why there are no tracks says more than that there are none.
            Err(reason) => {
                return Err(problem.filter(|_| known.tracks().is_empty()).unwrap_or(reason));
            }
        };
        if known.count(track) == 0 {
            return Err(Reason::NoFilm);
        }
        let turn = Turn { quarters: own.turn, is_mirrored: own.is_mirrored };
        let stored = match own.size {
            (0, _) | (_, 0) => size_of_first(&index, (track, own), codec)?,
            said => said,
        };
        let of_file = own.crop.map_or(stored, |own| (own.width, own.height));
        let size = seen(of_file, own.pixel, turn).ok_or(Reason::TooMuch)?;
        let number = |own: u16| u8::try_from(own).unwrap_or(NOT_SAID);
        let mut colour = own.colour.map_or(Colour::UNSAID, |own| Colour {
            transfer: number(own.transfer),
            matrix: number(own.matrix),
            brightest: 0,
        });
        // Only what the file itself says: to look into the first picture too would take a start in the middle of a film longer.
        colour.brightest = own.light(&[]).map_or(0, brightest);
        let place = |own: u32| usize::try_from(own).unwrap_or(usize::MAX);
        let part = own.crop.map(|own| Part {
            x: place(own.x),
            y: place(own.y),
            width: place(own.width),
            height: place(own.height),
        });
        let look = Look { turn, part, is_later: false, colour };
        let (second, shown) = (own.second, (own.starts, own.ends));
        let order = (own.is_counted && codec.is_out_of_order()).then(RefCell::default);
        let is_shapeless = matches!(codec, Codec::Dv | Codec::Dnx) && own.pixel == (1, 1);
        let mut own = Self {
            index,
            track,
            codec,
            starts: RefCell::default(),
            spare: Spare::default(),
            second,
            shown,
            size,
            two_times: None,
            stored,
            look,
            end: Offset::default(),
            threads,
            begun: 0,
            takes: Duration::ZERO,
            clock: None,
            stretches: VecDeque::new(),
            order,
            room: ROOM,
            at: Offset::default(),
            #[cfg(feature = "chip")]
            chip: Default::default(),
        };
        own.end = own.find_end().map_err(|reason| reason.unwrap_or(Reason::Damaged))?;
        if is_shapeless {
            // DV and DNxHD say it in their pictures, and mostly nobody else does.
            let mut first = Vec::new();
            own.load(0, &mut first)?;
            let pixel = alone::shape(codec, &first, of_file.0).unwrap_or((1, 1));
            own.size = seen(of_file, pixel, turn).ok_or(Reason::TooMuch)?;
        }
        // What is wrong with the film as a whole is said at once, and not of each picture.
        own.new_run()?;
        Ok(own)
    }

    /// Whether an exact picture is so far from what is there that the graphics processor has it sooner, though its program has yet to start.
    #[cfg(feature = "chip")]
    pub(crate) fn is_far(&mut self, wish: &Wish, stop: &AtomicBool, busy: &dyn Fn(u32)) -> bool {
        // In a drag any picture will do.
        if wish.which != Which::Exact {
            return false;
        }
        let found = self.find(self.units(wish.at), stop, &|| busy(u32::MAX));
        let Ok(wanted) = found else { return false };
        let Ok(stretch) = self.stretch(wanted, stop) else { return false };
        let needs = stretch.run.needs(wanted.saturating_sub(stretch.first));
        self.keep(stretch);
        needs.is_some_and(|own| own.pixels >= FAR)
    }

    /// Not in this build.
    #[cfg(not(feature = "chip"))]
    #[expect(clippy::unused_self, reason = "as it is where that can be")]
    pub(crate) const fn is_far(&mut self, _: &Wish, _: &AtomicBool, _: &dyn Fn(u32)) -> bool {
        false
    }

    /// Has the graphics processor decode what it can from now on. With `is_far` it is for a picture for which next to nothing is there.
    #[cfg(feature = "chip")]
    pub(crate) fn lend(&mut self, chip: Lent, is_far: bool) {
        self.chip.0.replace(chip);
        // Those that are there know nothing of it. The one in use goes on as it is, or all of it would have to be made again; but what is
        // there of the next ones is little.
        let most = usize::from(!is_far);
        while self.stretches.len() > most {
            self.stretches.pop_front();
        }
    }

    /// Whether the graphics processor can do anything for films like this one.
    #[cfg(feature = "chip")]
    pub(crate) fn suits_a_chip(&self) -> bool {
        #[cfg(feature = "hevc")]
        if self.codec == Codec::Hevc {
            return true;
        }
        self.codec == Codec::H264
    }

    /// Whether the graphics processor has no part in it, or none any more.
    #[cfg(feature = "chip")]
    pub(crate) fn is_alone(&self) -> bool {
        matches!(*self.chip.0.borrow(), Lent::None)
    }

    /// Whether the graphics processor can do anything for it: not in this build.
    #[cfg(not(feature = "chip"))]
    #[expect(clippy::unused_self, reason = "as it is where that can be")]
    pub(crate) const fn suits_a_chip(&self) -> bool {
        false
    }

    /// Whether the graphics processor has no part in it: here it never has.
    #[cfg(not(feature = "chip"))]
    #[expect(clippy::unused_self, reason = "as it is where that can be")]
    pub(crate) const fn is_alone(&self) -> bool {
        true
    }

    pub(crate) fn size(&self) -> Size {
        self.size
    }

    pub(crate) fn look(&self) -> Look {
        self.look
    }

    fn find_end(&mut self) -> Result<Offset, Option<Reason>> {
        let never = AtomicBool::new(false);
        // The last in the order of decoding need not be the last that is shown.
        let mut last = self.find(i64::MAX, &never, &|| ())?;
        let sample = self.sample(last).ok_or(Reason::Damaged)?;
        if self.index.is_long() && self.beside(last, true).is_none() {
            // How long it lasts is told by the one before, which need not be in this window.
            self.find(sample.shown.saturating_sub(1), &never, &|| ())?;
            last = self.find(sample.shown, &never, &|| ())?;
        }
        Ok(self.times(last, &sample).1)
    }

    /// When the last picture ends.
    pub(crate) fn length(&self) -> Offset {
        self.end
    }

    /// A time that the film has: the nearest.
    fn within(&self, time: i64) -> i64 {
        let (starts, ends) = self.shown;
        let last = ends.map_or(i64::MAX, |ends| ends.saturating_sub(1)).max(starts);
        time.clamp(starts, last)
    }

    /// The sample that is shown at a time, or at the nearest that the film has. More of the film is read for it if need be, and what was
    /// decoded elsewhere in a long one is given up. An error with no reason is that it is wanted no more.
    fn find(
        &mut self,
        time: i64,
        stop: &AtomicBool,
        sign: &dyn Fn(),
    ) -> Result<usize, Option<Reason>> {
        let found = self.index.find(self.track, self.within(time), stop, sign);
        // After an error too, there may be another window.
        let is_moved = found.as_ref().map_or(true, |own| own.1);
        if is_moved && self.index.is_long() {
            self.stretches.clear();
            self.starts.get_mut().clear();
        }
        found.map(|own| self.seen_at(own.0))
    }

    /// The same by what is known already. None if that does not tell.
    fn known_at(&self, time: i64) -> Option<usize> {
        match self.index.film().at(self.track, self.within(time)) {
            Shown::Sample(number) => Some(self.seen_at(number)),
            // Before the first one, unless the film only begins elsewhere for now.
            Shown::Nothing if !self.index.is_long() => Some(0),
            Shown::Nothing | Shown::NotYet => None,
        }
    }

    fn sample(&self, number: usize) -> Option<Sample> {
        let film = self.index.film();
        let mut own = film.sample(self.track, number)?;
        let Some(order) = &self.order else { return Some(own) };
        let (first, make, next) = self.to_order(number);
        // Nothing that is called here asks for it again.
        let place = order.try_borrow_mut().ok()?.place((first, number), make, next);
        let times = film.sample(self.track, place)?;
        (own.shown, own.until) = (times.shown, times.until);
        Some(own)
    }

    /// The sample that is seen as the one with a number would be, if all were stored as they are seen.
    fn seen_at(&self, place: usize) -> usize {
        let Some(order) = &self.order else { return place };
        let (first, make, next) = self.to_order(place);
        order.try_borrow_mut().map_or(place, |mut own| own.number((first, place), make, next))
    }

    /// What [`Order`] needs: where the group of a sample begins, a decoder for it, and its samples.
    fn to_order(
        &self,
        number: usize,
    ) -> (usize, impl FnOnce() -> Option<Run>, impl Fn(usize) -> Option<Vec<u8>>) {
        let film = self.index.film();
        let make =
            || self.codec.run(film.tracks().get(self.track)?, ROOM.all, NonZeroUsize::MIN).ok();
        let next = |number| {
            let mut bytes = Vec::new();
            self.load(number, &mut bytes).ok().map(|()| bytes)
        };
        (film.begin(self.track, number).unwrap_or(0), make, next)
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
    /// one that is shown before it, which need not be the one before it in the file.
    fn times(&self, number: usize, sample: &Sample) -> (Offset, Offset) {
        let (starts, ends) = self.shown;
        let from = self.offset(sample.shown.max(starts));
        // The last one ends with the film, once that is known.
        if sample.until.is_none() && self.end > from {
            return (from, self.end);
        }
        let until = sample.until.unwrap_or_else(|| {
            let before = self.beside(number, true).and_then(|own| self.sample(own));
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

    /// The same for what is seen of a sample at a time, and whether that is the later half: a picture whose rows were taken at two times is
    /// shown as two, each for half as long. That is only known of the last one that was made: of others this is as if there were one.
    fn times_at(&self, number: usize, sample: &Sample, at: Offset) -> (Offset, Offset, bool) {
        let (from, until) = self.times(number, sample);
        let middle = halfway(from, until);
        if self.two_times != Some(number) || middle >= until {
            return (from, until, false);
        }
        if at < middle { (from, middle, false) } else { (middle, until, true) }
    }

    /// The picture for a wish. None where it is wanted no more.
    pub(crate) fn picture(
        &mut self,
        wish: &Wish,
        stop: &AtomicBool,
        busy: &dyn Fn(u32),
    ) -> Result<Option<Found>, Reason> {
        self.at = wish.at;
        // A film that plays may be at a time before the picture that it goes on from.
        let at = wish.at.max(wish.shown.filter(|_| wish.which == Which::Soon).unwrap_or_default());
        // How far it is with looking for the place cannot be said, only that it goes on.
        let wanted = match self.find(self.units(at), stop, &|| busy(u32::MAX)) {
            Ok(own) => own,
            Err(None) => return Ok(None),
            Err(Some(reason)) => return Err(reason),
        };
        self.clock = None;
        let wanted = self.of_its_kind(wanted);
        let wanted = match wish.shown.filter(|_| wish.which == Which::Soon) {
            Some(shown) => {
                self.clock = Some((wish.at, Instant::now(), shown));
                // At the worst the one beside it, and never one before.
                let next = self.known_at(self.units(shown)).and_then(|own| self.beside(own, false));
                self.after(shown, wish.at, stop).or(next).unwrap_or(wanted)
            }
            None => wanted,
        };
        let mut stretch = match self.stretch(wanted, stop) {
            Ok(stretch) => stretch,
            Err(None) => return Ok(None),
            Err(Some(reason)) => return Err(reason),
        };
        let is_shown = self
            .sample(wanted)
            .is_some_and(|sample| wish.shown == Some(self.times_at(wanted, &sample, at).0));
        let number = match wish.which {
            Which::Near if !is_shown => self.near(&stretch, wanted),
            Which::Near | Which::Exact | Which::Soon => wanted,
        };
        self.know_end(number, stop, busy)?;
        let sample = self.sample(number).ok_or(Reason::Damaged)?;
        // Where there is no time for all pictures, there is none for halves.
        if wish.which == Which::Soon {
            self.two_times = None;
        }
        let (from, until, _) = self.times_at(number, &sample, at);
        if let Some(clock) = &mut self.clock {
            clock.2 = from;
        }
        // In a drag back, what is shown may be nearer than the last one before the pointer.
        let nearer = wish
            .shown
            .filter(|own| number != wanted && *own > wish.at && wish.at >= halfway(from, *own));
        if let Some(own) = nearer.or(wish.shown.filter(|own| *own == from)) {
            self.keep(stretch);
            let number = self.known_at(self.units(own));
            let sample = number.and_then(|number| Some((number, self.sample(number)?)));
            let until =
                sample.map_or(until, |(number, sample)| self.times_at(number, &sample, own).1);
            return Ok(Some(Found::Same { from: own, until }));
        }
        self.make_room(&mut stretch);
        let begun = if wish.which == Which::Near { 0 } else { self.begun };
        if begun > 0 {
            self.read_on_in(&mut stretch, number.saturating_add(begun), stop);
        }
        stretch.run.read_ahead(begun);
        stretch.run.set_threads(self.threads_for(wish.which));
        let (worth, first) = (self.worth(), stretch.first);
        let seen = self.in_its_place(&stretch, number);
        let (frames, since) = (stretch.left(seen).unwrap_or(0), Instant::now());
        let made = stretch.picture(
            seen.saturating_sub(first),
            stop,
            |own| worth.of(first, own),
            // Once for each frame, so this is progress, and not only a sign of life.
            |left| busy(u32::try_from(left).unwrap_or(u32::MAX)),
        );
        // One that was given up says nothing of how long it takes.
        if made.is_ok() {
            self.took(since.elapsed(), frames);
        }
        self.keep(stretch);
        let is_of_two =
            wish.which != Which::Soon && made.as_ref().is_ok_and(Picture::is_of_two_times);
        // One that stands in another's place has its halves behind it.
        let is_of_two = is_of_two && seen == number;
        self.two_times = is_of_two.then_some(number);
        let (from, until, is_later) = self.times_at(number, &sample, at);
        match made {
            // It was not known before that there are two of it, of which this one is shown.
            Ok(_) if is_of_two && wish.shown == Some(from) => Ok(Some(Found::Same { from, until })),
            Ok(picture) => Ok(Some(Found::Picture { picture, from, until, is_later })),
            Err(None) => Ok(None),
            Err(Some(reason)) => Err(reason),
        }
    }

    /// Whether a sample goes by another description than the film does, so that our decoder cannot read it: some old films of `QuickTime` begin with a still of
    /// another codec. (The old codecs of palettes can change over.)
    fn is_of_another_kind(&self, number: usize) -> bool {
        let track = self.index.film().tracks().get(self.track);
        let is_other = |sample: Sample| track.is_some_and(|own| own.form != sample.form);
        self.codec != Codec::Old && self.sample(number).is_some_and(is_other)
    }

    /// The sample itself, or the nearest one after it, or else before it, that our decoder can read.
    fn of_its_kind(&self, number: usize) -> usize {
        if !self.is_of_another_kind(number) {
            return number;
        }
        let nearest = |is_before| {
            let mut own = number;
            for _ in 0..LOOK {
                own = self.beside(own, is_before)?;
                if !self.is_of_another_kind(own) {
                    return Some(own);
                }
            }
            None
        };
        nearest(false).or_else(|| nearest(true)).unwrap_or(number)
    }

    /// An exact picture that somebody waits for gets all threads there are. What is played is on time without, and the nearest one in a drag is not
    /// there sooner.
    fn threads_for(&self, which: Which) -> NonZeroUsize {
        if which == Which::Exact && self.begun == 0 { self.threads } else { self.usual() }
    }

    /// So many threads for what nobody waits for.
    fn usual(&self) -> NonZeroUsize {
        if self.codec.is_in_parts() { self.threads } else { self.threads.min(USUAL_THREADS) }
    }

    /// The sample itself, or if it has no picture that can be had, the last one before it that has one: as long as nothing new can be seen, the old is. That is
    /// one that is damaged, or of a kind that its decoder does not know, as some of Windows Media Video 8. Itself too if there is none.
    fn in_its_place(&self, stretch: &Stretch, number: usize) -> usize {
        let mut own = number;
        for _ in 0..LOOK {
            if stretch.left(own).is_some() {
                return own;
            }
            let before = self.beside(own, true).filter(|before| self.is_in(stretch, *before));
            let Some(before) = before else { break };
            own = before;
        }
        number
    }

    /// What can be said of wishes while [`Self::ahead`] works, after a picture that was the answer to one.
    /// What is likely looked through is read first: a wish beyond that could not be judged, and would stop
    /// the work.
    pub(crate) fn still(&mut self, shown: (Offset, Offset), stop: &AtomicBool) -> Still {
        let mut still = Still { shown, since: shown.0, open: shown.1, quick: Vec::new() };
        self.know(shown.1, stop);
        let Some(begun) = self.known_at(self.units(shown.0)) else { return still };
        // The later half of it is there as well.
        if let Some(own) = self.sample(begun) {
            still.open = still.open.max(self.times(begun, &own).1);
        }
        self.read_on(begun.saturating_add(LOOK), stop);
        let mut number = begun;
        // Back, as far as the one that would be offered instead.
        for _ in 0..LOOK / 2 {
            let Some(before) = self.beside(number, true) else { break };
            let Some(sample) = self.sample(before) else { break };
            let times = self.times(before, &sample);
            let own = self.stretches.iter().find(|own| self.is_in(own, before));
            let left = own.and_then(|own| own.left(before));
            if left == Some(1) {
                still.quick.push(times);
            }
            number = before;
            still.since = halfway(times.0, shown.0);
            if left == Some(0) || own.is_none_or(|own| own.first == before) {
                break;
            }
        }
        let Some(stretch) = self.stretches.back() else { return still };
        let mut number = begun;
        // Half, so that the one that is shown is among those that would be looked through.
        for _ in 0..LOOK / 2 {
            let Some(next) = self.beside(number, false).filter(|own| self.is_in(stretch, *own))
            else {
                break;
            };
            let Some(sample) = self.sample(next) else { break };
            let times = self.times(next, &sample);
            match stretch.left(next) {
                Some(0) => break,
                Some(1) => still.quick.push(times),
                _ => {}
            }
            (number, still.open) = (next, times.1);
        }
        still
    }

    /// Reads more of the index of a long film, until [`KNOWN`] is reached. What is wrong is said when it is wanted.
    fn know(&mut self, at: Offset, stop: &AtomicBool) {
        let far = KNOWN.saturating_mul(u64::try_from(NANOS).unwrap_or(0));
        let until = self.units(Offset::from_nanos(at.nanos().saturating_add(far)));
        while !stop.load(Ordering::Acquire) && self.known_at(until).is_none() {
            if !self.index.read_on().unwrap_or(false) {
                return;
            }
        }
    }

    /// Reads more of the index of a long film, until it is known when a sample ends. In a film that is too heavy it may be the last one that is known, as
    /// there is no time to read ahead: it would be taken for the last of all, and stand until the film ends.
    fn know_end(
        &mut self,
        number: usize,
        stop: &AtomicBool,
        busy: &dyn Fn(u32),
    ) -> Result<(), Reason> {
        while self.sample(number).is_some_and(|own| own.until.is_none())
            && !stop.load(Ordering::Acquire)
        {
            busy(u32::MAX);
            if !self.index.read_on()? {
                break;
            }
        }
        Ok(())
    }

    /// Reads the stretch in use up to a sample, or to its end.
    fn read_on(&mut self, until: usize, stop: &AtomicBool) {
        let Some(mut own) = self.stretches.pop_back() else { return };
        self.read_on_in(&mut own, until, stop);
        self.stretches.push_back(own);
    }

    fn read_on_in(&mut self, own: &mut Stretch, until: usize, stop: &AtomicBool) {
        // Where each stands alone, a few are read as one stretch, to be made at once. It gets no more of them, or all of a film would be held.
        let is_group = self.codec.is_made_beside() && own.data.len() == 1;
        for next in own.end()..=until {
            let is_here =
                self.sample(next).is_some() && (is_group || self.begin(next, next) != Ok(next));
            // What is wrong is said when it is wanted.
            if !is_here || self.go_on(own, next, stop).is_err() {
                break;
            }
        }
    }

    /// Whether the pictures that follow are likely wanted one by one: then some of them are begun with the one that is wanted.
    pub(crate) fn plays(&mut self, own: bool) {
        self.begun = if own { BEGUN } else { 0 };
    }

    /// Decodes some of what is likely wanted next, while nobody waits. `between` is called before each
    /// frame, with whether it has been enough for once. False where there is nothing more to do.
    pub(crate) fn ahead(&mut self, aim: Aim, stop: &AtomicBool, between: &dyn Fn(bool)) -> bool {
        self.at = aim.at;
        let Some(in_use) = self.stretches.back().map(|own| own.first) else { return false };
        // In a film that plays, what it will go on with. If that is not the next one, there is no time for anything else.
        let mut first = None;
        if let Some((at, since, given)) = self.clock.filter(|own| own.1.elapsed() < LIVELY) {
            let now = Offset::from_nanos(at.nanos().saturating_add(nanos(since.elapsed())));
            let next = self.known_at(self.units(given)).and_then(|own| self.beside(own, false));
            first = self.after(given, now, stop);
            if first.is_some() && first != next {
                let own = first.unwrap_or(0);
                return self.work_ahead(own..=own, in_use, stop, between).unwrap_or(false);
            }
        }
        for among in first.map(|own| own..=own).into_iter().chain(self.likely(aim)) {
            // What is wrong with one picture may not matter to the next.
            let made = self.work_ahead(among, in_use, stop, between).unwrap_or(false);
            // The one in use stays the last to go.
            let place = self.stretches.iter().position(|own| own.first == in_use);
            if let Some(own) = place.and_then(|at| self.stretches.remove(at)) {
                self.stretches.push_back(own);
            }
            if made || stop.load(Ordering::Acquire) {
                return true;
            }
        }
        false
    }

    /// Decodes some of what one picture needs among some of a stretch, the one that needs least. False if
    /// there is nothing to do, or no room.
    fn work_ahead(
        &mut self,
        among: RangeInclusive<usize>,
        in_use: usize,
        stop: &AtomicBool,
        between: &dyn Fn(bool),
    ) -> Result<bool, Option<Reason>> {
        let mut stretch = self.stretch(*among.end(), stop)?;
        let all = among.filter(|own| self.is_in(&stretch, *own));
        let all = all.map(|own| own.saturating_sub(stretch.first));
        let all = all.filter_map(|own| Some((stretch.run.needs(own)?, own)));
        let least = all.min_by_key(|(needs, _)| (needs.frames, needs.pixels));
        let (needs, own) = least.unwrap_or_default();
        let is_in_use = stretch.first == in_use;
        if needs.frames == 0 || (!is_in_use && needs.pixels > self.next_room()) {
            self.keep(stretch);
            return Ok(false);
        }
        if is_in_use {
            self.make_room(&mut stretch);
        } else {
            stretch.run.set_max_pixels(self.next_room());
        }
        stretch.run.set_threads(self.usual());
        let count = Cell::new(0_usize);
        let (worth, first) = (self.worth(), stretch.first);
        let began = Instant::now();
        let made = stretch.picture(
            own,
            stop,
            |own| worth.of(first, own),
            |_| {
                between(count.get() >= AT_A_TIME);
                count.set(count.get().saturating_add(1));
            },
        );
        if made.is_ok() {
            self.took(began.elapsed(), needs.frames);
        }
        self.keep(stretch);
        match made {
            Ok(_) | Err(None) => Ok(true),
            Err(reason) => Err(reason),
        }
    }

    /// What is likely wanted next, one of each of these, those first that matter most: the picture that is
    /// wanted now, the first ones of the stretches that a drag comes to, the next few in this stretch
    /// and the one after, one here and there in all of both, and then all the drag comes to in them.
    fn likely(&self, aim: Aim) -> Vec<RangeInclusive<usize>> {
        let pixels = self.pixels();
        let all = self.on_the_way(aim, (self.room.all / 2).div_euclid(pixels).clamp(1, AHEAD));
        let homes: Vec<_> = all.iter().filter_map(|own| self.home(*own).ok()).collect();
        let mut firsts = homes.clone();
        firsts.dedup();
        let most = (self.room.others / 2).div_euclid(pixels).min(FIRSTS);
        let is_near = |home: usize| firsts.iter().take(2).any(|own| *own == home);
        let near = all.iter().zip(&homes).filter(|(_, home)| is_near(**home)).map(|(own, _)| *own);
        let others = firsts.iter().skip(1).copied().zip(0..most).map(|(own, _)| own);
        let one = |own: usize| own..=own;
        let first = near.clone().take(1).chain(others).chain(near.clone().skip(1).take(SOON));
        let spread = self.spread(aim, (self.room.all / 4).div_euclid(pixels).min(AHEAD), is_near);
        first.map(one).chain(spread).chain(near.skip(1).map(one)).collect()
    }

    /// The samples from the wanted one on, by [`APART`] of a stretch, as long as those are near.
    fn spread(
        &self,
        aim: Aim,
        count: u64,
        is_near: impl Fn(usize) -> bool,
    ) -> Vec<RangeInclusive<usize>> {
        let mut all = Vec::new();
        let mut next = self.known_at(self.units(aim.at));
        for _ in 0..count {
            let Some(own) = next.filter(|own| self.sample(*own).is_some()) else { break };
            let Some(home) = self.home(own).ok().filter(|home| is_near(*home)) else { break };
            let into = own.saturating_sub(home);
            let start = own.saturating_sub(into.checked_rem(APART).unwrap_or(0));
            // Not into the next stretch, nor past the end.
            let is_here = |own: &usize| {
                self.sample(*own).is_some() && self.home(*own).is_ok_and(|own| own == home)
            };
            let end = (own..start.saturating_add(APART)).rev().find(is_here).unwrap_or(own);
            all.push(start..=end);
            next = if aim.is_back { start.checked_sub(1) } else { end.checked_add(1) };
        }
        all
    }

    /// The picture that is wanted, and so many that come if the drag goes on as it does: each as far on
    /// again, or at least the one beside.
    fn on_the_way(&self, aim: Aim, count: u64) -> Vec<usize> {
        let Some(mut last) = self.known_at(self.units(aim.at)) else { return Vec::new() };
        let mut all = vec![last];
        for steps in 1..=count {
            let far = aim.step.saturating_mul(steps);
            let at = aim.at.nanos();
            let at = if aim.is_back { at.saturating_sub(far) } else { at.saturating_add(far) };
            let there = self.known_at(self.units(Offset::from_nanos(at)));
            let when = |own: usize| self.sample(own).map(|own| own.shown);
            let is_on = |there: &usize| {
                if aim.is_back { when(*there) < when(last) } else { when(*there) > when(last) }
            };
            let next = there.filter(is_on).or_else(|| self.beside(last, aim.is_back));
            let Some(next) = next else { break };
            all.push(next);
            last = next;
        }
        all
    }

    /// The picture before or after another.
    fn beside(&self, number: usize, is_back: bool) -> Option<usize> {
        let own = self.sample(number)?;
        let time = if is_back { own.shown.saturating_sub(1) } else { own.until? };
        self.known_at(time).filter(|next| *next != number)
    }

    /// A picture for the film strip: the one where decoding can begin, at a time or before it. It is made with
    /// nothing else, so that it takes no room from what a drag needs. An error with no reason is that
    /// something else is wanted.
    pub(crate) fn glimpse(&self, at: Offset, stop: &AtomicBool) -> Result<Picture, Option<Reason>> {
        let time = self.within(self.units(at));
        let aside = self.index.aside(self.track, time, stop)?;
        let film = aside.as_ref().map_or(self.index.film(), |own| own.film());
        let first = if aside.is_some() {
            let own = if let Shown::Sample(own) = film.at(self.track, time) { own } else { 0 };
            film.begin(self.track, own).unwrap_or(0)
        } else {
            self.begin(self.of_its_kind(self.known_at(time).unwrap_or(0)), 0)?
        };
        // One that is only there to decode others is not to be seen.
        let is_seen = |own: &Sample| own.shown >= self.shown.0;
        film.sample(self.track, first).filter(is_seen).ok_or(Reason::Damaged)?;
        let mut bytes = Vec::new();
        self.index.load_aside(film, self.track, first, &mut bytes)?;
        let mut run = self.new_run()?;
        self.colour(film, &mut run, first, stop)?;
        run.push(&bytes);
        alone(&mut run, &bytes, stop)
    }

    /// The stretch that a sample is in, read as far as that. An error with no reason is a wish that is
    /// wanted no more.
    fn stretch(&mut self, wanted: usize, stop: &AtomicBool) -> Result<Stretch, Option<Reason>> {
        let first = self.home(wanted)?;
        // It is taken out, and put back by whoever is done with it.
        let place = self.stretches.iter().position(|own| own.first == first);
        let mut own = match place.and_then(|at| self.stretches.remove(at)) {
            Some(own) => own,
            None => Stretch { first, run: self.new_run()?, data: Vec::new(), bytes: 0 },
        };
        match self.go_on(&mut own, wanted, stop) {
            Ok(()) => Ok(own),
            Err(reason) => {
                // What was read is of use the next time.
                if reason.is_none() {
                    self.keep(own);
                }
                Err(reason)
            }
        }
    }

    /// Where the stretch begins that a sample is in, or would be.
    fn home(&self, wanted: usize) -> Result<usize, Reason> {
        let begun = self.stretches.iter().filter(|own| self.can_begin(own.first, wanted));
        let Some(nearest) = begun.max_by_key(|own| own.first) else { return self.begin(wanted, 0) };
        if nearest.has(wanted) {
            return Ok(nearest.first);
        }
        // Unless another begins between its end and the sample, it goes on.
        let end = nearest.end();
        Ok(Some(self.begin(wanted, end)?).filter(|first| *first >= end).unwrap_or(nearest.first))
    }

    /// Whether a sample can be decoded from another where decoding can begin: an earlier one, or itself. A picture that comes after
    /// that one in the file but is shown before it may be made of others before both ("open" groups): from
    /// there it would be another picture, with nothing said of it.
    fn can_begin(&self, first: usize, wanted: usize) -> bool {
        let shown = |own| self.sample(own).map(|own| own.shown);
        let is_led = shown(wanted) < shown(first);
        first <= wanted && !is_led
    }

    /// Whether a stretch has a sample, and what it is made of.
    fn is_in(&self, own: &Stretch, number: usize) -> bool {
        own.has(number) && self.can_begin(own.first, number)
    }

    /// Puts a stretch with the others, as the one that was used last.
    fn keep(&mut self, own: Stretch) {
        self.stretches.push_back(own);
        if self.stretches.len() > STRETCHES {
            self.stretches.pop_front();
        }
    }

    /// Lets each stretch have its share of frames and no more, before one that was taken out is used. Of
    /// those used longer ago, none gets more than half of what they have together, so that a long one
    /// leaves room for the first frames of others.
    fn make_room(&mut self, in_use: &mut Stretch) {
        let (next, others) = (self.next_room(), self.room.others);
        // Not by a method: that would hold on to the stretches too.
        let (film, at) = (self.index.film(), self.units(self.at));
        let worth = Worth { film, track: self.track, at };
        let mut rest = next.saturating_add(others);
        let mut held = 0_u64;
        // The one used last first.
        for own in self.stretches.iter_mut().rev() {
            own.run.let_go_by(rest.min(next.max(others / 2)), |number| worth.of(own.first, number));
            rest = rest.saturating_sub(own.run.held());
            held = held.saturating_add(own.run.held());
        }
        let most = self.room.all.saturating_sub(held);
        in_use.run.set_max_pixels(most);
        in_use.run.let_go_by(most, |number| worth.of(in_use.first, number));
    }

    /// So many frames took so long.
    fn took(&mut self, own: Duration, frames: usize) {
        let Some(one) = u32::try_from(frames).ok().and_then(|frames| own.checked_div(frames))
        else {
            return;
        };
        // An eighth of it: a few heavy ones in a row are heard, and one is not.
        self.takes = self.takes.saturating_mul(7).saturating_add(one).checked_div(8).unwrap_or(one);
    }

    fn worth(&self) -> Worth<'_> {
        Worth { film: self.index.film(), track: self.track, at: self.units(self.at) }
    }

    /// Pixels of a decoded picture, however little of it is to be seen.
    fn pixels(&self) -> u64 {
        u64::from(self.stored.0).saturating_mul(self.stored.1.into()).max(1)
    }

    /// What the stretch may have that was used last before the one in use.
    fn next_room(&self) -> u64 {
        let rest = self.room.all.saturating_sub(self.room.next).saturating_sub(self.room.others);
        if self.pixels().saturating_mul(self.codec.frames()) > rest { 0 } else { self.room.next }
    }

    fn new_run(&self) -> Result<Run, Reason> {
        let track = self.index.film().tracks().get(self.track).ok_or(Reason::Damaged)?;
        let mut own = self.codec.run(track, ROOM.all, self.usual())?;
        if let Run::Alone(own) = &mut own {
            own.share(&self.spare);
        }
        #[cfg(feature = "chip")]
        if !matches!(*self.chip.0.borrow(), Lent::None) {
            self.chip.1.set(self.chip.1.get().saturating_add(1));
            let own = own.lent(&self.chip.0, self.chip.1.get(), ROOM.all);
            if !own.is_lent() {
                // A film that it has no use for. The program with the driver ends by this.
                self.chip.0.replace(Lent::None);
            }
            return Ok(own);
        }
        Ok(own)
    }

    /// The last sample up to one where decoding can begin. One below `least` is not looked for: then
    /// it is the one before `least`, or the first of all.
    fn begin(&self, wanted: usize, least: usize) -> Result<usize, Reason> {
        if self.codec.is_asked_where_it_begins() {
            return self.begin_read(wanted, least);
        }
        if let Some(mut first) = self.index.film().begin(self.track, wanted) {
            // Only here is it known that it is seen before that one, if the film tells no times.
            while self.order.is_some() && first > 0 && !self.can_begin(first, wanted) {
                let before = self.index.film().begin(self.track, first.saturating_sub(1));
                first = before.unwrap_or(0).min(first.saturating_sub(1));
            }
            return Ok(if first < least { least.saturating_sub(1) } else { first });
        }
        // The file does not say, but the codec does.
        let mut bytes = Vec::new();
        for number in (least..=wanted).rev() {
            let sample = self.sample(number).ok_or(Reason::Damaged)?;
            let begins = if let Some(begins) = sample.begins {
                begins
            } else {
                self.load(number, &mut bytes)?;
                self.new_run()?.starts_at(&bytes)
            };
            if begins {
                return Ok(number);
            }
        }
        Ok(least.saturating_sub(1))
    }

    /// [`Self::begin`] for codecs whose files cannot be believed: the samples where decoding is said to begin are read, and tell it themselves.
    fn begin_read(&self, wanted: usize, least: usize) -> Result<usize, Reason> {
        let mut until = wanted;
        loop {
            // Where the file says nothing, it may be any.
            let own = self.index.film().begin(self.track, until).unwrap_or(until).min(until);
            if own < least {
                return Ok(least.saturating_sub(1));
            }
            let Some(before) = own.checked_sub(1) else { return Ok(own) };
            let known = self.starts.try_borrow().ok().and_then(|all| all.get(&own).copied());
            let begins = if let Some(begins) = known {
                begins
            } else {
                let mut bytes = Vec::new();
                self.load(own, &mut bytes)?;
                let begins = self.new_run()?.starts_at(&bytes);
                if let Ok(mut all) = self.starts.try_borrow_mut() {
                    all.insert(own, begins);
                }
                begins
            };
            if begins {
                return Ok(own);
            }
            until = before;
        }
    }

    /// Before a sample is given to a decoder: the palette that it goes by, where that changes along the film. Gives back how many bytes are held for it.
    fn colour(
        &self,
        film: &paranoid_film::Film,
        run: &mut Run,
        number: usize,
        stop: &AtomicBool,
    ) -> Result<usize, Option<Reason>> {
        let Run::Old(run) = run else { return Ok(0) };
        run.next_is_key(film.sample(self.track, number).and_then(|own| own.begins));
        let is_first = run.len() == 0;
        // A decoder begins with the description that the track tells of.
        let usual = film.tracks().get(self.track).map_or(0, |own| own.form);
        let form = |own| film.sample(self.track, own).map_or(usual, |own| own.form);
        let before = number.checked_sub(1).filter(|_| !is_first).map_or(usual, form);
        let is_other = form(number) != before;
        if is_other {
            let track = film.tracks().get(self.track).ok_or(Reason::Damaged)?;
            run.go_by(track, form(number))?;
        }
        // All that came before the first one, and then those that come with each.
        let all = film.repaints(self.track);
        let from = if is_first { 0 } else { all.partition_point(|own| own.before < number) };
        let until = all.partition_point(|own| own.before <= number);
        let new = all.get(from..until).unwrap_or_default();
        if let Some(palette) = run.palette().filter(|_| !new.is_empty()) {
            let mut palette = Repainted::new(&palette);
            let mut bytes = Vec::new();
            for own in new.iter().rev() {
                if stop.load(Ordering::Acquire) {
                    return Err(None);
                }
                self.index.load_repaint(*own, &mut bytes)?;
                if palette.before(&bytes) {
                    break;
                }
            }
            run.set(&palette.palette())?;
        }
        Ok(if is_other || !new.is_empty() { HELD_FOR_ONE } else { 0 })
    }

    /// Reads the samples up to one. Where there is no room for them, stretches that were not used for
    /// longest go.
    fn go_on(
        &mut self,
        stretch: &mut Stretch,
        wanted: usize,
        stop: &AtomicBool,
    ) -> Result<(), Option<Reason>> {
        for number in stretch.end()..=wanted {
            if stop.load(Ordering::Acquire) {
                return Err(None);
            }
            let mut bytes = Vec::new();
            // (A sample counts, and has nothing for a decoder that it is not for.)
            if !self.is_of_another_kind(number) {
                self.load(number, &mut bytes)?;
            }
            let palette = self.colour(self.index.film(), &mut stretch.run, number, stop)?;
            stretch.bytes = stretch.bytes.saturating_add(bytes.len()).saturating_add(palette);
            let with = |sum: usize, own: &Stretch| sum.saturating_add(own.bytes);
            while self.stretches.iter().fold(stretch.bytes, with) > HELD {
                self.stretches.pop_front().ok_or(Reason::TooMuch)?;
            }
            // What is wrong with one sample may not matter to the one that is wanted. But one that was not
            // counted would give each picture after it another's number.
            let is_read = stretch.run.push(&bytes).is_some();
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
        let Some(latest) = self.sample(wanted).map(|own| own.shown) else { return wanted };
        if stretch.left(wanted).is_some_and(|frames| frames <= 1) {
            return wanted;
        }
        let from = wanted.saturating_sub(LOOK).max(stretch.first);
        let until = wanted.saturating_add(LOOK).min(stretch.end());
        let held = (from..until).filter(|own| stretch.left(*own) == Some(0));
        let all = std::iter::once(stretch.first).chain(held);
        let timed = all.filter_map(|own| Some((self.sample(own)?.shown, own)));
        let seen = timed.filter(|(shown, _)| (self.shown.0..=latest).contains(shown));
        seen.max().map_or(wanted, |(_, own)| own)
    }

    /// While a film plays, which is at a time by now: the first of the samples shown after one that will be there when it is due, by how many
    /// frames it still needs and how long one took lately. If there is none, the one that will be least late.
    ///
    /// So a film that is too heavy leaves out what costs most. Pictures that others are made of are mostly seen: they are there already.
    fn in_time(&self, stretch: &Stretch, (shown, at): (i64, i64), wanted: usize) -> usize {
        let from = wanted.saturating_sub(STORED).max(stretch.first);
        let until = wanted.saturating_add(STORED).min(stretch.end());
        let timed = (from..until).filter_map(|own| Some((self.sample(own)?.shown, own)));
        let mut after: Vec<_> = timed.filter(|own| own.0 > shown).collect();
        after.sort_unstable();
        let past = after.iter().take_while(|own| own.0 <= at).count();
        let some = after.into_iter().take(past.saturating_add(FEW));
        let now = self.offset(at).nanos();
        let late = some.filter_map(|(due, own)| {
            let frames = u32::try_from(stretch.left(own)?).unwrap_or(u32::MAX);
            let there = now.saturating_add(nanos(self.takes.saturating_mul(frames)));
            Some((there.saturating_sub(self.offset(due).nanos()), own))
        });
        // The first of those that are as late, so mostly the first that is not late at all.
        late.min_by_key(|own| own.0).map_or(wanted, |own| own.1)
    }

    /// The sample that a film which plays goes on with.
    fn after(&mut self, shown: Offset, at: Offset, stop: &AtomicBool) -> Option<usize> {
        let own = self.known_at(self.units(shown))?;
        let next = self.beside(own, false)?;
        let (shown, at) = (self.sample(own)?.shown, self.units(at));
        let wanted = if self.sample(next)?.shown >= at { next } else { self.known_at(at)? };
        let mut stretch = self.stretch(wanted, stop).ok()?;
        self.read_on_in(&mut stretch, wanted.saturating_add(STORED), stop);
        let found = self.in_time(&stretch, (shown, at), wanted);
        self.keep(stretch);
        Some(found)
    }

    fn load(&self, number: usize, bytes: &mut Vec<u8>) -> Result<(), Reason> {
        self.index.load(self.track, number, bytes)
    }
}

/// The first moment that is no nearer to the first of two times than to the second.
fn halfway(first: Offset, second: Offset) -> Offset {
    let far = second.nanos().saturating_sub(first.nanos());
    Offset::from_nanos(first.nanos().saturating_add(far.div_ceil(2)))
}

/// The track to be shown: one that is meant to be before others, of those that can be. Files that a server chose from for each viewer still name
/// tracks for all speeds of lines, of which most have nothing: one that has pictures is before any that has none. And some trailers of `QuickTime` have stills
/// of a title in tracks of their own before the film's: one with a single picture is after those with more, once the file has told of all.
fn chosen(film: &paranoid_film::Film) -> Result<(usize, Codec, &Track), Reason> {
    let pictures = || film.tracks().iter().enumerate().filter(|(_, own)| own.kind == Kind::Picture);
    let known = || pictures().filter_map(|(at, own)| Some((at, Codec::of(own.codec)?, own)));
    let nothing = if pictures().next().is_some() { Reason::Unsupported } else { Reason::NoFilm };
    let full = || known().filter(|own| film.count(own.0) > 0);
    let is_still = |at| film.is_whole() && film.count(at) == 1;
    let moving = || full().filter(|own| !is_still(own.0));
    let meant = moving().find(|(_, _, own)| own.is_default).or_else(|| moving().next());
    let meant = meant.or_else(|| full().find(|(_, _, own)| own.is_default));
    meant.or_else(|| full().next()).or_else(|| known().next()).ok_or(nothing)
}

/// How large pictures are to be seen: with square pixels, and turned.
fn seen(size: (u32, u32), pixel: (u32, u32), turn: Turn) -> Option<Size> {
    let wide = u64::from(size.0).saturating_mul(u64::from(pixel.0));
    let wide = wide.checked_div(u64::from(pixel.1)).and_then(|own| u32::try_from(own).ok());
    // A pixel of a shape that cannot be is taken for a square.
    let wide = wide.filter(|own| (1..=capstan_talk::LONGEST_SIDE).contains(own)).unwrap_or(size.0);
    if turn.is_sideways() { Size::new(size.1, wide) } else { Size::new(wide, size.1) }
}

/// The picture of the only sample that a decoder was given. (Written once, as each call of [`Run::picture`] is compiled with all decoders anew.)
fn alone(run: &mut Run, bytes: &[u8], stop: &AtomicBool) -> Result<Picture, Option<Reason>> {
    run.picture(0, |_| bytes, stop, |_| 0, |_| ())
}

/// How large the first picture is, where the file does not say it, as Flash films may not.
fn size_of_first(
    index: &Index<'_>,
    (number, track): (usize, &Track),
    codec: Codec,
) -> Result<(u32, u32), Reason> {
    let mut first = Vec::new();
    index.load(number, 0, &mut first)?;
    let mut run = codec.run(track, ROOM.all, NonZeroUsize::MIN)?;
    run.push(&first).ok_or(Reason::Damaged)?;
    let never = AtomicBool::new(false);
    let picture =
        alone(&mut run, &first, &never).map_err(|reason| reason.unwrap_or(Reason::Damaged))?;
    let light = picture.to_paint(|own| own)?.light;
    let side = |own: usize| u32::try_from(own).map_err(|_error| Reason::TooMuch);
    Ok((side(light.width)?, side(light.height)?))
}

/// Reads so many bytes of a file, or as many as there are.
pub(crate) fn read(file: &File, at: u64, length: u64, bytes: &mut Vec<u8>) -> Result<(), Reason> {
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

pub(crate) fn why_no_index(error: paranoid_film::Error) -> Reason {
    match error {
        paranoid_film::Error::Unknown => Reason::NoFilm,
        paranoid_film::Error::Truncated | paranoid_film::Error::Invalid(_) => Reason::Damaged,
        paranoid_film::Error::TooLarge | paranoid_film::Error::OutOfMemory => Reason::TooMuch,
    }
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
mod tests {
    use std::io::Write as _;

    use capstan_talk::Buffer;

    use super::*;

    /// 60 pictures at 24000 in 1001 seconds; decoding can begin at each 20th.
    const GREYS: &str = include_str!("../films/greys.mp4.hex");

    /// The first nanosecond of a picture.
    fn begins(number: u64) -> Offset {
        Offset::from_nanos((number * 1001 * 1_000_000_000).div_ceil(24_000))
    }

    fn file(own: &str) -> (File, u64) {
        in_memory(&hex(own))
    }

    fn hex(own: &str) -> Vec<u8> {
        let digits: Vec<_> = own.chars().filter_map(|own| own.to_digit(16)).collect();
        digits.chunks(2).map(|two| u8::try_from(two[0] * 16 + two[1]).unwrap()).collect()
    }

    fn in_memory(bytes: &[u8]) -> (File, u64) {
        let own = rustix::fs::memfd_create("film", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        let mut file = File::from(own);
        file.write_all(bytes).unwrap();
        let length = u64::try_from(bytes.len()).unwrap();
        (file, length)
    }

    /// The film after a wish for one exact picture, and all work ahead for an aim.
    fn after(wanted: u64, aim: Aim, check: impl FnOnce(&mut Film<'_>)) {
        let (file, length) = file(GREYS);
        let mut playing = Film::read(&file, length, NonZeroUsize::MIN).unwrap();
        assert_eq!(seen_at(&mut playing, wanted, Which::Exact), wanted);
        let stop = AtomicBool::new(false);
        let mut turns = 0;
        while playing.ahead(aim, &stop, &|is_enough| stop.store(is_enough, Ordering::Release)) {
            stop.store(false, Ordering::Release);
            turns += 1;
            assert!(turns < 60, "it does not end");
        }
        check(&mut playing);
    }

    fn wish(wanted: u64, which: Which) -> Wish {
        let (buffer, size) = (Buffer::new(0).unwrap(), Size::new(64, 48).unwrap());
        let turn = Quarters::default();
        Wish {
            number: 1,
            at: begins(wanted),
            which,
            buffer,
            size,
            turn,
            scales: capstan_talk::Scales::default(),
            shown: None,
        }
    }

    /// Which picture comes for a wish.
    fn seen_at(film: &mut Film<'_>, wanted: u64, which: Which) -> u64 {
        let found =
            film.picture(&wish(wanted, which), &AtomicBool::new(false), &|_| ()).unwrap().unwrap();
        let (Found::Picture { from, .. } | Found::Same { from, .. }) = found;
        (0..60).find(|own| begins(*own) == from).unwrap()
    }

    /// How many frames are still to be decoded for a picture. None if its samples were not read.
    fn left(film: &Film<'_>, wanted: u64) -> Option<usize> {
        let number = film.known_at(film.units(begins(wanted)))?;
        let own = film.stretches.iter().find(|own| own.has(number))?;
        own.left(number)
    }

    /// Or a file could have any number of them held, by saying that next to nothing of each is to be seen.
    #[test]
    fn room_is_reckoned_by_what_is_decoded() {
        let (file, length) = file(include_str!("../films/quarters-cut.mp4.hex"));
        let own = Film::read(&file, length, NonZeroUsize::MIN).unwrap();
        assert_eq!((own.size(), own.pixels()), (Size::new(30, 20).unwrap(), 64 * 48));
    }

    /// The pictures are 41.7 ms apart.
    #[test]
    fn a_film_that_is_behind_goes_on_with_what_will_be_there() {
        after(5, aim(5, 0, false), |film| {
            let next = |film: &mut Film<'_>, shown: u64, now: u64, takes: u64| {
                film.takes = Duration::from_millis(takes);
                let own = Wish { shown: Some(begins(shown)), ..wish(now, Which::Soon) };
                let found = film.picture(&own, &AtomicBool::new(false), &|_| ()).unwrap().unwrap();
                let Found::Picture { from, .. } = found else { panic!("the same") };
                (0..60).find(|own| begins(*own) == from).unwrap()
            };
            // The one beside it while there is time, though the one before is still due, or one before that.
            assert_eq!(next(film, 5, 5, 1), 6);
            assert_eq!(next(film, 6, 4, 1), 7);
            // One that is due now and was made ahead is there.
            assert_eq!(left(film, 10), Some(0));
            assert_eq!(next(film, 7, 10, 10), 10);
            // Here the first is 60 ms late, the next 70 - 41.7, and the one after is there after 80, which is before its time in 83.4.
            assert_eq!(seen_at(film, 44, Which::Exact), 44);
            assert_eq!(next(film, 44, 50, 10), 52);
            // None is there in time. Two are to be decoded for 55, which is least late: 2 * 68 - 83.4 = 52.6. 53 is 68 late, and 54 3 * 68 - 41.7.
            assert_eq!([53, 54, 55].map(|own| left(film, own)), [Some(1), Some(3), Some(2)]);
            assert_eq!(next(film, 52, 53, 68), 55);
        });
    }

    fn aim(at: u64, pictures: u64, is_back: bool) -> Aim {
        Aim { at: begins(at), step: begins(pictures).nanos(), is_back }
    }

    #[test]
    fn what_a_drag_comes_to_is_there_before_it() {
        // Slowly forwards, in this stretch and the next.
        after(5, aim(5, 0, false), |film| {
            for own in 5..38 {
                assert_eq!(left(film, own), Some(0), "{own}");
            }
        });
        // Back, over where decoding begins.
        after(42, aim(42, 1, true), |film| {
            for own in 20..=42 {
                assert_eq!(left(film, own), Some(0), "{own}");
                assert_eq!(seen_at(film, own, Which::Near), own);
            }
        });
        // In long steps: where each stretch begins, though only two are gone through.
        after(2, aim(2, 21, false), |film| {
            assert_eq!([20, 40].map(|own| left(film, own)), [Some(0); 2]);
        });
    }

    /// What follows is read with a picture while the film plays, as it may be begun with it: not in a drag, and not where one goes to.
    #[test]
    fn the_next_pictures_are_read_while_it_plays() {
        after(2, aim(2, 0, false), |film| {
            // (Decoding can begin at each 20th, so nothing was read of these.)
            for (plays, wanted, which, read) in [
                (false, 40, Which::Exact, 0),
                (true, 41, Which::Exact, BEGUN),
                (false, 45, Which::Exact, 0),
                (true, 46, Which::Near, 0),
                (true, 58, Which::Exact, 1),
            ] {
                film.plays(plays);
                seen_at(film, wanted, which);
                let last = film.stretches.back().unwrap().end() - 1;
                let wanted = film.known_at(film.units(begins(wanted))).unwrap();
                assert_eq!(last, wanted + read, "{wanted}");
            }
        });
    }

    /// Where each picture stands alone, and takes a while: some that follow are made at once with it, and only while the film plays.
    #[test]
    fn jpegs_that_follow_are_made_beside_while_it_plays() {
        for film in [
            include_str!("../films/jpeg-usual.avi.hex"),
            include_str!("../films/lossless-huff-yuv.avi.hex"),
        ] {
            let (file, length) = file(film);
            for (threads, plays, made) in [(4, true, 2), (2, true, 1), (4, false, 0), (1, true, 0)]
            {
                let mut playing =
                    Film::read(&file, length, NonZeroUsize::new(threads).unwrap()).unwrap();
                playing.plays(plays);
                assert_eq!(seen_at(&mut playing, 0, Which::Exact), 0);
                let own = playing.stretches.back().unwrap();
                let is_there = |number: &usize| own.left(*number) == Some(0);
                let there = (1..own.data.len()).filter(is_there).count();
                assert_eq!(there, made, "on {threads} threads");
            }
        }
    }

    /// Only an exact picture that is waited for is made on more threads than four: a drag was behind by a fifth more on eight.
    #[test]
    fn what_is_waited_for_has_all_threads() {
        let (own, length) = file(include_str!("../films/lossless-ffv1-411.avi.hex"));
        let many = |own| NonZeroUsize::new(own).unwrap();
        let mut film = Film::read(&own, length, many(8)).unwrap();
        for (plays, which, threads) in [
            (false, Which::Exact, 8),
            (false, Which::Near, 4),
            (false, Which::Soon, 4),
            (true, Which::Exact, 4),
        ] {
            film.plays(plays);
            assert_eq!(film.threads_for(which), many(threads), "{plays} {which:?}");
        }
        let few = Film::read(&own, length, many(2)).unwrap();
        assert_eq!((few.threads_for(Which::Exact), few.usual()), (many(2), many(2)));
    }

    /// Of cameras' and editors' films each picture stands alone and has parts for many threads: all of them are made on as many as there are.
    #[test]
    fn films_of_cameras_have_all_threads() {
        let (own, length) = file(include_str!("../films/prores.mov.hex"));
        let many = NonZeroUsize::new(8).unwrap();
        let mut film = Film::read(&own, length, many).unwrap();
        for (plays, which) in [
            (false, Which::Exact),
            (false, Which::Near),
            (false, Which::Soon),
            (true, Which::Exact),
        ] {
            film.plays(plays);
            assert_eq!(film.threads_for(which), many, "{plays} {which:?}");
        }
    }

    /// Of FFV1 a sample with nothing in it shows the picture before it, and one that has none before it shows nothing.
    #[test]
    fn a_sample_with_nothing_shows_the_one_before() {
        let (own, length) = file(include_str!("../films/lossless-ffv1-411.avi.hex"));
        let read = Film::read(&own, length, NonZeroUsize::MIN).unwrap();
        let mut all = vec![Vec::new(); 5];
        read.load(0, &mut all[1]).unwrap();
        read.load(1, &mut all[4]).unwrap();
        let mut run = read.new_run().unwrap();
        for own in &all {
            run.push(own);
        }
        let mut light = |number: usize| {
            let never = AtomicBool::new(false);
            let data = |own: usize| all[own].as_slice();
            let own = run.picture(number, data, &never, |_| 0, |_| ()).ok()?;
            let own = own.to_paint(|own| own).unwrap().light;
            let capstan_paint::Samples::Narrow(own) = own.samples else { panic!("wide") };
            Some(own.to_vec())
        };
        assert_eq!(light(0), None);
        let first = light(1).unwrap();
        assert_eq!((light(2).unwrap(), light(3).unwrap()), (first.clone(), first.clone()));
        assert_ne!(light(4).unwrap(), first);
    }

    /// Where each picture is a stretch of its own, one that has to go leaves its memory to the next.
    #[test]
    fn pictures_that_stand_alone_leave_their_memory_to_others() {
        let packed = hex(include_str!("../films/cineform.mov.z.hex"));
        let (file, length) = in_memory(&paranoid_inflate::zlib(&packed, 1 << 22).data);
        let mut playing = Film::read(&file, length, NonZeroUsize::MIN).unwrap();
        let never = AtomicBool::new(false);
        assert!(playing.picture(&wish(0, Which::Exact), &never, &|_| ()).unwrap().is_some());
        assert!(!playing.spare.is_there());
        playing.stretches.clear();
        assert!(playing.spare.is_there());
    }

    /// A drag that was answered with a picture near by.
    #[test]
    fn the_picture_that_is_wanted_comes_first() {
        after(0, aim(17, 0, false), |film| assert_eq!(left(film, 17), Some(0)));
    }

    /// What the listener says of a wish is what the film would have said.
    #[test]
    fn in_a_drag_back_the_nearer_one_stays() {
        after(30, aim(30, 0, true), |film| {
            let shown = Some(begins(59));
            // All after the 40th is only read, and 40 the only one there.
            let near = |film: &mut Film<'_>, at: u64| {
                let number = film.known_at(film.units(begins(at))).unwrap();
                let mut wish = wish(at, Which::Near);
                wish.shown = shown;
                let is_quick = film
                    .stretches
                    .iter()
                    .find(|own| own.has(number))
                    .is_some_and(|own| own.left(number) == Some(1));
                let found = film.picture(&wish, &AtomicBool::new(false), &|_| ());
                (is_quick, matches!(found, Ok(Some(Found::Same { .. }))))
            };
            assert!(near(film, 59).1);
            let still = film.still((begins(59), begins(60)), &AtomicBool::new(false));
            assert_eq!(still.since, halfway(begins(40), begins(59)));
            for at in (50..59).rev() {
                let (is_quick, is_same) = near(film, at);
                assert_eq!(is_same, !is_quick, "{at}");
            }
            assert!(!near(film, 48).1);
        });
    }

    #[test]
    fn it_is_known_what_stays_on_the_screen() {
        // Nothing is decoded after the 3rd, but where frames are quickly made.
        after(3, aim(3, 0, true), |film| {
            seen_at(film, 19, Which::Near);
            let shown = (begins(3), begins(4));
            let still = film.still(shown, &AtomicBool::new(false));
            assert_eq!(still.shown, shown);
            for own in 4..20 {
                let is_quick = still.quick.contains(&(begins(own), begins(own + 1)));
                match left(film, own).unwrap() {
                    0 => return assert_eq!(still.open, begins(own)),
                    count => assert_eq!(is_quick, count == 1, "{own}"),
                }
            }
            assert_eq!(still.open, begins(20));
        });
    }

    #[test]
    fn a_long_film_is_read_only_where_it_is_wanted() {
        is_read_where_it_is_wanted(&crate::index::tests::slow());
    }

    #[test]
    fn a_long_matroska_is_read_only_where_it_is_wanted() {
        is_read_where_it_is_wanted(&crate::index::tests::slow_matroska());
    }

    /// There is no time to read ahead then, and still none is taken for the last of the film, which would be seen until that ends.
    #[test]
    fn no_picture_of_a_film_that_is_too_heavy_stays_until_its_end() {
        for bytes in [crate::index::tests::slow(), crate::index::tests::slow_matroska()] {
            let own = rustix::fs::memfd_create("film", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
            let mut file = File::from(own);
            file.write_all(&bytes).unwrap();
            let length = file.metadata().unwrap().len();
            let most = Most { short: 0, head: 1 << 20 };
            let mut playing = Film::read_most(&file, length, NonZeroUsize::MIN, most).unwrap();
            let second = |own: u64| Offset::from_nanos(own * 1_000_000_000);
            for (shown, takes) in (0..55).flat_map(|own| [(own, 0), (own, 1), (own, 5)]) {
                playing.takes = Duration::from_secs(takes);
                let mut wish = wish(0, Which::Soon);
                (wish.at, wish.shown) = (second(shown + 1), Some(second(shown)));
                let found = playing.picture(&wish, &AtomicBool::new(false), &|_| ()).unwrap();
                let Some(Found::Picture { from, until, .. }) = found else { panic!("{shown}") };
                // (Matroska has whole milliseconds, not all of them alike.)
                let long = until.nanos() - from.nanos();
                assert!(long < 1_100_000_000, "{shown}, {takes}: {long}");
            }
        }
    }

    fn is_read_where_it_is_wanted(bytes: &[u8]) {
        let own = rustix::fs::memfd_create("film", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        let mut file = File::from(own);
        file.write_all(bytes).unwrap();
        let length = file.metadata().unwrap().len();
        let read = |most| Film::read_most(&file, length, NonZeroUsize::MIN, most).unwrap();
        let mut whole = read(Most { short: u64::MAX, head: 0 });
        let mut long = read(Most { short: 0, head: 1 << 20 });
        assert!(long.index.is_long() && !whole.index.is_long());
        assert_eq!(long.length(), whole.length());
        let stop = AtomicBool::new(false);
        for second in [0, 45, 46, 47, 48, 44, 20, 3, 2, 59, 30, 0] {
            let at = Offset::from_nanos(second * 1_000_000_000 + 500_000_000);
            let wish = Wish { at, ..wish(0, Which::Exact) };
            let [own, wanted] = [&mut long, &mut whole].map(|film| {
                let found = film.picture(&wish, &stop, &|_| ()).unwrap().unwrap();
                let Found::Picture { picture, from, until, .. } = found else { panic!("the same") };
                let light = |own| match own {
                    capstan_paint::Samples::Narrow(own) => own[0],
                    capstan_paint::Samples::Wide(_) | capstan_paint::Samples::Rows(_) => 0,
                };
                (light(picture.to_paint(|own| own).unwrap().light.samples), from, until)
            });
            assert_eq!(own, wanted, "{second}");
            assert_eq!(u64::from(own.0).abs_diff(20 + 3 * second) / 2, 0, "{second}");
            assert!(long.index.film().count(long.track) < 45, "{second}");
            // And so are the stills, which leave the rest as it was.
            let count = long.index.film().count(long.track);
            assert!(long.glimpse(Offset::from_nanos(33_000_000_000), &stop).is_ok());
            assert_eq!(long.index.film().count(long.track), count);
            // What is likely wanted next is decoded before it is, there too.
            let shown = (own.1, own.2);
            long.still(shown, &stop);
            let aim = Aim { at: own.2, step: 1_000_000_000, is_back: false };
            assert!(long.ahead(aim, &stop, &|_| ()) || second == 59 || second == 0, "{second}");
        }
    }
}
