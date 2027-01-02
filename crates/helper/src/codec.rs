//! The decoders that there are, as one: what the rest of the helper knows of a codec.

use std::num::NonZeroUsize;
#[cfg(feature = "chip")]
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use capstan_paint::{Colour, Fields, Place, Plane, Samples};
#[cfg(any(feature = "h264", feature = "hevc"))]
use capstan_paint::{Row, Rows};
use capstan_talk::{LONGEST_SIDE, Reason};
use paranoid_film::Track;
#[cfg(feature = "vc1")]
use paranoid_vc1::older::Version;

use crate::alone::{Alone, Made};
#[cfg(feature = "chip")]
use crate::chip::{ChipRun, Shared};
use crate::lossless::{Ffv1, Stored};
use crate::old::{Old, Split};
use crate::vp6;

/// The most work for one picture, in about a nanosecond each: ten minutes on one thread. A wish that
/// replaces this one ends it sooner.
pub(crate) const WORK: u64 = 600_000_000_000;

/// From so many pixels on that have to be decoded for one picture, the graphics processor is asked for it, though its program has yet to start and
/// its first picture is compared with ours: 31 pictures of 1920x1080, or 8 of four times as many. Chosen so that a start at the beginning never
/// pays for that, which was 20 ms at 1080p and 60 to 105 at 2160p on a desktop of four cores; with it, far starts were quicker (docs/trials.md).
#[cfg(feature = "chip")]
pub(crate) const FAR: u64 = 64_000_000;

/// Which decoder a film needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Codec {
    Av1,
    /// MPEG-1 and MPEG-2.
    Mpeg,
    /// MPEG-4, part 2: `DivX`, Xvid, and telephones of that time.
    Mpeg4,
    /// Sorenson's H.263, of the first films of Flash.
    Flash,
    /// `RealVideo` 1 and 2.
    Real,
    Theora,
    /// On2's, of later films of Flash and older ones in AVI.
    Vp6,
    Vp8,
    /// Intel's, of films of Windows from 1992 on: the third, and the fourth and fifth, whose samples tell which.
    Indeo3,
    Indeo5,
    /// `QuickTime`'s before H.264: Sorenson Video 1, and 3.
    Svq1,
    Svq3,
    Vp9,
    ProRes,
    /// `DNxHD` and `DNxHR`.
    Dnx,
    CineForm,
    Apv,
    Dv,
    /// Motion JPEG: each picture is one, or two of half as many lines.
    Jpeg,
    /// Of captures, each picture alone, and nothing of it lost.
    Huff,
    /// Of archives, and nothing lost either.
    Ffv1,
    /// Those of the first films on home computers, and Flash's of screens: see [`crate::old`].
    Old,
    #[cfg(feature = "h264")]
    H264,
    #[cfg(feature = "hevc")]
    Hevc,
    /// Windows Media Video 9 as files have had it, which says little of itself; and its later kind, also on discs.
    /// `RealVideo` 3 and 4, a codec of its own.
    #[cfg(feature = "realvideo")]
    LaterReal,
    #[cfg(feature = "vc1")]
    Wmv9,
    #[cfg(feature = "vc1")]
    Vc1,
    /// What Microsoft had before it: MS-MPEG4, whose third version is known as `DivX` 3 too, and Windows Media Video 7 and 8.
    #[cfg(feature = "vc1")]
    BeforeVc1(Version),
}

impl Codec {
    /// By the name that files have for it. None for one that is not here.
    pub(crate) fn of(name: [u8; 4]) -> Option<Self> {
        match &name.map(|own| own.to_ascii_lowercase()) {
            b"av01" => Some(Self::Av1),
            // The first is where nothing was read yet that tells which.
            b"mpgv" | b"mpg1" | b"mpg2" => Some(Self::Mpeg),
            b"mp4v" | b"s263" | b"h263" => Some(Self::Mpeg4),
            b"flv1" => Some(Self::Flash),
            b"rv10" | b"rv20" => Some(Self::Real),
            b"theo" => Some(Self::Theora),
            b"vp60" | b"vp61" | b"vp62" | b"vp6f" | b"vp6a" => Some(Self::Vp6),
            // As Matroska has them, or MP4; and as IVF does.
            b"vp08" | b"vp80" => Some(Self::Vp8),
            b"iv31" | b"iv32" => Some(Self::Indeo3),
            b"iv41" | b"iv50" => Some(Self::Indeo5),
            b"svq1" => Some(Self::Svq1),
            b"svq3" => Some(Self::Svq3),
            b"vp09" | b"vp90" => Some(Self::Vp9),
            b"apco" | b"apcs" | b"apcn" | b"apch" | b"ap4h" | b"ap4x" => Some(Self::ProRes),
            // By the program of Avid, and `DNxHR`.
            b"avdn" | b"avdh" => Some(Self::Dnx),
            b"cfhd" => Some(Self::CineForm),
            b"apv1" => Some(Self::Apv),
            // One for tapes at home, and others for those of studios. What each is, its pictures say.
            b"dvc " | b"dvcp" | b"dvpp" | b"dv5n" | b"dv5p" | b"dv50" => Some(Self::Dv),
            // As cameras for everybody had it; and with two fields, of Apple's and Avid's programs.
            b"jpeg" | b"mjpa" | b"mjpb" | b"avdj" => Some(Self::Jpeg),
            b"hfyu" | b"ffvh" => Some(Self::Huff),
            b"ffv1" => Some(Self::Ffv1),
            b"cvid" | b"cram" | b"msvc" | b"mrle" | b"rle " | b"rpza" | b"smc " | b"fsv1"
            | b"fsv2" => Some(Self::Old),
            #[cfg(feature = "h264")]
            b"avc1" | b"avc3" => Some(Self::H264),
            #[cfg(feature = "hevc")]
            b"hvc1" | b"hev1" => Some(Self::Hevc),
            #[cfg(feature = "realvideo")]
            b"rv30" | b"rv40" => Some(Self::LaterReal),
            #[cfg(feature = "vc1")]
            b"wmv3" => Some(Self::Wmv9),
            #[cfg(feature = "vc1")]
            b"wvc1" | b"vc-1" => Some(Self::Vc1),
            // These have many names, all of which their decoder knows.
            #[cfg(feature = "vc1")]
            own if Version::of(*own).is_some() => Version::of(*own).map(Self::BeforeVc1),
            _ => None,
        }
    }

