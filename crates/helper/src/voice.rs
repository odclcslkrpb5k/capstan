//! The decoders of sound behind one face: packets go in, and two channels come out.

use capstan_talk::Reason;
use paranoid_ac3::Place;
use paranoid_film::Track;

use crate::emphasis::Emphasis;
use crate::sound::{Both, Share};
use crate::stream::Stream;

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

/// What has frames or packets so long that they are decoded in pieces, each when it is wanted.
pub(crate) struct Pieces {
    own: Slow,
    /// Those of the frame.
    bytes: Vec<u8>,
}

enum Slow {
    /// Monkey's Audio. A frame can be 27 seconds long and take a second to decode, and has pieces of up to 4096 samples.
    Monkey(Box<paranoid_ape::Decoder>),
    /// A packet of version 8 has 64 frames of 1152 samples mostly, and may have 16,384.
    Musepack(Box<paranoid_musepack::Decoder>),
}

/// A piece as a decoder has it.
struct Raw<'a> {
    places: Vec<Place>,
    samples: Samples<'a>,
}

enum Samples<'a> {
    /// Whole numbers of so many bits.
    Whole(&'a [i32], u32),
    Real(&'a [f32]),
}

/// `WavPack` as its own files have it, or as Matroska does, which leaves out most of what each frame begins with. Which it is, is seen by the frames.
pub(crate) struct WavPack {
    whole: paranoid_wavpack::Decoder,
    short: paranoid_wavpack::Decoder,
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
    Tta(Box<paranoid_tta::Decoder>),
    /// Monkey's Audio and Musepack.
    Pieces(Pieces),
    /// Shorten, which has no frames that could be found.
    Stream(Box<Stream>),
    WavPack(Box<WavPack>),
    /// Differences of samples, of so many channels at a rate; and the voice of the first telephones without wires.
    Adpcm(Box<paranoid_adpcm::Decoder>, u32),
    Gsm(Box<paranoid_gsm::Decoder>, u32),
    /// The voices of Flash, for one ear, at a rate.
    Nellymoser(Box<paranoid_nellymoser::Decoder>, u32),
    Speex(Box<paranoid_speex::Decoder>),
    /// Intel Music Coder and Indeo Audio, of films of Windows: for speakers at these places, at a rate.
    Intel(Box<paranoid_imc::Decoder>, &'static [Place], u32),
    /// The sound of Sony's discs and Walkmans: of so many channels, at a rate.
    Atrac(Box<paranoid_atrac::Decoder>, Vec<Place>, u32),
    /// `QDesign` Music, of old `QuickTime` films, whose samples have several packets each.
    Qdesign(Box<paranoid_qdm::Decoder>, Vec<Place>, u32),
    /// Cook, 28.8, 14.4 and Sipro, of `RealAudio`: for speakers at these places, at a rate.
    Real(Box<paranoid_realaudio::Decoder>, Vec<Place>, u32),
    /// Sound of one bit a sample, as on SACDs: for speakers at these places, at a rate.
    Dsd(Box<paranoid_dsd::Decoder>, &'static [Place], u32),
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
    /// None for what cannot be decoded, or not in this build. The first packet has so many bytes, if there is one.
    pub(crate) fn new(track: &Track, first: Option<u32>) -> Option<Self> {
        match &track.codec {
            b"ac-3" | b"ec-3" => Some(Self::Ac3(Box::new(paranoid_ac3::Decoder::new()))),
            #[cfg(feature = "dts")]
            b"dtsc" | b"dtse" | b"dtsh" | b"dtsl" => {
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
            b"TTA1" => Some(Self::Tta(Box::new(true_audio(track)?))),
            b"MAC " => {
                let own = paranoid_ape::Decoder::new(track.setup(*b"priv")?).ok()?;
                Some(Self::Pieces(Pieces::new(Slow::Monkey(Box::new(own)))))
            }
            b"MPC7" | b"MPC8" => {
                let own = paranoid_musepack::Decoder::new(track.setup(*b"priv")?).ok()?;
                Some(Self::Pieces(Pieces::new(Slow::Musepack(Box::new(own)))))
            }
            b"wvpk" => Some(Self::WavPack(Box::new(WavPack {
                whole: paranoid_wavpack::Decoder::new(),
                short: paranoid_wavpack::Decoder::matroska(),
            }))),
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
            b"NELL" => {
                let own = paranoid_nellymoser::Decoder::new().ok()?;
                Some(Self::Nellymoser(Box::new(own), track.sound?.rate))
            }
            b"ms\0\x02" | b"ms\0\x11" | b"ima4" | b"SWFA" => {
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
            b"ms\x04\x01" => intel(track, paranoid_imc::Kind::Music),
            b"ms\x04\x02" => intel(track, paranoid_imc::Kind::Indeo),
            b"DSD " | b"DST " => one_bit(track),
            b"cook" | b"28_8" | b"14_4" | b"sipr" => real(track),
            b"spex" => {
                let own = match track.setup(*b"priv") {
                    Some(own) => paranoid_speex::Decoder::new(own).ok()?,
                    // Flash says nothing of it, as it only ever has this kind.
                    None => paranoid_speex::Decoder::plain(paranoid_speex::Band::Wide, false),
                };
                Some(Self::Speex(Box::new(own)))
            }
            b"atr1" | b"atr3" | b"at3p" | b"atrc" => atrac(track, first),
            b"QDMC" | b"QDM2" => {
                let own = paranoid_qdm::Decoder::new(track.codec, track.setup(*b"QDCA")?).ok()?;
                let (places, rate) = (speakers(0, own.head().channels), own.head().rate);
                Some(Self::Qdesign(Box::new(own), places, rate))
            }
            b"ajkg" => Some(Self::Stream(Box::default())),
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
            Self::Flac(_)
            | Self::Alac(_)
            | Self::Tta(_)
            | Self::WavPack(_)
            | Self::Plain(..)
            | Self::Adpcm(..)
            | Self::Stream(_)
            | Self::Dv(_) => 0,
            Self::Pieces(own) => match &own.own {
                Slow::Monkey(_) => 0,
                Slow::Musepack(own) if own.info().version == 7 => LEAD_OF_SEVEN,
                Slow::Musepack(_) => LEAD_OF_EIGHT,
            },
            Self::Nellymoser(..) => LEAD_OF_NELLYMOSER,
            Self::Gsm(..) => LEAD_OF_GSM,
            Self::Intel(..) => LEAD_OF_INTEL,
            Self::Speex(_) => LEAD_OF_SPEEX,
            Self::Atrac(..) => paranoid_atrac::Decoder::LEAD,
            Self::Qdesign(..) => paranoid_qdm::Decoder::LEAD,
            Self::Dsd(..) => LEAD_OF_DSD,
            Self::Real(own, ..) if own.lead() > 1 => {
                return Lead { packets: 0, samples: LEAD_OF_SPEECH };
            }
            Self::Real(..) => LEAD_OF_COOK,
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
            Self::Speex(own) => own.reset(),
            Self::Intel(own, ..) => own.reset(),
            Self::Atrac(own, ..) => own.reset(),
            Self::Qdesign(own, ..) => own.reset(),
            Self::Dsd(own, ..) => own.reset(),
            Self::Real(own, ..) => own.reset(),
            #[cfg(feature = "amr")]
            Self::Amr(own) => own.reset(),
            #[cfg(feature = "wma")]
            Self::Wma(own) => own.own.reset(),
            Self::Dv(own) => own.reset(),
            Self::Pieces(own) => {
                own.begin(Vec::new(), 0);
                if let Slow::Musepack(own) = &mut own.own {
                    own.reset();
                }
            }
            Self::Nellymoser(own, _) => own.reset(),
            Self::Flac(_) | Self::Alac(_) | Self::Tta(_) | Self::WavPack(_) | Self::Stream(_) => {}
            #[cfg(feature = "aac")]
            Self::Aac(own) => own.reset(),
            #[cfg(feature = "aac")]
            Self::AacStream(own) => own.reset(),
        }
    }

    /// After a reset: the packet that comes next is not the first of the film.
    pub(crate) fn land(&mut self) {
        if let Self::Pieces(own) = self
            && let Slow::Musepack(own) = &mut own.own
        {
            own.land();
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

    /// Whether decoding can begin with a packet: with all but those of Windows' lossless sound, of Intel's and of xHE-AAC, of which it can with one in some.
    pub(crate) fn begins(&self, packet: &[u8]) -> bool {
        match self {
            // (One of an AVI may have seconds, in hundreds of blocks: it is silent up to the first that tells its own levels, and by the next one all is there.)
            Self::Intel(own, places, _) => {
                let long = paranoid_imc::BLOCK.saturating_mul(places.len()).max(1);
                packet.chunks(long).any(|blocks| own.starts(blocks))
            }
            #[cfg(feature = "wma")]
            Self::Wma(own) => own.own.begins(packet),
            #[cfg(feature = "aac")]
            Self::Aac(own) => own.begins(packet),
            _ => !packet.is_empty(),
        }
    }

    /// Whether this is xHE-AAC or Intel's, of which decoding can only begin with some packets.
    pub(crate) fn begins_seldom(&self) -> bool {
        match self {
            Self::Intel(..) => true,
            // (The first bit says it, and only of that kind.)
            #[cfg(feature = "aac")]
            Self::Aac(own) => !own.begins(&[0]),
            _ => false,
        }
    }

    /// So many packets at the most is one looked for that decoding can begin with.
    pub(crate) fn back(&self) -> usize {
        match self {
            #[cfg(feature = "aac")]
            Self::Aac(_) => BACK_OF_AAC,
            Self::Intel(..) => BACK_OF_INTEL,
            _ => BACK,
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
                heard.push(laid(&places, frame.samples, paranoid_opus::RATE)?);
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
            Self::Flac(own) => return flac(own, bytes),
            Self::Alac(own) => heard.push(alac(own, bytes)?),
            Self::Tta(own) => heard.push(tta(own, bytes)?),
            // (Their frames are not decoded at once: see [`Pieces`].)
            Self::Pieces(_) | Self::Stream(_) => {}
            Self::WavPack(own) => heard.push(own.decode(bytes)?),
            Self::Adpcm(own, rate) => {
                let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
                heard.push(small(frame.samples, frame.channels, *rate)?);
            }
            Self::Speex(own) => heard.push(speex(own, bytes)?),
            Self::Intel(own, places, rate) => {
                let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
                heard.push(laid(places, frame.samples, *rate)?);
            }
            Self::Real(own, places, rate) => {
                let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
                heard.push(laid(places, frame.samples, *rate)?);
            }
            Self::Dsd(own, places, rate) => {
                let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
                let samples = parts(frame.samples, 24)?;
                heard.push(laid(places, &samples, *rate)?);
            }
            Self::Qdesign(own, places, rate) => heard.push(designed(own, bytes, (places, *rate))?),
            Self::Atrac(own, places, rate) => {
                let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
                heard.push(laid(places, frame.samples, *rate)?);
            }
            Self::Nellymoser(own, rate) => {
                let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
                heard.push(laid(one_or_two(1), frame.samples, *rate)?);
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
            Self::Plain(own, rate) => heard.push(plain(own, *rate, bytes)?),
            #[cfg(feature = "aac")]
            Self::Aac(own) => {
                let frame = own.frame(bytes);
                let places: Vec<_> = frame.places.iter().map(|own| of_aac(*own)).collect();
                heard.push(laid(&places, frame.samples, frame.rate)?);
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
        let all =
            Share::new(one_or_two(frame.channels), SIDE, SIDE, false).mix_all(frame.samples)?;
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

/// So many packets at the most is one looked for that decoding can begin with. In files of Windows' lossless sound it is one of about four.
const BACK: usize = 64;

/// The same of xHE-AAC. Its makers' files have one in 50, but a free encoder (Ittiam's `xaacenc`) has only the first unless it is asked for more, and then all
/// before what is wanted has to be decoded. So many are three minutes at 48,000 samples a second, and take 1.1 s on a desktop of 2015 (i7-6700T: 0.27 ms each), where
/// the player waits for 3 s. Further on in such a file a jump is silent until the next one: nobody would wait for more.
#[cfg(feature = "aac")]
const BACK_OF_AAC: usize = 4096;

/// The same of Intel Music Coder and Indeo Audio. In 27 real files one in 52 packets or more has levels of its own, and in one file only one in 346: this is the next
/// power of two.
const BACK_OF_INTEL: usize = 512;

/// How many packets of Intel's: each is heard together with the one before.
const LEAD_OF_INTEL: usize = 1;

/// The decoder of Intel's two, which have one channel or two.
fn intel(track: &Track, kind: paranoid_imc::Kind) -> Option<Voice> {
    let said = track.sound?;
    let channels = u16::try_from(said.channels).ok()?;
    let own = paranoid_imc::Decoder::new(kind, said.rate, channels).ok()?;
    Some(Voice::Intel(Box::new(own), one_or_two(channels.into()), said.rate))
}

/// How loud the centre and the sides are in two channels, where the film does not say: the root of a half, which
/// is what ITU-R BS.775 has for it.
pub(crate) const SIDE: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// How many packets of Speex come before the first that is wanted: a second, where a packet has one frame as in most files. A voice is as good as the same
/// after 10, but a buzz that does not change goes on as it began. It takes some ms.
const LEAD_OF_SPEEX: usize = 50;
const _: () = assert!(paranoid_speex::LEAD == 50, "it needs so many");

/// How much of the voices of `RealAudio` comes before the first that is wanted, in samples, as a packet may have one frame or many. 28.8 needs the most, as its
/// filters are found from the sound before: its decoder asks for 150 frames of 160. The others ask for less: 14.4 for 100 of 160, and Sipro for 30 of up to
/// 480 or 60 of 160. All of it takes some thousandths of a second, so that they have the same.
const LEAD_OF_SPEECH: u32 = 150 * 160;

/// How many packets of Cook: a frame reaches into the next.
const LEAD_OF_COOK: usize = 1;

/// How many packets of DSD: a sample is made of the seven bytes before it as well.
const LEAD_OF_DSD: usize = 1;
const _: () = assert!(paranoid_dsd::LEAD == 1, "it needs so many");

/// How many packets of Musepack: of version 7 its levels are told as differences, and up to so many frames may pass until all were told anew; and one of
/// version 8 is heard together with the one before.
const LEAD_OF_SEVEN: usize = 32;
const LEAD_OF_EIGHT: usize = 1;
const _: () = assert!(paranoid_musepack::LEAD_SEVEN == 32, "it needs so many");
const _: () = assert!(paranoid_musepack::LEAD_EIGHT == 1, "it needs so many");

/// How many packets of Nellymoser: each half of a block is heard together with the one before.
const LEAD_OF_NELLYMOSER: usize = 1;

/// How many packets of GSM come before the first that is wanted: a voice is made of what was heard up to 120 samples ago, and its filters go on from
/// there. A packet has 160 samples or 320.
const LEAD_OF_GSM: usize = 25;

/// How many packets of AMR come before the first that is wanted: a voice is made of what was heard before, and mostly 30 dB closer to it by then.
#[cfg(feature = "amr")]
const LEAD_OF_AMR: usize = 8;
#[cfg(feature = "amr")]
const _: () = assert!(paranoid_amr::LEAD == 8, "it needs so many");

/// The frames of a packet of FLAC, which has one of them in most files.
fn flac(own: &mut paranoid_flac::Decoder, bytes: &[u8]) -> Result<Vec<Heard>, Reason> {
    let mut heard = Vec::new();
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
    Ok(heard)
}

/// A frame of Apple's lossless sound.
fn alac(own: &mut paranoid_alac::Decoder, bytes: &[u8]) -> Result<Heard, Reason> {
    let (rate, depth) = (own.info().rate, own.info().depth);
    let frame = own.frame(bytes);
    let places: Vec<_> = frame.places.iter().map(|own| of_alac(*own)).collect();
    let samples = parts(frame.samples, depth)?;
    let all = Share::new(&places, SIDE, SIDE, false).mix_all(&samples)?;
    Ok(Heard { rate, all, at: None })
}

fn true_audio(track: &Track) -> Option<paranoid_tta::Decoder> {
    let own = track.setup(*b"priv").and_then(|own| paranoid_tta::Decoder::new(own).ok());
    // Matroska may have no more than what it says of every sound.
    own.or_else(|| {
        let own = track.sound?;
        let info = paranoid_tta::Info {
            channels: usize::try_from(own.channels).ok()?,
            rate: own.rate,
            depth: own.bits,
        };
        paranoid_tta::Decoder::of(info).ok()
    })
}

/// `RealAudio`, whose track has a head of its own.
/// The sound of a packet, for speakers at these places, which is heard where the film has the packet.
fn laid(places: &[Place], samples: &[f32], rate: u32) -> Result<Heard, Reason> {
    let all = Share::new(places, SIDE, SIDE, false).mix_all(samples)?;
    Ok(Heard { rate, all, at: None })
}

/// Sony's own files and WAV have what WAV says of a format, in which the size of a frame comes after 12 bytes and what is the codec's after 18. `RealMedia`
/// has the codec's alone, and one frame in a packet.
fn atrac(track: &Track, first: Option<u32>) -> Option<Voice> {
    /// Where the size of a frame is, of two bytes: `nBlockAlign` of WAV's format.
    const SIZE: usize = 12;
    /// Where the codec's own begins: after the 18 bytes that every such format has.
    const OWN: usize = 18;
    let said = track.sound?;
    let format = track.setup(*b"priv")?;
    let (size, setup) = if track.codec == paranoid_atrac::REAL {
        (usize::try_from(first?).ok()?, format)
    } else {
        let size = format.get(SIZE..)?.first_chunk()?;
        (u16::from_le_bytes(*size).into(), format.get(OWN..).unwrap_or_default())
    };
    let channels = usize::try_from(said.channels).ok()?;
    let format = paranoid_atrac::Format { codec: track.codec, channels, size, setup };
    let own = paranoid_atrac::Decoder::new(&format).ok()?;
    let places = speakers(speakers_of_sony(track.codec, format.setup, channels), channels);
    Some(Voice::Atrac(Box::new(own), places, said.rate))
}

fn real(track: &Track) -> Option<Voice> {
    let format = paranoid_realaudio::Format::read(track.setup(*b"priv")?)?;
    let own = paranoid_realaudio::Decoder::new(&format).ok()?;
    let places = speakers(own.speakers(), own.channels());
    Some(Voice::Real(Box::new(own), places, format.rate))
}

fn one_bit(track: &Track) -> Option<Voice> {
    use paranoid_dsd::Form::{Packed, Plain};
    let said = track.sound?;
    let form = if track.codec == *b"DST " { Packed } else { Plain };
    let own = paranoid_dsd::Decoder::new(form, said.channels, said.rate).ok()?;
    Some(Voice::Dsd(Box::new(own), of_disc(said.channels), said.rate))
}

/// A frame of TTA.
fn tta(own: &mut paranoid_tta::Decoder, bytes: &[u8]) -> Result<Heard, Reason> {
    let (rate, depth) = (own.info().rate, own.info().depth);
    // (How long the last one is, a Matroska may not say.)
    let frame = own.frame(bytes, None).map_err(|_error| Reason::TooMuch)?;
    let places: Vec<_> = frame.places.iter().map(|own| of_tta(*own)).collect();
    let samples = parts(frame.samples, depth)?;
    let all = Share::new(&places, SIDE, SIDE, false).mix_all(&samples)?;
    Ok(Heard { rate, all, at: None })
}

impl Slow {
    fn next(&mut self, bytes: &[u8]) -> Result<Option<Raw<'_>>, Reason> {
        match self {
            Self::Monkey(own) => {
                let (channels, depth) = (own.info().channels, own.info().depth);
                let Some(piece) = own.next(bytes).map_err(|_error| Reason::TooMuch)? else {
                    return Ok(None);
                };
                // (Of more than eight channels nobody says where they are.)
                let places = if piece.places.is_empty() {
                    (0..channels).map(|own| further(u8::from(own % 2 > 0))).collect()
                } else {
                    piece.places.iter().map(|own| of_ape(*own)).collect()
                };
                let samples = match piece.samples {
                    paranoid_ape::Samples::Whole(own) => Samples::Whole(own, depth),
                    paranoid_ape::Samples::Real(own) => Samples::Real(own),
                };
                Ok(Some(Raw { places, samples }))
            }
            Self::Musepack(own) => {
                let places = one_or_two(own.info().channels).to_vec();
                let frame = own.next(bytes);
                Ok(frame.map(|own| Raw { places, samples: Samples::Real(own.samples) }))
            }
        }
    }
}

impl Pieces {
    fn new(own: Slow) -> Self {
        Self { own, bytes: Vec::new() }
    }

    /// Whether each frame has all that it needs, so that one before what is wanted need not be decoded.
    pub(crate) fn is_alone(&self) -> bool {
        matches!(self.own, Slow::Monkey(_))
    }

    /// From here on this frame is decoded, that has so many samples of each channel.
    pub(crate) fn begin(&mut self, bytes: Vec<u8>, long: u32) {
        self.bytes = bytes;
        match &mut self.own {
            Slow::Monkey(own) => own.begin(long),
            Slow::Musepack(own) => own.begin(long),
        }
    }

    /// The next piece that does not end within so many samples, and how many samples there were before it. None where the frame ends.
    pub(crate) fn next(&mut self, before: usize) -> Result<Option<(usize, Vec<Both>)>, Reason> {
        let mut passed = 0_usize;
        while let Some(Raw { places, samples }) = self.own.next(&self.bytes)? {
            let all = match samples {
                Samples::Whole(own, _) => own.len(),
                Samples::Real(own) => own.len(),
            };
            let end = passed.saturating_add(all.checked_div(places.len()).unwrap_or(0));
            if end <= before {
                passed = end;
                continue;
            }
            let share = Share::new(&places, SIDE, SIDE, false);
            let all = match samples {
                Samples::Whole(own, depth) => share.mix_all(&parts(own, depth)?)?,
                Samples::Real(own) => share.mix_all(own)?,
            };
            return Ok(Some((passed, all)));
        }
        Ok(None)
    }
}

impl WavPack {
    fn decode(&mut self, bytes: &[u8]) -> Result<Heard, Reason> {
        // (What Matroska leaves begins with how many samples there are: by these letters that would be more than any frame has.)
        let own = if bytes.starts_with(b"wvpk") { &mut self.whole } else { &mut self.short };
        let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
        let places: Vec<_> = frame.places.iter().map(|own| of_wavpack(*own)).collect();
        let share = Share::new(&places, SIDE, SIDE, false);
        let all = match frame.samples {
            paranoid_wavpack::Samples::Whole { depth, own } => {
                share.mix_all(&parts(own, depth)?)?
            }
            paranoid_wavpack::Samples::Real(own) => share.mix_all(own)?,
        };
        Ok(Heard { rate: frame.rate, all, at: None })
    }
}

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

/// Samples that are not compressed, at the rate that the film says if they do not say it.
fn plain(own: &mut paranoid_pcm::Decoder, rate: u32, bytes: &[u8]) -> Result<Heard, Reason> {
    let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
    let places: Vec<_> = frame.places.iter().map(|own| of_plain(*own)).collect();
    let share = Share::new(&places, SIDE, SIDE, false);
    let all = match frame.samples {
        paranoid_pcm::Samples::Whole { depth, own } => share.mix_all(&parts(own, depth)?)?,
        paranoid_pcm::Samples::Real(own) => share.mix_all(own)?,
        _ => return Err(Reason::Unsupported),
    };
    Ok(Heard { rate: frame.rate.unwrap_or(rate), all, at: None })
}

/// A packet of Speex, for one ear or two.
fn speex(own: &mut paranoid_speex::Decoder, bytes: &[u8]) -> Result<Heard, Reason> {
    let (rate, places) = (own.rate(), one_or_two(own.channels()));
    let frame = own.frame(bytes).map_err(|_error| Reason::TooMuch)?;
    let all = Share::new(places, SIDE, SIDE, false).mix_all(frame.samples)?;
    Ok(Heard { rate, all, at: None })
}

/// Where the channels of DSD are, by how many there are (DSDIFF 1.5, 3.2.2, and Sony's DSF 1.01).
fn of_disc(channels: u32) -> &'static [Place] {
    use Place::{BackLeft, BackRight, Center, Left, Low, Right};
    match channels {
        1 => &[Center],
        2 => &[Left, Right],
        3 => &[Left, Right, Center],
        4 => &[Left, Right, BackLeft, BackRight],
        5 => &[Left, Right, Center, BackLeft, BackRight],
        _ => &[Left, Right, Center, Low, BackLeft, BackRight],
    }
}

/// Where the channels are of what never has more than two.
fn one_or_two(channels: usize) -> &'static [Place] {
    if channels == 1 { &[Place::Center] } else { &[Place::Left, Place::Right] }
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

/// The same bits for sound of Sony's: what a WAV file says, and for `ATRAC3plus` that does not say it what its number of channels means. Of four and of
/// seven the last is behind the listener, and not where files have it mostly.
fn speakers_of_sony(codec: [u8; 4], setup: &[u8], channels: usize) -> u32 {
    /// Left, right, center, and behind.
    const FOUR: u32 = 0x107;
    /// Left, right, center, low, two at the back, and one between those.
    const SEVEN: u32 = 0x13F;
    if codec != paranoid_atrac::PLUS {
        return 0;
    }
    // (After two bytes that say how many bits of a sample are used.)
    let told =
        setup.get(2..).and_then(<[u8]>::first_chunk).map_or(0, |own| u32::from_le_bytes(*own));
    match channels {
        _ if told != 0 => told,
        4 => FOUR,
        7 => SEVEN,
        _ => 0,
    }
}

/// The sound of all packets that a sample of a film has.
fn designed(
    own: &mut paranoid_qdm::Decoder,
    packets: &[u8],
    (places, rate): (&[Place], u32),
) -> Result<Heard, Reason> {
    // (What is damaged is silent there, and there is no more to be told of it here.)
    let frame = own.frame(packets).map_err(|_error| Reason::TooMuch)?;
    laid(places, frame.samples, rate)
}

/// Where so many channels are to be heard, by those bits. If they do not say it of each, it is as files have so many mostly.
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

/// Whole numbers of so many bits as parts of the loudest there is, which is 1. One that is beyond them is the loudest: it would come out on the other side.
pub(crate) fn parts(own: &[i32], depth: u32) -> Result<Vec<f32>, Reason> {
    let up = 32_u32.checked_sub(depth).filter(|own| *own < 32).ok_or(Reason::Damaged)?;
    let (least, most) = (i32::MIN.wrapping_shr(up), i32::MAX.wrapping_shr(up));
    let mut all = Vec::new();
    all.try_reserve_exact(own.len()).map_err(|_error| Reason::TooMuch)?;
    all.extend(own.iter().map(|own| {
        // As two halves, of which a float has every value: so it is rounded once, where they are added.
        let [first, second, third, fourth] =
            (*own).clamp(least, most).wrapping_shl(up).to_be_bytes();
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
places!(of_tta, paranoid_tta, [SideLeft, SideRight],);
places!(of_ape, paranoid_ape, [SideLeft, SideRight],);
places!(
    of_wavpack, paranoid_wavpack, [SideLeft, SideRight],
    From::NearLeft => Place::LeftOfCenter,
    From::NearRight => Place::RightOfCenter,
    From::Further(own) => further(own)
);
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
        // A decoder may give more than it says: that is as loud as can be, and on its own side.
        let beyond = parts(&[8_388_608, 12_000_000, -8_388_609, i32::MIN], 24).unwrap();
        assert!(beyond[..2].iter().all(|own| *own > 0.99), "{beyond:?}");
        assert_eq!(beyond[2..], [-1.0, -1.0]);
        assert_eq!(parts(&[1], 0), Err(Reason::Damaged));
        assert_eq!(parts(&[1], 33), Err(Reason::Damaged));
    }

    #[test]
    fn the_last_of_four_and_of_seven_is_behind_with_sony() {
        let of = |setup: &[u8], count| {
            speakers(speakers_of_sony(paranoid_atrac::PLUS, setup, count), count)
        };
        assert_eq!(of(&[], 1), [Place::Center]);
        for count in [2, 3, 6, 8] {
            assert_eq!(of(&[], count), ORDER[..count]);
        }
        assert_eq!(of(&[], 4), [Place::Left, Place::Right, Place::Center, Place::BackCenter]);
        assert_eq!(of(&[], 7)[..6], ORDER[..6]);
        assert_eq!(of(&[], 7)[6], Place::BackCenter);
        // Two at the front and two at the back, as a WAV file may say.
        let quad = [Place::Left, Place::Right, Place::BackLeft, Place::BackRight];
        assert_eq!(of(&[0, 8, 0x33, 0, 0, 0], 4), quad);
        assert_eq!(speakers_of_sony(paranoid_atrac::THREE, &[1; 14], 2), 0);
    }
}
