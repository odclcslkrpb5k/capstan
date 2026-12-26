//! Places in a film as people write them: `83`, `1:23` or `1:23:45.678`. All of it is whole
//! numbers, since floating point must never decide which frame is meant (docs/plan.md, section 1).

use std::fmt;

const NANOS_IN_SECOND: u64 = 1_000_000_000; // By definition.

/// The digits after the point: nanoseconds, finer than any film's own time.
const FRACTION_DIGITS: usize = 9;

/// Hours, minutes and seconds. Days would only be a way to mistype.
const MOST_FIELDS: usize = 3;

/// How far into a film a place is, to the nanosecond.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Offset(u64);

/// Why text is not a place in a film.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It is not digits, with colons and one point between them.
    NotATime,
    /// Minutes or seconds after a colon that are not two digits below 60.
    Sixty,
    /// More than nine digits after the point.
    TooFine,
    /// Longer than can be counted, some 584 years.
    TooFar,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotATime => "a time is written as 83, 1:23 or 1:23:45.678",
            Self::Sixty => "after a colon come two digits, below 60",
            Self::TooFine => "a time has at most nine digits after the point",
            Self::TooFar => "no film is that long",
        })
    }
}

impl std::error::Error for Error {}

impl Offset {
    #[must_use]
    pub const fn from_nanos(nanos: u64) -> Self {
        Self(nanos)
    }

    #[must_use]
    pub const fn nanos(self) -> u64 {
        self.0
    }

    /// Reads a time as a person wrote it. The first field may be of any size: `90:00` is an hour
    /// and a half.
    ///
    /// # Errors
    ///
    /// When it is not a time, or has more digits than can be kept.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let (whole, fraction) = match text.split_once('.') {
            Some((whole, fraction)) => (whole, nanos_of(fraction)?),
            None => (text, 0),
        };
        let mut seconds = 0_u64;
        for (field, place) in whole.split(':').zip(0..=MOST_FIELDS) {
            if place == MOST_FIELDS {
                return Err(Error::NotATime);
            }
            let number = number(field)?;
            if place > 0 && (field.len() != 2 || number >= 60) {
                return Err(Error::Sixty);
            }
            let sum = seconds.checked_mul(60).and_then(|own| own.checked_add(number));
            seconds = sum.ok_or(Error::TooFar)?;
        }
        let nanos = seconds.checked_mul(NANOS_IN_SECOND).and_then(|own| own.checked_add(fraction));
        nanos.map(Self).ok_or(Error::TooFar)
    }
}

/// Digits and nothing else: `parse` alone would take a sign.
fn number(digits: &str) -> Result<u64, Error> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::NotATime);
    }
    digits.parse().map_err(|_too_large| Error::TooFar)
}

/// The nanoseconds that the digits after a point stand for.
fn nanos_of(digits: &str) -> Result<u64, Error> {
    if digits.len() > FRACTION_DIGITS {
        return Err(Error::TooFine);
    }
    let missing = FRACTION_DIGITS.saturating_sub(digits.len());
    Ok((0..missing).fold(number(digits)?, |own, _| own.saturating_mul(10)))
}

/// As [`Offset::parse`] reads it, with hours always and no needless zeros at the end.
impl fmt::Display for Offset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (seconds, nanos) = (self.0 / NANOS_IN_SECOND, self.0 % NANOS_IN_SECOND);
        let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
        write!(f, "{hours}:{minutes:02}:{:02}", seconds % 60)?;
        if nanos > 0 {
            let (mut digits, mut width) = (nanos, FRACTION_DIGITS);
            while digits % 10 == 0 {
                (digits, width) = (digits / 10, width.saturating_sub(1));
            }
            write!(f, ".{digits:0width$}")?;
        }
        Ok(())
    }
}
