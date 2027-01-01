//! Films in which each picture stands alone: of cameras and editors `ProRes`, `DNxHD`, `CineForm`, APV, DV and Motion JPEG, and of captures `HuffYUV`. Any picture can be had at once, and in any order.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};
use std::thread;

use capstan_paint::{Colour, Fields, Place, Plane, Row, Rows, Samples};
use capstan_talk::{LONGEST_SIDE, Reason};
use paranoid_film::Track;
use paranoid_mjpeg::Colours;

use crate::codec::{BT601, Codec, Needs, WORK, Why, fields, older, parts, said};
use crate::forward::Forward;
use crate::lossless::{Manner, Stored};
use crate::studio::{self, cut, plain};

/// Which of them.
enum Decoder {
    ProRes(paranoid_prores::Decoder),
    Dnx {
        own: paranoid_dnxhd::Decoder,
        /// All numbers are used, and not only those in the middle, if the file says it. The pictures do not.
        is_full: bool,
    },
    Apv {
        own: paranoid_apv::Decoder,
        /// As the file has it, for pictures that say nothing of colours.
        is_full: bool,
    },
    CineForm {
        own: paranoid_cineform::Decoder,
        /// What it works in, which is much, and is used again.
        room: Arc<Mutex<paranoid_cineform::Room>>,
        /// As large as the film is. Pictures may have a few more lines and columns, to be a multiple of 8.
        size: (usize, usize),
        /// Whether the upper field is the earlier one. Only the file may say it.
        is_upper_first: bool,
    },
    Dv,
    Jpeg {
        own: paranoid_mjpeg::Decoder,
        /// Whether the upper field is the earlier one, if the file says it.
        is_upper_first: Option<bool>,
    },
    Huff {
        own: paranoid_lossless::huffyuv::Decoder,
        manner: Manner,
    },
}

impl Decoder {
    /// A picture, in the memory of an old one if that is of the same kind. Of a sample with two it is the first or the second.
    fn make(
        &self,
        (data, is_second): (&[u8], bool),
        stop: &AtomicBool,
        old: Option<Made>,
    ) -> Result<Made, Option<Reason>> {
        match self {
            Self::ProRes(own) => {
                let room = if let Some(Made::ProRes(own)) = old { Some(own) } else { None };
                Ok(Made::ProRes(own.picture_in(data, stop, room).map_err(Why::why)?))
            }
            Self::Dnx { own, is_full } => {
                let room = if let Some(Made::Dnx { own, .. }) = old { Some(own) } else { None };
                let own = own.picture_in(data, stop, room).map_err(Why::why)?;
                Ok(Made::Dnx { own, is_full: *is_full })
            }
            Self::Apv { own, is_full } => {
                // (It works in nothing but the memory of its picture.)
                let mut room = paranoid_apv::Room::default();
                if let Some(Made::Apv { own, .. }) = old {
                    room.take(own);
                }
                let own = own.picture_in(data, stop, &mut room).map_err(Why::why)?;
                Ok(Made::Apv { own, is_full: *is_full })
            }
            Self::CineForm { own, room, size, is_upper_first } => {
                let mut room = room.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(Made::CineForm { own, .. }) = old {
                    room.take(own);
                }
                let own = own.picture_in(data, is_second.into(), stop, &mut room);
                let own = cut(own.map_err(Why::why)?, *size);
                Ok(Made::CineForm { own, is_upper_first: *is_upper_first })
            }
            Self::Dv => {
                let own = paranoid_dv::picture(data).map_err(|error| Some(why(error)))?;
                Ok(Made::Dv(doubled(own).map_err(Some)?))
            }
            Self::Jpeg { own, is_upper_first } => {
                let room = match old {
                    Some(Made::Jpeg { info, planes, .. }) => Some(room(info, planes)),
                    _ => None,
                };
                let own = own.picture_in(data, stop, room).map_err(Why::why)?;
                of_jpeg(own, *is_upper_first).map_err(Some)
            }
            Self::Huff { own, manner } => {
                let room = if let Some(Made::Huff(own)) = old { Some(own.room()) } else { None };
                let own = own.picture_in(data, stop, room).map_err(Why::why)?;
                Ok(Made::Huff(Stored::of(own, *manner).map_err(Some)?))
            }
        }
    }
}

