//! Subtitles: what is to be read around some time, of a film's own track or of a file that has nothing else.

use std::error::Error;
use std::fs::File;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use capstan_talk::{
    Cue, Cued, Drawing, LENGTH, LONGEST_CUE, LONGEST_FRAME, Language, Listed, Look, MOST_CUES,
    MOST_DOTS, Part, Place, Reason, write_cues, write_drawing, write_listed,
};
use capstan_time::Offset;
use paranoid_film::{Film, Kind, Reader, Shown, Track};
use paranoid_subtitles::pictures::{self, Event};
use paranoid_subtitles::{Decoder, Limits, Style, Text};

use crate::contained;
use crate::film::read;
use crate::index::{Index, Most};

/// Nanoseconds in a second, and in a thousandth of one.
const SECOND: u64 = 1_000_000_000;
const THOUSANDTH: u64 = 1_000_000;

/// Texts are told for so long from the time that was asked for: long enough that it is seldom asked, and short enough that little is read
/// for nothing where the user goes elsewhere.
const AHEAD: u64 = 10 * SECOND;

/// The last text of a film that does not say when it ends stays for so long: a long line is read in that.
const LAST: u64 = 10 * SECOND;

/// After a jump in a long film, texts are looked for from so long before. What leads there is the last text that began by then: one that began
/// before that and is still there, such as the words of a sign below those that are spoken, is missed if it is older than this.
const BEFORE: u64 = 10 * SECOND;

/// The most bytes of a long film that are gone through to find the text that began before the time that is wanted: half a second of a slow
/// disk. A film without an index of its texts may have none for an hour. Then those that began before are missed.
const BACK: u64 = 64 << 20;

/// And the most from there on: [`AHEAD`] of the fastest films, Blu-ray's 48 Mbit/s and as much again. What is after that is asked for again.
const ON: u64 = 128 << 20;

/// The most bytes that a text may lie among: in packets, those of the pictures are between them.
const SPREAD: u32 = 12 << 20;

/// So many packets at the most is one looked for that can be read without those before it. Discs have one at least each time that something new is
/// seen; between are changes of colour, of which a picture that fades has some 25 in a second.
const BEFORE_IT: usize = 256;

pub(crate) struct Texts<'a> {
    way: Way<'a>,
    /// What the player is told of them.
    its: Cued,
    /// Of all that there are.
    listed: Vec<Listed>,
}

enum Way<'a> {
    /// All of them, by when they begin.
    File(Vec<Cue>),
    Film(Box<Own<'a>>),
}

/// What a track says is read as words, or is seen as pictures.
enum Speller {
    Words(Decoder),
    Pictures(Box<pictures::Decoder>),
}

/// What there is for some time.
enum Seen {
    Words(Vec<Cue>),
    /// All that time the same, or nothing.
    Picture(Option<Drawing>),
}

/// A track of a film.
struct Own<'a> {
    index: Index<'a>,
    track: usize,
    decoder: Speller,
    /// The track by which is known how far a long film was read: texts are far between.
    guide: usize,
    /// Around the time that was asked for last, in a long one, and that time.
    window: Option<(Offset, Reader)>,
}

impl<'a> Texts<'a> {
    /// `wanted` is the number of a track among those that can be read, or none for the one that is meant for all.
    pub(crate) fn open(file: &'a File, length: u64, wanted: Option<u8>) -> Result<Self, Reason> {
        Self::open_most(file, length, wanted, Most::default())
    }

    /// The same of a DVD's in two files, where the other one says the times.
    pub(crate) fn beside(
        file: &'a File,
        length: u64,
        times: &[u8],
        wanted: Option<u8>,
    ) -> Result<Self, Reason> {
        Self::of_film(Index::beside(file, length, times)?, wanted)
    }

    fn open_most(
        file: &'a File,
        length: u64,
        wanted: Option<u8>,
        most: Most,
    ) -> Result<Self, Reason> {
        match Index::open(file, length, most) {
            Ok((index, _)) if !index.film().tracks().is_empty() => Self::of_film(index, wanted),
            _ => Self::of_file(file, length),
        }
    }

