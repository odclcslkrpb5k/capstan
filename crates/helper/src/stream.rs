//! Shorten: a file that is one stream of bits, in which nothing says where anything is. So a jump is to decode from a place before it, of which some are
//! kept; and as that can be an hour of sound, it is done in parts, each short enough that the helper still answers.

use std::cell::RefCell;
use std::rc::Rc;

use capstan_talk::{BLOCK, Reason};
use paranoid_ac3::Place;
use paranoid_shorten::{Decoder, Error, Step};

use crate::sound::{Both, Share};
use crate::voice::{SIDE, parts};

/// Bytes that are read at once: a third of a second of a CD's sound, or more.
const PART: u64 = 1 << 16;

/// The longest head that is looked for: the program that made most of these files has as much room for what it copies, and less.
const LONGEST_HEAD: u64 = 1 << 20;

/// The most that is decoded for one question, in samples of all channels: some six minutes of a CD's sound, which took 0.4 s on a desktop of 2015 (i7-6700T: 396,288 times two
/// in 9.0 ms, median of 5). The player waits for 5 s, so a machine ten times slower still answers.
const MOST: u64 = 1 << 25;

/// What a step costs besides its samples, in the same unit: or a file with blocks of one sample could take a hundred times as long.
const STEP: u64 = 64;

/// The most places that are kept. Of 80 minutes they are 40 s apart, which is a jump of 40 ms at the most.
const PLACES: usize = 128;

/// All of them together may have so many bytes. (One is some thousands mostly, but a file can say that its blocks are long.)
const ROOM: usize = 64 << 20;

/// Places to go back to: how many samples there are before each, and a decoder that was there. The first is the beginning.
#[derive(Default)]
struct Places {
    all: Vec<(u64, Decoder)>,
    /// They are so many samples apart at the least.
    apart: u64,
    most: usize,
}

impl Places {
    fn begin(&mut self, decoder: Decoder) {
        let info = decoder.info();
        // What it may hold is less than what may be wanted for each channel at once.
        let each = decoder.most().saturating_mul(info.channels).max(1);
        self.most = ROOM.checked_div(each).unwrap_or(0).clamp(2, PLACES);
        self.apart = info.rate.into();
        if self.all.is_empty() {
            self.all.push((0, decoder));
        }
    }

    /// The last one that is not after so many samples.
    fn before(&self, time: u64) -> Option<&(u64, Decoder)> {
        let count = self.all.partition_point(|own| own.0 <= time);
        self.all.get(count.checked_sub(1)?)
    }

    fn keep(&mut self, time: u64, decoder: &Decoder) {
        let after = self.all.partition_point(|own| own.0 <= time);
        let is_near =
            |own: Option<&(u64, Decoder)>| own.is_some_and(|own| own.0.abs_diff(time) < self.apart);
        if is_near(after.checked_sub(1).and_then(|own| self.all.get(own)))
            || is_near(self.all.get(after))
        {
            return;
        }
        self.all.insert(after, (time, decoder.clone()));
        if self.all.len() > self.most {
            // Every other one goes.
            let mut is_kept = false;
            self.all.retain(|_| {
                is_kept = !is_kept;
                is_kept
            });
            self.apart = self.apart.saturating_mul(2);
        }
    }
}

/// What came of a question.
pub(crate) enum Next {
    /// Sound from a place on.
    Sound(i64, Vec<Both>),
    /// It has not come so far yet: ask again.
    Late,
    End,
}

/// Bytes of the file from a place on, as many as there are.
#[derive(Default)]
struct Bytes {
    from: u64,
    own: Vec<u8>,
    is_all: bool,
}

#[derive(Default)]
pub(crate) struct Stream {
    decoder: Option<Decoder>,
    /// How many samples of each channel it has given.
    time: u64,
    has_ended: bool,
    places: Rc<RefCell<Places>>,
    bytes: Bytes,
    share: Option<Share>,
}

impl Stream {
    /// Reads the head. `read` gives so many bytes of the stream from a place on, or as many as there are.
    pub(crate) fn open(
        &mut self,
        read: impl Fn(u64, u64, &mut Vec<u8>) -> Result<(), Reason>,
    ) -> Result<(), Reason> {
        let mut head = Vec::new();
        for long in [PART, LONGEST_HEAD] {
            read(0, long, &mut head)?;
            match Decoder::new(&head) {
                Ok(own) => {
                    if let Ok(mut places) = self.places.try_borrow_mut() {
                        places.begin(own.clone());
                    }
                    self.decoder = Some(own);
                    return Ok(());
                }
                Err(Error::Short) => {}
                Err(Error::Unknown) => return Err(Reason::Unsupported),
                Err(Error::OutOfMemory) => return Err(Reason::TooMuch),
            }
        }
        Err(Reason::Damaged)
    }

