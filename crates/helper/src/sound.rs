//! The sound of a film: which is heard when, decoding it, and making two channels of it.
//!
//! Places are counted in samples from the beginning of the film, whatever its track begins with.

use std::collections::VecDeque;
use std::error::Error;
use std::fs::File;
use std::io::{ErrorKind, Read as _, Write as _};
use std::mem;
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::sync::atomic::AtomicBool;

use capstan_talk::{BLOCK, BLOCK_BYTES, LENGTH, Language, Listen, Rate, Reason, Told};
use paranoid_ac3::Place;
use paranoid_film::{Film, Kind};

use crate::contained;
use crate::halves::Halves;
use crate::index::{Index, Most};
use crate::stream::Next;
use crate::voice::{After, Heard, Voice};

/// Left and right, at one moment.
pub(crate) type Both = [f32; 2];

/// The most bytes that are decoded at once. The largest are of what is not compressed or without loss: 65,535 samples, which is all that
/// a frame of FLAC can have, of 8 channels with 4 bytes each, make 2 MB. (Of the others none has more than some 36 KB.) What a file has
/// beyond that is no sound.
const PACKET: u32 = 2 << 20;

/// The same for what is decoded in pieces: Musepack may have 7 minutes in a packet, which are 19 MB at the 350 kbit/s of its best.
const LONG_PACKET: u32 = 32 << 20;

/// And where a film is in packets, the most that they are spread over, with those of the pictures between them: a second of
/// the fastest there are, Blu-ray's 48 Mbit/s and as much again.
const SPREAD: u32 = 12 << 20;

/// The most packets that are decoded for one block. The shortest are of Opus and have 120 samples: with those that come
/// before the first after a jump that makes 235. A file whose times make no sense gets silence, and not a helper that
/// never answers.
const PACKETS: usize = 256;

/// So often is the index of a long film read on for one packet: 256 KB or more each time, so that it is [`SPREAD`].
const STEPS: u32 = 48;

/// In a long film, a window begins at least so many seconds before what is wanted: more than all that leads to it, which is half
/// a second of Opus, or 13 frames of others, whose longest have 72 ms.
const BEFORE: i64 = 1;

/// The same of xHE-AAC, which begins at one of some 50 frames: with the 13 that is 2.7 seconds at 48,000 samples a second, and twice that at 24,000. Others are not
/// to pay for it: a second of a film can be megabytes. Of Intel's sound, 346 packets were the most in a real film, which are two seconds at 44,100.
const BEFORE_FAR: i64 = 6;

/// So many packets are decoded to learn how many samples a second there are. That an HE-AAC film has twice as many as
/// its file says is told by the first frame that has high sounds: the first, or the one after.
const FIRST: usize = 3;

/// So many thousandths of a second may a packet's time be off before it is believed that something is missing
/// or there twice. Some files count in thousandths or coarser, and sound put together by such times would crackle.
const LOOSE: i64 = 5;

/// Sound that was decoded, and the place of its first sample.
struct Piece {
    from: i64,
    all: Vec<Both>,
}

impl Piece {
    fn end(&self) -> i64 {
        self.from.saturating_add(i64::try_from(self.all.len()).unwrap_or(i64::MAX))
    }
}

pub(crate) struct Sound<'a> {
    index: Index<'a>,
    track: usize,
    /// What the player is told of it.
    its: capstan_talk::Track,
    rate: Rate,
    /// Units of time in a second, over so many.
    second: (u32, u32),
    /// What is put before the sound and is not to be heard is taken off all times in whole units of them. This is what that was too much.
    late: i64,
    /// The first place that is heard, and the first after the film if the file says.
    heard: (i64, Option<i64>),
    voice: Voice,
    /// Between that and [`Sound::rate`].
    halves: Halves,
    /// The packet that is decoded next.
    next: usize,
    /// So many more packets than [`PACKETS`] may be decoded for the next block, as it was begun so far before what is wanted.
    behind: usize,
    /// Where what was decoded last ends. None where nothing was that goes before.
    end: Option<i64>,
    /// How many bytes the decoder was given since the place it was sent to.
    given: u64,
    /// Of the packets that these were in, from the one on that the last frame began in: before how many bytes each begins, and when
    /// it is heard. That is the time of the first frame that begins in it, and None once that frame was there.
    begun: VecDeque<(u64, Option<i64>)>,
    /// Decoded, and not all given out.
    ready: VecDeque<Piece>,
    /// Where the block begins that would go on from the last one.
    at: Option<i64>,
    /// The last block is silent only as decoding has not come so far yet.
    is_late: bool,
}