    fn of_file(file: &File, length: u64) -> Result<Self, Reason> {
        let limits = Limits::default();
        if usize::try_from(length).map_or(true, |own| own > limits.bytes) {
            return Err(Reason::TooMuch);
        }
        let mut bytes = Vec::new();
        read(file, 0, length, &mut bytes)?;
        let own = paranoid_subtitles::File::read(&bytes, None, limits).map_err(why)?;
        let time = |own: u64| Offset::from_nanos(own.saturating_mul(THOUSANDTH));
        let cues = own.cues.iter().map(|own| cue(&own.text, time(own.from), time(own.until)));
        let its = Cued::Texts { number: 0, count: 1, language: None };
        Ok(Self { way: Way::File(cues.collect()), its, listed: vec![Listed::default()] })
    }

    fn of_film(index: Index<'a>, wanted: Option<u8>) -> Result<Self, Reason> {
        let tracks = index.film().tracks();
        let texts = tracks.iter().enumerate().filter(|own| own.1.kind == Kind::Text);
        let known = texts.filter_map(|(at, own)| Some((at, own, decoder(own)?)));
        let mut known: Vec<_> = known.take(usize::from(u8::MAX)).collect();
        let meant = || known.iter().position(|own| own.1.is_default).unwrap_or(0);
        let which = wanted.map(usize::from).filter(|own| *own < known.len()).unwrap_or_else(meant);
        let count = u8::try_from(known.len()).unwrap_or(u8::MAX);
        if known.is_empty() {
            return Err(Reason::NoFilm);
        }
        let listed = known.iter().map(|(_, own, decoder)| Listed {
            language: own.language.and_then(Language::new),
            is_drawn: matches!(decoder, Speller::Pictures(_)),
            is_forced: own.is_forced,
        });
        let listed = listed.collect();
        let (track, own, decoder) = known.swap_remove(which);
        let number = u8::try_from(which).unwrap_or(0);
        let its = Cued::Texts { number, count, language: own.language.and_then(Language::new) };
        let guide = tracks.iter().position(|own| own.kind == Kind::Picture).unwrap_or(track);
        let own = Own { index, track, decoder, guide, window: None };
        Ok(Self { way: Way::Film(Box::new(own)), its, listed })
    }

    pub(crate) fn its(&self) -> Cued {
        self.its
    }

    /// As they are to lie where the player sees them.
    pub(crate) fn listed(&self) -> Vec<u8> {
        write_listed(&self.listed)
    }

    /// Answers until the player goes away.
    pub(crate) fn serve(
        &mut self,
        talk: &mut UnixStream,
        shared: &File,
    ) -> Result<(), Box<dyn Error>> {
        loop {
            let mut message = [0; LENGTH];
            match talk.read_exact(&mut message) {
                Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(()),
                own => own?,
            }
            let asked = Look::read(&message)?;
            // What goes wrong costs the texts of that time.
            let found = contained(|| self.look(asked.at));
            let (seen, until) =
                found.unwrap_or_else(|_reason| (Seen::Words(Vec::new()), after(asked.at, AHEAD)));
            let number = asked.number;
            let told = match seen {
                Seen::Words(cues) => {
                    let (bytes, until) = write_cues(&cues, until);
                    shared.write_all_at(&bytes, 0)?;
                    Cued::Cues { number, bytes: u32::try_from(bytes.len())?, until }
                }
                Seen::Picture(own) => {
                    // One that no disc can have is not seen.
                    let bytes = own.as_ref().and_then(write_drawing).unwrap_or_default();
                    shared.write_all_at(&bytes, 0)?;
                    Cued::Drawn { number, bytes: u32::try_from(bytes.len())?, until }
                }
            };
            talk.write_all(&told.write())?;
        }
    }

    /// What is to be read at some moment from a time on, and until when that is all. In the order in which they begin.
    fn look(&mut self, at: Offset) -> Result<(Seen, Offset), Reason> {
        let end = after(at, AHEAD);
        match &mut self.way {
            Way::File(all) => {
                let own = all.iter().filter(|own| own.until > at && own.from < end);
                let own = own.take(MOST_CUES.saturating_add(1)).cloned().collect();
                Ok((Seen::Words(own), end))
            }
            Way::Film(own) => own.look(at, end),
        }
    }
}