/// A decoded picture.
pub(crate) enum Made {
    ProRes(paranoid_prores::Picture),
    Dnx {
        own: paranoid_dnxhd::Picture,
        is_full: bool,
    },
    Apv {
        own: paranoid_apv::Picture,
        is_full: bool,
    },
    CineForm {
        own: paranoid_cineform::Picture,
        is_upper_first: bool,
    },
    /// With no fewer colours than one for two pixels side by side: see [`doubled`].
    Dv(paranoid_dv::Picture),
    Jpeg {
        info: paranoid_mjpeg::Info,
        /// With no fewer colours than one for two pixels, as there.
        planes: Vec<Lines>,
        fields: Fields,
    },
    Huff(Stored),
}

/// A plane of a JPEG, whose lines may be longer than what is seen of them.
#[derive(Debug)]
pub(crate) enum Lines {
    Stored(paranoid_mjpeg::Plane),
    /// With twice as many columns.
    Doubled {
        samples: Vec<u8>,
        width: usize,
        height: usize,
    },
}

impl Rows for Lines {
    fn row(&self, number: usize) -> Row<'_> {
        Row::Narrow(match self {
            Self::Stored(own) => own.line(number),
            Self::Doubled { samples, width, .. } => {
                samples.chunks(*width.max(&1)).nth(number).unwrap_or_default()
            }
        })
    }
}

impl Lines {
    fn plane(&self) -> Plane<'_> {
        let (width, height) = match self {
            Self::Stored(own) => (own.width(), own.height()),
            Self::Doubled { width, height, .. } => (*width, *height),
        };
        Plane { width, height, samples: Samples::Rows(self) }
    }

    /// The same with a sample for two pixels, where it has one for four side by side. Each lies in the middle of its pixels, so both that it becomes
    /// are nearer to it than to the one beside them: three parts of it to one.
    fn doubled(own: &paranoid_mjpeg::Plane) -> Result<Self, Reason> {
        let (width, height) = (own.width().saturating_mul(2), own.height());
        let mut samples = Vec::new();
        let count = width.saturating_mul(height);
        samples.try_reserve_exact(count).map_err(|_unavailable| Reason::TooMuch)?;
        let near = |own: u8, other: u8| own.midpoint(own.midpoint(other));
        for row in (0..height).map(|number| own.line(number)) {
            // The first has none before it, and the last none after.
            let before = row.first().into_iter().chain(row);
            let after = row.iter().skip(1).chain(row.last());
            let both = row.iter().zip(before).zip(after);
            samples.extend(
                both.flat_map(|((own, before), after)| [near(*own, *before), near(*own, *after)]),
            );
        }
        Ok(Self::Doubled { samples, width, height })
    }
}

/// What is known of a sample once its head was read.
pub(crate) struct Said {
    pub(crate) begins: bool,
}

/// A picture, or why there is none: with no reason, it is wanted no more.
type Tried = Result<Made, Option<Reason>>;

/// A thread that makes a picture.
type Making<'s> = thread::ScopedJoinHandle<'s, Tried>;