impl<'a> Sound<'a> {
    /// Reads the index. `wanted` is the number of a track among those that can be played, or none for the one that is meant for all.
    pub(crate) fn read(file: &'a File, length: u64, wanted: Option<u8>) -> Result<Self, Reason> {
        Self::read_most(file, length, wanted, Most::default())
    }

    /// The same, but it says how much of a film in packets is read.
    fn read_most(
        file: &'a File,
        length: u64,
        wanted: Option<u8>,
        most: Most,
    ) -> Result<Self, Reason> {
        let (index, problem) = Index::open(file, length, most)?;
        let tracks = index.film().tracks();
        let Chosen { at: track, number, count, mut voice } = match chosen(index.film(), wanted) {
            Ok(own) => own,
            Err(reason) => {
                return Err(problem.filter(|_| tracks.is_empty()).unwrap_or(reason));
            }
        };
        let own = tracks.get(track).ok_or(Reason::Damaged)?;
        let (second, starts, ends) = (own.second, own.starts, own.ends);
        let language = own.language.and_then(Language::new);
        let said = own.sound.map_or(0, |own| own.rate);
        let rate = first_rate(&index, track, &mut voice).filter(|own| Halves::new(*own).is_some());
        let (halves, rate) = Halves::new(rate.unwrap_or(said)).ok_or(Reason::Unsupported)?;
        if let Voice::Stream(own) = &mut voice {
            own.open(|from, long, bytes| index.load_part((track, 0), (from, long), bytes))?;
        }
        if matches!(voice, Voice::Pieces(_) | Voice::Stream(_)) && halves.from() != rate.get() {
            // Of those nobody has files.
            return Err(Reason::Unsupported);
        }
        let is_alone = !tracks.iter().any(|own| own.kind == Kind::Picture);
        let its = capstan_talk::Track { rate, number, count, language, is_alone };
        let heard = (place(starts, second, rate), ends.map(|own| place(own, second, rate)));
        // In nanoseconds.
        let before = i64::try_from(own.before).unwrap_or(0);
        let before = place(before, (1_000_000_000, 1), rate);
        let late = place(time(before, second, rate), second, rate).saturating_sub(before);
        let own = Self {
            index,
            track,
            its,
            rate,
            second,
            late,
            heard,
            voice,
            halves,
            next: 0,
            behind: 0,
            end: None,
            given: 0,
            begun: VecDeque::new(),
            ready: VecDeque::new(),
            at: None,
            is_late: false,
        };
        Ok(own)
    }

    pub(crate) fn track(&self) -> capstan_talk::Track {
        self.its
    }

    /// The first place after all that is heard.
    pub(crate) fn end(&mut self) -> Result<u64, Reason> {
        let ends = if let Some(own) = self.heard.1 {
            own
        } else {
            let last = self.index.find(self.track, i64::MAX, &AtomicBool::new(false), &|| ());
            let (last, _) = last.map_err(|reason| reason.unwrap_or(Reason::Damaged))?;
            let sample = self.index.film().sample(self.track, last).ok_or(Reason::Damaged)?;
            self.place(sample.until.unwrap_or(sample.shown))
        };
        u64::try_from(ends).map_err(|_before| Reason::Damaged)
    }

