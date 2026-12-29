//! Painting only a part of a picture: what the file says is to be seen.

use std::num::NonZeroUsize;

use crate::{Colour, Error, Fields, Picture, Plane, Row, Rows, Samples, check, colour, paint};

/// A part of a picture, in pixels as they are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    /// Columns before it.
    pub x: usize,
    /// Rows above it.
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// The rows of a plane within a part.
#[derive(Debug)]
struct Within<'a> {
    plane: Plane<'a>,
    part: Part,
}

impl Within<'_> {
    fn plane(&self) -> Plane<'_> {
        let Part { width, height, .. } = self.part;
        Plane { width, height, samples: Samples::Rows(self) }
    }
}

impl Rows for Within<'_> {
    fn row(&self, number: usize) -> Row<'_> {
        /// None of it where it does not reach so far.
        fn some<T>(row: &[T], from: usize, count: usize) -> &[T] {
            row.get(from..from.saturating_add(count)).unwrap_or(&[])
        }
        let Part { x, y, width, height } = self.part;
        let number = if number < height { number.saturating_add(y) } else { usize::MAX };
        let from = number.saturating_mul(self.plane.width).saturating_add(x);
        match self.plane.samples {
            Samples::Narrow(own) => Row::Narrow(some(own, from, width)),
            Samples::Wide(own) => Row::Wide(some(own, from, width)),
            Samples::Rows(own) => match own.row(number) {
                Row::Narrow(own) => Row::Narrow(some(own, x, width)),
                Row::Wide(own) => Row::Wide(some(own, x, width)),
            },
        }
    }
}

/// Up to the next number that can be divided by `step`, and so much less of the length.
fn from(at: usize, length: usize, step: usize) -> (usize, usize) {
    let next = at.checked_next_multiple_of(step).unwrap_or(usize::MAX);
    (next, length.saturating_sub(next.saturating_sub(at)))
}

/// Paints a part of a picture as [`paint`] does all of it.
///
/// It begins where a sample of its colours does, and with a row of the first of two times: up to three rows and one column of it may be left
/// out for that, and none is seen that should not be. A part that is not within the picture is of another one, and all of this one is painted.
///
/// # Errors
/// As [`Error`] says. What is in `out` is then of no use.
pub fn paint_part(
    picture: &Picture<'_>,
    part: Part,
    size: (usize, usize),
    out: &mut [u8],
    threads: NonZeroUsize,
) -> Result<(), Error> {
    check(picture)?;
    let step = |is_halved: bool| if is_halved { 2 } else { 1 };
    let steps = (step(picture.halved.0), step(picture.halved.1));
    let times = if picture.fields == Fields::One { 1 } else { 2 };
    let (x, width) = from(part.x, part.width, steps.0);
    let (y, height) = from(part.y, part.height, steps.1.saturating_mul(times));
    let is_within = |at: usize, length: usize, all: usize| {
        length > 0 && at.checked_add(length).is_some_and(|end| end <= all)
    };
    let light = picture.light;
    if !is_within(x, width, light.width) || !is_within(y, height, light.height) {
        return paint(picture, size, out, threads);
    }
    let within = |plane, steps: (usize, usize)| {
        let part = Part {
            x: x.checked_div(steps.0).unwrap_or(0),
            y: y.checked_div(steps.1).unwrap_or(0),
            width: width.div_ceil(steps.0),
            height: height.div_ceil(steps.1),
        };
        Within { plane, part }
    };
    let light = within(light, (1, 1));
    let colours = picture.colours.map(|own| own.map(|own| within(own, steps)));
    let colours = colours.as_ref().map(|[blue, red]| [blue.plane(), red.plane()]);
    // Of what is guessed by the height, the part has another.
    let matrix = colour::known(picture.colour.matrix, picture.light.height);
    let colour = Colour { matrix, ..picture.colour };
    paint(&Picture { light: light.plane(), colours, colour, ..*picture }, size, out, threads)
}