    /// Whether some pictures are stored before others that are seen earlier, in films that tell no times too.
    pub(crate) fn is_out_of_order(self) -> bool {
        match self {
            // The second has pictures between others, and says when each is seen.
            Self::Mpeg4 | Self::Real | Self::Svq3 => true,
            #[cfg(feature = "h264")]
            Self::H264 => true,
            #[cfg(feature = "hevc")]
            Self::Hevc => true,
            #[cfg(feature = "realvideo")]
            Self::LaterReal => true,
            #[cfg(feature = "vc1")]
            Self::Wmv9 | Self::Vc1 => true,
            Self::Av1
            | Self::Mpeg
            | Self::Flash
            | Self::Theora
            | Self::Vp6
            | Self::Vp8
            | Self::Indeo3
            | Self::Indeo5
            | Self::Svq1
            | Self::Vp9
            | Self::ProRes
            | Self::Dnx
            | Self::CineForm
            | Self::Apv
            | Self::Dv
            | Self::Jpeg
            | Self::Huff
            | Self::Ffv1
            | Self::Old => false,
            #[cfg(feature = "vc1")]
            Self::BeforeVc1(_) => false,
        }
    }

    /// Whether each picture stands alone and takes a thread some time, so that several are best made at once. (Those of `ProRes`, `DNxHD`, `CineForm` and APV have parts for that, and
    /// DV takes little.)
    pub(crate) fn is_made_beside(self) -> bool {
        matches!(self, Self::Jpeg | Self::Huff)
    }

    /// Whether each picture stands alone and has parts that are made at once: then it gains by as many threads as there are, and a drag does too (`docs/trials.md`).
    pub(crate) fn is_in_parts(self) -> bool {
        matches!(self, Self::ProRes | Self::Dnx | Self::CineForm | Self::Apv)
    }

    /// Whether samples are asked themselves if decoding can begin there, whatever the file says. With old codecs it says so of samples that need others; and with
    /// Windows Media Video 8 of some that their decoder does not know, after which what was seen before them is nearer than nothing. And of old films of
    /// `CineForm` every other sample has nothing, as its picture came with the one before it.
    pub(crate) fn is_asked_where_it_begins(self) -> bool {
        #[cfg(feature = "vc1")]
        if matches!(self, Self::BeforeVc1(_)) {
            return true;
        }
        matches!(self, Self::Old | Self::Indeo3 | Self::Indeo5 | Self::CineForm)
    }

    /// How many frames are needed at once at the most: those that one can be made of, and that one.
    pub(crate) fn frames(self) -> u64 {
        match self {
            Self::Av1 => 9,
            Self::Mpeg
            | Self::Mpeg4
            | Self::Flash
            | Self::Real
            | Self::Theora
            | Self::Vp6
            | Self::Svq3 => 3,
            Self::Vp8 | Self::Vp9 => 4,
            Self::Ffv1 | Self::Indeo3 | Self::Indeo5 | Self::Svq1 => 2,
            // Flash's second may need the last whole one too.
            Self::Old => 3,
            Self::ProRes
            | Self::Dnx
            | Self::CineForm
            | Self::Apv
            | Self::Dv
            | Self::Jpeg
            | Self::Huff => 1,
            #[cfg(feature = "h264")]
            Self::H264 => 17,
            #[cfg(feature = "hevc")]
            Self::Hevc => 17,
            #[cfg(feature = "realvideo")]
            Self::LaterReal => 3,
            #[cfg(feature = "vc1")]
            Self::Wmv9 | Self::Vc1 => 3,
            #[cfg(feature = "vc1")]
            Self::BeforeVc1(_) => 2,
        }
    }

    /// A decoder with what the file says apart from all samples. It holds so many pixels at the most.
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
            Self::Mpeg => Ok(mpeg(track, max_pixels, threads)),
            Self::Mpeg4 => Ok(mpeg4(track, max_pixels)),
            Self::Flash => {
                let limits =
                    paranoid_mpeg4::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
                // Its pictures begin like those of telephones, and so it has to be told.
                Ok(Run::Mpeg4(Box::new(paranoid_mpeg4::Run::flash(limits))))
            }
            Self::Real => {
                let limits =
                    paranoid_mpeg4::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
                let head = track.setup(*b"priv").ok_or(Reason::Damaged)?;
                let run = paranoid_mpeg4::Run::real(limits, head)
                    .map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                Ok(Run::Mpeg4(Box::new(run)))
            }
            Self::Theora => {
                let limits =
                    paranoid_theora::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
                // Its samples have nothing of its size or its codes. (It has no use for more than one thread.)
                let head = track.setup(*b"priv").ok_or(Reason::Damaged)?;
                let run = paranoid_theora::Run::new(head, limits)
                    .map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                Ok(Run::Theora(Box::new(run)))
            }
            Self::Vp6 => {
                let limits =
                    paranoid_vp6::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
                Ok(Run::Vp6(Box::new(vp6::Film::new(limits, track.codec, track.size))))
            }
            Self::Vp8 => {
                let limits =
                    paranoid_vp8::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
                // It has no use for more than one thread.
                Ok(Run::Vp8(Box::new(paranoid_vp8::Run::new(limits))))
            }
            Self::Indeo3 => Ok(indeo3(max_pixels)),
            Self::Indeo5 => Ok(indeo5(max_pixels)),
            Self::Svq1 => {
                let limits =
                    paranoid_svq1::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
                Ok(Run::Svq1(Box::new(paranoid_svq1::Run::new(limits))))
            }
            Self::Svq3 => svq3(track, max_pixels),
            Self::Vp9 => {
                let limits =
                    paranoid_vp9::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
                Ok(Run::Vp9(Box::new(paranoid_vp9::Run::new(limits).on_threads(threads))))
            }
            Self::ProRes => Ok(Run::Alone(Box::new(Alone::prores(max_pixels, threads)))),
            Self::Dnx => Ok(Run::Alone(Box::new(Alone::dnx(track, max_pixels, threads)))),
            Self::CineForm => Ok(Run::Alone(Box::new(Alone::cineform(track, max_pixels, threads)))),
            Self::Apv => Ok(Run::Alone(Box::new(Alone::apv(track, max_pixels, threads)))),
            Self::Dv => Ok(Run::Alone(Box::new(Alone::dv(max_pixels)))),
            Self::Jpeg => Ok(Run::Alone(Box::new(Alone::jpeg(track, max_pixels, threads)))),
            Self::Huff => Ok(Run::Alone(Box::new(Alone::huff(track, max_pixels, threads)?))),
            Self::Ffv1 => Ok(Run::Ffv1(Box::new(Ffv1::new(track, max_pixels, threads)?))),
            Self::Old => Ok(Run::Old(Box::new(Old::new(track, max_pixels)?))),
            #[cfg(feature = "h264")]
            Self::H264 => {
                let limits =
                    paranoid_h264::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
                let mut run = paranoid_h264::Run::new(limits).on_threads(threads);
                match track.setup(*b"avcC") {
                    Some(own) => {
                        run.setup(own).map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                    }
                    // Its samples have all that it needs, as in MPEG's streams.
                    None if track.codec == *b"avc3" => {}
                    None => return Err(Reason::Damaged),
                }
                Ok(Run::H264(Box::new(run)))
            }
            #[cfg(feature = "hevc")]
            Self::Hevc => {
                let limits =
                    paranoid_hevc::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
                let mut run = paranoid_hevc::Run::new(limits).on_threads(threads);
                match track.setup(*b"hvcC") {
                    Some(own) => {
                        run.setup(own).map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
                    }
                    // Its samples have all that it needs, as in MPEG's streams.
                    None if track.codec == *b"hev1" => {}
                    None => return Err(Reason::Damaged),
                }
                Ok(Run::Hevc(Box::new(run)))
            }
            #[cfg(feature = "realvideo")]
            Self::LaterReal => later_real(track, max_pixels),
            #[cfg(feature = "vc1")]
            Self::Wmv9 | Self::Vc1 => windows(self, track, max_pixels),
            #[cfg(feature = "vc1")]
            Self::BeforeVc1(version) => before_vc1(version, track, max_pixels),
        }
    }
}