    /// Answers until the player goes away.
    pub(crate) fn serve(
        &mut self,
        talk: &mut UnixStream,
        shared: &File,
    ) -> Result<(), Box<dyn Error>> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(BLOCK_BYTES)?;
        loop {
            let mut message = [0; LENGTH];
            match talk.read_exact(&mut message) {
                Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(()),
                own => own?,
            }
            let asked = Listen::read(&message)?;
            // What goes wrong with a block costs that block.
            let block = contained(|| self.block(asked.from)).unwrap_or_else(|_reason| {
                self.at = None;
                Vec::new()
            });
            bytes.clear();
            bytes.extend(block.iter().flatten().flat_map(|own| own.to_le_bytes()));
            bytes.resize(BLOCK_BYTES, 0);
            shared.write_all_at(&bytes, 0)?;
            talk.write_all(
                &Told::Block { number: asked.number, is_partial: self.voice.is_partial() }.write(),
            )?;
        }
    }

    /// [`BLOCK`] samples of both channels, from a place on. Silence where the film has nothing.
    pub(crate) fn block(&mut self, from: u64) -> Result<Vec<Both>, Reason> {
        let long = i64::try_from(BLOCK).unwrap_or(i64::MAX);
        // Beyond any film, where a sum could go too far.
        let from = i64::try_from(from).unwrap_or(i64::MAX).min(i64::MAX.saturating_sub(long));
        let until = from.saturating_add(long);
        let mut block = Vec::new();
        block.try_reserve_exact(BLOCK).map_err(|_error| Reason::TooMuch)?;
        block.resize(BLOCK, Both::default());
        if self.at != Some(from) {
            self.go(from)?;
        }
        self.at = Some(until);
        self.is_late = false;
        let mut packets = 0..PACKETS.saturating_add(mem::take(&mut self.behind));
        loop {
            while let Some(piece) = self.ready.front().filter(|own| own.from < until) {
                self.lay(piece, from, &mut block);
                if piece.end() > until {
                    return Ok(block);
                }
                self.ready.pop_front();
            }
            // The next piece is of a later block.
            if !self.ready.is_empty() || packets.next().is_none() || !self.decode()? {
                return Ok(block);
            }
        }
    }

    /// Puts as much of a piece as belongs there into a block, and as is meant to be heard.
    fn lay(&self, piece: &Piece, from: i64, block: &mut [Both]) {
        let (starts, ends) = self.heard;
        let until = from.saturating_add(i64::try_from(block.len()).unwrap_or(i64::MAX));
        let first = from.max(piece.from).max(starts);
        let last = until.min(piece.end()).min(ends.unwrap_or(i64::MAX));
        let count = |own: i64| usize::try_from(own).unwrap_or(0);
        let long = count(last.saturating_sub(first));
        let to = block.iter_mut().skip(count(first.saturating_sub(from)));
        let own = piece.all.iter().skip(count(first.saturating_sub(piece.from)));
        for (to, own) in to.zip(own).take(long) {
            *to = *own;
        }
    }

    /// Whether the last block has to be asked for again, as decoding has not come so far yet: each time it does.
    pub(crate) fn is_late(&self) -> bool {
        self.is_late
    }

    /// What this one learns of where to begin in a stream, another of the same file knows too from now on.
    pub(crate) fn share(&mut self, other: &Self) {
        if let (Voice::Stream(own), Voice::Stream(other)) = (&mut self.voice, &other.voice) {
            own.share(other);
        }
    }

    /// Decodes a stream from where it is, up to what is wanted.
    fn flow(&mut self) -> Result<bool, Reason> {
        let wanted = self.wanted();
        let Voice::Stream(own) = &mut self.voice else { return Ok(false) };
        let (index, track) = (&self.index, self.track);
        let read =
            |from, long, bytes: &mut Vec<u8>| index.load_part((track, 0), (from, long), bytes);
        match own.next(wanted, read)? {
            Next::Sound(from, all) => self.ready.push_back(Piece { from, all }),
            Next::Late => self.is_late = true,
            Next::End => {}
        }
        Ok(!self.ready.is_empty())
    }

    /// Begins anew, some packets before a place: a decoder needs those for the first that is wanted.
    fn go(&mut self, from: i64) -> Result<(), Reason> {
        if let Voice::Stream(own) = &mut self.voice {
            self.ready.clear();
            own.go(from);
            return Ok(());
        }
        self.voice.reset();
        self.halves.reset();
        (self.given, self.begun) = (0, VecDeque::new());
        self.ready.clear();
        self.end = None;
        let lead = self.voice.lead();
        let time = time(
            from.saturating_sub(lead.samples.saturating_add(self.halves.lead()).into()),
            self.second,
            self.rate,
        );
        let is_long = self.index.is_long();
        let mut find = |time| {
            let found = self.index.find(self.track, time, &AtomicBool::new(false), &|| ());
            found.map(|own| own.0).map_err(|reason| reason.unwrap_or(Reason::Damaged))
        };
        if is_long {
            // The window has to have the packets before it too.
            let before = if self.voice.begins_seldom() { BEFORE_FAR } else { BEFORE };
            let second = i64::from(self.second.0).checked_div(self.second.1.into()).unwrap_or(0);
            find(time.saturating_sub(second.saturating_mul(before)))?;
        }
        let own = find(time)?;
        // One more, as a time that was rounded may tell of the one after.
        self.next = own.saturating_sub(lead.packets.saturating_add(1));
        self.back_to_one_that_begins();
        if self.next > 0 {
            self.voice.land();
        }
        Ok(())
    }

    /// From the packet that is next back to one with which decoding can begin. If there is none near, it stays.
    fn back_to_one_that_begins(&mut self) {
        let mut bytes = Vec::new();
        let first = self.next.saturating_sub(self.voice.back());
        let begins = (first..=self.next).rev().find(|own| {
            let sample = self.index.film().sample(self.track, *own);
            let is_there = sample.is_some_and(|own| own.size <= most(&self.voice, false))
                && self.index.load(self.track, *own, &mut bytes).is_ok();
            is_there && self.voice.begins(&bytes)
        });
        let begins = begins.unwrap_or(self.next);
        self.behind = self.next.saturating_sub(begins);
        self.next = begins;
    }

    /// Where the sound of a packet is, by the time that the film has for it.
    fn place(&self, shown: i64) -> i64 {
        place(shown, self.second, self.rate).saturating_add(self.late)
    }

    /// When a frame is heard, if the file says it: of the first one that begins in a packet. The others follow it.
    fn time_of(&mut self, at: Option<u64>) -> Option<i64> {
        // Without a place, it is all of the packet that came last.
        let at = at.unwrap_or(u64::MAX);
        while self.begun.get(1).is_some_and(|own| own.0 <= at) {
            self.begun.pop_front();
        }
        self.begun.front_mut().and_then(|own| own.1.take())
    }

    /// How many samples the first packet is heard before its time: it ends where the second begins.
    fn early(&self, shown: i64, heard: &[Heard]) -> i64 {
        let Some(next) = self.index.film().sample(self.track, 1) else { return 0 };
        let long = heard.iter().map(|own| own.all.len()).fold(0, usize::saturating_add);
        let long = i64::try_from(long).unwrap_or(i64::MAX);
        self.place(shown).saturating_sub(self.place(next.shown).saturating_sub(long)).max(0)
    }

    /// The first place of the block that is wanted.
    fn wanted(&self) -> i64 {
        self.at.unwrap_or(0).saturating_sub(i64::try_from(BLOCK).unwrap_or(i64::MAX))
    }

    /// Whether a packet need not be decoded, as it ends before what is wanted. Only where that is known to the sample, and takes long: with others the
    /// decoder may want it for the next.
    fn is_passed(&self, own: usize) -> bool {
        let until = self.index.film().sample(self.track, own).and_then(|own| own.until);
        matches!(&self.voice, Voice::Pieces(own) if own.is_alone())
            && until.is_some_and(|own| self.place(own) <= self.wanted())
    }

    /// Decodes the next piece of a frame that is decoded in pieces, from what is wanted on. False where there is none.
    fn go_on(&mut self) -> Result<bool, Reason> {
        let wanted = self.wanted();
        let (Voice::Pieces(own), Some(end)) = (&mut self.voice, self.end) else { return Ok(false) };
        let before = usize::try_from(wanted.saturating_sub(end)).unwrap_or(0);
        let Some((passed, all)) = own.next(before)? else { return Ok(false) };
        let from = end.saturating_add(i64::try_from(passed).unwrap_or(i64::MAX));
        let piece = Piece { from, all };
        self.end = Some(piece.end());
        self.ready.push_back(piece);
        Ok(true)
    }

    /// Decodes the next packet. False where there is none.
    fn decode(&mut self) -> Result<bool, Reason> {
        if matches!(self.voice, Voice::Stream(_)) {
            return self.flow();
        }
        if self.go_on()? {
            return Ok(true);
        }
        let own = self.next;
        self.next = own.saturating_add(1);
        // As many as this one may be spread over. What is not found by then has silence, and is looked for with the next block.
        let mut steps = 0..STEPS;
        while self.index.film().sample(self.track, own).is_none() && self.index.read_on()? {
            if steps.next().is_none() {
                self.next = own;
                return Ok(false);
            }
        }
        if self.is_passed(own) {
            return Ok(true);
        }
        let packet = packet(&self.index, self.track, own, &mut self.voice)?;
        let Some(Packet { shown, size, heard }) = packet else { return Ok(false) };
        if matches!(self.voice, Voice::Pieces(_)) {
            self.end = Some(self.place(shown));
            return Ok(true);
        }
        self.begun.push_back((self.given, Some(shown)));
        self.given = self.given.saturating_add(size);
        let wanders = self.voice.wanders().map(|own| i64::try_from(own).unwrap_or(0));
        let early = match self.voice.early() {
            Some(own) => i64::try_from(own).unwrap_or(0),
            None if own == 0 && wanders.is_some() => self.early(shown, &heard),
            None => 0,
        };
        let early = early.saturating_add(self.halves.late());
        let film = self.index.film();
        let is_last = film.is_whole() && self.next >= film.count(self.track);
        // Where the next frame would be if nothing said so.
        let mut due = self.end.unwrap_or_else(|| self.place(shown).saturating_sub(early));
        let loose = i64::from(self.rate.get()).saturating_mul(LOOSE).checked_div(1000).unwrap_or(0);
        let loose = wanders.unwrap_or(loose);
        for Heard { rate, all, at } in heard {
            if let Some(shown) = self.time_of(at) {
                due = self.place(shown).saturating_sub(early);
            }
            // Sound at another rate would be too high or too low, and has no place here.
            if rate != self.halves.from() {
                continue;
            }
            let all = self.halves.go(all, is_last)?;
            let from = self.end.filter(|end| end.abs_diff(due) <= loose.unsigned_abs());
            let piece = Piece { from: from.unwrap_or(due), all };
            due = piece.end();
            self.end = Some(due);
            self.ready.push_back(piece);
        }
        Ok(true)
    }
}

