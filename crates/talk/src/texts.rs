//! What the player and its helper for subtitles say to each other: `docs/plan.md`, section 3.
//!
//! The player asks what is to be read from some time on. The helper puts the texts where both can see them, and says until when these are all.
//! How they lie there is written and read here, in one place.

use capstan_time::Offset;

use crate::{LONGEST_DRAWING, Language, Malformed, Message, Reader, Reason, message};

/// What the helper is told after the name of the film, or of a file of subtitles, to be the one for these. The number of a track may follow.
pub const TEXT: &str = "text";

/// The most texts at once: more than are read in the time that they are for.
pub const MOST_CUES: usize = 256;

/// The most bytes of one text: more than any screen shows.
pub const LONGEST_CUE: usize = 4096;

/// The most bytes that texts take where both can see them.
pub const LONGEST_CUES: usize = 64 << 10;

/// Which part of the picture a text is shown in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Place {
    Top,
    #[default]
    Bottom,
}

/// A text, and when it is to be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub from: Offset,
    /// Later than `from`.
    pub until: Offset,
    pub place: Place,
    pub is_italic: bool,
    /// Red, green and blue, if it says.
    pub colour: Option<[u8; 3]>,
    /// Never empty. Anybody's words.
    pub text: String,
}

/// Asks what is to be read from a time on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// Larger with each. The answer repeats it.
    pub number: u64,
    pub at: Offset,
}

/// What the helper for subtitles says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cued {
    /// First of all: that there are some. Which these are of those that can be read, and how many of those there are: more than `number`.
    Texts { number: u8, count: u8, language: Option<Language> },
    /// Instead of that: that there are none to be had.
    Nothing(Reason),
    /// Those that are to be read at some moment from the time that was asked for until this one are where both can see them.
    Cues { number: u64, bytes: u32, until: Offset },
    /// Instead of that, where they are pictures: what is seen from the time that was asked for until this one, all that time the same, lies where both
    /// can see it. Of no bytes: nothing is.
    Drawn { number: u64, bytes: u32, until: Offset },
}

impl Look {
    /// As it is sent.
    #[must_use]
    pub fn write(self) -> Message {
        message(&[&[4], &self.number.to_le_bytes(), &self.at.nanos().to_le_bytes()])
    }

    /// # Errors
    /// Where it is none, or not written as [`Self::write`] does.
    pub fn read(message: &Message) -> Result<Self, Malformed> {
        let mut rest = Reader(message);
        if rest.byte()? != 4 {
            return Err(Malformed);
        }
        let own = Self { number: rest.u64()?, at: rest.time()? };
        rest.end()?;
        Ok(own)
    }
}

impl Cued {
    /// As it is sent.
    #[must_use]
    pub fn write(self) -> Message {
        match self {
            Self::Texts { number, count, language } => {
                message(&[&[11], &[number, count], &language.map_or([0; 3], |own| own.0)])
            }
            Self::Nothing(reason) => message(&[&[8], &[reason.number()]]),
            Self::Cues { number, bytes, until } => message(&[
                &[12],
                &number.to_le_bytes(),
                &bytes.to_le_bytes(),
                &until.nanos().to_le_bytes(),
            ]),
            Self::Drawn { number, bytes, until } => message(&[
                &[13],
                &number.to_le_bytes(),
                &bytes.to_le_bytes(),
                &until.nanos().to_le_bytes(),
            ]),
        }
    }

    /// # Errors
    /// Where it is no such thing, or not written as [`Self::write`] does.
    pub fn read(message: &Message) -> Result<Self, Malformed> {
        let mut rest = Reader(message);
        let own = match rest.byte()? {
            11 => {
                let (number, count) = (rest.byte()?, rest.byte()?);
                let letters = rest.take()?;
                let language = Language::new(letters);
                if number >= count || (language.is_none() && letters != [0; 3]) {
                    return Err(Malformed);
                }
                Self::Texts { number, count, language }
            }
            8 => Self::Nothing(rest.reason()?),
            12 => {
                let own =
                    Self::Cues { number: rest.u64()?, bytes: rest.u32()?, until: rest.time()? };
                let most = u32::try_from(LONGEST_CUES).unwrap_or(u32::MAX);
                if matches!(own, Self::Cues { bytes, .. } if bytes > most) {
                    return Err(Malformed);
                }
                own
            }
            13 => {
                let (number, bytes, until) = (rest.u64()?, rest.u32()?, rest.time()?);
                if usize::try_from(bytes).map_or(true, |own| own > LONGEST_DRAWING) {
                    return Err(Malformed);
                }
                Self::Drawn { number, bytes, until }
            }
            _ => return Err(Malformed),
        };
        rest.end()?;
        Ok(own)
    }
}

