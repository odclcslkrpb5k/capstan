//! Turns a decoded picture into what the screen shows: from light and two colours of 8 to 12 bits to
//! blue, green, red and an unused byte, at any size.
//!
//! All of it is whole numbers. A picture that is made smaller by more than half is averaged over
//! blocks first, so that thin lines do not flicker; the rest is done between the two nearest samples.
//! High dynamic range is brought into the ordinary one: `light.rs`.

mod colour;
mod light;
mod part;
mod scale;
mod turn;

use std::fmt;
use std::num::NonZeroUsize;
use std::thread;

use colour::Mix;
use scale::{Columns, Tap, taps};

pub use part::{Part, paint_part};
pub use turn::Turn;

/// Bytes of a pixel that is painted: blue, green, red, and one that is 0.
pub const PIXEL: usize = 4;

/// Samples of a plane, as decoders have them: in bytes where 8 bits are all there is.
#[derive(Debug, Clone, Copy)]
pub enum Samples<'a> {
    /// Of 8 bits.
    Narrow(&'a [u8]),
    /// Of any depth.
    Wide(&'a [u16]),
    /// Still with the decoder, which gives one row after another: so nothing is copied first.
    Rows(&'a dyn Rows),
}

/// A plane that gives its rows, to several threads at a time.
pub trait Rows: Sync + fmt::Debug {
    /// Row `number`, or an empty one if there is none. All rows of a plane are as long, and of the same kind.
    fn row(&self, number: usize) -> Row<'_>;
}

/// A row of [`Rows`].
#[derive(Debug, Clone, Copy)]
pub enum Row<'a> {
    /// Of 8 bits.
    Narrow(&'a [u8]),
    /// Of any depth.
    Wide(&'a [u16]),
}

/// One plane of a picture: rows from the top, each from the left, with nothing in between.
#[derive(Debug, Clone, Copy)]
pub struct Plane<'a> {
    /// Samples in a row.
    pub width: usize,
    /// Rows.
    pub height: usize,
    /// `width * height` of them.
    pub samples: Samples<'a>,
}

/// Where the samples of the colours lie, if there are fewer of them than of light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// At the left of the pixels they belong to, and between two rows: usual for films.
    Left,
    /// At their upper left corner.
    Corner,
    /// In the middle of all of them, as in MPEG-1.
    Middle,
    /// The same, where what is halved is halved once more, as in old films for computers: one for 4 by 4 pixels (4:1:0).
    Fours,
}

/// When the rows of a picture were taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fields {
    /// All at one time.
    #[default]
    One,
    /// The first row and every other one after it at one time, and those between them later. What moved is not where it was then, so
    /// they are only shown as far as they fit the earlier ones.
    UpperFirst,
    /// The first row is one of the later ones.
    LowerFirst,
}

impl Fields {
    /// With the times changed over: so a picture is painted as it was at the later one.
    #[must_use]
    pub const fn later(self) -> Self {
        match self {
            Self::One => Self::One,
            Self::UpperFirst => Self::LowerFirst,
            Self::LowerFirst => Self::UpperFirst,
        }
    }
}

/// What the numbers of colours mean, each by its number in ITU-T H.273.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colour {
    /// How much light a number is: 16 and 18 are high dynamic range, whose colours are taken for those of BT.2020, as BT.2100 has it. All others are
    /// taken as the screen has them.
    pub transfer: u8,
    /// How they are mixed. One that is not known is guessed from the height, as players do.
    pub matrix: u8,
    /// How light a film in PQ gets, in candela per square metre; 0 where that is not said. Highlights are brought together by it.
    pub brightest: u16,
}

impl Colour {
    /// Nothing is said of them.
    pub const UNSAID: Self = Self { transfer: 2, matrix: 2, brightest: 0 };
}

/// A decoded picture and what its numbers mean.
#[derive(Debug, Clone, Copy)]
pub struct Picture<'a> {
    /// How light it is.
    pub light: Plane<'a>,
    /// The two colours, blue first, unless it is grey.
    pub colours: Option<[Plane<'a>; 2]>,
    /// Whether the colours have half the columns, and half the rows.
    pub halved: (bool, bool),
    /// Bits of a sample, 8 to 12.
    pub depth: u8,
    /// What the numbers mean.
    pub colour: Colour,
    /// All numbers are used, and not only those in the middle.
    pub full: bool,
    /// Where the samples of colours lie.
    pub place: Place,
    /// When its rows were taken.
    pub fields: Fields,
}

impl Picture<'_> {
    /// How many pixels have one sample of the colours, side by side and above each other.
    fn steps(&self) -> (usize, usize) {
        let halved = if self.place == Place::Fours { 4 } else { 2 };
        let step = |is_halved: bool| if is_halved { halved } else { 1 };
        (step(self.halved.0), step(self.halved.1))
    }
}

/// Why nothing was painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The planes do not fit each other, their own size or the depth.
    Picture,
    /// The room for the pixels is not of the size that was given.
    Room,
    /// There is no memory.
    Memory,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Picture => "a picture whose parts do not fit",
            Self::Room => "room of another size than the picture",
            Self::Memory => "no memory to paint in",
        })
    }
}

impl std::error::Error for Error {}