impl Own<'_> {
    fn look(&mut self, at: Offset, end: Offset) -> Result<(Seen, Offset), Reason> {
        let end = if self.index.is_long() { self.go(at, end)? } else { end };
        let film = self.window.as_ref().map_or(self.index.film(), |own| own.1.film());
        let decoder = match &mut self.decoder {
            Speller::Words(own) => own,
            Speller::Pictures(own) => {
                let (own, until) = picture(own, &self.index, film, self.track, at);
                return Ok((Seen::Picture(own), until.min(end)));
            }
        };
        let mut all = Vec::new();
        for number in 0..film.count(self.track) {
            let Some(own) = film.sample(self.track, number) else { break };
            let from = Self::offset(film, self.track, own.shown);
            let until = own.until.map(|own| Self::offset(film, self.track, own));
            let until = until.unwrap_or_else(|| after(from, LAST));
            if until <= at || from >= end || own.size > SPREAD {
                continue;
            }
            let (mut bytes, mut texts) = (Vec::new(), Vec::new());
            self.index.load_aside(film, self.track, number, &mut bytes)?;
            // One that cannot be read is none, and says nothing of the others.
            if decoder.sample(&bytes, &mut texts).is_ok() {
                all.extend(texts.iter().map(|own| cue(own, from, until)));
            }
            if all.len() > MOST_CUES {
                break;
            }
        }
        all.sort_by_key(|own| own.from);
        Ok((Seen::Words(all), end))
    }

    /// Has a long film known from a time until another, or as far as can be had for some work. Says until when.
    fn go(&mut self, at: Offset, end: Offset) -> Result<Offset, Reason> {
        let kept = self.window.take().filter(|(begun, reader)| {
            // It was read until about there, and goes on.
            *begun <= at && self.known(reader.film()) >= at
        });
        let mut own = match kept {
            Some(own) => own,
            None => (at, self.begin(at)?),
        };
        self.read_until(&mut own.1, end, ON)?;
        let known = self.known(own.1.film());
        self.window = Some(own);
        // Later than what was asked for in any case, or it would be asked for ever.
        Ok(known.min(end).max(after(at, SECOND)))
    }

    /// Reads near a time: where the text began that is there then, or else where the pictures are.
    fn begin(&self, at: Offset) -> Result<Reader, Reason> {
        for (track, most) in [(self.track, BACK), (self.guide, ON)] {
            let from = Offset::from_nanos(at.nanos().saturating_sub(BEFORE));
            let time = self.units(track, from);
            let Some(mut near) = self.index.near(track, time) else { continue };
            if self.read_until(&mut near, at, most)? {
                return Ok(near);
            }
        }
        Err(Reason::TooMuch)
    }

    /// Reads on until a time is known. False if that took more than so many bytes.
    fn read_until(&self, reader: &mut Reader, end: Offset, most: u64) -> Result<bool, Reason> {
        let mut read = 0_u64;
        while self.known(reader.film()) < end {
            if read > most {
                return Ok(false);
            }
            read = read.saturating_add(self.index.go_on(reader)?);
        }
        Ok(true)
    }

    /// Until when a part of the film is known.
    fn known(&self, film: &Film) -> Offset {
        if film.is_whole() {
            return Offset::from_nanos(u64::MAX);
        }
        let last = film.count(self.guide).checked_sub(1);
        let last = last.and_then(|own| film.sample(self.guide, own));
        // As long as the place is still looked for, nothing is.
        let is_found = |time| film.at(self.guide, time) != Shown::NotYet;
        last.filter(|own| is_found(own.shown.saturating_sub(1)) || is_found(own.shown))
            .map_or(Offset::default(), |own| Self::offset(film, self.guide, own.shown))
    }

    fn offset(film: &Film, track: usize, units: i64) -> Offset {
        let second = film.tracks().get(track).map_or((1, 1), |own| own.second);
        let units = u128::from(u64::try_from(units).unwrap_or(0));
        let over = units.saturating_mul(second.1.into()).saturating_mul(SECOND.into());
        let nanos = over.div_ceil(u128::from(second.0.max(1)));
        Offset::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
    }

    fn units(&self, track: usize, at: Offset) -> i64 {
        let second = self.index.film().tracks().get(track).map_or((1, 1), |own| own.second);
        let under = u128::from(second.1.max(1)).saturating_mul(SECOND.into());
        let over = u128::from(at.nanos()).saturating_mul(second.0.into());
        i64::try_from(over.checked_div(under).unwrap_or(0)).unwrap_or(i64::MAX)
    }
}