/// Texts as they lie where both can see them: as many as there is room for, and until when those are all, which is no later than `until`.
/// They are taken in the order in which they begin.
#[must_use]
pub fn write_cues(cues: &[Cue], until: Offset) -> (Vec<u8>, Offset) {
    let (mut all, mut count) = (Vec::new(), 0_usize);
    for own in cues {
        // What makes no sense, or is of nothing, is left out here: it would be refused on the other side.
        if own.until <= own.from || own.text.is_empty() || own.text.len() > LONGEST_CUE {
            continue;
        }
        let one = [
            &own.from.nanos().to_le_bytes()[..],
            &own.until.nanos().to_le_bytes(),
            &[u8::from(own.place == Place::Top), u8::from(own.is_italic)],
            &[u8::from(own.colour.is_some())],
            &own.colour.unwrap_or_default(),
            &u32::try_from(own.text.len()).unwrap_or(0).to_le_bytes(),
            own.text.as_bytes(),
        ]
        .concat();
        if count >= MOST_CUES || all.len().saturating_add(one.len()) > LONGEST_CUES {
            return (all, until.min(own.from));
        }
        all.extend(one);
        count = count.saturating_add(1);
    }
    (all, until)
}

/// What a film says of some of its subtitles, for whoever is to choose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Listed {
    pub language: Option<Language>,
    /// They are pictures. Of these each may say for itself whether it is forced.
    pub is_drawn: bool,
    /// They are only for what everybody is to understand, such as signs and speech in a foreign language: to be seen by whoever wants no others.
    pub is_forced: bool,
}

/// The bytes that each takes.
pub const LISTED: usize = 4;

/// What there is of subtitles, in the order of their numbers, as it lies where both can see it until the first question.
#[must_use]
pub fn write_listed(all: &[Listed]) -> Vec<u8> {
    let own = |own: &Listed| {
        let [a, b, c] = own.language.map_or([0; 3], |own| own.0);
        [a, b, c, u8::from(own.is_drawn) | u8::from(own.is_forced) << 1]
    };
    all.iter().flat_map(own).collect()
}

/// What [`write_listed`] made. What is no language is as one that is not known.
#[must_use]
pub fn read_listed(bytes: &[u8]) -> Vec<Listed> {
    let own = |[a, b, c, flags]: &[u8; LISTED]| Listed {
        language: Language::new([*a, *b, *c]),
        is_drawn: flags & 1 != 0,
        is_forced: flags & 2 != 0,
    };
    bytes.as_chunks().0.iter().map(own).collect()
}

