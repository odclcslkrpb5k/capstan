//! The decoders of sound behind one face: packets go in, and two channels come out.

use capstan_talk::Reason;
use paranoid_ac3::Place;
use paranoid_film::Track;

use crate::emphasis::Emphasis;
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

/// What comes after a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum After {
    /// Perhaps the rest of its last frame.
    Rest,
    /// Another, and this one ends with a whole frame.
    Packet,
    /// Nothing: it was the last.
    End,
}

/// Windows Media Audio, versions 1 and 2. A frame that begins in one packet is heard with the next, and so are the times of packets meant.
#[cfg(feature = "wma")]
pub(crate) struct Wma {
    own: paranoid_wma::Decoder,
    rate: u32,
    /// Where its channels are to be heard.
    places: Vec<Place>,
    /// How many samples its packets' times may be off, if they are.
    loose: Option<usize>,
    /// In versions 9 and 10: how many samples before the time of the last packet its sound begins, which the packets before it began.
    early: Option<usize>,
    /// Some was stored in a way that nobody has published.
    is_partial: bool,
}

pub(crate) enum Voice {
    Ac3(Box<paranoid_ac3::Decoder>),
    #[cfg(feature = "dts")]
    Dts(Box<paranoid_dts::Decoder>),
    /// And MLP, which it is made of.
    #[cfg(feature = "truehd")]
    TrueHd(Box<paranoid_truehd::Decoder>),
    /// MP2 and MP3.
    Mpeg(Box<paranoid_mpa::Decoder>),
    Opus(Box<paranoid_opus::Decoder>),
    Vorbis(Box<paranoid_vorbis::Decoder>),
    Flac(Box<paranoid_flac::Decoder>),
    Alac(Box<paranoid_alac::Decoder>),
    /// Differences of samples, of so many channels at a rate; and the voice of the first telephones without wires.
    Adpcm(Box<paranoid_adpcm::Decoder>, u32),
    Gsm(Box<paranoid_gsm::Decoder>, u32),
    #[cfg(feature = "amr")]
    Amr(Box<paranoid_amr::Decoder>),
    #[cfg(feature = "wma")]
    Wma(Box<Wma>),
    /// What is within the pictures of DV.
    Dv(Emphasis),
    /// Plain samples, with what the film says of how many there are in a second. Those of discs say it themselves.
    Plain(Box<paranoid_pcm::Decoder>, u32),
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
            // Those whose packets are no core or lossless sound (`dtse`) are not read yet.
            #[cfg(feature = "dts")]
            b"dtsc" | b"dtsh" | b"dtsl" => {
                Some(Self::Dts(Box::new(paranoid_dts::Decoder::new().ok()?)))
            }
            #[cfg(feature = "truehd")]
            b"mlpa" | b"mlp " => {
                Some(Self::TrueHd(Box::new(paranoid_truehd::Decoder::new().ok()?)))
            }
            b"mpga" => Some(Self::Mpeg(Box::new(paranoid_mpa::Decoder::new()))),
            b"Opus" => {
                let own = paranoid_opus::Decoder::new(track.setup(*b"dOps")?).ok()?;
                Some(Self::Opus(Box::new(own)))
            }
            b"vorb" => {
                let own = paranoid_vorbis::Decoder::new(track.setup(*b"priv")?).ok()?;
                Some(Self::Vorbis(Box::new(own)))
            }
            b"fLaC" => {
                let own = paranoid_flac::Decoder::new(track.setup(*b"dfLa")?).ok()?;
                Some(Self::Flac(Box::new(own)))
            }
            b"alac" => {
                let own = paranoid_alac::Decoder::new(track.setup(*b"alac")?).ok()?;
                Some(Self::Alac(Box::new(own)))
            }
            #[cfg(feature = "aac")]
            b"mp4a" => {
                let own = paranoid_aac::Decoder::new(track.setup(*b"esds")?).ok()?;
                Some(Self::Aac(Box::new(own)))
            }
            #[cfg(feature = "aac")]
            b"adts" | b"latm" => Some(Self::AacStream(Box::new(paranoid_aac::Stream::new()))),
            b"ms\0\x02" | b"ms\0\x11" | b"ima4" => {
                let said = track.sound?;
                let setup = track.setup(*b"priv").unwrap_or_default();
                let own = paranoid_adpcm::Decoder::new(track.codec, said.channels, setup).ok()?;
                Some(Self::Adpcm(Box::new(own), said.rate))
            }
            #[cfg(feature = "amr")]
            b"samr" | b"sawb" => {
                Some(Self::Amr(Box::new(paranoid_amr::Decoder::new(track.codec).ok()?)))
            }
            #[cfg(feature = "wma")]
            b"ms\x00\x0A" | b"ms\x01\x60" | b"ms\x01\x61" | b"ms\x01\x62" | b"ms\x01\x63" => {
                Some(Self::Wma(Box::new(Wma::new(track)?)))
            }
            b"dvc " => Some(Self::Dv(Emphasis::default())),
            b"ms\0\x31" | b"agsm" => {
                let own = paranoid_gsm::Decoder::new(track.codec).ok()?;
                Some(Self::Gsm(Box::new(own), track.sound?.rate))
            }
            _ => {
                let said = track.sound?;
                // `QuickTime` says in a box of its own which byte comes first.
                let setup = track.setup(*b"pcmC").or_else(|| track.setup(*b"enda"));
                let kind = paranoid_pcm::Kind::of(track.codec, said.bits, setup)?;
                let own = paranoid_pcm::Decoder::new(kind, said.channels).ok()?;
                Some(Self::Plain(Box::new(own), said.rate))
            }
        }
    }

    pub(crate) fn lead(&self) -> Lead {
        let packets = match self {
            Self::Ac3(_) => paranoid_ac3::Decoder::LEAD,
            #[cfg(feature = "dts")]
            Self::Dts(_) => LEAD_OF_DTS,
            // Until its next start it is silent, which is at least at each 128th.
            #[cfg(feature = "truehd")]
            Self::TrueHd(_) => paranoid_truehd::LEAD,
            // Which of both it is, is told by its frames. MP2 would do with less.
            Self::Mpeg(_) => paranoid_mpa::Decoder::LEAD_THREE,
            Self::Opus(_) => return Lead { packets: 0, samples: LEAD_OF_OPUS },
            Self::Vorbis(_) => LEAD_OF_VORBIS,
            // Each packet has all that it needs.
            Self::Flac(_) | Self::Alac(_) | Self::Plain(..) | Self::Adpcm(..) | Self::Dv(_) => 0,
            Self::Gsm(..) => LEAD_OF_GSM,
            #[cfg(feature = "amr")]
            Self::Amr(_) => LEAD_OF_AMR,
            #[cfg(feature = "wma")]
            Self::Wma(_) => LEAD_OF_WMA,
            #[cfg(feature = "aac")]
            Self::Aac(_) | Self::AacStream(_) => LEAD,
        };
        Lead { packets, samples: 0 }
    }

    pub(crate) fn reset(&mut self) {
        match self {
            Self::Ac3(own) => own.reset(),
            #[cfg(feature = "dts")]
            Self::Dts(own) => own.reset(),
            #[cfg(feature = "truehd")]
            Self::TrueHd(own) => own.reset(),
            Self::Mpeg(own) => own.reset(),
            Self::Opus(own) => own.reset(),
            Self::Vorbis(own) => own.reset(),
            Self::Plain(own, _) => own.reset(),
            Self::Adpcm(own, _) => own.reset(),
            Self::Gsm(own, _) => own.reset(),
            #[cfg(feature = "amr")]
            Self::Amr(own) => own.reset(),
            #[cfg(feature = "wma")]
            Self::Wma(own) => own.own.reset(),
            Self::Dv(own) => own.reset(),
            Self::Flac(_) | Self::Alac(_) => {}
            #[cfg(feature = "aac")]
            Self::Aac(own) => own.reset(),
            #[cfg(feature = "aac")]
            Self::AacStream(own) => own.reset(),
        }
    }

    /// If the times of packets are only near what is meant, how many samples they may be off; and then that of the first is said by the
    /// second, as Windows has 0 for it whatever it begins with.
    pub(crate) fn wanders(&self) -> Option<usize> {
        match self {
            #[cfg(feature = "wma")]
            Self::Wma(own) => own.loose,
            _ => None,
        }
    }

    /// How many samples before its time the last packet's sound begins, if the decoder knows.
    pub(crate) fn early(&self) -> Option<usize> {
        match self {
            #[cfg(feature = "wma")]
            Self::Wma(own) => own.early,
            _ => None,
        }
    }

    /// Whether decoding can begin with a packet: with all but those of Windows' lossless sound, of which it can with one in some.
    pub(crate) fn begins(&self, packet: &[u8]) -> bool {
        match self {
            #[cfg(feature = "wma")]
            Self::Wma(own) => own.own.begins(packet),
            _ => !packet.is_empty(),
        }
    }

    /// Whether some of what was decoded so far is missing, as nobody has published how it is stored.
    pub(crate) fn is_partial(&self) -> bool {
        match self {
            #[cfg(feature = "wma")]
            Self::Wma(own) => own.is_partial,
            _ => false,
        }
    }

    /// The frames of a packet. If that ends with a whole one, all of them come; otherwise the last may come with the next packet.
    pub(crate) fn decode(&mut self, bytes: &[u8], after: After) -> Result<Vec<Heard>, Reason> {
        let ends = after != After::Rest;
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
            #[cfg(feature = "dts")]
            Self::Dts(own) => return dts(own, bytes, ends),
            #[cfg(feature = "truehd")]
            Self::TrueHd(own) => return truehd(own, bytes, ends),
            Self::Mpeg(own) => return mpeg(own, bytes, ends),
            Self::Opus(own) => {
                let frame = own.frame(bytes);
                let places: Vec<_> = frame.places.iter().map(|own| of_opus(*own)).collect();
                let all = Share::new(&places, SIDE, SIDE, false).mix_all(frame.samples)?;
                heard.push(Heard { rate: paranoid_opus::RATE, all, at: None });
            }
            Self::Vorbis(own) => {
                let rate = own.rate();
                let frame = own.frame(bytes);
                let places: Vec<_> = frame.places.iter().map(|own| of_vorbis(*own)).collect();
                let all = Share::new(&places, SIDE, SIDE, false).mix_all(frame.samples)?;
                // The first one after a reset has nothing to be heard, so that its time is no place for the next.
                if !all.is_empty() {
                    heard.push(Heard { rate, all, at: None });
                }
            }
            Self::Flac(own) => {
                let mut rest = bytes;
                while !rest.is_empty() {
                    let frame = own.frame(rest).map_err(|_error| Reason::TooMuch)?;
                    let places: Vec<_> = frame.places.iter().map(|own| of_flac(*own)).collect();
                    let samples = parts(frame.samples, frame.depth)?;
                    let all = Share::new(&places, SIDE, SIDE, false).mix_all(&samples)?;
                    heard.push(Heard { rate: frame.rate, all, at: None });
                    rest = match rest.get(frame.bytes..) {
                        Some(own) if frame.bytes > 0 => own,
                        _ => break,
                    };
                }
            }
            Self::Alac(own) => {
                let (rate, depth) = (own.info().rate, own.info().depth);
                let frame = own.frame(bytes);
                let places: Vec<_> = frame.places.iter().map(|own| of_alac(*own)).collect();
                let samples = parts(frame.samples, depth)?;
                let all = Share::new(&places, SIDE, SIDE, false).mix_all(&samples)?;
                heard.push(Heard { rate, all, at: None });
            }
            Self::Adpcm(own, rate) => {
                let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
                heard.push(small(frame.samples, frame.channels, *rate)?);
            }
            Self::Gsm(own, rate) => {
                let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
                heard.push(small(frame.samples, 1, *rate)?);
            }
            #[cfg(feature = "amr")]
            Self::Amr(own) => heard.push(amr(own, bytes)?),
            #[cfg(feature = "wma")]
            Self::Wma(own) => {
                let own = own.decode(bytes, after)?;
                // A packet in which no frame ends has nothing to be heard, so that its time is no place for the next.
                if !own.all.is_empty() {
                    heard.push(own);
                }
            }
            Self::Dv(own) => heard.extend(dv(own, bytes)?),
            Self::Plain(own, rate) => {
                let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
                let places: Vec<_> = frame.places.iter().map(|own| of_plain(*own)).collect();
                let share = Share::new(&places, SIDE, SIDE, false);
                let all = match frame.samples {
                    paranoid_pcm::Samples::Whole { depth, own } => {
                        share.mix_all(&parts(own, depth)?)?
                    }
                    paranoid_pcm::Samples::Real(own) => share.mix_all(own)?,
                    _ => return Err(Reason::Unsupported),
                };
                heard.push(Heard { rate: frame.rate.unwrap_or(*rate), all, at: None });
            }
            #[cfg(feature = "aac")]
            Self::Aac(own) => {
                let frame = own.frame(bytes);
                let places: Vec<_> = frame.places.iter().map(|own| of_aac(*own)).collect();
                let all = Share::new(&places, SIDE, SIDE, false).mix_all(frame.samples)?;
                heard.push(Heard { rate: frame.rate, all, at: None });
            }
            #[cfg(feature = "aac")]
            Self::AacStream(own) => return aac_stream(own, bytes, ends),
        }
        Ok(heard)
    }
}

