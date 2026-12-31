//! Where a film's samples are in its file. Films in MP4 say so in one place. Those in packets and in Matroska do not, and what they have is
//! found by going through all of them: a short one is read whole, and of a long one only what is around the place that is wanted (its window),
//! and it grows as the film goes on. A sample's number is only good for the window that it was found in.

use std::fs::File;
use std::sync::atomic::{AtomicBool, Ordering};

use capstan_talk::Reason;
use paranoid_film::{Film, Reader, Repaint, Shown};

use crate::film::{read, why_no_index};
use crate::old::REPAINT;

/// What is read at once where the index wants less, as it goes through a file from frame to frame.
const AT_ONCE: u64 = 256 << 10;

/// What a film without a table has at the most to be read whole: some 50 ms of work, and half a second of a slow disk.
const SHORT: u64 = 32 << 20;

/// So much of a long one is read from its beginning, to learn what tracks it has: a second of the fastest there are.
const HEAD: u64 = 6 << 20;

/// What is so many seconds later than all that is known is looked for in another place, and not come to by reading on.
const FAR: i64 = 10;

/// How much of a film without a table is read before it is looked at.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Most {
    pub(crate) short: u64,
    pub(crate) head: u64,
}

impl Default for Most {
    fn default() -> Self {
        Self { short: SHORT, head: HEAD }
    }
}

pub(crate) struct Index<'a> {
    file: &'a File,
    length: u64,
    /// All of the film, or what its beginning told of a long one.
    head: Reader,
    /// Around another place, if that is in use.
    window: Option<Reader>,
}

impl<'a> Index<'a> {
    /// Reads it as far as it goes, or enough of it; and says why it goes no further, if it is not whole for that.
    pub(crate) fn open(
        file: &'a File,
        length: u64,
        most: Most,
    ) -> Result<(Self, Option<Reason>), Reason> {
        let head = Reader::new(length, paranoid_film::Limits::default());
        let mut own = Self { file, length, head, window: None };
        let mut problem = None;
        while let Some(wanted) = own.head.wants() {
            if length > most.short && wanted.start >= most.head && own.has_ways() {
                break;
            }
            problem = own.feed()?;
        }
        Ok((own, problem.map(why_no_index)))
    }

    /// Of a DVD's subtitles in two files: all that the one with the times says, and the other one, where they lie.
    pub(crate) fn beside(file: &'a File, length: u64, times: &[u8]) -> Result<Self, Reason> {
        let head = Reader::beside(times, length, paranoid_film::Limits::default());
        Ok(Self { file, length, head: head.map_err(why_no_index)?, window: None })
    }

    /// Whether any time of it can be found without all that comes before.
    fn has_ways(&self) -> bool {
        (0..self.head.film().tracks().len()).any(|track| self.head.near(track, 0).is_some())
    }

    /// What is known now.
    pub(crate) fn film(&self) -> &Film {
        self.window.as_ref().unwrap_or(&self.head).film()
    }

    /// Whether only a part of it is known at a time.
    pub(crate) fn is_long(&self) -> bool {
        self.window.is_some() || !self.head.film().is_whole()
    }

    /// Reads a sample of a track.
    pub(crate) fn load(
        &self,
        track: usize,
        number: usize,
        bytes: &mut Vec<u8>,
    ) -> Result<(), Reason> {
        load((self.file, self.length), self.film(), (track, number), bytes)
    }

    /// Reads a change of a palette, or as much of it as means something.
    pub(crate) fn load_repaint(&self, own: Repaint, bytes: &mut Vec<u8>) -> Result<(), Reason> {
        read(self.file, own.at, u64::from(own.size).min(REPAINT), bytes)
    }