/// A decoder of MPEG-1 and MPEG-2. Its samples may say their headers better than what the film has apart from them, and mostly say them all again; but some
/// films have them only once.
fn mpeg(track: &Track, max_pixels: u64, threads: NonZeroUsize) -> Run {
    let limits = paranoid_mpeg2::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
    let mut run = paranoid_mpeg2::Run::new(limits).on_threads(threads);
    if let Some(own) = track.setup(*b"priv") {
        run.setup(own).unwrap_or_default();
    }
    Run::Mpeg(Box::new(run))
}

/// A decoder of MPEG-4, whose headers are as those of [`mpeg`]: in a box of MP4, or as they are. It has no use for more than one thread.
fn mpeg4(track: &Track, max_pixels: u64) -> Run {
    let limits = paranoid_mpeg4::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
    let mut run = paranoid_mpeg4::Run::new(limits);
    if let Some(own) = track.setup(*b"esds").or_else(|| track.setup(*b"priv")) {
        run.setup(own).unwrap_or_default();
    }
    Run::Mpeg4(Box::new(run))
}

fn indeo3(max_pixels: u64) -> Run {
    let limits = paranoid_indeo3::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
    Run::Indeo3(Box::new(paranoid_indeo3::Run::new(limits)))
}

fn indeo5(max_pixels: u64) -> Run {
    let limits = paranoid_indeo5::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
    Run::Indeo5(Box::new(paranoid_indeo5::Run::new(limits)))
}

/// What is not in its pictures, the file has for all of them. Some have nothing.
fn svq3(track: &Track, max_pixels: u64) -> Result<Run, Reason> {
    let limits = paranoid_svq3::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
    let head = track.setup(*b"SMI ").unwrap_or_default();
    let run = paranoid_svq3::Run::new(limits, track.size, head)
        .map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
    Ok(Run::Svq3(Box::new(run)))
}

/// Errors of all decoders, as what the player is told. None is that the picture is wanted no more.
pub(crate) trait Why {
    fn why(self) -> Option<Reason>;
}

/// The same for each decoder.
macro_rules! why {
    ($error:ty) => {
        impl Why for $error {
            fn why(self) -> Option<Reason> {
                match self {
                    Self::Stopped => None,
                    Self::Unsupported(_) => Some(Reason::Unsupported),
                    Self::Truncated | Self::Corrupt(_) => Some(Reason::Damaged),
                    Self::TooLarge { .. } | Self::WorkLimit | Self::OutOfMemory => {
                        Some(Reason::TooMuch)
                    }
                }
            }
        }
    };
}

why!(paranoid_av1::Error);
why!(paranoid_mpeg2::Error);
why!(paranoid_mpeg4::Error);
why!(paranoid_theora::Error);
why!(paranoid_vp6::Error);
why!(paranoid_vp8::Error);
why!(paranoid_indeo3::Error);
why!(paranoid_indeo5::Error);
why!(paranoid_svq1::Error);
why!(paranoid_svq3::Error);
why!(paranoid_vp9::Error);
why!(paranoid_prores::Error);
why!(paranoid_dnxhd::Error);

impl Why for paranoid_apv::Error {
    fn why(self) -> Option<Reason> {
        match self {
            Self::Stopped => None,
            Self::Unsupported(_) => Some(Reason::Unsupported),
            Self::Truncated | Self::Corrupt(_) | Self::NoPicture => Some(Reason::Damaged),
            Self::TooLarge { .. } | Self::WorkLimit | Self::OutOfMemory => Some(Reason::TooMuch),
        }
    }
}

impl Why for paranoid_cineform::Error {
    fn why(self) -> Option<Reason> {
        match self {
            Self::Stopped => None,
            Self::Unsupported(_) => Some(Reason::Unsupported),
            // (One without a picture of its own, where nobody asked for that.)
            Self::Truncated | Self::Corrupt(_) | Self::Second => Some(Reason::Damaged),
            Self::TooLarge { .. } | Self::WorkLimit | Self::OutOfMemory => Some(Reason::TooMuch),
        }
    }
}

