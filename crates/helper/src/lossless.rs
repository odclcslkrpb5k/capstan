//! Video that loses nothing, as it is captured and archived: what is the same for `HuffYUV`, whose pictures each stand alone ([`crate::alone`]), and for FFV1.
//! Both have samples of more kinds than are painted, so some are brought to one that is.

use std::num::NonZeroUsize;
use std::sync::atomic::AtomicBool;

use capstan_paint::{Colour, Fields, Place, Samples};
use capstan_talk::{LONGEST_SIDE, Reason};
use paranoid_film::Track;
use paranoid_lossless::ffv1::{Needs, Run, Said};
use paranoid_lossless::{Colours, Error, Limits, Picture, Plane};

use crate::codec::{WORK, Why, fields, parts};

/// The most bits of a sample that are painted. No screen shows as many as archives keep, which is up to 16.
const MOST_BITS: u32 = 12;

/// What only the file says of such pictures.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Manner {
    fields: Fields,
    /// Whether samples use all of their range.
    is_full: Option<bool>,
}

impl Manner {
    pub(crate) fn of(track: &Track) -> Self {
        let own = track.fields.map(|own| own.is_upper_shown_first);
        Self {
            fields: own.map_or(Fields::One, |is_upper| fields(false, is_upper)),
            is_full: track.colour.and_then(|own| own.is_full),
        }
    }
}

/// A picture that can be painted.
pub(crate) struct Stored {
    /// Without how opaque it is, as there is nothing behind it; with no more than [`MOST_BITS`], and no fewer colours than one for a square of four pixels.
    own: Picture,
    manner: Manner,
}

impl Stored {
    pub(crate) fn of(mut own: Picture, manner: Manner) -> Result<Self, Reason> {
        own.planes.truncate(if own.info.colours == Colours::Grey { 1 } else { 3 });
        own.info.has_alpha = false;
        if let Some(above) = own.info.depth.checked_sub(MOST_BITS).filter(|above| *above > 0) {
            for plane in &mut own.planes {
                if let paranoid_lossless::Samples::More(all) = &mut plane.samples {
                    for own in all {
                        *own = own.checked_shr(above).unwrap_or(0);
                    }
                }
            }
            own.info.depth = MOST_BITS;
        }
        if let Colours::Yuv { across, down } = own.info.colours {
            if across > 2 || down > 2 {
                return Err(Reason::Unsupported);
            }
            let light = own.planes.first().map_or((0, 0), |own| (own.width, own.height));
            for plane in own.planes.iter_mut().skip(1) {
                if across == 2 {
                    widen(plane, light.0.div_ceil(2))?;
                }
                if down == 2 {
                    heighten(plane, light.1.div_ceil(2))?;
                }
            }
            own.info.colours = Colours::Yuv { across: across.min(1), down: down.min(1) };
        }
        Ok(Self { own, manner })
    }

    /// Its memory, once it is wanted no more.
    pub(crate) fn room(self) -> Picture {
        self.own
    }

    /// As [`crate::codec::Picture::to_paint`].
    pub(crate) fn to_paint(
        &self,
        colour: impl Fn(Colour) -> Colour,
    ) -> Result<capstan_paint::Picture<'_>, Reason> {
        let info = self.own.info;
        let (mut light, mut colours) = parts(&self.own.planes, |own| capstan_paint::Plane {
            width: own.width,
            height: own.height,
            samples: match &own.samples {
                paranoid_lossless::Samples::Eight(own) => Samples::Narrow(own),
                paranoid_lossless::Samples::More(own) => Samples::Wide(own),
            },
        })?;
        let mut mixed = colour(Colour::UNSAID);
        let (halved, usual) = match info.colours {
            // Without colours there was nothing to leave room for, and so programs use all of the range.
            Colours::Grey => ((false, false), true),
            Colours::Yuv { across, down } => ((across > 0, down > 0), false),
            Colours::Rgb => {
                // They come as red, green and blue, and are painted from green, blue and red.
                if let Some([first, second]) = &mut colours {
                    std::mem::swap(&mut light, first);
                    std::mem::swap(first, second);
                }
                mixed.matrix = 0;
                ((false, false), true)
            }
        };
        let is_plain = info.colours == Colours::Rgb;
        Ok(capstan_paint::Picture {
            light,
            colours,
            halved,
            depth: u8::try_from(info.depth).map_err(|_too_many| Reason::Unsupported)?,
            colour: mixed,
            full: is_plain || self.manner.is_full.unwrap_or(usual),
            place: Place::Left,
            fields: self.manner.fields,
        })
    }
}

/// Twice as many columns, or one less than that, where there was a colour for four pixels side by side. Each lies on the first of its pixels, so those between
/// are halfway between both beside them.
fn widen(plane: &mut Plane, wanted: usize) -> Result<(), Reason> {
    fn all<T: Copy>(
        from: &[T],
        (width, wanted): (usize, usize),
        between: fn(T, T) -> T,
    ) -> Result<Vec<T>, Reason> {
        let mut all = Vec::new();
        all.try_reserve_exact(from.len().saturating_mul(2))
            .map_err(|_unavailable| Reason::TooMuch)?;
        for row in from.chunks(width.max(1)) {
            // The last has none after it.
            let after = row.iter().skip(1).chain(row.last());
            let both = row.iter().zip(after);
            all.extend(both.flat_map(|(own, next)| [*own, between(*own, *next)]).take(wanted));
        }
        Ok(all)
    }
    let sides = (plane.width, wanted);
    plane.samples = match &plane.samples {
        paranoid_lossless::Samples::Eight(own) => {
            paranoid_lossless::Samples::Eight(all(own, sides, u8::midpoint)?)
        }
        paranoid_lossless::Samples::More(own) => {
            paranoid_lossless::Samples::More(all(own, sides, u16::midpoint)?)
        }
    };
    plane.width = wanted;
    Ok(())
}

