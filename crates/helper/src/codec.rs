//! The decoders that there are, as one: what the rest of the helper knows of a codec.

#[cfg(feature = "h264")]
use std::cell::Cell;
use std::num::NonZeroUsize;
use std::sync::atomic::AtomicBool;

use capstan_paint::{Place, Plane, Samples};
use capstan_talk::{LONGEST_SIDE, Reason};
use paranoid_film::Track;

/// The most work for one picture, in about a nanosecond each: ten minutes on one thread. A wish that
/// replaces this one ends it sooner.
const WORK: u64 = 600_000_000_000;

/// Which decoder a film needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Codec {
    Av1,
    #[cfg(feature = "h264")]
    H264,
}

impl Codec {
    /// By the name that files have for it. None for one that is not here.
    pub(crate) fn of(name: [u8; 4]) -> Option<Self> {
        match &name.map(|own| own.to_ascii_lowercase()) {
            b"av01" => Some(Self::Av1),
            #[cfg(feature = "h264")]
            b"avc1" => Some(Self::H264),
            _ => None,
        }
    }

    /// How many frames are needed at once at the most: those that one can be made of, and that one.
    pub(crate) fn frames(self) -> u64 {
        match self {
            Self::Av1 => 9,
            #[cfg(feature = "h264")]
            Self::H264 => 17,
        }
    }

    /// A decoder with what the file says apart from all samples. It holds so many pixels at the most.
    #[cfg_attr(
        not(feature = "h264"),
        expect(clippy::unnecessary_wraps, unused_variables, reason = "AV1 needs nothing more")
    )]
    pub(crate) fn run(
        self,
        track: &Track,
        max_pixels: u64,
        threads: NonZeroUsize,
    ) -> Result<Run, Reason> {
        match self {
            Self::Av1 => {
                // Its samples have all that it needs.
                let limits =
                    paranoid_av1::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
                Ok(Run::Av1(Box::new(paranoid_av1::Run::new(limits).on_threads(threads))))
            }
            #[cfg(feature = "h264")]
            Self::H264 => {
                let limits =
                    paranoid_h264::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
                let mut run = paranoid_h264::Run::new(limits).on_threads(threads);
                let setup = track.setup(*b"avcC").ok_or(Reason::Damaged)?;
                run.setup(setup).map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                Ok(Run::H264(Box::new(run)))
            }
        }
    }
}

/// Errors of all decoders, as what the player is told. None is that the picture is wanted no more.
trait Why {
    fn why(self) -> Option<Reason>;
}

impl Why for paranoid_av1::Error {
    fn why(self) -> Option<Reason> {
        match self {
            Self::Stopped => None,
            Self::Unsupported(_) => Some(Reason::Unsupported),
            Self::Truncated | Self::Corrupt(_) => Some(Reason::Damaged),
            Self::TooLarge { .. } | Self::WorkLimit | Self::OutOfMemory => Some(Reason::TooMuch),
        }
    }
}

#[cfg(feature = "h264")]
impl Why for paranoid_h264::Error {
    fn why(self) -> Option<Reason> {
        match self {
            Self::Stopped => None,
            Self::Unsupported(_) => Some(Reason::Unsupported),
            Self::Truncated | Self::Corrupt(_) => Some(Reason::Damaged),
            Self::TooLarge { .. } | Self::WorkLimit | Self::OutOfMemory => Some(Reason::TooMuch),
        }
    }
}

/// What is still to be decoded for a picture.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Needs {
    pub(crate) frames: usize,
    pub(crate) pixels: u64,
}

/// A decoder of samples in a row, the first of which needs nothing before it. Its pictures can be had in
/// any order.
pub(crate) enum Run {
    Av1(Box<paranoid_av1::Run>),
    #[cfg(feature = "h264")]
    H264(Box<paranoid_h264::Run>),
}

/// The same for each decoder.
macro_rules! each {
    ($own:expr, $run:ident => $does:expr) => {
        match $own {
            Self::Av1($run) => $does,
            #[cfg(feature = "h264")]
            Self::H264($run) => $does,
        }
    };
}

impl Run {
    /// Reads the headers of the next sample: whether decoding can begin there. None if they are wrong.
    pub(crate) fn push(&mut self, data: &[u8]) -> Option<bool> {
        each!(self, run => run.push(data).ok().map(|said| said.begins))
    }

    /// How many samples it was given.
    pub(crate) fn len(&self) -> usize {
        each!(self, run => run.len())
    }

    /// What is still to be decoded for the picture of a sample. None if it has none.
    pub(crate) fn needs(&self, sample: usize) -> Option<Needs> {
        each!(self, run => {
            let own = run.needs(sample).ok().flatten()?;
            Some(Needs { frames: own.frames, pixels: own.pixels })
        })
    }

