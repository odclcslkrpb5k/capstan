//! The decoders of sound behind one face: packets go in, and two channels come out.

use capstan_talk::Reason;
use paranoid_ac3::Place;
use paranoid_film::Track;

use crate::sound::{Both, Share};

/// The sound of one frame.
pub(crate) struct Heard {
    /// Samples a second. It is the frame's own: what a file says of it is often only half.
    pub(crate) rate: u32,
    pub(crate) all: Vec<Both>,
    /// How many bytes the decoder had been given before the first of this frame, since it was made or reset. None where a packet is
    /// always one frame.
    pub(crate) at: Option<u64>,
}

/// What has to be decoded before the first sound that is wanted, for that to be as it is in the whole film.
pub(crate) struct Lead {
    pub(crate) packets: usize,
    /// And before those so many samples, where packets can be of any length.
    pub(crate) samples: u32,
}

pub(crate) enum Voice {
    Ac3(Box<paranoid_ac3::Decoder>),
    /// MP2 and MP3.
    Mpeg(Box<paranoid_mpa::Decoder>),
    Opus(Box<paranoid_opus::Decoder>),
    #[cfg(feature = "aac")]
    Aac(Box<paranoid_aac::Decoder>),
    /// AAC whose packets say themselves what they are, as in MPEG's streams.
    #[cfg(feature = "aac")]
    AacStream(Box<paranoid_aac::Stream>),
}

impl Voice {
    /// None for what cannot be decoded, or not in this build.
    pub(crate) fn new(track: &Track) -> Option<Self> {
        match &track.codec {
            b"ac-3" | b"ec-3" => Some(Self::Ac3(Box::new(paranoid_ac3::Decoder::new()))),
            b"mpga" => Some(Self::Mpeg(Box::new(paranoid_mpa::Decoder::new()))),
            b"Opus" => {
                let own = paranoid_opus::Decoder::new(track.setup(*b"dOps")?).ok()?;
                Some(Self::Opus(Box::new(own)))
            }
            #[cfg(feature = "aac")]
            b"mp4a" => {
                let own = paranoid_aac::Decoder::new(track.setup(*b"esds")?).ok()?;
                Some(Self::Aac(Box::new(own)))
            }
            #[cfg(feature = "aac")]
            b"adts" | b"latm" => Some(Self::AacStream(Box::new(paranoid_aac::Stream::new()))),
            _ => None,
        }
    }

    pub(crate) fn lead(&self) -> Lead {
        let packets = match self {
            Self::Ac3(_) => paranoid_ac3::Decoder::LEAD,
            // Which of both it is, is told by its frames. MP2 would do with less.
            Self::Mpeg(_) => paranoid_mpa::Decoder::LEAD_THREE,
            Self::Opus(_) => return Lead { packets: 0, samples: LEAD_OF_OPUS },
            #[cfg(feature = "aac")]
            Self::Aac(_) | Self::AacStream(_) => LEAD,
        };
        Lead { packets, samples: 0 }
    }

    pub(crate) fn reset(&mut self) {
        match self {
            Self::Ac3(own) => own.reset(),
            Self::Mpeg(own) => own.reset(),
            Self::Opus(own) => own.reset(),
            #[cfg(feature = "aac")]
            Self::Aac(own) => own.reset(),
            #[cfg(feature = "aac")]
            Self::AacStream(own) => own.reset(),
        }
    }