#[cfg(feature = "aac")]
fn aac_stream(
    own: &mut paranoid_aac::Stream,
    bytes: &[u8],
    ends: bool,
) -> Result<Vec<Heard>, Reason> {
    let mut heard = Vec::new();
    own.push(bytes).map_err(|_error| Reason::TooMuch)?;
    if ends {
        own.finish();
    }
    while let Some(frame) = own.frame().map_err(|_error| Reason::TooMuch)? {
        let places: Vec<_> = frame.places.iter().map(|own| of_aac(*own)).collect();
        let all = Share::new(&places, SIDE, SIDE, false).mix_all(frame.samples)?;
        heard.push(Heard { rate: frame.rate, all, at: Some(frame.at) });
    }
    Ok(heard)
}

#[cfg(feature = "wma")]
impl Wma {
    fn new(track: &Track) -> Option<Self> {
        let format = paranoid_wma::Format::read(track.setup(*b"priv")?)?;
        let own = paranoid_wma::Decoder::new(&format).ok()?;
        let is_older = matches!(format.tag, paranoid_wma::FIRST | paranoid_wma::SECOND);
        let loose = match format.tag {
            // Its times are right, and what is beside them for long is beside the picture.
            paranoid_wma::VOICE => None,
            // An encoder begins with two frames of nothing.
            _ if is_older => Some(own.lead().div_euclid(2)),
            _ => usize::try_from(format.rate.div_euclid(FRAMES_OF_PRO)).ok(),
        };
        let places = speakers(own.speakers(), own.channels());
        let early = (!is_older).then_some(0);
        Some(Self { own, rate: format.rate, places, loose, early, is_partial: false })
    }