/// Paints a picture as large as `width` times `height` pixels, whatever its own shape, on so many
/// threads.
///
/// # Errors
/// As [`Error`] says. What is in `out` is then of no use.
pub fn paint(
    picture: &Picture<'_>,
    (width, height): (usize, usize),
    out: &mut [u8],
    threads: NonZeroUsize,
) -> Result<(), Error> {
    let row = width.checked_mul(PIXEL).filter(|row| *row > 0).ok_or(Error::Room)?;
    if row.checked_mul(height) != Some(out.len()) || height == 0 {
        return Err(Error::Room);
    }
    check(picture)?;
    // Whole blocks of pixels that would fall on one.
    let whole = picture.light;
    let block = (scale::block(whole.width, width), scale::block(whole.height, height));
    let smaller = |plane| scale::smaller(plane, block, picture.fields, threads);
    let light = smaller(&whole)?;
    let colours = match &picture.colours {
        Some([blue, red]) => Some([smaller(blue)?, smaller(red)?]),
        None => None,
    };
    let half = |own: bool, place| if own { Some(place) } else { None };
    let place = if picture.place == Place::Fours { Place::Middle } else { picture.place };
    let across = half(picture.halved.0, place);
    let down = half(picture.halved.1, place);
    let steps = picture.steps();
    let size = (light.width, light.height);
    let small = colours.as_ref().map_or(size, |[blue, _]| (blue.width, blue.height));
    // Between rows is where the colours of the others are, so only `Corner` moves them; and between columns those of `Middle`.
    let down = down.map(|place| place == Place::Corner);
    let across = across.map(|place| place != Place::Middle);
    let job = Job {
        columns: Columns::new(taps((size.0, 1), size.0, width, None)?),
        colour_columns: Columns::new(taps((size.0, steps.0), small.0, width, across)?),
        rows: taps((size.1, 1), size.1, height, None)?,
        colour_rows: taps((size.1, steps.1), small.1, height, down)?,
        mix: Mix::new(picture),
        light,
        colours,
    };
    let each = height.div_ceil(threads.get());
    let bands = out.chunks_mut(row.saturating_mul(each));
    let parts = bands.enumerate().map(|(number, band)| (number.saturating_mul(each), band));
    share(parts, |(from, band)| job.band(from, row, band))
}

/// Does each part on a thread of its own, the first on this one.
fn share<P: Send>(
    mut parts: impl Iterator<Item = P>,
    work: impl Fn(P) -> Result<(), Error> + Sync,
) -> Result<(), Error> {
    let Some(first) = parts.next() else { return Ok(()) };
    thread::scope(|scope| {
        let work = &work;
        let others: Vec<_> = parts
            .map(|part| thread::Builder::new().spawn_scoped(scope, move || work(part)))
            .collect();
        let mut done = work(first);
        for other in others {
            // No thread to be had is a lack of memory too, or of what the system allows.
            let one = other
                .map_err(|_refused| Error::Memory)
                .and_then(|own| own.join().unwrap_or(Err(Error::Memory)));
            done = done.and(one);
        }
        done
    })
}

/// Whether so many rows are there, all of a length and of one kind.
fn are_alike(rows: &dyn Rows, width: usize, height: usize) -> bool {
    let kind = |own| match own {
        Row::Narrow(own) => (true, own.len()),
        Row::Wide(own) => (false, own.len()),
    };
    let (is_narrow, _) = kind(rows.row(0));
    (0..height).all(|number| kind(rows.row(number)) == (is_narrow, width))
}

/// Whether the parts of a picture fit each other.
fn check(picture: &Picture<'_>) -> Result<(), Error> {
    let fits = |plane: &Plane<'_>| {
        let count = plane.width.checked_mul(plane.height).filter(|own| *own > 0);
        match plane.samples {
            Samples::Narrow(own) => count == Some(own.len()),
            Samples::Wide(own) => count == Some(own.len()),
            Samples::Rows(own) => count.is_some() && are_alike(own, plane.width, plane.height),
        }
    };
    let light = &picture.light;
    let steps = picture.steps();
    let small = (light.width.div_ceil(steps.0), light.height.div_ceil(steps.1));
    let colours = picture.colours.iter().flatten();
    let all = colours.clone().all(|own| fits(own) && (own.width, own.height) == small);
    if fits(light) && all && (8..=12).contains(&picture.depth) {
        Ok(())
    } else {
        Err(Error::Picture)
    }
}

/// All that the threads share.
struct Job<'a> {
    light: scale::Own<'a>,
    colours: Option<[scale::Own<'a>; 2]>,
    columns: Columns,
    colour_columns: Columns,
    rows: Vec<Tap>,
    colour_rows: Vec<Tap>,
    mix: Mix,
}

/// Memory for a row, of so many samples.
fn line(length: usize) -> Result<Vec<i32>, Error> {
    let mut own = Vec::new();
    own.try_reserve_exact(length).map_err(|_error| Error::Memory)?;
    own.resize(length, 0);
    Ok(own)
}

impl Job<'_> {
    /// Paints the rows from one on, as many as there is room for.
    fn band(&self, from: usize, row: usize, out: &mut [u8]) -> Result<(), Error> {
        let width = self.columns.len();
        let mut wide = line(self.light.width)?;
        let mut light = line(width)?;
        let small = self.colours.as_ref().map_or(0, |[blue, _]| blue.width);
        let mut narrow = line(small)?;
        // Without colours these stay in the middle, which is none.
        let mut blue = line(width)?;
        let mut red = line(width)?;
        let taps = self.rows.iter().zip(&self.colour_rows).skip(from);
        for (pixels, (tap, colour_tap)) in out.chunks_exact_mut(row).zip(taps) {
            self.light.row(*tap, &mut wide);
            scale::along(&wide, &self.columns, &mut light);
            if let Some([blues, reds]) = &self.colours {
                blues.row(*colour_tap, &mut narrow);
                scale::along(&narrow, &self.colour_columns, &mut blue);
                reds.row(*colour_tap, &mut narrow);
                scale::along(&narrow, &self.colour_columns, &mut red);
                self.mix.row(&light, &blue, &red, pixels);
            } else {
                self.mix.grey_row(&light, pixels);
            }
        }
        Ok(())
    }
}