    /// The picture of a sample. An error with no reason is that it is wanted no more. `data` gives the
    /// samples as they were pushed, and is asked once for each frame that is decoded. `worth` says how much
    /// each sample is worth keeping.
    pub(crate) fn picture<'d>(
        &mut self,
        sample: usize,
        data: impl Fn(usize) -> &'d [u8],
        stop: &AtomicBool,
        worth: impl Fn(usize) -> u64,
    ) -> Result<Picture, Option<Reason>> {
        let made = match self {
            Self::Av1(run) => run
                .picture_by(sample, data, stop, worth)
                .map(|own| own.map(Picture::Av1))
                .map_err(Why::why),
            #[cfg(feature = "h264")]
            Self::H264(run) => {
                // It asks for a sample several times, and for some before their turn. Whoever counts would
                // take that for frames, and end the work before one is made.
                let had = Cell::new(Vec::new());
                let once = |own: usize| {
                    let mut all: Vec<(usize, &'d [u8])> = had.take();
                    let before = all.iter().find(|had| had.0 == own).map(|had| had.1);
                    let bytes = before.unwrap_or_else(|| data(own));
                    if before.is_none() && all.try_reserve(1).is_ok() {
                        all.push((own, bytes));
                    }
                    had.set(all);
                    bytes
                };
                run.picture_by(sample, once, stop, worth)
                    .map(|own| own.map(Picture::H264))
                    .map_err(Why::why)
            }
        };
        made?.ok_or(Some(Reason::Damaged))
    }

    /// How many pixels are held.
    pub(crate) fn held(&self) -> u64 {
        each!(self, run => run.held())
    }

    /// Lets go of what is worth least, until no more than so many pixels are held.
    pub(crate) fn let_go_by(&mut self, pixels: u64, worth: impl Fn(usize) -> u64) {
        each!(self, run => run.let_go_by(pixels, worth));
    }

    /// How many pixels may be held from now on.
    pub(crate) fn set_max_pixels(&mut self, pixels: u64) {
        each!(self, run => run.set_max_pixels(pixels));
    }
}

/// A decoded picture.
pub(crate) enum Picture {
    Av1(paranoid_av1::Picture),
    #[cfg(feature = "h264")]
    H264(paranoid_h264::Picture),
}

impl Picture {
    /// As it is painted. `matrix` says how colours are mixed, from what the codec says of it.
    pub(crate) fn to_paint(
        &self,
        matrix: impl Fn(u8) -> u8,
    ) -> Result<capstan_paint::Picture<'_>, Reason> {
        match self {
            Self::Av1(own) => {
                let format = own.format;
                let (light, colours) = parts(&own.planes, |own| Plane {
                    width: own.width,
                    height: own.height,
                    samples: Samples::Wide(&own.samples),
                })?;
                Ok(capstan_paint::Picture {
                    light,
                    colours,
                    halved: format.halved,
                    depth: format.depth,
                    matrix: matrix(format.matrix),
                    full: format.full,
                    place: if format.place == 2 { Place::Corner } else { Place::Left },
                })
            }
            #[cfg(feature = "h264")]
            Self::H264(own) => {
                let info = own.info;
                let (light, colours) = parts(&own.planes, |own| Plane {
                    width: own.width,
                    height: own.height,
                    samples: match &own.samples {
                        paranoid_h264::Samples::Narrow(own) => Samples::Narrow(own),
                        paranoid_h264::Samples::Wide(own) => Samples::Wide(own),
                    },
                })?;
                let [depth, other] = info.depths;
                // No film is known to have either: more bits than a master has, or colours of another depth.
                if depth > MOST_BITS || (colours.is_some() && depth != other) {
                    return Err(Reason::Unsupported);
                }
                Ok(capstan_paint::Picture {
                    light,
                    colours,
                    halved: (matches!(info.chroma, 1 | 2), info.chroma == 1),
                    depth,
                    // 2 is that it does not say.
                    matrix: matrix(info.colour.map_or(2, |own| own.matrix)),
                    full: info.is_full_range,
                    // The other places that there are lie nearer to the left one, and are hardly used.
                    place: if info.chroma_place == 2 { Place::Corner } else { Place::Left },
                })
            }
        }
    }
}

/// The most bits of a sample that can be painted.
#[cfg(feature = "h264")]
const MOST_BITS: u8 = 12;

/// Light, and two colours if there are any.
type Parts<'a> = (Plane<'a>, Option<[Plane<'a>; 2]>);

fn parts<L>(layers: &[L], plane: impl Fn(&L) -> Plane<'_>) -> Result<Parts<'_>, Reason> {
    match layers {
        [light] => Ok((plane(light), None)),
        [light, blue, red] => Ok((plane(light), Some([plane(blue), plane(red)]))),
        _ => Err(Reason::Damaged),
    }
}