    /// Takes the places of another, who reads the same file, for its own: what one passes is known to both.
    pub(crate) fn share(&mut self, other: &Self) {
        self.places = Rc::clone(&other.places);
    }

    /// Goes to the last known place before so many samples, if that is nearer than where it is.
    pub(crate) fn go(&mut self, wanted: i64) {
        let wanted = u64::try_from(wanted).unwrap_or(0);
        if let Ok(places) = self.places.try_borrow()
            && let Some((time, decoder)) = places.before(wanted)
            && (self.time > wanted || self.time < *time)
        {
            self.decoder = Some(decoder.clone());
            (self.time, self.has_ended) = (*time, false);
        }
    }

    /// Some sound, that does not end before so many samples.
    pub(crate) fn next(
        &mut self,
        wanted: i64,
        read: impl Fn(u64, u64, &mut Vec<u8>) -> Result<(), Reason>,
    ) -> Result<Next, Reason> {
        let wanted = u64::try_from(wanted).unwrap_or(0);
        let Some(decoder) = &mut self.decoder else { return Ok(Next::End) };
        let mut all: Vec<Both> = Vec::new();
        let mut from = self.time;
        let mut spent = 0_u64;
        while !self.has_ended && all.len() < BLOCK {
            if spent >= MOST {
                // (Where some is there, it is given: then the next question goes on.)
                if all.is_empty() {
                    return Ok(Next::Late);
                }
                break;
            }
            let at = decoder.at();
            let skip = at.checked_sub(self.bytes.from).and_then(|own| usize::try_from(own).ok());
            let own = skip.and_then(|own| self.bytes.own.get(own..)).unwrap_or_default();
            let had = own.len();
            let depth = decoder.info().depth;
            match decoder.step(own, self.bytes.is_all && had > 0) {
                Step::Sound(frame) => {
                    let count = frame.samples.len().checked_div(frame.places.len()).unwrap_or(0);
                    let count = u64::try_from(count).unwrap_or(u64::MAX);
                    let cost = u64::try_from(frame.samples.len()).unwrap_or(u64::MAX);
                    spent = spent.saturating_add(cost).saturating_add(STEP);
                    self.time = frame.time.saturating_add(count);
                    if self.time > wanted {
                        if all.is_empty() {
                            from = frame.time;
                        }
                        let share = self.share.get_or_insert_with(|| {
                            let places: Vec<_> =
                                frame.places.iter().map(|own| place(*own)).collect();
                            Share::new(&places, SIDE, SIDE, false)
                        });
                        all.append(&mut share.mix_all(&parts(frame.samples, depth)?)?);
                    }
                    if let Ok(mut places) = self.places.try_borrow_mut() {
                        places.keep(self.time, decoder);
                    }
                }
                Step::More => {
                    // The most that it can want, if a part was not enough.
                    let most = u64::try_from(decoder.most()).unwrap_or(u64::MAX);
                    let is_part = u64::try_from(had).unwrap_or(u64::MAX) < PART;
                    let long = if is_part { PART } else { most.max(PART) };
                    let from = decoder.at();
                    read(from, long, &mut self.bytes.own)?;
                    let there = u64::try_from(self.bytes.own.len()).unwrap_or(u64::MAX);
                    (self.bytes.from, self.bytes.is_all) = (from, there < long);
                    spent = spent.saturating_add(there);
                    self.has_ended = there == 0;
                }
                Step::End { .. } => self.has_ended = true,
            }
        }
        if all.is_empty() {
            return Ok(Next::End);
        }
        Ok(Next::Sound(i64::try_from(from).unwrap_or(i64::MAX), all))
    }
}

fn place(own: paranoid_shorten::Place) -> Place {
    use paranoid_shorten::Place as Its;
    match own {
        Its::Left => Place::Left,
        Its::Right => Place::Right,
        Its::Center => Place::Center,
        Its::Low => Place::Low,
        Its::BackLeft => Place::BackLeft,
        Its::BackRight => Place::BackRight,
        Its::BackCenter => Place::BackCenter,
        Its::SideLeft => Place::SideLeft,
        Its::SideRight => Place::SideRight,
    }
}