fn after(at: Offset, nanos: u64) -> Offset {
    Offset::from_nanos(at.nanos().saturating_add(nanos))
}

fn why(error: paranoid_subtitles::Error) -> Reason {
    match error {
        paranoid_subtitles::Error::Unknown => Reason::NoFilm,
        paranoid_subtitles::Error::OutOfMemory | paranoid_subtitles::Error::TooLarge => {
            Reason::TooMuch
        }
    }
}

/// What is seen at a time of a track of pictures, and until when nothing changes, if the film is known until then.
///
/// Each packet says all that is seen from its time on. Some say only what is new, so that it is read from one on that needs none before it.
fn picture(
    decoder: &mut pictures::Decoder,
    index: &Index<'_>,
    film: &Film,
    track: usize,
    at: Offset,
) -> (Option<Drawing>, Offset) {
    let time =
        |number: usize| film.sample(track, number).map(|own| Own::offset(film, track, own.shown));
    let count = film.count(track);
    // The packets are in the order of their times: this many are of before, or of now.
    let known = count_until(count, |own| time(own).is_some_and(|own| own <= at));
    let mut until = time(known).unwrap_or(Offset::from_nanos(u64::MAX));
    let mut bytes = Vec::new();
    let load = |number: usize, bytes: &mut Vec<u8>| {
        bytes.clear();
        let is_small = film.sample(track, number).is_some_and(|own| own.size <= SPREAD);
        is_small && index.load_aside(film, track, number, bytes).is_ok()
    };
    let first = (known.saturating_sub(BEFORE_IT)..known).rev();
    let first = first.into_iter().find(|own| load(*own, &mut bytes) && decoder.begins(&bytes));
    let mut seen = None;
    decoder.reset();
    for number in first.unwrap_or(known)..known {
        let (Some(from), true) = (time(number), load(number, &mut bytes)) else { continue };
        // One that cannot be read is none, and says nothing of the others.
        let Ok(event) = decoder.packet(&bytes) else { continue };
        let begins = after(from, nanos(event.from));
        if begins > at {
            until = until.min(begins);
            break;
        }
        let ends = event.until.map(|own| after(from, nanos(own)));
        seen = Some((drawing(&event), ends));
    }
    let (own, ends) = seen.unwrap_or_default();
    match ends {
        Some(ends) if ends <= at => (None, until),
        ends => (own, until.min(ends.unwrap_or(until))),
    }
}

/// How many of so many are of before, where all of those come first.
fn count_until(count: usize, is_before: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = low.midpoint(high);
        if is_before(middle) { low = middle.saturating_add(1) } else { high = middle }
    }
    low
}

fn nanos(own: Duration) -> u64 {
    u64::try_from(own.as_nanos()).unwrap_or(u64::MAX)
}

/// What a packet shows, as the player is told of it. None if that is nothing, or cannot be.
fn drawing(event: &Event<'_>) -> Option<Drawing> {
    let word = |own: u32| u16::try_from(own).ok();
    let part = |own: pictures::Object<'_>| {
        let mut dots = Vec::new();
        for row in 0..own.height {
            let row = own.row(row);
            dots.try_reserve(row.len()).ok()?;
            dots.extend(row);
        }
        let (at, size) = ((word(own.x)?, word(own.y)?), (word(own.width)?, word(own.height)?));
        let colours = own.palette.to_vec();
        Some(Part { at, size, is_forced: own.is_forced, colours, dots })
    };
    let parts = event.objects().map(part).collect::<Option<Vec<_>>>()?;
    let frame = (word(event.canvas.0)?, word(event.canvas.1)?);
    (!parts.is_empty()).then_some(Drawing { frame, parts })
}

