//! Subtitles that are pictures, as Blu-rays and DVDs have them: how they lie where the player and its helper can both see them. The messages are those
//! of [`crate::Cued`].

use crate::{Malformed, Reader};

/// The most parts of one at once: a Blu-ray has two windows.
pub const MOST_PARTS: usize = 2;

/// The most dots of all parts together: those of a Blu-ray's whole frame, 1920 by 1080, beyond which its windows, that share no dot, cannot go.
pub const MOST_DOTS: usize = 1920 * 1080;

/// The longest side of the frame that places are counted in. The largest that is known is that of a Blu-ray; the subtitles of a film of four times as
/// many dots could be made for that.
pub const LONGEST_FRAME: u16 = 4096;

/// A colour is told by one byte.
pub const MOST_COLOURS: usize = 256;

/// What each has before its colours: the frame, how many colours there are, and how many parts.
const HEAD: usize = 7;

/// What each part has before its dots: place, size, and whether it is forced.
const PART: usize = 9;

/// The most bytes that they take.
pub const LONGEST_DRAWING: usize = HEAD + MOST_COLOURS * 4 + MOST_PARTS * PART + MOST_DOTS;

/// What is seen at once over a film.
#[derive(Clone, PartialEq, Eq)]
pub struct Drawing {
    /// How wide and how high the frame is that places are counted in. It lies over all of the film's picture.
    pub frame: (u16, u16),
    /// Red, green, blue, and how opaque it is, which has not weakened the others.
    pub colours: Vec<[u8; 4]>,
    /// One at least. What comes later lies over the others.
    pub parts: Vec<Part>,
}

/// One picture of a drawing.
#[derive(Clone, PartialEq, Eq)]
pub struct Part {
    /// Its first column and row in the frame, and how wide and high it is. All of it is in the frame.
    pub at: (u16, u16),
    pub size: (u16, u16),
    /// It is meant to be seen even by those who want no subtitles, such as the words of a sign.
    pub is_forced: bool,
    /// Row by row, the number of each dot's colour.
    pub dots: Vec<u8>,
}

impl std::fmt::Debug for Drawing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let parts: Vec<_> = self.parts.iter().map(|own| (own.at, own.size)).collect();
        f.debug_struct("Drawing")
            .field("frame", &self.frame)
            .field("parts", &parts)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Part")
            .field("at", &self.at)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl Drawing {
    /// Whether it is one that can be shown: this is asked on both sides.
    fn is_one(&self) -> bool {
        let (wide, high) = self.frame;
        let sides = 1..=LONGEST_FRAME;
        let is_within = |own: &Part| {
            let end = |at: u16, size: u16| u32::from(at).saturating_add(size.into());
            end(own.at.0, own.size.0) <= wide.into() && end(own.at.1, own.size.1) <= high.into()
        };
        let has_all = |own: &Part| {
            // (Of two numbers of 16 bits, so that it is right in 64.)
            let wanted = usize::from(own.size.0).saturating_mul(own.size.1.into());
            wanted > 0 && own.dots.len() == wanted
        };
        let largest = self.parts.iter().filter_map(|own| own.dots.iter().max()).max();
        sides.contains(&wide)
            && sides.contains(&high)
            && (1..=MOST_COLOURS).contains(&self.colours.len())
            && (1..=MOST_PARTS).contains(&self.parts.len())
            && self.parts.iter().all(|own| is_within(own) && has_all(own))
            && self.parts.iter().fold(0, |all: usize, own| all.saturating_add(own.dots.len()))
                <= MOST_DOTS
            && largest.is_some_and(|own| usize::from(*own) < self.colours.len())
    }
}

/// A drawing as it lies where both can see it. None if it makes no sense, or is more than a disc can have: the other side would refuse it.
#[must_use]
pub fn write_drawing(own: &Drawing) -> Option<Vec<u8>> {
    if !own.is_one() {
        return None;
    }
    let colours = u16::try_from(own.colours.len()).ok()?;
    let two = |(first, second): (u16, u16)| [first.to_le_bytes(), second.to_le_bytes()].concat();
    let mut all = two(own.frame);
    all.extend(colours.to_le_bytes());
    all.push(u8::try_from(own.parts.len()).ok()?);
    all.extend(own.colours.as_flattened());
    for part in &own.parts {
        all.extend(two(part.at));
        all.extend(two(part.size));
        all.push(part.is_forced.into());
        all.extend(&part.dots);
    }
    Some(all)
}