struct Packet {
    /// When it is heard, in the track's units.
    shown: i64,
    /// Its bytes.
    size: u64,
    heard: Vec<Heard>,
}

/// The most bytes that a packet may have, or be spread over where the film is in packets itself.
fn most(voice: &Voice, is_packed: bool) -> u32 {
    if matches!(voice, Voice::Pieces(_)) {
        LONG_PACKET
    } else if is_packed {
        SPREAD
    } else {
        PACKET
    }
}

/// A packet, decoded. None where there is no such packet.
fn packet(
    index: &Index<'_>,
    track: usize,
    own: usize,
    voice: &mut Voice,
) -> Result<Option<Packet>, Reason> {
    let film = index.film();
    let Some(sample) = film.sample(track, own) else { return Ok(None) };
    let shown = sample.shown;
    let mut bytes = Vec::new();
    if sample.size > most(voice, film.is_packed()) {
        return Ok(Some(Packet { shown, size: 0, heard: Vec::new() }));
    }
    index.load(track, own, &mut bytes)?;
    if let Voice::Pieces(voice) = voice {
        // (In samples, as all times of its files are.)
        let ends = sample.until.or_else(|| film.tracks().get(track)?.ends);
        let long = ends.map(|own| own.saturating_sub(shown));
        voice.begin(bytes, long.and_then(|own| u32::try_from(own).ok()).unwrap_or(u32::MAX));
        return Ok(Some(Packet { shown, size: 0, heard: Vec::new() }));
    }
    // Where a film is in packets, frames go on from one into the next.
    let after = if film.is_whole() && own.saturating_add(1) >= film.count(track) {
        After::End
    } else if film.is_packed() {
        After::Rest
    } else {
        After::Packet
    };
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    Ok(Some(Packet { shown, size, heard: voice.decode(&bytes, after)? }))
}

