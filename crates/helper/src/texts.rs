//! Subtitles: what is to be read around some time, of a film's own track or of a file that has nothing else.

use std::error::Error;
use std::fs::File;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;

use capstan_talk::{
    Cue, Cued, LENGTH, LONGEST_CUE, Language, Look, MOST_CUES, Place, Reason, write_cues,
    write_languages,
};
use capstan_time::Offset;
use paranoid_film::{Film, Kind, Reader, Shown, Track};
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

pub(crate) struct Texts<'a> {
    way: Way<'a>,
    /// What the player is told of them.
    its: Cued,
    /// Of all that there are.
    languages: Vec<Option<Language>>,
}

enum Way<'a> {
    /// All of them, by when they begin.
    File(Vec<Cue>),
    Film(Box<Own<'a>>),
}

/// A track of a film.
struct Own<'a> {
    index: Index<'a>,
    track: usize,
    decoder: Decoder,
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
        Ok(Self { way: Way::File(cues.collect()), its, languages: vec![None] })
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
        let languages = known.iter().map(|own| own.1.language.and_then(Language::new)).collect();
        let (track, own, decoder) = known.swap_remove(which);
        let number = u8::try_from(which).unwrap_or(0);
        let its = Cued::Texts { number, count, language: own.language.and_then(Language::new) };
        let guide = tracks.iter().position(|own| own.kind == Kind::Picture).unwrap_or(track);
        let own = Own { index, track, decoder, guide, window: None };
        Ok(Self { way: Way::Film(Box::new(own)), its, languages })
    }

    pub(crate) fn its(&self) -> Cued {
        self.its
    }

    /// As they are to lie where the player sees them.
    pub(crate) fn languages(&self) -> Vec<u8> {
        write_languages(&self.languages)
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
            let (cues, until) =
                found.unwrap_or_else(|_reason| (Vec::new(), after(asked.at, AHEAD)));
            let (bytes, until) = write_cues(&cues, until);
            shared.write_all_at(&bytes, 0)?;
            let bytes = u32::try_from(bytes.len())?;
            talk.write_all(&Cued::Cues { number: asked.number, bytes, until }.write())?;
        }
    }

    /// What is to be read at some moment from a time on, and until when that is all. In the order in which they begin.
    fn look(&mut self, at: Offset) -> Result<(Vec<Cue>, Offset), Reason> {
        let end = after(at, AHEAD);
        match &mut self.way {
            Way::File(all) => {
                let own = all.iter().filter(|own| own.until > at && own.from < end);
                Ok((own.take(MOST_CUES.saturating_add(1)).cloned().collect(), end))
            }
            Way::Film(own) => own.look(at, end),
        }
    }
}

impl Own<'_> {
    fn look(&mut self, at: Offset, end: Offset) -> Result<(Vec<Cue>, Offset), Reason> {
        let end = if self.index.is_long() { self.go(at, end)? } else { end };
        let film = self.window.as_ref().map_or(self.index.film(), |own| own.1.film());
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
            if self.decoder.sample(&bytes, &mut texts).is_ok() {
                all.extend(texts.iter().map(|own| cue(own, from, until)));
            }
            if all.len() > MOST_CUES {
                break;
            }
        }
        all.sort_by_key(|own| own.from);
        Ok((all, end))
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

/// None for one that is of pictures, or of another kind that is not known.
fn decoder(track: &Track) -> Option<Decoder> {
    let setup = match &track.codec {
        b"ass " | b"ssa " => track.setup(*b"priv"),
        b"tx3g" => track.setup(*b"tx3g"),
        _ => None,
    };
    Decoder::new(track.codec, setup.unwrap_or_default()).ok()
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

    /// Texts, with when they begin and end in thousandths of a second.
    fn found(own: &mut Texts<'_>, at: u64) -> Vec<(u64, u64, String)> {
        let (cues, until) = own.look(Offset::from_nanos(at * THOUSANDTH)).unwrap();
        assert!(until.nanos() > at * THOUSANDTH);
        let time = |own: Offset| own.nanos() / THOUSANDTH;
        let cues = cues.into_iter().filter(|own| own.from < until);
        cues.map(|own| (time(own.from), time(own.until), own.text)).collect()
    }

    /// The film of `slow-texts.mkv`, which does not say where its texts are, with a megabyte of nothing before each of its clusters.
    fn long() -> Vec<u8> {
        /// What a cluster begins with.
        const CLUSTER: [u8; 4] = [0x1F, 0x43, 0xB6, 0x75];
        const LONG: usize = 1 << 20;
        let mut nothing = vec![0xEC, 1, 0, 0, 0];
        nothing.extend(u32::try_from(LONG).unwrap().to_be_bytes());
        nothing.extend(vec![0; LONG]);
        let film = bytes(include_str!("../films/slow-texts.mkv.hex"));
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
        let (film, length) = file(&long());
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

    #[test]
    fn a_text_that_is_all_in_one_way_is_shown_so() {
        let (own, length) = file(b"1\n00:00:01,000 --> 00:00:02,000\n<i>All of\nit</i>\n\n2\n00:00:02,000 --> 00:00:03,000\n<i>Some</i> of it\n\n3\n00:00:03,000 --> 00:00:04,000\n{\\an8}<font color=\"#102030\">Above</font>\n");
        let mut own = Texts::open(&own, length, None).unwrap();
        let (cues, _) = own.look(Offset::default()).unwrap();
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
        let (cues, _) = own.look(Offset::default()).unwrap();
        assert_eq!(cues[0].text.len(), LONGEST_CUE - 1);
    }
}