    fn decode(&mut self, bytes: &[u8], after: After) -> Result<Heard, Reason> {
        let share = Share::new(&self.places, SIDE, SIDE, false);
        // (A frame whose beginning is missing, as after a jump, is silent and as long as it was.)
        let frame = self.own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
        self.is_partial |= frame.is_partial;
        self.early = self.early.map(|_| frame.early);
        let mut all = share.mix_all(frame.samples)?;
        if after == After::End {
            let frame = self.own.finish().map_err(|_error| Reason::TooMuch)?;
            self.is_partial |= frame.is_partial;
            all.append(&mut share.mix_all(frame.samples)?);
        }
        Ok(Heard { rate: self.rate, all, at: None })
    }
}

#[cfg(feature = "amr")]
fn amr(own: &mut paranoid_amr::Decoder, bytes: &[u8]) -> Result<Heard, Reason> {
    let rate = own.rate();
    let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
    small(frame.samples, 1, rate)
}

#[cfg(feature = "dts")]
fn dts(own: &mut paranoid_dts::Decoder, bytes: &[u8], ends: bool) -> Result<Vec<Heard>, Reason> {
    let mut heard = Vec::new();
    own.push(bytes).map_err(|_error| Reason::TooMuch)?;
    if ends {
        own.finish();
    }
    while let Some(frame) = own.frame().map_err(|_error| Reason::TooMuch)? {
        let places: Vec<_> = frame.places.iter().map(|own| of_dts(*own)).collect();
        let samples = parts(frame.samples, frame.depth)?;
        let all = Share::new(&places, SIDE, SIDE, false).mix_all(&samples)?;
        heard.push(Heard { rate: frame.rate, all, at: Some(frame.at) });
    }
    Ok(heard)
}