/// Samples a second, by the first frames. None where they do not tell.
fn first_rate(index: &Index<'_>, track: usize, voice: &mut Voice) -> Option<u32> {
    if matches!(voice, Voice::Pieces(_) | Voice::Stream(_)) {
        // Its files say it, and its frames are long.
        return None;
    }
    let packets = (0..FIRST).map_while(|own| packet(index, track, own, voice).ok()?);
    packets.flat_map(|own| own.heard).map(|own| own.rate).max()
}

/// How much of each channel goes to the left and to the right.
pub(crate) struct Share(Vec<Both>);

impl Share {
    /// By where the speakers are, and how loud the film wants the centre and the sides. All of it is made
    /// less loud by so much that no sum can be louder than the loudest.
    pub(crate) fn new(places: &[Place], center: f32, surround: f32, is_two: bool) -> Self {
        // Two programmes, of which one is to be heard.
        if is_two {
            let own = |at| if at == 0 { [1.0; 2] } else { [0.0; 2] };
            return Self((0..places.len()).map(own).collect());
        }
        let has_front = places.contains(&Place::Left);
        let own = |place: &Place| match place {
            Place::Left | Place::LeftOfCenter | Place::WideLeft => [1.0, 0.0],
            Place::Right | Place::RightOfCenter | Place::WideRight => [0.0, 1.0],
            Place::Center if has_front => [center, center],
            Place::Center => [1.0, 1.0],
            Place::BackLeft
            | Place::SideLeft
            | Place::DirectLeft
            | Place::TopFrontLeft
            | Place::TopSideLeft => [surround, 0.0],
            Place::BackRight
            | Place::SideRight
            | Place::DirectRight
            | Place::TopFrontRight
            | Place::TopSideRight => [0.0, surround],
            Place::BackCenter | Place::Top | Place::TopFrontCenter => {
                [surround * HALF, surround * HALF]
            }
            // Left out, as small speakers cannot play it.
            Place::Low | Place::SecondLow => [0.0, 0.0],
        };
        let all: Vec<Both> = places.iter().map(own).collect();
        let [left, right] = all.iter().fold([0.0; 2], |sum: Both, own| add(sum, *own, 1.0));
        let most = left.max(right).max(1.0);
        Self(all.into_iter().map(|own| own.map(|own| own / most)).collect())
    }

