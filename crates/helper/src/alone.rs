//! Films in which each picture stands alone: of cameras and editors `ProRes`, `DNxHD`, DV and Motion JPEG, and of captures `HuffYUV`. Any picture can be had at once, and in any order.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;

use capstan_paint::{Colour, Fields, Place, Plane, Row, Rows, Samples};
use capstan_talk::{LONGEST_SIDE, Reason};
use paranoid_film::Track;
use paranoid_mjpeg::Colours;

use crate::codec::{BT601, Codec, Needs, WORK, Why, fields, older, parts, said};
use crate::forward::Forward;
use crate::lossless::{Manner, Stored};

/// Which of them.
enum Decoder {
    ProRes(paranoid_prores::Decoder),
    Dnx(paranoid_dnxhd::Decoder),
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
    /// A picture, in the memory of an old one if that is of the same kind.
    fn make(
        &self,
        data: &[u8],
        stop: &AtomicBool,
        old: Option<Made>,
    ) -> Result<Made, Option<Reason>> {
        match self {
            Self::ProRes(own) => {
                let room = if let Some(Made::ProRes(own)) = old { Some(own) } else { None };
                Ok(Made::ProRes(own.picture_in(data, stop, room).map_err(Why::why)?))
            }
            Self::Dnx(own) => {
                let room = if let Some(Made::Dnx(own)) = old { Some(own) } else { None };
                Ok(Made::Dnx(own.picture_in(data, stop, room).map_err(Why::why)?))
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
    Dnx(paranoid_dnxhd::Picture),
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
    (wanted, old): (&[u8], Option<Made>),
    others: Vec<(usize, &[u8])>,
    stop: &AtomicBool,
) -> (Tried, Vec<(usize, Made)>) {
    if others.is_empty() {
        return (decoder.make(wanted, stop, old), Vec::new());
    }
    thread::scope(|scope| {
        let begin = |(number, data)| {
            let make = move || decoder.make(data, stop, None);
            let own = thread::Builder::new().spawn_scoped(scope, make).ok()?;
            Some((number, own))
        };
        let others: Vec<_> = others.into_iter().filter_map(begin).collect();
        let made = decoder.make(wanted, stop, old);
        let end = |(number, own): (usize, Making<'_>)| Some((number, own.join().ok()?.ok()?));
        (made, others.into_iter().filter_map(end).collect())
    })
}

/// Samples in a row, as [`crate::codec::Run`] has them, with those of their pictures that are kept.
pub(crate) struct Alone {
    decoder: Decoder,
    /// How many pixels each has. None if its head is wrong.
    pixels: Vec<Option<u64>>,
    kept: Forward<Arc<Made>>,
    /// The last that was let go of: the next is made in its memory, as to ask the system for so much each time takes milliseconds.
    old: Option<Arc<Made>>,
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

    pub(crate) fn dnx(max_pixels: u64, threads: NonZeroUsize) -> Self {
        let limits = paranoid_dnxhd::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
        let own = paranoid_dnxhd::Decoder::new(limits).on_threads(threads);
        Self::new(Decoder::Dnx(own), max_pixels)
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
        Self { threads, ..Self::new(Decoder::Jpeg { own, is_upper_first }, max_pixels) }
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
        Ok(Self { threads, ..Self::new(decoder, max_pixels) })
    }

    fn new(decoder: Decoder, most: u64) -> Self {
        Self {
            decoder,
            pixels: Vec::new(),
            kept: Forward::new(most),
            old: None,
            ahead: 0,
            threads: NonZeroUsize::MIN,
        }
    }

    /// Reads the head of the next sample. It counts as one, whatever is wrong with it.
    pub(crate) fn push(&mut self, data: &[u8]) -> Result<Said, Reason> {
        let own = self.read(data);
        self.pixels.try_reserve(1).map_err(|_unavailable| Reason::TooMuch)?;
        self.pixels.push(own.ok());
        own.map(|_pixels| Said { begins: true })
    }

    fn read(&self, data: &[u8]) -> Result<u64, Reason> {
        match &self.decoder {
            Decoder::ProRes(own) => {
                let info =
                    own.info(data).map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                Ok(u64::from(info.width).saturating_mul(info.height.into()))
            }
            Decoder::Dnx(own) => {
                let info =
                    own.info(data).map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                Ok(u64::from(info.width).saturating_mul(info.height.into()))
            }
            Decoder::Dv => {
                let info = paranoid_dv::info(data).map_err(why)?;
                let pixels = info.width.saturating_mul(info.height);
                Ok(u64::try_from(pixels).unwrap_or(u64::MAX))
            }
            Decoder::Jpeg { own, .. } => {
                let info =
                    own.info(data).map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                Ok(u64::from(info.width).saturating_mul(info.height.into()))
            }
            Decoder::Huff { own, .. } => {
                let info = own.info();
                Ok(u64::from(info.width).saturating_mul(info.height.into()))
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
        let is_wanted =
            |own: &usize| self.pixels.get(*own) == Some(&Some(pixels)) && !self.kept.has(*own);
        next.take(self.ahead).filter(is_wanted).take(room).collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.pixels.len()
    }

    pub(crate) fn needs(&self, sample: usize) -> Result<Option<Needs>, Reason> {
        let pixels = self.pixels.get(sample).copied().flatten().ok_or(Reason::Damaged)?;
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
        let pixels = self.read(data(sample)).map_err(Some)?;
        // (Not where it is still being painted.)
        let old = self.old.take().and_then(Arc::into_inner);
        let others = self.beside(sample, pixels).into_iter().map(|own| (own, data(own))).collect();
        let (made, others) = make_all(&self.decoder, (data(sample), old), others, stop);
        let made = Arc::new(made?);
        for (number, own) in others {
            self.kept.keep(number, Some((Arc::new(own), pixels)), number, &worth);
        }
        self.old = self.kept.keep(sample, Some((Arc::clone(&made), pixels)), sample, &worth);
        Ok(Some(made))
    }

    pub(crate) fn held(&self) -> u64 {
        self.kept.held()
    }

    pub(crate) fn let_go_by(&mut self, pixels: u64, worth: impl Fn(usize) -> u64) {
        let gone = self.kept.let_go_by(pixels, worth);
        // With less room than it has for itself, others are to have it, and nothing more will be made here soon.
        self.old = gone.or(self.old.take()).filter(|_| pixels >= self.kept.most());
    }

    pub(crate) fn set_max_pixels(&mut self, pixels: u64) {
        self.kept.set_most(pixels);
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

/// Planes that come as red, green and blue are painted from green, blue and red. What that is as a colour.
fn plain<'p>(light: &mut Plane<'p>, colours: &mut Option<[Plane<'p>; 2]>, said: Colour) -> Colour {
    if let Some([blue, red]) = colours {
        std::mem::swap(light, blue);
        std::mem::swap(blue, red);
    }
    Colour { matrix: 0, ..said }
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
            Self::Dnx(own) => {
                let info = own.info;
                let (mut light, mut colours) = parts(&own.planes, |own| Plane {
                    width: own.width,
                    height: own.height,
                    samples: Samples::Wide(&own.samples),
                })?;
                let said = colour(said!(info.colour));
                Ok(capstan_paint::Picture {
                    colour: if info.is_rgb { plain(&mut light, &mut colours, said) } else { said },
                    light,
                    colours,
                    halved: match info.chroma {
                        paranoid_dnxhd::Chroma::Quarter => (true, true),
                        paranoid_dnxhd::Chroma::Half => (true, false),
                        paranoid_dnxhd::Chroma::Full => (false, false),
                    },
                    depth: u8::try_from(info.depth).map_err(|_too_many| Reason::Unsupported)?,
                    full: false,
                    place: Place::Left,
                    // The first line is always of the earlier time.
                    fields: fields(info.is_progressive, true),
                })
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