/// Makes a picture, in the memory of an old one, and others beside it, by a thread each. Those that went wrong are left out: one of them says why when it is
/// wanted. (By itself, so that it is not compiled anew for each caller of [`Alone::picture_told`].)
fn make_all(
    decoder: &Decoder,
    (wanted, old): ((&[u8], bool), Option<Made>),
    others: Vec<(usize, &[u8])>,
    stop: &AtomicBool,
) -> (Tried, Vec<(usize, Made)>) {
    if others.is_empty() {
        return (decoder.make(wanted, stop, old), Vec::new());
    }
    thread::scope(|scope| {
        let begin = |(number, data)| {
            let make = move || decoder.make((data, false), stop, None);
            let own = thread::Builder::new().spawn_scoped(scope, make).ok()?;
            Some((number, own))
        };
        let others: Vec<_> = others.into_iter().filter_map(begin).collect();
        let made = decoder.make(wanted, stop, old);
        let end = |(number, own): (usize, Making<'_>)| Some((number, own.join().ok()?.ok()?));
        (made, others.into_iter().filter_map(end).collect())
    })
}

/// Memory for the next picture of a film, whichever samples it is made with: that of the last one that was let go of, and what `CineForm` works in. To ask the
/// system for so much each time takes longer than to decode into it, and each sample is a stretch of its own, which would begin with nothing (Eliminate).
#[derive(Clone, Default)]
pub(crate) struct Spare {
    old: Arc<Mutex<Option<Arc<Made>>>>,
    room: Arc<Mutex<paranoid_cineform::Room>>,
}

impl Spare {
    /// Puts the memory of a picture here, and lets go of what was here before.
    fn put(&self, own: Option<Arc<Made>>) {
        if own.is_some() {
            *self.old.lock().unwrap_or_else(PoisonError::into_inner) = own;
        }
    }

    /// None as well where that picture is still being painted.
    fn take(&self) -> Option<Made> {
        let own = self.old.lock().unwrap_or_else(PoisonError::into_inner).take();
        own.and_then(Arc::into_inner)
    }

    #[cfg(test)]
    pub(crate) fn is_there(&self) -> bool {
        self.old.lock().unwrap().is_some()
    }
}

/// What the head of a sample says.
#[derive(Clone, Copy)]
struct Head {
    pixels: u64,
    /// It has a picture for the sample after it too.
    is_double: bool,
    /// It has none: its picture is the second of the one before it.
    is_second: bool,
}

impl Head {
    fn one(width: u32, height: u32) -> Self {
        let pixels = u64::from(width).saturating_mul(height.into());
        Self { pixels, is_double: false, is_second: false }
    }
}

/// Samples in a row, as [`crate::codec::Run`] has them, with those of their pictures that are kept.
pub(crate) struct Alone {
    decoder: Decoder,
    /// None if it is wrong.
    heads: Vec<Option<Head>>,
    kept: Forward<Arc<Made>>,
    spare: Spare,
    /// So many of the next ones may be made beside one, by as many threads.
    ahead: usize,
    threads: NonZeroUsize,
}

impl Alone {
    pub(crate) fn prores(max_pixels: u64, threads: NonZeroUsize) -> Self {
        let limits = paranoid_prores::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
        let own = paranoid_prores::Decoder::new(limits).on_threads(threads);
        Self::new(Decoder::ProRes(own), max_pixels)
    }

    pub(crate) fn dnx(track: &Track, max_pixels: u64, threads: NonZeroUsize) -> Self {
        let limits = paranoid_dnxhd::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
        let own = paranoid_dnxhd::Decoder::new(limits).on_threads(threads);
        let is_full = track.colour.and_then(|own| own.is_full) == Some(true);
        Self::new(Decoder::Dnx { own, is_full }, max_pixels)
    }

    pub(crate) fn apv(track: &Track, max_pixels: u64, threads: NonZeroUsize) -> Self {
        let limits = paranoid_apv::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
        let own = paranoid_apv::Decoder::new(limits).on_threads(threads);
        let is_full = track.colour.and_then(|own| own.is_full) == Some(true);
        Self::new(Decoder::Apv { own, is_full }, max_pixels)
    }

    pub(crate) fn cineform(track: &Track, max_pixels: u64, threads: NonZeroUsize) -> Self {
        let limits =
            paranoid_cineform::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
        let own = paranoid_cineform::Decoder::new(limits).on_threads(threads);
        // (A film without a size has that of its pictures.)
        let most = |own: u32| usize::try_from(own).ok().filter(|own| *own > 0);
        let [width, height] =
            [track.size.0, track.size.1].map(|own| most(own).unwrap_or(usize::MAX));
        let is_upper_first = track.fields.is_none_or(|own| own.is_upper_shown_first);
        let room = Arc::default();
        Self::new(
            Decoder::CineForm { own, room, size: (width, height), is_upper_first },
            max_pixels,
        )
    }

    /// Its pictures have one of two sizes, so there is nothing to limit.
    pub(crate) fn dv(max_pixels: u64) -> Self {
        Self::new(Decoder::Dv, max_pixels)
    }

    /// The file says which lines are of the first field, and by its size whether a sample can have two.
    pub(crate) fn jpeg(track: &Track, max_pixels: u64, threads: NonZeroUsize) -> Self {
        let limits = paranoid_mjpeg::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
        let own = paranoid_mjpeg::Decoder::new(limits).in_film(track.size.0, track.size.1);
        let own = match track.fields.map(|own| own.is_upper_stored_first) {
            Some(true) => own.with_first(paranoid_mjpeg::First::Top),
            Some(false) => own.with_first(paranoid_mjpeg::First::Bottom),
            None => own,
        };
        let is_upper_first = track.fields.map(|own| own.is_upper_shown_first);
        Self::new(Decoder::Jpeg { own, is_upper_first }, max_pixels).on_threads(threads)
    }

    /// The file says of all pictures at once what they are.
    pub(crate) fn huff(
        track: &Track,
        max_pixels: u64,
        threads: NonZeroUsize,
    ) -> Result<Self, Reason> {
        let limits =
            paranoid_lossless::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
        let format = track.setup(*b"strf").ok_or(Reason::Damaged)?;
        let own = paranoid_lossless::huffyuv::Decoder::new(limits, format)
            .map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
        let decoder = Decoder::Huff { own, manner: Manner::of(track) };
        Ok(Self::new(decoder, max_pixels).on_threads(threads))
    }

    fn new(decoder: Decoder, most: u64) -> Self {
        Self {
            decoder,
            heads: Vec::new(),
            kept: Forward::new(most),
            spare: Spare::default(),
            ahead: 0,
            threads: NonZeroUsize::MIN,
        }
    }

    fn on_threads(mut self, threads: NonZeroUsize) -> Self {
        self.threads = threads;
        self
    }

    /// Has the memory of its film's other stretches from now on, and leaves its own to them.
    pub(crate) fn share(&mut self, spare: &Spare) {
        self.spare = spare.clone();
        if let Decoder::CineForm { room, .. } = &mut self.decoder {
            *room = Arc::clone(&spare.room);
        }
    }

    /// Reads the head of the next sample. It counts as one, whatever is wrong with it.
    pub(crate) fn push(&mut self, data: &[u8]) -> Result<Said, Reason> {
        let own = self.read(data);
        self.heads.try_reserve(1).map_err(|_unavailable| Reason::TooMuch)?;
        let begins = !own.is_ok_and(|own| own.is_second);
        self.heads.push(own.ok().and_then(|own| self.known(own)));
        own.map(|_head| Said { begins })
    }

    /// The same, and of one without a picture as large as the one before it, if that has two.
    fn known(&self, own: Head) -> Option<Head> {
        if !own.is_second {
            return Some(own);
        }
        let before = self.heads.last().copied().flatten().filter(|own| own.is_double)?;
        Some(Head { pixels: before.pixels, ..own })
    }

    /// The sample that has the picture of one, and whether it is the second there.
    fn source(&self, sample: usize) -> Result<(usize, Head), Reason> {
        let head = self.heads.get(sample).copied().flatten().ok_or(Reason::Damaged)?;
        Ok((if head.is_second { sample.saturating_sub(1) } else { sample }, head))
    }

    fn read(&self, data: &[u8]) -> Result<Head, Reason> {
        match &self.decoder {
            Decoder::ProRes(own) => {
                let info =
                    own.info(data).map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                Ok(Head::one(info.width, info.height))
            }
            Decoder::Dnx { own, .. } => {
                let info =
                    own.info(data).map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                Ok(Head::one(info.width, info.height))
            }
            Decoder::Apv { own, .. } => {
                let info =
                    own.info(data).map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                Ok(Head::one(info.width, info.height))
            }
            Decoder::CineForm { own, .. } => match own.info(data) {
                Ok(info) => {
                    let is_double = info.pictures > 1;
                    Ok(Head { is_double, ..Head::one(info.width, info.height) })
                }
                Err(paranoid_cineform::Error::Second) => {
                    Ok(Head { pixels: 0, is_double: false, is_second: true })
                }
                Err(error) => Err(error.why().unwrap_or(Reason::Damaged)),
            },
            Decoder::Dv => {
                let info = paranoid_dv::info(data).map_err(why)?;
                let side = |own: usize| u32::try_from(own).unwrap_or(u32::MAX);
                Ok(Head::one(side(info.width), side(info.height)))
            }
            Decoder::Jpeg { own, .. } => {
                let info =
                    own.info(data).map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                Ok(Head::one(info.width, info.height))
            }
            Decoder::Huff { own, .. } => {
                let info = own.info();
                Ok(Head::one(info.width, info.height))
            }
        }
    }

    /// As [`crate::codec::Run::read_ahead`].
    pub(crate) fn read_ahead(&mut self, pictures: usize) {
        self.ahead = pictures.min(self.threads.get().saturating_sub(1));
    }

    /// Those of the next ones that are to be made beside one, as far as there is room for them.
    fn beside(&self, sample: usize, pixels: u64) -> Vec<usize> {
        let room = self.kept.most().saturating_sub(self.kept.held()).saturating_sub(pixels);
        let room = usize::try_from(room.div_euclid(pixels.max(1))).unwrap_or(usize::MAX);
        let next = sample.saturating_add(1)..self.len();
        let is_wanted = |own: &usize| {
            let head = self.heads.get(*own).copied().flatten();
            head.is_some_and(|own| own.pixels == pixels && !own.is_second) && !self.kept.has(*own)
        };
        next.take(self.ahead).filter(is_wanted).take(room).collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.heads.len()
    }

    pub(crate) fn needs(&self, sample: usize) -> Result<Option<Needs>, Reason> {
        let (_, Head { pixels, .. }) = self.source(sample)?;
        let is_there = self.kept.has(sample);
        Ok(Some(if is_there { Needs::default() } else { Needs { frames: 1, pixels } }))
    }

    pub(crate) fn picture_told<'d>(
        &mut self,
        sample: usize,
        data: impl Fn(usize) -> &'d [u8],
        stop: &AtomicBool,
        worth: impl Fn(usize) -> u64,
        each: impl Fn(usize),
    ) -> Result<Option<Arc<Made>>, Option<Reason>> {
        if let Some(own) = self.kept.get(sample) {
            return Ok(Some(Arc::clone(own)));
        }
        each(1);
        let (source, Head { pixels, is_second, .. }) = self.source(sample).map_err(Some)?;
        let old = self.spare.take();
        let others = self.beside(sample, pixels).into_iter().map(|own| (own, data(own))).collect();
        let (made, others) =
            make_all(&self.decoder, ((data(source), is_second), old), others, stop);
        let made = Arc::new(made?);
        for (number, own) in others {
            self.kept.keep(number, Some((Arc::new(own), pixels)), number, &worth);
        }
        self.spare.put(self.kept.keep(sample, Some((Arc::clone(&made), pixels)), sample, &worth));
        Ok(Some(made))
    }

    pub(crate) fn held(&self) -> u64 {
        self.kept.held()
    }

    pub(crate) fn let_go_by(&mut self, pixels: u64, worth: impl Fn(usize) -> u64) {
        self.spare.put(self.kept.let_go_by(pixels, worth));
    }

    pub(crate) fn set_max_pixels(&mut self, pixels: u64) {
        self.kept.set_most(pixels);
    }
}