why!(paranoid_mjpeg::Error);
why!(paranoid_oldvideo::Error);
why!(paranoid_lossless::Error);
#[cfg(feature = "h264")]
why!(paranoid_h264::Error);
#[cfg(feature = "hevc")]
why!(paranoid_hevc::Error);
#[cfg(feature = "realvideo")]
why!(paranoid_realvideo::Error);
#[cfg(feature = "vc1")]
why!(paranoid_vc1::Error);

/// A decoder of `RealVideo` 3 or 4. It has no use for more than one thread.
#[cfg(feature = "realvideo")]
fn later_real(track: &Track, max_pixels: u64) -> Result<Run, Reason> {
    let limits = paranoid_realvideo::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
    let head = track.setup(*b"priv").ok_or(Reason::Damaged)?;
    let run = paranoid_realvideo::Run::new(limits, head)
        .map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
    Ok(Run::Real(Box::new(run)))
}

/// A decoder of what Windows has. It has no use for more than one thread.
#[cfg(feature = "vc1")]
fn windows(codec: Codec, track: &Track, max_pixels: u64) -> Result<Run, Reason> {
    let limits = paranoid_vc1::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
    let mut run = paranoid_vc1::Run::new(limits);
    let setup = track.setup(*b"priv").or_else(|| track.setup(*b"dvc1"));
    match (setup, codec) {
        (Some(own), Codec::Wmv9) => run
            .setup_simple(own, track.size)
            .map_err(|error| error.why().unwrap_or(Reason::Damaged))?,
        // Its samples may say it better, and mostly say it all again.
        (Some(own), _) => run.setup(own).unwrap_or_default(),
        (None, Codec::Wmv9) => return Err(Reason::Damaged),
        (None, _) => {}
    }
    Ok(Run::Vc1(Box::new(run)))
}

/// A decoder of what Windows had before. Its pictures do not say how large they are, and it has no use for more than one thread.
#[cfg(feature = "vc1")]
fn before_vc1(version: Version, track: &Track, max_pixels: u64) -> Result<Run, Reason> {
    let limits = paranoid_vc1::Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
    // Only the last version needs it, and says so itself.
    let setup = track.setup(*b"priv").unwrap_or_default();
    let run = paranoid_vc1::older::Run::new(version, track.size, setup, limits)
        .map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
    Ok(Run::BeforeVc1(Box::new(run)))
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
    Mpeg(Box<paranoid_mpeg2::Run>),
    Mpeg4(Box<paranoid_mpeg4::Run>),
    Theora(Box<paranoid_theora::Run>),
    Vp6(Box<vp6::Film>),
    Vp8(Box<paranoid_vp8::Run>),
    Indeo3(Box<paranoid_indeo3::Run>),
    Indeo5(Box<paranoid_indeo5::Run>),
    Svq1(Box<paranoid_svq1::Run>),
    Svq3(Box<paranoid_svq3::Run>),
    Vp9(Box<paranoid_vp9::Run>),
    /// Those whose pictures each stand alone.
    Alone(Box<Alone>),
    Ffv1(Box<Ffv1>),
    Old(Box<Old>),
    #[cfg(feature = "h264")]
    H264(Box<paranoid_h264::Run>),
    #[cfg(feature = "chip")]
    Chip(Box<ChipRun<paranoid_h264::Run>>),
    #[cfg(all(feature = "chip", feature = "hevc"))]
    ChipHevc(Box<ChipRun<paranoid_hevc::Run>>),
    #[cfg(feature = "hevc")]
    Hevc(Box<paranoid_hevc::Run>),
    #[cfg(feature = "realvideo")]
    Real(Box<paranoid_realvideo::Run>),
    #[cfg(feature = "vc1")]
    Vc1(Box<paranoid_vc1::Run>),
    #[cfg(feature = "vc1")]
    BeforeVc1(Box<paranoid_vc1::older::Run>),
}

/// The same for each decoder.
macro_rules! each {
    ($own:expr, $run:ident => $does:expr) => {
        match $own {
            Self::Av1($run) => $does,
            Self::Mpeg($run) => $does,
            Self::Mpeg4($run) => $does,
            Self::Theora($run) => $does,
            Self::Vp6($run) => $does,
            Self::Vp8($run) => $does,
            Self::Indeo3($run) => $does,
            Self::Indeo5($run) => $does,
            Self::Svq1($run) => $does,
            Self::Svq3($run) => $does,
            Self::Vp9($run) => $does,
            Self::Alone($run) => $does,
            Self::Ffv1($run) => $does,
            Self::Old($run) => $does,
            #[cfg(feature = "h264")]
            Self::H264($run) => $does,
            #[cfg(feature = "chip")]
            Self::Chip($run) => $does,
            #[cfg(all(feature = "chip", feature = "hevc"))]
            Self::ChipHevc($run) => $does,
            #[cfg(feature = "hevc")]
            Self::Hevc($run) => $does,
            #[cfg(feature = "realvideo")]
            Self::Real($run) => $does,
            #[cfg(feature = "vc1")]
            Self::Vc1($run) => $does,
            #[cfg(feature = "vc1")]
            Self::BeforeVc1($run) => $does,
        }
    };
}

impl Run {
    /// The same, but with what the graphics processor can make of it. `number` is another for each.
    #[cfg(feature = "chip")]
    pub(crate) fn lent(self, chip: &Shared, number: u64, max_pixels: u64) -> Self {
        match self {
            Self::H264(run) => {
                Self::Chip(Box::new(ChipRun::new(run, Rc::clone(chip), number, max_pixels)))
            }
            #[cfg(feature = "hevc")]
            Self::Hevc(run) => {
                Self::ChipHevc(Box::new(ChipRun::new(run, Rc::clone(chip), number, max_pixels)))
            }
            other => other,
        }
    }

    #[cfg(feature = "chip")]
    pub(crate) const fn is_lent(&self) -> bool {
        #[cfg(feature = "hevc")]
        if matches!(self, Self::ChipHevc(_)) {
            return true;
        }
        matches!(self, Self::Chip(_))
    }