    /// The frames of a packet. If that `ends` with a whole one, or is the last, all of them come; otherwise the last may come with
    /// the next packet.
    pub(crate) fn decode(&mut self, bytes: &[u8], ends: bool) -> Result<Vec<Heard>, Reason> {
        let mut heard = Vec::new();
        match self {
            Self::Ac3(own) => {
                own.push(bytes).map_err(|_error| Reason::TooMuch)?;
                if ends {
                    own.finish();
                }
                while let Some(frame) = own.frame() {
                    let share =
                        Share::new(frame.places, frame.center, frame.surround, frame.is_two);
                    let all = share.mix_all(frame.samples)?;
                    heard.push(Heard { rate: frame.rate, all, at: Some(frame.at) });
                }
            }
            Self::Mpeg(own) => {
                own.push(bytes).map_err(|_error| Reason::TooMuch)?;
                if ends {
                    own.finish();
                }
                while let Some(frame) = own.frame() {
                    let places: &[_] = match frame.channels {
                        1 => &[Place::Center],
                        _ => &[Place::Left, Place::Right],
                    };
                    let all = Share::new(places, SIDE, SIDE, false).mix_all(frame.samples)?;
                    heard.push(Heard { rate: frame.rate, all, at: Some(frame.at) });
                }
            }
            Self::Opus(own) => {
                let frame = own.frame(bytes);
                let places: Vec<_> = frame.places.iter().map(|own| same_as_opus(*own)).collect();
                let all = Share::new(&places, SIDE, SIDE, false).mix_all(frame.samples)?;
                heard.push(Heard { rate: paranoid_opus::RATE, all, at: None });
            }
            #[cfg(feature = "aac")]
            Self::Aac(own) => {
                let frame = own.frame(bytes);
                let places: Vec<_> = frame.places.iter().map(|own| same(*own)).collect();
                let all = Share::new(&places, SIDE, SIDE, false).mix_all(frame.samples)?;
                heard.push(Heard { rate: frame.rate, all, at: None });
            }
            #[cfg(feature = "aac")]
            Self::AacStream(own) => {
                own.push(bytes).map_err(|_error| Reason::TooMuch)?;
                if ends {
                    own.finish();
                }
                while let Some(frame) = own.frame().map_err(|_error| Reason::TooMuch)? {
                    let places: Vec<_> = frame.places.iter().map(|own| same(*own)).collect();
                    let all = Share::new(&places, SIDE, SIDE, false).mix_all(frame.samples)?;
                    heard.push(Heard { rate: frame.rate, all, at: Some(frame.at) });
                }
            }
        }
        Ok(heard)
    }
}

/// How many samples of Opus come before the first that is wanted: half a second. Its standard has 80 ms (RFC 7845, 4.6),
/// after which the test's films are off by a tenth of their tone, and after this by nothing that counts.
const LEAD_OF_OPUS: u32 = 24_000;
const _: () = assert!(LEAD_OF_OPUS >= paranoid_opus::LEAD, "it needs so many at the least");

/// How many frames of AAC come before the first that is wanted. The decoder itself needs one. But HE-AAC tells how its high
/// sounds and its two sides are made only now and then, and until it does the sound can be off by almost a third. This
/// is half a second of it, in which its encoders are to say it again. 4 were too few for the test's film, and 8 enough.
#[cfg(feature = "aac")]
const LEAD: usize = 12;
#[cfg(feature = "aac")]
const _: () = assert!(LEAD >= paranoid_aac::Decoder::LEAD, "it needs so many at the least");

/// How loud the centre and the sides are in two channels, where the film does not say: the root of a half, which
/// is what ITU-R BS.775 has for it.
const SIDE: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Each decoder has names of its own for where a speaker is.
fn same_as_opus(own: paranoid_opus::Place) -> Place {
    use paranoid_opus::Place as From;
    match own {
        From::Left => Place::Left,
        From::Right => Place::Right,
        From::Center => Place::Center,
        From::Low => Place::Low,
        From::BackLeft => Place::BackLeft,
        From::BackRight => Place::BackRight,
        From::BackCenter => Place::BackCenter,
        From::SideLeft => Place::SideLeft,
        From::SideRight => Place::SideRight,
        From::Further(own) => further(own),
    }
}

/// Nobody says where these are. They come in pairs mostly, and are to be heard.
fn further(own: u8) -> Place {
    if own.is_multiple_of(2) { Place::SideLeft } else { Place::SideRight }
}

/// See [`same_as_opus`].
#[cfg(feature = "aac")]
fn same(own: paranoid_aac::Place) -> Place {
    use paranoid_aac::Place as From;
    match own {
        From::Left => Place::Left,
        From::Right => Place::Right,
        From::Center => Place::Center,
        From::Low => Place::Low,
        From::BackLeft => Place::BackLeft,
        From::BackRight => Place::BackRight,
        From::LeftOfCenter => Place::LeftOfCenter,
        From::RightOfCenter => Place::RightOfCenter,
        From::BackCenter => Place::BackCenter,
        From::SideLeft => Place::SideLeft,
        From::TopFrontLeft => Place::TopFrontLeft,
        From::TopFrontRight => Place::TopFrontRight,
        From::SecondLow => Place::SecondLow,
        From::SideRight => Place::SideRight,
        From::Further(own) => further(own),
    }
}