    /// Reads so many bytes of a sample from a place in it on, or as many as there are. Only of films that are not in packets.
    pub(crate) fn load_part(
        &self,
        (track, number): (usize, usize),
        (from, long): (u64, u64),
        bytes: &mut Vec<u8>,
    ) -> Result<(), Reason> {
        let sample = self.film().sample(track, number).ok_or(Reason::Damaged)?;
        let at = sample.at.saturating_add(from);
        let end = sample.at.saturating_add(sample.size.into()).min(self.length);
        read(self.file, at, end.saturating_sub(at).min(long), bytes)
    }

    /// Reads on by one step. What is wrong with the file ends what is known, and is said.
    fn feed(&mut self) -> Result<Option<paranoid_film::Error>, Reason> {
        feed((self.file, self.length), self.window.as_mut().unwrap_or(&mut self.head))
    }

    /// Reads on by one step. False if there is no more.
    pub(crate) fn read_on(&mut self) -> Result<bool, Reason> {
        if self.film().is_whole() {
            return Ok(false);
        }
        self.feed()?;
        Ok(true)
    }

    /// The number of the sample that is shown at a time, or of the first if that is later; and whether there is another window now, in
    /// which all numbers are others. `sign` is called between the steps. An error with no reason is that it was told to stop.
    pub(crate) fn find(
        &mut self,
        track: usize,
        time: i64,
        stop: &AtomicBool,
        sign: &dyn Fn(),
    ) -> Result<(usize, bool), Option<Reason>> {
        let mut is_moved = false;
        loop {
            let film = self.film();
            let shown = film.at(track, time);
            let is_done = match shown {
                // Until the next is known, it may be another that is shown.
                Shown::Sample(own) => {
                    film.is_whole()
                        || film.sample(track, own).is_some_and(|own| own.until.is_some())
                }
                Shown::Nothing => is_moved || self.window.is_none(),
                Shown::NotYet => film.is_whole(),
            };
            if is_done {
                let number = if let Shown::Sample(own) = shown { own } else { 0 };
                return Ok((number, is_moved));
            }
            if stop.load(Ordering::Acquire) {
                return Err(None);
            }
            let is_elsewhere = shown == Shown::Nothing || is_far(film, track, time);
            if !is_moved && is_elsewhere && self.go(track, time) {
                is_moved = true;
                continue;
            }
            sign();
            self.read_on()?;
        }
    }

    /// Takes another window. False if there is no way to find one.
    fn go(&mut self, track: usize, time: i64) -> bool {
        if self.window.is_some() && !is_far(self.head.film(), track, time) {
            self.window = None;
            return true;
        }
        let near = self.head.near(track, time);
        let is_there = near.is_some();
        if is_there {
            self.window = near;
        }
        is_there
    }

    /// The film around a time, for one look at it: the window in use stays. None if that has the time already, or there is no
    /// other. An error with no reason is that it was told to stop.
    pub(crate) fn aside(
        &self,
        track: usize,
        time: i64,
        stop: &AtomicBool,
    ) -> Result<Option<Reader>, Option<Reason>> {
        if !self.is_long() || matches!(self.film().at(track, time), Shown::Sample(_)) {
            return Ok(None);
        }
        let Some(mut near) = self.head.near(track, time) else { return Ok(None) };
        while near.film().at(track, time) == Shown::NotYet && !near.film().is_whole() {
            if stop.load(Ordering::Acquire) {
                return Err(None);
            }
            feed((self.file, self.length), &mut near)?;
        }
        Ok(Some(near))
    }

    /// Another reader of a long film, that begins around a time of a track. None if there is no way to find that.
    pub(crate) fn near(&self, track: usize, time: i64) -> Option<Reader> {
        self.head.near(track, time)
    }

    /// Reads on with that by one step, and says how many bytes these were.
    pub(crate) fn go_on(&self, reader: &mut Reader) -> Result<u64, Reason> {
        let wanted = reader.wants().map_or(0, |own| own.end.saturating_sub(own.start));
        feed((self.file, self.length), reader)?;
        Ok(wanted.max(AT_ONCE))
    }