    /// From the next picture on, those that gain from it decode on so many threads. (AV1 and VP9 could, and stay as they were made: with AV1 exact
    /// seeks took longer on eight than on four, `docs/trials.md`, and VP9 was not tried.)
    #[cfg_attr(
        not(any(feature = "h264", feature = "hevc")),
        expect(unused_variables, reason = "both that gain from it are build options")
    )]
    pub(crate) fn set_threads(&mut self, threads: NonZeroUsize) {
        match self {
            #[cfg(feature = "h264")]
            Self::H264(run) => run.set_threads(threads),
            #[cfg(feature = "hevc")]
            Self::Hevc(run) => run.set_threads(threads),
            _ => {}
        }
    }

    /// So many pictures after the one that is asked for may be begun with it, by threads that have nothing else to do.
    pub(crate) fn read_ahead(&mut self, pictures: usize) {
        match self {
            Self::Av1(run) => run.read_ahead(pictures),
            #[cfg(feature = "h264")]
            Self::H264(run) => run.read_ahead(pictures),
            #[cfg(feature = "hevc")]
            Self::Hevc(run) => run.read_ahead(pictures),
            Self::Vp9(run) => run.read_ahead(pictures),
            // These do not have it. Each is named, so that one that gets it is not forgotten.
            Self::Mpeg(_)
            | Self::Mpeg4(_)
            | Self::Theora(_)
            | Self::Vp6(_)
            | Self::Vp8(_)
            | Self::Indeo3(_)
            | Self::Indeo5(_)
            | Self::Svq1(_)
            | Self::Svq3(_)
            | Self::Ffv1(_)
            | Self::Old(_) => {}
            Self::Alone(run) => run.read_ahead(pictures),
            #[cfg(feature = "chip")]
            Self::Chip(_) => {}
            #[cfg(all(feature = "chip", feature = "hevc"))]
            Self::ChipHevc(_) => {}
            #[cfg(feature = "realvideo")]
            Self::Real(_) => {}
            #[cfg(feature = "vc1")]
            Self::Vc1(_) | Self::BeforeVc1(_) => {}
        }
    }

    /// Reads the headers of the next sample: whether decoding can begin there. None if they are wrong.
    pub(crate) fn push(&mut self, data: &[u8]) -> Option<bool> {
        each!(self, run => run.push(data).ok().map(|said| said.begins))
    }

    /// Whether decoding can begin at a sample, by one that was given nothing yet.
    pub(crate) fn starts_at(mut self, data: &[u8]) -> bool {
        if let Self::Old(run) = &mut self {
            // It takes whatever comes first for a start. So another is there first, which draws nothing.
            run.push(&[]).ok();
        }
        self.push(data) == Some(true)
    }

    /// As which of all samples one is seen, where the film has no times: `place` of its decoder. The others are taken as they are stored.
    pub(crate) fn place(&self, sample: usize) -> Option<usize> {
        match self {
            Self::Mpeg4(run) => run.place(sample),
            Self::Svq3(run) => run.place(sample),
            Self::Av1(_)
            | Self::Mpeg(_)
            | Self::Theora(_)
            | Self::Vp6(_)
            | Self::Vp8(_)
            | Self::Indeo3(_)
            | Self::Indeo5(_)
            | Self::Svq1(_)
            | Self::Vp9(_)
            | Self::Alone(_)
            | Self::Ffv1(_)
            | Self::Old(_) => Some(sample),
            #[cfg(feature = "h264")]
            Self::H264(run) => run.place(sample),
            #[cfg(feature = "chip")]
            Self::Chip(_) => Some(sample),
            #[cfg(all(feature = "chip", feature = "hevc"))]
            Self::ChipHevc(_) => Some(sample),
            #[cfg(feature = "hevc")]
            Self::Hevc(run) => run.place(sample),
            #[cfg(feature = "realvideo")]
            Self::Real(run) => run.place(sample),
            #[cfg(feature = "vc1")]
            Self::Vc1(run) => run.place(sample),
            #[cfg(feature = "vc1")]
            Self::BeforeVc1(_) => Some(sample),
        }
    }

    /// Says that no more samples come: then all places are known.
    pub(crate) fn end(&mut self) {
        match self {
            #[cfg(feature = "h264")]
            Self::H264(run) => run.end(),
            #[cfg(feature = "hevc")]
            Self::Hevc(run) => run.end(),
            _ => {}
        }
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
    /// samples as they were pushed, `worth` says how much each is worth keeping, and `each` is called before
    /// each frame, with how many are left.
    pub(crate) fn picture<'d>(
        &mut self,
        sample: usize,
        data: impl Fn(usize) -> &'d [u8],
        stop: &AtomicBool,
        worth: impl Fn(usize) -> u64,
        each: impl Fn(usize),
    ) -> Result<Picture, Option<Reason>> {
        let made = match self {
            Self::Av1(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Av1))
                .map_err(Why::why),
            Self::Mpeg(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Mpeg))
                .map_err(Why::why),
            Self::Mpeg4(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Mpeg4))
                .map_err(Why::why),
            Self::Theora(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Theora))
                .map_err(Why::why),
            Self::Vp6(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Vp6))
                .map_err(Why::why),
            Self::Vp8(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Vp8))
                .map_err(Why::why),
            Self::Indeo3(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Indeo3))
                .map_err(Why::why),
            Self::Indeo5(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Indeo5))
                .map_err(Why::why),
            Self::Svq1(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Svq1))
                .map_err(Why::why),
            Self::Svq3(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Svq3))
                .map_err(Why::why),
            Self::Vp9(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Vp9))
                .map_err(Why::why),
            Self::Alone(run) => {
                run.picture_told(sample, data, stop, worth, each).map(|own| own.map(Picture::Alone))
            }
            Self::Ffv1(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Lossless)),
            Self::Old(run) => {
                run.picture_told(sample, data, stop, worth, each).map(|own| own.map(Picture::Old))
            }
            #[cfg(feature = "h264")]
            Self::H264(run) => run
                .still(sample, data, stop, worth, each)
                .map(|own| own.map(|own| Picture::H264(Box::new(StillPlane::all(&own)))))
                .map_err(Why::why),
            #[cfg(feature = "chip")]
            Self::Chip(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Shared))
                .map_err(Why::why),
            #[cfg(all(feature = "chip", feature = "hevc"))]
            Self::ChipHevc(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::SharedHevc))
                .map_err(Why::why),
            #[cfg(feature = "hevc")]
            Self::Hevc(run) => run
                .still(sample, data, stop, worth, each)
                .map(|own| own.map(|own| Picture::Hevc(Box::new(StillPlane::all(&own)))))
                .map_err(Why::why),
            #[cfg(feature = "realvideo")]
            Self::Real(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Real))
                .map_err(Why::why),
            #[cfg(feature = "vc1")]
            Self::Vc1(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Vc1))
                .map_err(Why::why),
            #[cfg(feature = "vc1")]
            Self::BeforeVc1(run) => run
                .picture_told(sample, data, stop, worth, each)
                .map(|own| own.map(Picture::Vc1))
                .map_err(Why::why),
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

