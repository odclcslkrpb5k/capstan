//! Films in which each picture stands alone, as cameras record them: `ProRes` and DV. Any picture can be had at once, and in any order.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use capstan_paint::{Colour, Place, Plane, Samples};
use capstan_talk::{LONGEST_SIDE, Reason};

use crate::codec::{BT601, Needs, WORK, Why, fields, parts, said};
use crate::forward::Forward;

/// Which of both.
enum Decoder {
    ProRes(paranoid_prores::Decoder),
    Dv,
}

/// A decoded picture.
pub(crate) enum Made {
    ProRes(paranoid_prores::Picture),
    /// With no fewer colours than one for two pixels side by side: see [`doubled`].
    Dv(paranoid_dv::Picture),
}

/// What is known of a sample once its head was read.
pub(crate) struct Said {
    pub(crate) begins: bool,
}

/// Samples in a row, as [`crate::codec::Run`] has them, with those of their pictures that are kept.
pub(crate) struct Alone {
    decoder: Decoder,
    /// How many pixels each has. None if its head is wrong.
    pixels: Vec<Option<u64>>,
    kept: Forward<Arc<Made>>,
    /// The last that was let go of: the next is made in its memory, as to ask the system for so much each time takes milliseconds.
    old: Option<Arc<Made>>,
}

impl Alone {
    pub(crate) fn prores(max_pixels: u64, threads: NonZeroUsize) -> Self {
        let limits = paranoid_prores::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
        let own = paranoid_prores::Decoder::new(limits).on_threads(threads);
        Self::new(Decoder::ProRes(own), max_pixels)
    }

    /// Its pictures have one of two sizes, so there is nothing to limit.
    pub(crate) fn dv(max_pixels: u64) -> Self {
        Self::new(Decoder::Dv, max_pixels)
    }

    fn new(decoder: Decoder, most: u64) -> Self {
        Self { decoder, pixels: Vec::new(), kept: Forward::new(most), old: None }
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
            Decoder::Dv => {
                let info = paranoid_dv::info(data).map_err(why)?;
                let pixels = info.width.saturating_mul(info.height);
                Ok(u64::try_from(pixels).unwrap_or(u64::MAX))
            }
        }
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
        let made = Arc::new(match &self.decoder {
            Decoder::ProRes(own) => {
                // (Not where it is still being painted.)
                let room = match self.old.take().and_then(Arc::into_inner) {
                    Some(Made::ProRes(own)) => Some(own),
                    _ => None,
                };
                Made::ProRes(own.picture_in(data(sample), stop, room).map_err(Why::why)?)
            }
            Decoder::Dv => {
                let own = paranoid_dv::picture(data(sample)).map_err(|error| Some(why(error)))?;
                Made::Dv(doubled(own).map_err(Some)?)
            }
        });
        self.old = self.kept.keep(sample, Some((Arc::clone(&made), pixels)), sample, worth);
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
/// all video of that time (ITU-R BT.601): a film that says otherwise is believed.
pub(crate) fn shape(sample: &[u8]) -> Option<(u32, u32)> {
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