    /// Reads a sample of what [`Self::aside`] or [`Self::near`] found.
    pub(crate) fn load_aside(
        &self,
        film: &Film,
        track: usize,
        number: usize,
        bytes: &mut Vec<u8>,
    ) -> Result<(), Reason> {
        load((self.file, self.length), film, (track, number), bytes)
    }
}

/// Whether a time is much later than all that is known of a track.
fn is_far(film: &Film, track: usize, time: i64) -> bool {
    let last = film.count(track).checked_sub(1).and_then(|own| film.sample(track, own));
    let second = film.tracks().get(track).map_or((1, 1), |own| own.second);
    let far = i64::from(second.0).saturating_mul(FAR).checked_div(second.1.into()).unwrap_or(0);
    time.saturating_sub(last.map_or(0, |own| own.shown)) > far
}

/// Gives a reader what it wants next. What is wrong with the file is no error here: it is as whole then as it will be.
fn feed(
    (file, length): (&File, u64),
    reader: &mut Reader,
) -> Result<Option<paranoid_film::Error>, Reason> {
    let Some(wanted) = reader.wants() else { return Ok(None) };
    let end = wanted.end.max(wanted.start.saturating_add(AT_ONCE)).min(length);
    let mut bytes = Vec::new();
    read(file, wanted.start, end.saturating_sub(wanted.start), &mut bytes)?;
    Ok(reader.give(&bytes).err())
}

/// Reads a sample of a track. It may lie past the end of a file that is cut off, and is then as long as there is of it.
fn load(
    (file, length): (&File, u64),
    index: &Film,
    (track, number): (usize, usize),
    bytes: &mut Vec<u8>,
) -> Result<(), Reason> {
    let sample = index.sample(track, number).ok_or(Reason::Damaged)?;
    let there = length.saturating_sub(sample.at).min(u64::from(sample.size));
    if !index.is_packed() {
        return read(file, sample.at, there, bytes);
    }
    // It lies in packets, among those of other tracks.
    let mut packets = Vec::new();
    read(file, sample.at, there, &mut packets)?;
    bytes.clear();
    match index.unpack(track, number, &packets, bytes) {
        Ok(()) | Err(paranoid_film::Error::Truncated) => Ok(()),
        Err(error) => Err(why_no_index(error)),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    fn bytes(film: &str) -> Vec<u8> {
        let digits: Vec<_> = film.chars().filter_map(|own| own.to_digit(16)).collect();
        digits.chunks(2).map(|two| u8::try_from(two[0] << 4 | two[1]).unwrap()).collect()
    }

    /// So many packets with nothing in them after each of the film.
    const EMPTY: usize = 60;

    /// The film of [`slow`] in Matroska, without cues, and half a megabyte of nothing before each of its clusters.
    pub(crate) fn slow_matroska() -> Vec<u8> {
        /// What a cluster begins with.
        const CLUSTER: [u8; 4] = [0x1F, 0x43, 0xB6, 0x75];
        /// So much is nothing: what is so called, and how long it is in 8 bytes.
        const LONG: u32 = 1 << 19;
        let mut nothing = vec![0xEC, 1, 0, 0, 0];
        nothing.extend(LONG.to_be_bytes());
        let head = vec![0; usize::try_from(LONG).unwrap()];
        nothing.extend(head);
        let film = bytes(include_str!("../films/slow.mkv.hex"));
        let mut all = Vec::new();
        for (at, own) in film.iter().enumerate() {
            if film[at..].starts_with(&CLUSTER) {
                all.extend(&nothing);
            }
            all.push(*own);
        }
        all
    }

    /// 60 greys, one a second, with a tone that rises; and as large as a film of that length may well be.
    pub(crate) fn slow() -> Vec<u8> {
        let bytes = bytes(include_str!("../films/slow.ts.hex"));
        let mut empty = [0xFF; 188];
        empty[..4].copy_from_slice(&[0x47, 0x1F, 0xFF, 0x10]);
        bytes.chunks(188).flat_map(|own| [own, &empty.repeat(EMPTY)].concat()).collect()
    }
}