#[cfg(feature = "truehd")]
fn truehd(
    own: &mut paranoid_truehd::Decoder,
    bytes: &[u8],
    ends: bool,
) -> Result<Vec<Heard>, Reason> {
    let mut heard = Vec::new();
    own.push(bytes).map_err(|_error| Reason::TooMuch)?;
    if ends {
        own.finish();
    }
    while let Some(frame) = own.frame() {
        let places: Vec<_> = frame.places.iter().map(|own| of_truehd(*own)).collect();
        let samples = parts(frame.samples, frame.depth)?;
        let all = Share::new(&places, SIDE, SIDE, false).mix_all(&samples)?;
        heard.push(Heard { rate: frame.rate, all, at: Some(frame.at) });
    }
    Ok(heard)
}

fn mpeg(own: &mut paranoid_mpa::Decoder, bytes: &[u8], ends: bool) -> Result<Vec<Heard>, Reason> {
    let mut heard = Vec::new();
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
    Ok(heard)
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

/// How many packets of GSM come before the first that is wanted: a voice is made of what was heard up to 120 samples ago, and its filters go on from
/// there. A packet has 160 samples or 320.
const LEAD_OF_GSM: usize = 25;

/// How many packets of AMR come before the first that is wanted: a voice is made of what was heard before, and mostly 30 dB closer to it by then.
#[cfg(feature = "amr")]
const LEAD_OF_AMR: usize = 8;
#[cfg(feature = "amr")]
const _: () = assert!(paranoid_amr::LEAD == 8, "it needs so many");

/// The sound of a frame of DV, if it has any. Four channels are two pairs: what was recorded, and what was added later.
fn dv(emphasis: &mut Emphasis, bytes: &[u8]) -> Result<Option<Heard>, Reason> {
    let own = match paranoid_dv::sound(bytes) {
        Ok(own) => own,
        Err(paranoid_dv::Error::OutOfMemory) => return Err(Reason::TooMuch),
        Err(_) => return Err(Reason::Damaged),
    };
    let Some(own) = own else { return Ok(None) };
    let places: Vec<_> =
        [Place::Left, Place::Right].into_iter().cycle().take(own.channels).collect();
    let places = if own.channels == 1 { &[Place::Center][..] } else { &places };
    let mut heard = of_words(&own.samples, places, own.rate)?;
    if own.is_emphasized {
        // (After channels were added up it is the same as before.)
        emphasis.undo(&mut heard.all, own.rate);
    } else {
        emphasis.reset();
    }
    Ok(Some(heard))
}

/// Samples of 16 bits, of channels in the order that files of Windows have them in.
fn small(samples: &[i16], channels: usize, rate: u32) -> Result<Heard, Reason> {
    let places = match channels {
        1 => &[Place::Center][..],
        _ => ORDER.get(..channels).ok_or(Reason::Unsupported)?,
    };
    of_words(samples, places, rate)
}

/// Samples of 16 bits, of channels at these places.
fn of_words(samples: &[i16], places: &[Place], rate: u32) -> Result<Heard, Reason> {
    let mut all = Vec::new();
    all.try_reserve_exact(samples.len()).map_err(|_error| Reason::TooMuch)?;
    all.extend(samples.iter().map(|own| f32::from(*own) / 32_768.0));
    let all = Share::new(places, SIDE, SIDE, false).mix_all(&all)?;
    Ok(Heard { rate, all, at: None })
}

/// Where the channels are, if there are two or more.
const ORDER: [Place; 8] = [
    Place::Left,
    Place::Right,
    Place::Center,
    Place::Low,
    Place::BackLeft,
    Place::BackRight,
    Place::SideLeft,
    Place::SideRight,
];

/// So many frames of versions 9 and 10 are in a second at least: 2048 samples at 32,000 a second. In 10 of 28 public files some packets' times are 8 to 20 ms off.
#[cfg(feature = "wma")]
const FRAMES_OF_PRO: u32 = 15;

/// Where Windows has speakers, by the bits of `WAVEFORMATEXTENSIBLE`, from the lowest on.
#[cfg(feature = "wma")]
const SPEAKERS: [Place; 18] = [
    Place::Left,
    Place::Right,
    Place::Center,
    Place::Low,
    Place::BackLeft,
    Place::BackRight,
    Place::LeftOfCenter,
    Place::RightOfCenter,
    Place::BackCenter,
    Place::SideLeft,
    Place::SideRight,
    Place::Top,
    Place::TopFrontLeft,
    Place::TopFrontCenter,
    Place::TopFrontRight,
    // Above the back there is no name for: above the sides is the nearest.
    Place::TopSideLeft,
    Place::Top,
    Place::TopSideRight,
];

/// Where so many channels are to be heard, by those bits. If they do not say it of each, it is as files have so many mostly.
#[cfg(feature = "wma")]
fn speakers(bits: u32, count: usize) -> Vec<Place> {
    let is_there = |own: u32| bits.checked_shr(own).unwrap_or(0) & 1 == 1;
    let told = SPEAKERS.iter().zip(0..u32::BITS).filter(|own| is_there(own.1));
    let told: Vec<_> = told.map(|own| *own.0).collect();
    if told.len() == count {
        return told;
    }
    let usual = if count == 1 { &[Place::Center][..] } else { &ORDER };
    usual.iter().copied().chain((0..=u8::MAX).map(further)).take(count).collect()
}

/// How many packets of Windows Media Audio come before the first that is wanted.
#[cfg(feature = "wma")]
const LEAD_OF_WMA: usize = 2;
#[cfg(feature = "wma")]
const _: () = assert!(paranoid_wma::LEAD == 2, "it needs so many");

/// How many packets of Vorbis come before the first that is wanted: each is heard together with the one before.
const LEAD_OF_VORBIS: usize = 1;
const _: () = assert!(paranoid_vorbis::LEAD == 1, "it needs so many");

/// How many packets of DTS come before the first that is wanted: its core is heard together with the one before.
#[cfg(feature = "dts")]
const LEAD_OF_DTS: usize = paranoid_dts::Decoder::LEAD;

/// Whole numbers of so many bits as parts of the loudest there is, which is 1.
fn parts(own: &[i32], depth: u32) -> Result<Vec<f32>, Reason> {
    let up = 32_u32.checked_sub(depth).filter(|own| *own < 32).ok_or(Reason::Damaged)?;
    let mut all = Vec::new();
    all.try_reserve_exact(own.len()).map_err(|_error| Reason::TooMuch)?;
    all.extend(own.iter().map(|own| {
        // As two halves, of which a float has every value: so it is rounded once, where they are added.
        let [first, second, third, fourth] = own.wrapping_shl(up).to_be_bytes();
        let high = f32::from(i16::from_be_bytes([first, second])) / 32_768.0;
        let low = f32::from(u16::from_be_bytes([third, fourth])) / 32_768.0 / 65_536.0;
        high + low
    }));
    Ok(all)
}

/// Nobody says where these are. They come in pairs mostly, and are to be heard.
fn further(own: u8) -> Place {
    if own.is_multiple_of(2) { Place::SideLeft } else { Place::SideRight }
}

/// Each decoder has names of its own for where a speaker is. Most are the same in all.
macro_rules! places {
    ($name:ident, $theirs:ident, [$($same:ident),*], $($other:pat => $ours:expr),*) => {
        fn $name(own: $theirs::Place) -> Place {
            use $theirs::Place as From;
            match own {
                From::Left => Place::Left,
                From::Right => Place::Right,
                From::Center => Place::Center,
                From::Low => Place::Low,
                From::BackLeft => Place::BackLeft,
                From::BackRight => Place::BackRight,
                From::BackCenter => Place::BackCenter,
                $(From::$same => Place::$same,)*
                $($other => $ours,)*
            }
        }
    };
}

places!(of_opus, paranoid_opus, [SideLeft, SideRight], From::Further(own) => further(own));
places!(of_vorbis, paranoid_vorbis, [SideLeft, SideRight], From::Further(own) => further(own));
places!(of_plain, paranoid_pcm, [SideLeft, SideRight], From::Further(own) => further(own));
places!(of_flac, paranoid_flac, [SideLeft, SideRight],);
places!(
    of_alac, paranoid_alac, [],
    From::NearLeft => Place::LeftOfCenter,
    From::NearRight => Place::RightOfCenter
);
#[cfg(feature = "aac")]
places!(
    of_aac, paranoid_aac,
    [SideLeft, SideRight, LeftOfCenter, RightOfCenter, TopFrontLeft, TopFrontRight, SecondLow],
    From::Further(own) => further(own)
);

#[cfg(feature = "dts")]
places!(
    of_dts, paranoid_dts, [SideLeft, SideRight, Top],
    From::NearLeft => Place::LeftOfCenter,
    From::NearRight => Place::RightOfCenter,
    From::TopLeft => Place::TopFrontLeft,
    From::TopCenter => Place::TopFrontCenter,
    From::TopRight => Place::TopFrontRight,
    From::TopBackLeft => Place::TopSideLeft,
    From::TopBackCenter => Place::Top,
    From::TopBackRight => Place::TopSideRight,
    From::Other(own) => further(own)
);
#[cfg(feature = "truehd")]
places!(
    of_truehd, paranoid_truehd, [SideLeft, SideRight, Top, WideLeft, WideRight, DirectLeft, DirectRight],
    From::NearLeft => Place::LeftOfCenter,
    From::NearRight => Place::RightOfCenter,
    From::TopLeft => Place::TopFrontLeft,
    From::TopCenter => Place::TopFrontCenter,
    From::TopRight => Place::TopFrontRight,
    From::OtherLow => Place::SecondLow
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_are_parts_of_the_loudest() {
        for (depth, most) in [(8, 127), (16, 32_767), (24, 8_388_607), (32, i32::MAX)] {
            let own = parts(&[0, -most - 1, most, (most / 2) + 1, -1], depth).unwrap();
            assert_eq!(own[..2], [0.0, -1.0], "{depth}");
            // The loudest has less than 1 below it, and as a float of 24 bits may be rounded to it.
            assert!(own[2] > 0.99 && own[2] <= 1.0, "{depth}: {}", own[2]);
            assert_eq!(own[3].to_bits(), 0.5_f32.to_bits(), "{depth}");
            assert!(own[4] < 0.0 && own[4] >= -1.0 / 128.0, "{depth}: {}", own[4]);
        }
        assert_eq!(parts(&[1], 0), Err(Reason::Damaged));
        assert_eq!(parts(&[1], 33), Err(Reason::Damaged));
    }
}