    /// Of the samples of all channels for a time, and then for the next.
    pub(crate) fn mix_all(&self, samples: &[f32]) -> Result<Vec<Both>, Reason> {
        let times = samples.chunks_exact(self.0.len().max(1));
        let mut all = Vec::new();
        all.try_reserve_exact(times.len()).map_err(|_error| Reason::TooMuch)?;
        all.extend(times.map(|own| self.mix(own)));
        Ok(all)
    }

    fn mix(&self, samples: &[f32]) -> Both {
        let each = samples.iter().zip(&self.0);
        each.fold([0.0; 2], |sum, (own, share)| add(sum, *share, *own))
    }
}

/// What makes sound from between two speakers as loud as from one: the root of a half.
const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;

fn add([left, right]: Both, share: Both, times: f32) -> Both {
    let [own, other] = share;
    [own.mul_add(times, left), other.mul_add(times, right)]
}

/// The place of a time that is counted in the track's units.
fn place(time: i64, second: (u32, u32), rate: Rate) -> i64 {
    scaled(time, (second.1, rate.get()), (second.0, 1))
}

/// And back.
fn time(place: i64, second: (u32, u32), rate: Rate) -> i64 {
    scaled(place, (second.0, 1), (second.1, rate.get()))
}

/// Times both of `by`, and in as many parts as both of `over` say, to the nearest.
fn scaled(own: i64, by: (u32, u32), over: (u32, u32)) -> i64 {
    let all = i128::from(own).saturating_mul(by.0.into()).saturating_mul(by.1.into());
    let over = i128::from(over.0).saturating_mul(over.1.into()).max(1);
    let half = over.checked_div(2).unwrap_or(0);
    let near = all.saturating_add(half).checked_div_euclid(over).unwrap_or(0);
    i64::try_from(near).unwrap_or(if near < 0 { i64::MIN } else { i64::MAX })
}