/// What [`write_cues`] made.
///
/// # Errors
/// Where it is something else.
pub fn read_cues(bytes: &[u8]) -> Result<Vec<Cue>, Malformed> {
    let mut rest = Reader(bytes);
    let mut all = Vec::new();
    while !rest.0.is_empty() {
        let (from, until) = (rest.time()?, rest.time()?);
        let place = if rest.flag()? { Place::Top } else { Place::Bottom };
        let (is_italic, has_colour) = (rest.flag()?, rest.flag()?);
        let colour = rest.take()?;
        let length = usize::try_from(rest.u32()?).map_err(|_too_many| Malformed)?;
        let own = rest.part(length)?;
        let text = std::str::from_utf8(own).map_err(|_error| Malformed)?.to_owned();
        let is_one = until > from && (1..=LONGEST_CUE).contains(&length);
        if !is_one || (!has_colour && colour != [0; 3]) || all.len() >= MOST_CUES {
            return Err(Malformed);
        }
        let colour = has_colour.then_some(colour);
        all.push(Cue { from, until, place, is_italic, colour, text });
    }
    Ok(all)
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn cue(from: u64, text: &str) -> Cue {
        let (from, until) = (Offset::from_nanos(from), Offset::from_nanos(from + 5));
        let (place, colour) = (Place::Top, Some([1, 2, 3]));
        Cue { from, until, place, is_italic: true, colour, text: text.into() }
    }

    const END: Offset = Offset::from_nanos(1000);

    #[test]
    fn texts_arrive_as_they_were_sent() {
        let all = [cue(3, "Who?\nMe."), Cue { colour: None, ..cue(4, "\u{5d0}") }];
        let (bytes, until) = write_cues(&all, END);
        assert_eq!((read_cues(&bytes).unwrap(), until), (all.to_vec(), END));
        for end in 1..bytes.len() {
            let own = read_cues(&bytes[..end]);
            assert!(own.is_err() || own.is_ok_and(|own| own == all[..1]), "{end}");
        }
        assert_eq!(read_cues(&[]), Ok(Vec::new()));
    }

    /// The player asks again from there on, and misses nothing.
    #[test]
    fn where_there_is_no_room_for_all_it_is_said_until_when_there_was() {
        let all: Vec<_> = (0..300).map(|own| cue(own, "a")).collect();
        let (bytes, until) = write_cues(&all, END);
        assert_eq!(read_cues(&bytes).unwrap(), all[..MOST_CUES]);
        assert_eq!(until, Offset::from_nanos(256));
        let long = "x".repeat(LONGEST_CUE);
        let all: Vec<_> = (0..20).map(|own| cue(own, &long)).collect();
        let (bytes, until) = write_cues(&all, END);
        assert!(bytes.len() <= LONGEST_CUES);
        let count = read_cues(&bytes).unwrap().len();
        assert_eq!(until.nanos(), u64::try_from(count).unwrap());
    }

    #[test]
    fn what_cannot_be_read_is_not_sent() {
        let own = cue(3, "a");
        let all =
            [cue(3, ""), cue(3, &"x".repeat(LONGEST_CUE + 1)), Cue { until: own.from, ..own }];
        assert_eq!(write_cues(&all, END), (Vec::new(), END));
    }

    #[test]
    fn what_there_is_arrives_as_it_was_sent() {
        let own = |letters, is_drawn, is_forced| {
            let language = Language::new(letters);
            Listed { language, is_drawn, is_forced }
        };
        let all = [own(*b"deu", false, true), own([0; 3], false, false), own(*b"eng", true, false)];
        let bytes = write_listed(&all);
        assert_eq!(read_listed(&bytes), all);
        assert_eq!(read_listed(b"\x1b[2\0deu\x02"), [all[1], all[0]]);
    }

    #[test]
    fn messages_arrive_as_they_were_sent() {
        let own = Look { number: 7, at: END };
        assert_eq!(Look::read(&own.write()), Ok(own));
        let language = Language::new(*b"deu");
        for own in [
            Cued::Texts { number: 1, count: 2, language },
            Cued::Texts { number: 0, count: 1, language: None },
            Cued::Nothing(Reason::Unsupported),
            Cued::Cues { number: 9, bytes: 65_536, until: END },
            Cued::Drawn { number: 9, bytes: 2_074_649, until: END },
        ] {
            assert_eq!(Cued::read(&own.write()), Ok(own));
        }
        let wrong = Cued::Texts { number: 2, count: 2, language };
        assert_eq!(Cued::read(&wrong.write()), Err(Malformed));
        let wrong = Cued::Drawn { number: 9, bytes: 2_074_650, until: END };
        assert_eq!(Cued::read(&wrong.write()), Err(Malformed));
        let wrong = Cued::Cues { number: 9, bytes: 65_537, until: END };
        assert_eq!(Cued::read(&wrong.write()), Err(Malformed));
    }

    proptest! {
        /// Whatever lies there is refused, or is what would be written for it.
        #[test]
        fn nothing_else_is_believed(
            at in any::<prop::sample::Index>(),
            own in any::<u8>(),
        ) {
            let all = [cue(3, "Who?"), cue(4, "Me.")];
            let (mut bytes, _) = write_cues(&all, END);
            let at = at.index(bytes.len());
            bytes[at] = own;
            if let Ok(all) = read_cues(&bytes) {
                prop_assert_eq!(write_cues(&all, END).0, bytes);
            }
        }
    }
}