impl Drop for Alone {
    fn drop(&mut self) {
        self.let_go_by(0, |_sample| 0);
    }
}

/// The memory of a picture that is wanted no more.
fn room(info: paranoid_mjpeg::Info, planes: Vec<Lines>) -> paranoid_mjpeg::Picture {
    let stored = |own| if let Lines::Stored(own) = own { Some(own) } else { None };
    let planes = planes.into_iter().filter_map(stored).collect();
    paranoid_mjpeg::Picture { info, planes, alpha: None, complete: true, work: 0 }
}

/// (What is transparent in it is not: there is nothing behind it.)
fn of_jpeg(own: paranoid_mjpeg::Picture, is_upper_first: Option<bool>) -> Result<Made, Reason> {
    let info = own.info;
    let (wide, high) = info.each;
    if high > 2 {
        return Err(Reason::Unsupported);
    }
    let line = |(own, is_colour): (paranoid_mjpeg::Plane, bool)| {
        if is_colour && wide == 4 { Lines::doubled(&own) } else { Ok(Lines::Stored(own)) }
    };
    let is_colour = [false, true, true];
    let planes = own.planes.into_iter().zip(is_colour).map(line).collect::<Result<_, _>>()?;
    let fields = info.first.map_or(Fields::One, |first| {
        fields(false, is_upper_first.unwrap_or(first == paranoid_mjpeg::First::Top))
    });
    Ok(Made::Jpeg { info, planes, fields })
}