/// None for one of a kind that is not known.
fn decoder(track: &Track) -> Option<Speller> {
    if matches!(&track.codec, b"pgs " | b"mp4s" | b"dvbs") {
        let limits = pictures::Limits {
            side: LONGEST_FRAME.into(),
            pixels: MOST_DOTS,
            ..pictures::Limits::default()
        };
        let setup = track.setup(*b"priv").unwrap_or_default();
        let own = pictures::Decoder::new(track.codec, setup, limits).ok()?;
        return Some(Speller::Pictures(Box::new(own)));
    }
    let setup = match &track.codec {
        b"ass " | b"ssa " => track.setup(*b"priv"),
        b"tx3g" => track.setup(*b"tx3g"),
        _ => None,
    };
    Decoder::new(track.codec, setup.unwrap_or_default()).ok().map(Speller::Words)
}

/// A text as the player shows it: all of it in one way, if the film has all of it so.
fn cue(own: &Text, from: Offset, until: Offset) -> Cue {
    let mut end = own.text.len().min(LONGEST_CUE);
    while !own.text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let text = own.text.get(..end).unwrap_or_default().to_owned();
    let style = |at: usize| {
        let mark = own.marks.iter().find(|own| (own.from..own.until).contains(&at));
        mark.map_or(Style::default(), |own| own.style)
    };
    // What is not seen has no style.
    let seen = own.text.char_indices().filter(|own| !own.1.is_whitespace());
    let mut styles = seen.map(|(at, _)| style(at));
    let first = styles.next().unwrap_or_default();
    let (is_italic, is_coloured) = styles.fold((true, true), |all, own| {
        (all.0 && own.is_italic == first.is_italic, all.1 && own.colour == first.colour)
    });
    let place = match own.place {
        paranoid_subtitles::Place::Top => Place::Top,
        // There is no place amid the picture yet.
        paranoid_subtitles::Place::Middle | paranoid_subtitles::Place::Bottom | _ => Place::Bottom,
    };
    Cue {
        from,
        until,
        place,
        is_italic: is_italic && first.is_italic,
        colour: first.colour.filter(|_| is_coloured),
        text,
    }
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
mod tests {
    use super::*;

    fn bytes(film: &str) -> Vec<u8> {
        let digits: Vec<_> = film.chars().filter_map(|own| own.to_digit(16)).collect();
        digits.chunks(2).map(|two| u8::try_from(two[0] * 16 + two[1]).unwrap()).collect()
    }

    fn file(bytes: &[u8]) -> (File, u64) {
        let own =
            File::from(rustix::fs::memfd_create("film", rustix::fs::MemfdFlags::CLOEXEC).unwrap());
        own.write_all_at(bytes, 0).unwrap();
        (own, u64::try_from(bytes.len()).unwrap())
    }

    fn words(own: &mut Texts<'_>, at: Offset) -> (Vec<Cue>, Offset) {
        match own.look(at).unwrap() {
            (Seen::Words(own), until) => (own, until),
            (Seen::Picture(_), _) => panic!("these are no words"),
        }
    }

    /// Texts, with when they begin and end in thousandths of a second.
    fn found(own: &mut Texts<'_>, at: u64) -> Vec<(u64, u64, String)> {
        let (cues, until) = words(own, Offset::from_nanos(at * THOUSANDTH));
        assert!(until.nanos() > at * THOUSANDTH);
        let time = |own: Offset| own.nanos() / THOUSANDTH;
        let cues = cues.into_iter().filter(|own| own.from < until);
        cues.map(|own| (time(own.from), time(own.until), own.text)).collect()
    }

    /// Such a film as `slow-texts.mkv`, which does not say where its texts are, with a megabyte of nothing before each of its clusters.
    fn long(film: &str) -> Vec<u8> {
        /// What a cluster begins with.
        const CLUSTER: [u8; 4] = [0x1F, 0x43, 0xB6, 0x75];
        const LONG: usize = 1 << 20;
        let mut nothing = vec![0xEC, 1, 0, 0, 0];
        nothing.extend(u32::try_from(LONG).unwrap().to_be_bytes());
        nothing.extend(vec![0; LONG]);
        let film = bytes(film);
        let mut all = Vec::new();
        for (at, own) in film.iter().enumerate() {
            if film[at..].starts_with(&CLUSTER) {
                all.extend(&nothing);
            }
            all.push(*own);
        }
        all
    }

    /// ffmpeg made the film, of these texts.
    #[test]
    fn a_long_film_has_the_same_texts_as_it_is_read_whole() {
        let (film, length) = file(&long(include_str!("../films/slow-texts.mkv.hex")));
        let most = Most { short: 0, head: 1 << 20 };
        let mut own = Texts::open_most(&film, length, None, most).unwrap();
        assert!(matches!(&own.way, Way::Film(own) if own.index.is_long()));
        let mut whole = Texts::open(&film, length, None).unwrap();
        assert!(matches!(&whole.way, Way::Film(own) if !own.index.is_long()));
        // On, and to and fro.
        for at in [0, 9_500, 19_000, 28_500, 40_000, 17_000, 58_000, 3_000, 25_900, 26_100] {
            let wanted: Vec<_> = [2, 9, 16, 23, 30, 37, 44, 51]
                .map(|own| {
                    (
                        own * 1000,
                        if own == 16 { 26_000 } else { own * 1000 + 3000 },
                        format!("Text at {own}"),
                    )
                })
                .into_iter()
                .filter(|own| own.1 > at && own.0 < at + 10_000)
                .collect();
            assert_eq!(found(&mut whole, at), wanted, "whole, at {at}");
            let mut left = wanted;
            // It may say that it knows less, and is asked again from there.
            let (_, until) = own.look(Offset::from_nanos(at * THOUSANDTH)).unwrap();
            left.retain(|own| own.0 * THOUSANDTH < until.nanos());
            assert_eq!(found(&mut own, at), left, "at {at}");
        }
    }

    /// What a long film shows is known for less time at once, but is the same, forth and back.
    #[test]
    fn a_long_film_has_the_same_pictures_as_it_is_read_whole() {
        for (name, bytes) in [
            ("Matroska", long(include_str!("../films/pictures.mkv.hex"))),
            ("packets", bytes(include_str!("../films/pictures.m2ts.hex"))),
        ] {
            let (film, length) = file(&bytes);
            let most = Most { short: 0, head: 1 << 20 };
            let mut own = Texts::open_most(&film, length, None, most).unwrap();
            let mut whole = Texts::open(&film, length, None).unwrap();
            for at in [0, 500, 1500, 2500, 3500, 4500, 5500, 3200, 100, 5999] {
                let at = Offset::from_nanos(at * THOUSANDTH);
                let [(one, until), (other, end)] =
                    [&mut own, &mut whole].map(|own| match own.look(at) {
                        Ok((Seen::Picture(own), until)) => (own, until),
                        _ => panic!("{name}: no pictures"),
                    });
                assert!(one == other, "{name}: {one:?}, not {other:?}, at {at:?}");
                assert!(
                    at < until && until <= end,
                    "{name}: until {until:?}, not {end:?}, at {at:?}"
                );
            }
        }
    }

    #[test]
    fn a_text_that_is_all_in_one_way_is_shown_so() {
        let (own, length) = file(b"1\n00:00:01,000 --> 00:00:02,000\n<i>All of\nit</i>\n\n2\n00:00:02,000 --> 00:00:03,000\n<i>Some</i> of it\n\n3\n00:00:03,000 --> 00:00:04,000\n{\\an8}<font color=\"#102030\">Above</font>\n");
        let mut own = Texts::open(&own, length, None).unwrap();
        let (cues, _) = words(&mut own, Offset::default());
        let looks: Vec<_> = cues.iter().map(|own| (own.is_italic, own.colour, own.place)).collect();
        let below = Place::Bottom;
        let above = (false, Some([16, 32, 48]), Place::Top);
        assert_eq!(looks, [(true, None, below), (false, None, below), above]);
    }

    #[test]
    fn a_text_that_is_too_long_ends_between_letters() {
        let text = "\u{5d0}".repeat(LONGEST_CUE);
        let (own, length) = file(format!("1\n00:00:01,000 --> 00:00:02,000\na{text}\n").as_bytes());
        let mut own = Texts::open(&own, length, None).unwrap();
        let (cues, _) = words(&mut own, Offset::default());
        assert_eq!(cues[0].text.len(), LONGEST_CUE - 1);
    }
}