/// What [`write_drawing`] made.
///
/// # Errors
/// Where it is something else.
pub fn read_drawing(bytes: &[u8]) -> Result<Drawing, Malformed> {
    let mut rest = Reader(bytes);
    let frame = (rest.u16()?, rest.u16()?);
    let (colours, parts) = (usize::from(rest.u16()?), rest.byte()?);
    let wanted = colours.checked_mul(4).ok_or(Malformed)?;
    let colours = rest.part(wanted)?.as_chunks::<4>().0.to_vec();
    let mut own = Drawing { frame, colours, parts: Vec::new() };
    for _ in 0..parts {
        let (at, size) = ((rest.u16()?, rest.u16()?), (rest.u16()?, rest.u16()?));
        let is_forced = rest.flag()?;
        // No more than there are.
        let dots = rest.part(usize::from(size.0).saturating_mul(size.1.into()))?.to_vec();
        own.parts.push(Part { at, size, is_forced, dots });
    }
    if rest.0.is_empty() && own.is_one() { Ok(own) } else { Err(Malformed) }
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn part(at: (u16, u16), size: (u16, u16), dot: u8) -> Part {
        let dots = vec![dot; usize::from(size.0) * usize::from(size.1)];
        Part { at, size, is_forced: dot == 1, dots }
    }

    fn drawing() -> Drawing {
        let parts = vec![part((3, 5), (4, 2), 1), part((0, 0), (1, 1), 0)];
        Drawing { frame: (7, 7), colours: vec![[1, 2, 3, 4], [5, 6, 7, 255]], parts }
    }

    #[test]
    fn drawings_arrive_as_they_were_sent() {
        let own = drawing();
        let bytes = write_drawing(&own).unwrap();
        assert_eq!(read_drawing(&bytes), Ok(own));
        for end in 0..bytes.len() {
            assert_eq!(read_drawing(&bytes[..end]), Err(Malformed), "{end}");
        }
        assert_eq!(read_drawing(&[&bytes[..], &[0]].concat()), Err(Malformed));
    }

    /// The most there can be has room, and not one dot more.
    #[test]
    fn as_much_as_a_disc_has_is_sent() {
        let whole = |parts| Drawing { frame: (1920, 1081), colours: vec![[9; 4]; 256], parts };
        let most = whole(vec![part((0, 0), (1920, 540), 255), part((0, 540), (1920, 540), 7)]);
        let bytes = write_drawing(&most).unwrap();
        assert_eq!(bytes.len(), LONGEST_DRAWING);
        assert_eq!(read_drawing(&bytes), Ok(most));
        let more = whole(vec![part((0, 0), (1920, 540), 255), part((0, 540), (1920, 541), 7)]);
        assert_eq!(write_drawing(&more), None);
    }

    #[test]
    fn what_makes_no_sense_is_not_sent() {
        type Change = fn(&mut Drawing);
        let wrong: [(&str, Change); 10] = [
            ("too far right", |own| own.parts[0].at.0 = 4),
            ("too far down", |own| own.parts[0].at.1 = 6),
            ("too far to count", |own| own.parts[0].at.0 = u16::MAX),
            ("a colour that is not there", |own| own.parts[1].dots[0] = 2),
            ("a dot too few", |own| own.parts[0].dots.truncate(7)),
            ("a part without dots", |own| own.parts[1] = part((0, 0), (0, 5), 0)),
            ("no colours", |own| own.colours.clear()),
            ("too many colours", |own| own.colours = vec![[0; 4]; 257]),
            ("no parts", |own| own.parts.clear()),
            ("too many parts", |own| own.parts.push(part((0, 0), (1, 1), 0))),
        ];
        for (name, change) in wrong {
            let mut own = drawing();
            change(&mut own);
            assert_eq!(write_drawing(&own), None, "{name}");
        }
        let large = Drawing { frame: (4097, 7), ..drawing() };
        assert_eq!(write_drawing(&large), None);
    }

    proptest! {
        /// Whatever lies there is refused, or is what would be written for it.
        #[test]
        fn nothing_else_is_believed(at in any::<prop::sample::Index>(), own in any::<u8>()) {
            let mut bytes = write_drawing(&drawing()).unwrap();
            let at = at.index(bytes.len());
            bytes[at] = own;
            if let Ok(own) = read_drawing(&bytes) {
                prop_assert_eq!(write_drawing(&own), Some(bytes));
            }
        }
    }
}