/// What a codec says of colours, each with a type of its own.
macro_rules! said {
    ($own:expr) => {
        Colour { transfer: $own.transfer, matrix: $own.matrix, brightest: 0 }
    };
}
pub(crate) use said;

/// Which lines of a picture come first, if they are not all of one time.
pub(crate) const fn fields(is_progressive: bool, top_first: bool) -> Fields {
    match (is_progressive, top_first) {
        (true, _) => Fields::One,
        (false, true) => Fields::UpperFirst,
        (false, false) => Fields::LowerFirst,
    }
}

/// A decoded picture.
pub(crate) enum Picture {
    Av1(paranoid_av1::Picture),
    Mpeg(paranoid_mpeg2::Picture),
    Mpeg4(paranoid_mpeg4::Picture),
    Theora(paranoid_theora::Picture),
    Vp6(paranoid_vp6::Picture),
    Vp8(paranoid_vp8::Picture),
    Indeo3(paranoid_indeo3::Picture),
    Indeo5(paranoid_indeo5::Picture),
    Svq1(paranoid_svq1::Picture),
    Svq3(paranoid_svq3::Picture),
    Vp9(paranoid_vp9::Picture),
    Alone(Arc<Made>),
    Lossless(Stored),
    Old(Split),
    #[cfg(feature = "h264")]
    /// Where it was decoded, so that nothing is copied. The run cannot use its memory again until it is let go of.
    H264(Box<[StillPlane<paranoid_h264::Still>; 3]>),
    /// One that is kept too.
    #[cfg(feature = "chip")]
    Shared(Arc<paranoid_h264::Picture>),
    #[cfg(all(feature = "chip", feature = "hevc"))]
    SharedHevc(Arc<paranoid_hevc::Picture>),
    #[cfg(feature = "hevc")]
    /// As that one.
    Hevc(Box<[StillPlane<paranoid_hevc::Still>; 3]>),
    #[cfg(feature = "realvideo")]
    Real(paranoid_realvideo::Picture),
    #[cfg(feature = "vc1")]
    Vc1(paranoid_vc1::Picture),
}

impl Picture {
    /// Whether half of its rows were taken later than the others.
    pub(crate) fn is_of_two_times(&self) -> bool {
        self.to_paint(|own| own).is_ok_and(|own| own.fields != Fields::One)
    }

    /// As it is painted. `colour` says what its numbers mean, from what the codec says of it.
    pub(crate) fn to_paint(
        &self,
        colour: impl Fn(Colour) -> Colour,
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
                    colour: colour(said!(format)),
                    full: format.full,
                    place: if format.place == 2 { Place::Corner } else { Place::Left },
                    // Its decoder says nothing of fields.
                    fields: Fields::One,
                })
            }
            Self::Mpeg4(own) => {
                let info = own.info;
                let (light, colours) = parts(&own.planes, |own| Plane {
                    width: own.width,
                    height: own.height,
                    samples: Samples::Narrow(&own.samples),
                })?;
                Ok(capstan_paint::Picture {
                    light,
                    colours,
                    halved: (true, true),
                    depth: 8,
                    // 2 is that it does not say.
                    colour: colour(info.colour.map_or(Colour::UNSAID, |own| said!(own))),
                    full: info.colour.is_some_and(|own| own.is_full),
                    place: Place::Left,
                    fields: fields(own.motion.is_progressive, own.motion.top_first),
                })
            }
            Self::Mpeg(own) => {
                let info = own.info;
                let (light, colours) = parts(&own.planes, |own| Plane {
                    width: own.width,
                    height: own.height,
                    samples: Samples::Narrow(&own.samples),
                })?;
                Ok(capstan_paint::Picture {
                    light,
                    colours,
                    halved: match info.chroma {
                        paranoid_mpeg2::Chroma::Quarter => (true, true),
                        paranoid_mpeg2::Chroma::Half => (true, false),
                        paranoid_mpeg2::Chroma::Full => (false, false),
                    },
                    depth: 8,
                    // 2 is that it does not say.
                    colour: colour(info.colour.map_or(Colour::UNSAID, |own| said!(own))),
                    full: false,
                    place: if info.is_mpeg2 { Place::Left } else { Place::Middle },
                    fields: fields(own.motion.is_progressive, own.motion.top_first),
                })
            }
            Self::Theora(own) => of_theora(own, colour),
            Self::Vp6(own) => of_vp6(own, colour),
            Self::Vp8(own) => of_vp8(own, colour),
            Self::Indeo3(own) => {
                let planes = parts(&own.planes, |own| plane((own.width, own.height), &own.samples));
                Ok(of_indeo(planes?, older(&colour)))
            }
            Self::Indeo5(own) => {
                let planes = parts(&own.planes, |own| plane((own.width, own.height), &own.samples));
                Ok(of_indeo(planes?, older(&colour)))
            }
            Self::Svq1(own) => {
                let planes = parts(&own.planes, |own| plane((own.width, own.height), &own.samples));
                Ok(of_sorenson(planes?, Place::Fours, older(&colour)))
            }
            Self::Svq3(own) => {
                let planes = parts(&own.planes, |own| plane((own.width, own.height), &own.samples));
                Ok(of_sorenson(planes?, Place::Middle, older(&colour)))
            }
            Self::Vp9(own) => of_vp9(own, colour),
            Self::Alone(own) => own.to_paint(colour),
            Self::Lossless(own) => own.to_paint(colour),
            Self::Old(own) => Ok(own.to_paint(colour)),
            #[cfg(feature = "h264")]
            Self::H264(own) => of_still_h264(own, colour),
            #[cfg(feature = "chip")]
            Self::Shared(own) => of_h264(own, colour),
            #[cfg(all(feature = "chip", feature = "hevc"))]
            Self::SharedHevc(own) => of_hevc(own, colour),
            #[cfg(feature = "hevc")]
            Self::Hevc(own) => of_still_hevc(own, colour),
            #[cfg(feature = "vc1")]
            Self::Vc1(own) => of_vc1(own, colour),
            #[cfg(feature = "realvideo")]
            Self::Real(own) => of_real(own, colour),
        }
    }
}