/// The same with rows. Each lies in the middle of its four, so both that it becomes are nearer to it than to the one beside them: three parts of it to one.
fn heighten(plane: &mut Plane, wanted: usize) -> Result<(), Reason> {
    fn all<T: Copy>(
        from: &[T],
        (width, wanted): (usize, usize),
        between: fn(T, T) -> T,
    ) -> Result<Vec<T>, Reason> {
        let mut all = Vec::new();
        let count = width.saturating_mul(wanted);
        all.try_reserve_exact(count).map_err(|_unavailable| Reason::TooMuch)?;
        let rows = || from.chunks(width.max(1));
        // The first has none before it, and the last none after.
        let before = rows().take(1).chain(rows());
        let after = rows().skip(1).chain(rows().last());
        let each = rows().zip(before).zip(after);
        let pairs = each.flat_map(|((own, before), after)| [(own, before), (own, after)]);
        for (own, beside) in pairs.take(wanted) {
            let near = |(own, beside): (&T, &T)| between(*own, between(*own, *beside));
            all.extend(own.iter().zip(beside).map(near));
        }
        Ok(all)
    }
    let sides = (plane.width, wanted);
    plane.samples = match &plane.samples {
        paranoid_lossless::Samples::Eight(own) => {
            paranoid_lossless::Samples::Eight(all(own, sides, u8::midpoint)?)
        }
        paranoid_lossless::Samples::More(own) => {
            paranoid_lossless::Samples::More(all(own, sides, u16::midpoint)?)
        }
    };
    plane.height = wanted;
    Ok(())
}

/// A decoder of FFV1. A sample with nothing in it shows the picture before it for longer.
pub(crate) struct Ffv1 {
    run: Run,
    manner: Manner,
    /// For each sample the last up to it that shows a picture.
    shown: Vec<Option<usize>>,
}

impl Ffv1 {
    pub(crate) fn new(
        track: &Track,
        max_pixels: u64,
        threads: NonZeroUsize,
    ) -> Result<Self, Reason> {
        let limits = Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
        // Its first versions have none: each picture that others go on from says it.
        let description = track.setup(*b"glbl").or_else(|| track.setup(*b"priv"));
        let run = Run::new(limits, track.size, description.filter(|own| !own.is_empty()))
            .map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
        Ok(Self { run: run.on_threads(threads), manner: Manner::of(track), shown: Vec::new() })
    }

    pub(crate) fn push(&mut self, data: &[u8]) -> Result<Said, Error> {
        self.shown.try_reserve(1).map_err(|_unavailable| Error::OutOfMemory)?;
        let number = self.run.len();
        let said = self.run.push(data);
        if self.run.len() > number {
            let is_seen = !data.is_empty();
            let own = if is_seen { Some(number) } else { self.shown.last().copied().flatten() };
            self.shown.push(own);
        }
        said
    }

    pub(crate) fn len(&self) -> usize {
        self.run.len()
    }

    fn shown(&self, sample: usize) -> Option<usize> {
        self.shown.get(sample).copied().flatten()
    }

    pub(crate) fn needs(&self, sample: usize) -> Result<Option<Needs>, Error> {
        self.shown(sample).map_or(Ok(None), |own| self.run.needs(own))
    }

    pub(crate) fn picture_told<'d>(
        &mut self,
        sample: usize,
        data: impl Fn(usize) -> &'d [u8],
        stop: &AtomicBool,
        worth: impl Fn(usize) -> u64,
        each: impl Fn(usize),
    ) -> Result<Option<Stored>, Option<Reason>> {
        let Some(own) = self.shown(sample) else { return Ok(None) };
        let made = self.run.picture_told(own, data, stop, worth, each).map_err(Why::why)?;
        made.map(|own| Stored::of(own, self.manner)).transpose().map_err(Some)
    }

    pub(crate) fn held(&self) -> u64 {
        self.run.held()
    }

    pub(crate) fn let_go_by(&mut self, pixels: u64, worth: impl Fn(usize) -> u64) {
        self.run.let_go_by(pixels, worth);
    }

    pub(crate) fn set_max_pixels(&mut self, pixels: u64) {
        self.run.set_max_pixels(pixels);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Colours for sixteen pixels become some for four, also where the picture ends in the middle of them.
    #[test]
    fn colours_come_to_lie_between_those_beside_them() {
        let mut own = Plane {
            width: 2,
            height: 2,
            samples: paranoid_lossless::Samples::Eight(vec![0, 100, 40, 140]),
        };
        widen(&mut own, 3).unwrap();
        assert_eq!((own.width, own.height), (3, 2));
        let paranoid_lossless::Samples::Eight(all) = &own.samples else { panic!("wide") };
        assert_eq!(all, &[0, 50, 100, 40, 90, 140]);
        heighten(&mut own, 3).unwrap();
        assert_eq!((own.width, own.height), (3, 3));
        let paranoid_lossless::Samples::Eight(all) = &own.samples else { panic!("wide") };
        assert_eq!(all, &[0, 50, 100, 10, 60, 110, 30, 80, 130]);
    }
}