fn why(error: paranoid_dv::Error) -> Reason {
    match error {
        paranoid_dv::Error::Unsupported(_) => Reason::Unsupported,
        paranoid_dv::Error::Truncated | paranoid_dv::Error::Corrupt(_) => Reason::Damaged,
        paranoid_dv::Error::OutOfMemory => Reason::TooMuch,
    }
}

/// The same with a colour for two pixels side by side, where DV has one for four (4:1:1, tapes with 30 pictures a second). Nothing else here has
/// that. Every other colour is the one that is there, and those between are halfway between both beside them, as painting would have them.
fn doubled(mut own: paranoid_dv::Picture) -> Result<paranoid_dv::Picture, Reason> {
    if own.info.sampling != paranoid_dv::Sampling::Four11 {
        return Ok(own);
    }
    let [_, blue, red] = &mut own.planes;
    for plane in [blue, red] {
        let mut samples = Vec::new();
        let count = plane.samples.len().saturating_mul(2);
        samples.try_reserve_exact(count).map_err(|_unavailable| Reason::TooMuch)?;
        for row in plane.samples.chunks(plane.width.max(1)) {
            // The last has none after it.
            let after = row.iter().skip(1).chain(row.last());
            samples
                .extend(row.iter().zip(after).flat_map(|(own, next)| [*own, own.midpoint(*next)]));
        }
        plane.samples = samples;
        plane.width = plane.width.saturating_mul(2);
    }
    own.info.sampling = paranoid_dv::Sampling::Four22;
    Ok(own)
}