/// [`Picture::to_paint`] for a picture of `RealVideo` 3 or 4. It says nothing of colours, and knows no fields.
#[cfg(feature = "realvideo")]
fn of_real(
    own: &paranoid_realvideo::Picture,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let (light, colours) = parts(&own.planes, |own| Plane {
        width: own.width,
        height: own.height,
        samples: Samples::Narrow(&own.samples),
    })?;
    Ok(capstan_paint::Picture {
        light,
        colours,
        halved: (true, true),
        depth: 8,
        colour: colour(Colour::UNSAID),
        full: false,
        place: Place::Left,
        fields: Fields::One,
    })
}

/// [`Picture::to_paint`] for a picture of VC-1. Some are stored smaller than others of their film, and stretched as they are painted.
#[cfg(feature = "vc1")]
fn of_vc1(
    own: &paranoid_vc1::Picture,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let info = own.info;
    let (light, colours) = parts(&own.planes, |own| Plane {
        width: own.width,
        height: own.height,
        samples: Samples::Narrow(&own.samples),
    })?;
    Ok(capstan_paint::Picture {
        light,
        colours,
        halved: (true, true),
        depth: 8,
        // 2 is that it does not say.
        colour: colour(info.colour.map_or(Colour::UNSAID, |own| said!(own))),
        full: info.colour.is_some_and(|own| own.is_full),
        place: Place::Left,
        fields: fields(own.motion.is_progressive, own.motion.top_first),
    })
}

/// [`Picture::to_paint`] for a picture of H.264 that was made with the driver.
#[cfg(feature = "chip")]
fn of_h264(
    own: &paranoid_h264::Picture,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let all = parts(&own.planes, |own| Plane {
        width: own.width,
        height: own.height,
        samples: match &own.samples {
            paranoid_h264::Samples::Narrow(own) => Samples::Narrow(own),
            paranoid_h264::Samples::Wide(own) => Samples::Wide(own),
        },
    })?;
    of_h264_parts(own.info, own.fields, all, colour)
}

/// The same for one that lies where it was decoded.
#[cfg(feature = "h264")]
fn of_still_h264(
    own: &[StillPlane<paranoid_h264::Still>; 3],
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let (still, all) = StillPlane::parts(own)?;
    of_h264_parts(still.info, still.fields, all, colour)
}

#[cfg(feature = "h264")]
fn of_h264_parts(
    info: paranoid_h264::Info,
    fields: Option<paranoid_h264::Lines>,
    (light, colours): Parts<'_>,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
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
        colour: colour(info.colour.map_or(Colour::UNSAID, |own| said!(own))),
        full: info.is_full_range,
        // The other places that there are lie nearer to the left one, and are hardly used.
        place: if info.chroma_place == 2 { Place::Corner } else { Place::Left },
        // It says which lines are the earlier ones.
        fields: match fields {
            None | Some(paranoid_h264::Lines::All) => Fields::One,
            Some(paranoid_h264::Lines::Upper) => Fields::UpperFirst,
            Some(paranoid_h264::Lines::Lower) => Fields::LowerFirst,
        },
    })
}

/// Of codecs that have their colours mixed in one way only, the one of BT.601. A file that says otherwise was made so by its writer.
pub(crate) fn older(colour: &impl Fn(Colour) -> Colour) -> Colour {
    match colour(Colour::UNSAID) {
        own if own.matrix == Colour::UNSAID.matrix => Colour { matrix: BT601, ..own },
        own => own,
    }
}

/// [`Picture::to_paint`] for a picture of Theora.
fn of_theora(
    own: &paranoid_theora::Picture,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let (light, colours) = parts(&own.planes, |own| Plane {
        width: own.width,
        height: own.height,
        samples: Samples::Narrow(&own.samples),
    })?;
    // The decoder tells it by their size alone.
    let halved = colours
        .as_ref()
        .map_or((true, true), |[own, _]| (own.width < light.width, own.height < light.height));
    Ok(capstan_paint::Picture {
        light,
        colours,
        halved,
        depth: 8,
        // One way only (4.3 of its specification).
        colour: older(&colour),
        full: false,
        // Amid their pixels (4.4), as those of MPEG-1.
        place: Place::Middle,
        fields: Fields::One,
    })
}

/// [`Picture::to_paint`] for a picture of VP6.
fn of_vp6(
    own: &paranoid_vp6::Picture,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let (light, colours) = parts(&own.planes, |own| Plane {
        width: own.width,
        height: own.height,
        samples: Samples::Narrow(&own.samples),
    })?;
    Ok(capstan_paint::Picture {
        light,
        colours,
        halved: (true, true),
        depth: 8,
        // One way only, as its decoder says.
        colour: older(&colour),
        full: false,
        // As those of VP8, which is made after it.
        place: Place::Middle,
        // (It may have two fields in a picture, but not say which comes first.)
        fields: Fields::One,
    })
}

/// [`Picture::to_paint`] for a picture of VP8.
fn of_vp8(
    own: &paranoid_vp8::Picture,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let (light, colours) = parts(&own.planes, |own| Plane {
        width: own.width,
        height: own.height,
        samples: Samples::Narrow(&own.samples),
    })?;
    Ok(capstan_paint::Picture {
        light,
        colours,
        halved: (true, true),
        depth: 8,
        // One way only (RFC 6386, 9.2).
        colour: older(&colour),
        full: false,
        // Its colours lie amid their four pixels, as those of MPEG-1 do.
        place: Place::Middle,
        fields: Fields::One,
    })
}

const fn plane((width, height): (usize, usize), samples: &[u8]) -> Plane<'_> {
    Plane { width, height, samples: Samples::Narrow(samples) }
}