/// The track that is to be heard.
struct Chosen {
    /// Among all of the film.
    at: usize,
    /// Among those that can be played, and how many of these there are.
    number: u8,
    count: u8,
    voice: Voice,
}

/// The sound with this number, among those that can be played; or, without one, that which is meant to be heard if nobody chooses, or the
/// first. One that is known to have nothing is not among them.
fn chosen(film: &Film, wanted: Option<u8>) -> Result<Chosen, Reason> {
    let is_empty = |own| film.is_whole() && film.count(own) == 0;
    let sounds = || film.tracks().iter().enumerate().filter(|(_, own)| own.kind == Kind::Sound);
    let sounds = || sounds().filter(|(at, _)| !is_empty(*at));
    let nothing = if sounds().next().is_some() { Reason::Unsupported } else { Reason::NoFilm };
    let first = |at| film.sample(at, 0).map(|own| own.size);
    let known =
        sounds().filter_map(|(at, own)| Some((at, own.is_default, Voice::new(own, first(at))?)));
    // (No film has more of them than a number has room for.)
    let known: Vec<_> = known.take(u8::MAX.into()).collect();
    let count = u8::try_from(known.len()).map_err(|_too_many| Reason::TooMuch)?;
    let meant = || known.iter().position(|own| own.1).unwrap_or(0);
    let which = wanted.map(usize::from).filter(|own| *own < known.len()).unwrap_or_else(meant);
    let number = u8::try_from(which).map_err(|_too_many| Reason::TooMuch)?;
    let (at, _, voice) = known.into_iter().nth(which).ok_or(nothing)?;
    Ok(Chosen { at, number, count, voice })
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
mod tests {
    use super::*;

    #[test]
    fn a_time_has_its_place_and_back() {
        let rate = Rate::new(48_000).unwrap();
        // Two seconds and two thousandths, of 24000 units in 1001 seconds.
        assert_eq!(place(48, (24_000, 1001), rate), 96_096);
        assert_eq!(time(96_096, (24_000, 1001), rate), 48);
        assert_eq!(place(-256, (48_000, 1), rate), -256);
        // Of thousandths, to the nearest.
        assert_eq!((place(33, (1000, 1), rate), time(1600, (1000, 1), rate)), (1584, 33));
        assert_eq!(place(i64::MAX, (1, u32::MAX), rate), i64::MAX);
        assert_eq!(place(i64::MIN, (1, u32::MAX), rate), i64::MIN);
    }

    fn mixed(places: &[Place], samples: &[f32]) -> Both {
        Share::new(places, 0.5, 0.25, false).mix(samples)
    }

    #[test]
    fn each_channel_is_heard_on_its_side() {
        use Place::{Center, Left, Low, Right, SideLeft, SideRight};
        let six = [Left, Center, Right, SideLeft, SideRight, Low];
        let share = |own: f32| own / 1.75;
        for (at, both) in [
            (0, [1.0, 0.0]),
            (1, [0.5, 0.5]),
            (2, [0.0, 1.0]),
            (3, [0.25, 0.0]),
            (4, [0.0, 0.25]),
            (5, [0.0, 0.0]),
        ] {
            let mut samples = [0.0; 6];
            samples[at] = 1.0;
            assert_eq!(mixed(&six, &samples), both.map(share), "{at}");
        }
        // As loud as it can be, and no louder.
        let [left, right] = mixed(&six, &[1.0; 6]);
        assert!((left - 1.0).abs() < 1e-6 && (right - 1.0).abs() < 1e-6);
    }

    #[test]
    fn one_or_two_channels_are_as_loud_as_they_were() {
        assert_eq!(mixed(&[Place::Center], &[0.5]), [0.5, 0.5]);
        assert_eq!(mixed(&[Place::Left, Place::Right], &[0.5, -0.25]), [0.5, -0.25]);
        // Two programmes: the first.
        let two = Share::new(&[Place::Left, Place::Right], 0.5, 0.5, true);
        assert_eq!(two.mix_all(&[0.5, -0.25, 0.125, 1.0]), Ok(vec![[0.5, 0.5], [0.125, 0.125]]));
    }

    /// A film of a minute, whose packets are far apart, as they are in a large file.
    fn file_of(bytes: &[u8]) -> File {
        let own = rustix::fs::memfd_create("film", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        let mut file = File::from(own);
        file.write_all(bytes).unwrap();
        file
    }

    #[test]
    fn sound_of_a_long_film_is_the_same_as_of_a_short_one() {
        is_the_same_as_of_a_short_one(&crate::index::tests::slow());
    }

    #[test]
    fn sound_of_a_long_matroska_is_the_same_as_of_a_short_one() {
        is_the_same_as_of_a_short_one(&crate::index::tests::slow_matroska());
    }

    fn is_the_same_as_of_a_short_one(bytes: &[u8]) {
        let file = file_of(bytes);
        let length = file.metadata().unwrap().len();
        let mut whole =
            Sound::read_most(&file, length, None, Most { short: u64::MAX, head: 0 }).unwrap();
        let mut long =
            Sound::read_most(&file, length, None, Most { short: 0, head: 1 << 20 }).unwrap();
        assert!(long.index.is_long() && !whole.index.is_long());
        assert_eq!(long.track(), whole.track());
        let block = u64::try_from(BLOCK).unwrap();
        let second = u64::from(whole.track().rate.get());
        for from in [0, 40, 41, 7, 55, 0, 23, 24] {
            for next in 0..3 {
                let at = from * second + 77 + next * block;
                let [own, wanted] = [&mut long, &mut whole].map(|own| own.block(at).unwrap());
                assert!(own == wanted, "{from} and {next}");
                assert!(wanted.iter().any(|own| own[0].abs() > 0.05), "{from} is silent");
            }
        }
        // Where a window begins there is nothing that leads to it, so that another is needed.
        for from in [40, 30, 50] {
            long.block(from * second).unwrap();
            let first = long.index.film().sample(long.track, 0).unwrap().shown;
            let units = u64::from(long.second.0) / u64::from(long.second.1);
            let at = u64::try_from(first).unwrap() * second / units + 77;
            assert!(at > second && at < from * second, "{from} has no window of its own");
            let [own, wanted] = [&mut long, &mut whole].map(|own| own.block(at).unwrap());
            assert!(own == wanted, "where the window for {from} begins");
        }
        // It ends as well.
        assert!(long.block(70 * second).unwrap().iter().flatten().all(|own| own.to_bits() == 0));
    }
}