/// How wide a pixel of DV is, and how high, by its first picture. The 704 in the middle of its 720 pixels are what is 4 by 3, or 16 by 9, as in
/// all video of that time (ITU-R BT.601): a film that says otherwise is believed. `DNxHD` says it itself, where its lines have as many samples as
/// the film says: some files say how wide it is shown instead.
pub(crate) fn shape(codec: Codec, sample: &[u8], width: u32) -> Option<(u32, u32)> {
    if codec == Codec::Dnx {
        let info = paranoid_dnxhd::Decoder::new(paranoid_dnxhd::Limits::default()).info(sample);
        return info.ok().filter(|own| own.width == width)?.pixel;
    }
    let info = paranoid_dv::info(sample).ok()?;
    Some(match (info.height, info.is_wide) {
        (480, false) => (10, 11),
        (480, true) => (40, 33),
        (_, false) => (12, 11),
        (_, true) => (16, 11),
    })
}

impl Made {
    /// As [`crate::codec::Picture::to_paint`].
    pub(crate) fn to_paint(
        &self,
        colour: impl Fn(Colour) -> Colour,
    ) -> Result<capstan_paint::Picture<'_>, Reason> {
        match self {
            Self::ProRes(own) => {
                let info = own.info;
                let (light, colours) = parts(&own.planes, |own| Plane {
                    width: own.width,
                    height: own.height,
                    samples: Samples::Wide(&own.samples),
                })?;
                Ok(capstan_paint::Picture {
                    light,
                    colours,
                    halved: (!info.is_full, false),
                    depth: u8::try_from(info.depth).map_err(|_too_many| Reason::Unsupported)?,
                    colour: colour(said!(info.colour)),
                    full: false,
                    place: Place::Left,
                    fields: fields(info.is_progressive, info.top_first),
                })
            }
            Self::Dnx { own, is_full } => studio::dnx(own, *is_full, colour),
            Self::Apv { own, is_full } => studio::apv(own, *is_full, colour),
            Self::CineForm { own, is_upper_first } => {
                studio::cineform(own, *is_upper_first, colour)
            }
            Self::Jpeg { info, planes, fields } => {
                let (mut light, mut colours) = parts(planes, Lines::plane)?;
                let is_plain = info.colours == Colours::Rgb;
                let said = older(&colour);
                Ok(capstan_paint::Picture {
                    colour: if is_plain { plain(&mut light, &mut colours, said) } else { said },
                    light,
                    colours,
                    halved: (info.each.0 > 1, info.each.1 > 1),
                    depth: 8,
                    full: info.is_full,
                    place: Place::Middle,
                    fields: *fields,
                })
            }
            Self::Huff(own) => own.to_paint(colour),
            Self::Dv(own) => {
                let info = own.info;
                let (light, colours) = parts(&own.planes, |own| Plane {
                    width: own.width,
                    height: own.height,
                    samples: Samples::Narrow(&own.samples),
                })?;
                let is_quarter = info.sampling == paranoid_dv::Sampling::Four20;
                Ok(capstan_paint::Picture {
                    light,
                    colours,
                    halved: (true, is_quarter),
                    depth: 8,
                    // It has one way only, whatever its file says.
                    colour: Colour { matrix: BT601, ..Colour::UNSAID },
                    full: false,
                    place: Place::Left,
                    fields: fields(info.is_progressive, info.top_first),
                })
            }
        }
    }
}