/// [`Picture::to_paint`] for a picture of Indeo 3, 4 or 5. Nothing is told of its colours. Black is 16 in its films, and white 235:
/// that was measured. Where the colours lie is a guess.
const fn of_indeo(planes: Parts<'_>, colour: Colour) -> capstan_paint::Picture<'_> {
    capstan_paint::Picture { full: false, ..of_sorenson(planes, Place::Fours, colour) }
}

/// [`Picture::to_paint`] for a picture of Sorenson Video. It says nothing of colours. Films use all numbers,
/// as a JPEG does; that was measured, and nothing says it of the first. Where the colours lie is a guess.
const fn of_sorenson(
    (light, colours): Parts<'_>,
    place: Place,
    colour: Colour,
) -> capstan_paint::Picture<'_> {
    capstan_paint::Picture {
        light,
        colours,
        halved: (true, true),
        depth: 8,
        colour,
        full: true,
        place,
        fields: Fields::One,
    }
}

/// [`Picture::to_paint`] for a picture of VP9.
fn of_vp9(
    own: &paranoid_vp9::Picture,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let format = own.format;
    let (light, colours) = parts(&own.planes, |own| Plane {
        width: own.width,
        height: own.height,
        samples: match &own.samples {
            paranoid_vp9::Samples::Narrow(own) => Samples::Narrow(own),
            paranoid_vp9::Samples::Wide(own) => Samples::Wide(own),
        },
    })?;
    Ok(capstan_paint::Picture {
        light,
        colours,
        halved: format.halved,
        depth: format.depth,
        colour: colour(Colour { matrix: format.matrix, ..Colour::UNSAID }),
        full: format.full,
        // It does not say, and its encoders leave them where most films have them.
        place: Place::Left,
        fields: Fields::One,
    })
}

/// [`Picture::to_paint`] for a picture of HEVC that was made with the driver.
#[cfg(all(feature = "chip", feature = "hevc"))]
fn of_hevc(
    own: &paranoid_hevc::Picture,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let all = parts(&own.planes, |own| Plane {
        width: own.width,
        height: own.height,
        samples: match &own.samples {
            paranoid_hevc::Samples::Narrow(own) => Samples::Narrow(own),
            paranoid_hevc::Samples::Wide(own) => Samples::Wide(own),
        },
    })?;
    of_hevc_parts(own.format, all, colour)
}

/// A picture that lies where it was decoded.
#[cfg(any(feature = "h264", feature = "hevc"))]
pub(crate) trait Lying: Clone + Sync {
    fn planes(&self) -> usize;
    fn size(&self, plane: usize) -> (usize, usize);
    fn row(&self, plane: usize, number: usize) -> Row<'_>;
}

/// Both decoders have the same, each with types of its own.
#[cfg(any(feature = "h264", feature = "hevc"))]
macro_rules! lying {
    ($codec:ident) => {
        impl Lying for $codec::Still {
            fn planes(&self) -> usize {
                self.planes()
            }

            fn size(&self, plane: usize) -> (usize, usize) {
                self.size(plane)
            }

            fn row(&self, plane: usize, number: usize) -> Row<'_> {
                match self.row(plane, number) {
                    $codec::Row::Narrow(own) => Row::Narrow(own),
                    $codec::Row::Wide(own) => Row::Wide(own),
                }
            }
        }
    };
}
#[cfg(feature = "h264")]
lying!(paranoid_h264);
#[cfg(feature = "hevc")]
lying!(paranoid_hevc);

/// A plane of one.
#[cfg(any(feature = "h264", feature = "hevc"))]
#[derive(Debug)]
pub(crate) struct StillPlane<S> {
    still: S,
    plane: usize,
}

#[cfg(any(feature = "h264", feature = "hevc"))]
impl<S: Lying + std::fmt::Debug> StillPlane<S> {
    /// All that a picture can have. (The picture is not copied: they share it.)
    fn all(still: &S) -> [Self; 3] {
        [0, 1, 2].map(|plane| Self { still: still.clone(), plane })
    }

    /// The picture, and those of its planes that there are, to be painted.
    fn parts(own: &[Self; 3]) -> Result<(&S, Parts<'_>), Reason> {
        let [Self { still, .. }, ..] = own;
        let there = own.get(..still.planes()).ok_or(Reason::Damaged)?;
        let all = parts(there, |own| {
            let (width, height) = own.still.size(own.plane);
            Plane { width, height, samples: Samples::Rows(own) }
        })?;
        Ok((still, all))
    }
}

#[cfg(any(feature = "h264", feature = "hevc"))]
impl<S: Lying + std::fmt::Debug> Rows for StillPlane<S> {
    fn row(&self, number: usize) -> Row<'_> {
        self.still.row(self.plane, number)
    }
}

/// [`Picture::to_paint`] for a picture of HEVC that lies where it was decoded.
#[cfg(feature = "hevc")]
fn of_still_hevc(
    own: &[StillPlane<paranoid_hevc::Still>; 3],
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let (still, all) = StillPlane::parts(own)?;
    of_hevc_parts(still.format, all, colour)
}

#[cfg(feature = "hevc")]
fn of_hevc_parts(
    format: paranoid_hevc::Format,
    (light, colours): Parts<'_>,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    // No film is known to have colours of another depth.
    if colours.is_some() && format.depth != format.colour_depth {
        return Err(Reason::Unsupported);
    }
    Ok(capstan_paint::Picture {
        light,
        colours,
        halved: format.halved,
        depth: format.depth,
        colour: colour(said!(format)),
        full: format.full,
        // As for H.264: the others lie nearer to the left one.
        place: if format.place == 2 { Place::Corner } else { Place::Left },
        // As HEVC has them, each field is a picture of its own.
        fields: Fields::One,
    })
}

/// The number for how BT.601 mixes colours, as ITU-T H.273 has them.
pub(crate) const BT601: u8 = 6;

/// The most bits of a sample that can be painted.
#[cfg(feature = "h264")]
const MOST_BITS: u8 = 12;

/// Light, and two colours if there are any.
pub(crate) type Parts<'a> = (Plane<'a>, Option<[Plane<'a>; 2]>);

pub(crate) fn parts<L>(layers: &[L], plane: impl Fn(&L) -> Plane<'_>) -> Result<Parts<'_>, Reason> {
    match layers {
        [light] => Ok((plane(light), None)),
        [light, blue, red] => Ok((plane(light), Some([plane(blue), plane(red)]))),
        _ => Err(Reason::Damaged),
    }
}
