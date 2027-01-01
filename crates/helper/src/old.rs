//! The codecs of the first films on home computers: Cinepak, those of Windows (Video 1 and RLE) and those of `QuickTime` (Animation, Video and Graphics).
//! Their pictures are red, green and blue, many of them by a palette, which may change along the film. And both versions of what Flash has for films of
//! screens, which are of the same kind.

use std::sync::atomic::AtomicBool;

use capstan_paint::{Colour, Fields, Place, Plane, Samples};
use capstan_talk::{LONGEST_SIDE, Reason};
use paranoid_film::Track;
use paranoid_oldvideo::{Error, Limits, Needs, Palette, Run, Said, Setup, repaint};

use crate::codec::{WORK, Why};

/// The colours of a palette.
const COLOURS: usize = 256;

/// The most bytes of a change of a palette that mean something: four that say which colours it has, and four for each.
pub(crate) const REPAINT: u64 = 4 + 4 * 256;

/// So much is held for each palette that samples go by.
pub(crate) const HELD_FOR_ONE: usize = 4 * COLOURS;

/// Samples in a row, and the palette that the next ones go by.
pub(crate) struct Old {
    run: Run,
    setup: Setup,
    limits: Limits,
    /// Whether the size is only what the file says: the samples of Flash's say it themselves, and that is what counts.
    is_sized_by_file: bool,
    /// Whether the film says that the next sample is a key picture.
    is_key: Option<bool>,
}

impl Old {
    pub(crate) fn new(track: &Track, max_pixels: u64) -> Result<Self, Reason> {
        let limits = Limits { max_side: LONGEST_SIDE, max_pixels, max_work: WORK };
        let screen = |codec| {
            let (width, height) = (track.size.0.max(1), track.size.1.max(1));
            let setup = Setup { codec, width, height, bits: 24, palette: None };
            Ok(Self { is_sized_by_file: true, ..Self::of(&setup, limits)? })
        };
        match &track.codec {
            b"FSV1" => screen(paranoid_oldvideo::Codec::Screen),
            b"FSV2" => screen(paranoid_oldvideo::Codec::Screen2),
            _ => Self::of(&setup(track, track.form)?, limits),
        }
    }

    fn of(setup: &Setup, limits: Limits) -> Result<Self, Reason> {
        let run =
            Run::new(limits, setup).map_err(|error| error.why().unwrap_or(Reason::Damaged))?;
        Ok(Self { run, setup: *setup, limits, is_sized_by_file: false, is_key: None })
    }

    /// Goes by another description of the same track from the next sample on. Of what is decoded already only the palette can change.
    pub(crate) fn go_by(&mut self, track: &Track, form: usize) -> Result<(), Reason> {
        let next = setup(track, form)?;
        if self.run.is_empty() {
            *self = Self::of(&next, self.limits)?;
            return Ok(());
        }
        let same = Setup { palette: self.setup.palette, ..next };
        if same != self.setup || next.palette.is_some() != self.setup.palette.is_some() {
            return Err(Reason::Unsupported);
        }
        next.palette.map_or(Ok(()), |own| self.set(&own))
    }

    /// The palette that the next sample goes by, if it goes by one.
    pub(crate) fn palette(&self) -> Option<Palette> {
        self.setup.palette.filter(|_| self.run.has_palette())
    }

    pub(crate) fn set(&mut self, palette: &Palette) -> Result<(), Reason> {
        self.setup.palette = Some(*palette);
        self.run.set_palette(palette).map_err(|error| error.why().unwrap_or(Reason::TooMuch))
    }

    pub(crate) fn push(&mut self, data: &[u8]) -> Result<Said, Error> {
        if self.is_sized_by_file && !data.is_empty() {
            self.size_by(data)?;
        }
        self.run.push_told(data, self.is_key.take())
    }

    /// What the film says of the next sample: Flash's second version goes by it, as its pictures are made of the last key picture.
    pub(crate) const fn next_is_key(&mut self, is_key: Option<bool>) {
        self.is_key = is_key;
    }

    /// Goes by the size that the first sample says which has anything. Those before it show nothing.
    fn size_by(&mut self, data: &[u8]) -> Result<(), Error> {
        let is_second = self.setup.codec == paranoid_oldvideo::Codec::Screen2;
        let Some(setup) = Setup::of_screen(data, is_second) else { return Ok(()) };
        let mut run = Run::new(self.limits, &setup)?;
        for _ in 0..self.run.len() {
            run.push(&[])?;
        }
        (self.run, self.setup, self.is_sized_by_file) = (run, setup, false);
        Ok(())
    }

    pub(crate) fn len(&self) -> usize {
        self.run.len()
    }

    pub(crate) fn needs(&self, sample: usize) -> Result<Option<Needs>, Error> {
        self.run.needs(sample)
    }

    pub(crate) fn picture_told<'d>(
        &mut self,
        sample: usize,
        data: impl Fn(usize) -> &'d [u8],
        stop: &AtomicBool,
        worth: impl Fn(usize) -> u64,
        each: impl Fn(usize),
    ) -> Result<Option<Split>, Option<Reason>> {
        let own = self.run.picture_told(sample, data, stop, worth, each).map_err(Why::why)?;
        own.map(|own| Split::of(&own)).transpose().map_err(Some)
    }

    pub(crate) fn held(&self) -> u64 {
        self.run.held()
    }

    pub(crate) fn let_go_by(&mut self, pixels: u64, worth: impl Fn(usize) -> u64) {
        self.run.let_go_by(pixels, worth);
    }

    pub(crate) fn set_max_pixels(&mut self, pixels: u64) {
        self.limits.max_pixels = pixels;
        self.run.set_max_pixels(pixels);
    }
}

/// What a file says of a track's pictures, by one of its descriptions. (AVI has only one.)
fn setup(track: &Track, form: usize) -> Result<Setup, Reason> {
    if let Some(own) = track.setup(*b"strf") {
        return Setup::of_windows(own).ok_or(Reason::Damaged);
    }
    let own = track.setup(*b"stsd").or_else(|| track.setup(*b"priv")).ok_or(Reason::Damaged)?;
    Setup::of_quicktime(own, form).ok_or(Reason::Damaged)
}

/// A palette after changes to it, which are given from the last one back: so a film that is entered far from its beginning needs few of them, as no more
/// are asked for once each colour was said.
pub(crate) struct Repainted {
    own: Palette,
    is_said: [bool; COLOURS],
}

impl Repainted {
    /// `own` is the palette before all of them.
    pub(crate) const fn new(own: &Palette) -> Self {
        Self { own: *own, is_said: [false; COLOURS] }
    }

    /// Takes the change before those that it was given. True once those before that one change nothing.
    pub(crate) fn before(&mut self, chunk: &[u8]) -> bool {
        // What it says is the same in both, and what it does not say is not.
        let (mut some, mut other): (Palette, Palette) = ([[0; 3]; COLOURS], [[1; 3]; COLOURS]);
        repaint(&mut some, chunk);
        repaint(&mut other, chunk);
        let all = self.own.iter_mut().zip(&mut self.is_said);
        for ((own, is_said), (some, other)) in all.zip(some.iter().zip(&other)) {
            if some == other && !*is_said {
                *own = *some;
                *is_said = true;
            }
        }
        self.is_said.iter().all(|own| *own)
    }

    pub(crate) const fn palette(self) -> Palette {
        self.own
    }
}

/// A picture as it is painted, each of its three colours by itself. (How opaque it is is not kept: there is nothing behind it.)
pub(crate) struct Split {
    width: usize,
    height: usize,
    red: Vec<u8>,
    green: Vec<u8>,
    blue: Vec<u8>,
}

impl Split {
    fn of(own: &paranoid_oldvideo::Picture) -> Result<Self, Reason> {
        let pixels = own.pixels.as_chunks::<4>().0;
        let part = |of: fn(&[u8; 4]) -> u8| {
            let mut all = Vec::new();
            all.try_reserve_exact(pixels.len()).map_err(|_unavailable| Reason::TooMuch)?;
            all.extend(pixels.iter().map(of));
            Ok(all)
        };
        let side = |own: u32| usize::try_from(own).map_err(|_too_large| Reason::TooMuch);
        Ok(Self {
            width: side(own.width)?,
            height: side(own.height)?,
            red: part(|[own, _, _, _]| *own)?,
            green: part(|[_, own, _, _]| *own)?,
            blue: part(|[_, _, own, _]| *own)?,
        })
    }

    /// As [`crate::codec::Picture::to_paint`].
    pub(crate) fn to_paint(&self, colour: impl Fn(Colour) -> Colour) -> capstan_paint::Picture<'_> {
        let plane =
            |own| Plane { width: self.width, height: self.height, samples: Samples::Narrow(own) };
        capstan_paint::Picture {
            light: plane(&self.green),
            colours: Some([plane(&self.blue), plane(&self.red)]),
            halved: (false, false),
            depth: 8,
            // 0 is that they are colours themselves, whatever the file says.
            colour: Colour { matrix: 0, ..colour(Colour::UNSAID) },
            full: true,
            place: Place::Middle,
            fields: Fields::One,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both ways to a palette end with the same one, and going back ends as soon as it can.
    #[test]
    fn a_palette_is_found_from_its_last_changes() {
        let change = |first: u8, count: u8, grey: u8| {
            let mut own = vec![first, count, 0, 0];
            let many = if count == 0 { 256 } else { usize::from(count) };
            own.extend([grey, grey, grey, 0].repeat(many));
            own
        };
        let all = [change(0, 2, 10), change(0, 0, 20), change(5, 3, 30), change(6, 1, 40)];
        let mut forwards = [[7; 3]; COLOURS];
        for own in &all {
            repaint(&mut forwards, own);
        }
        let mut back = Repainted::new(&[[7; 3]; COLOURS]);
        assert_eq!(all.iter().rev().position(|own| back.before(own)), Some(2));
        assert_eq!(back.palette(), forwards);
        // What none of them says stays as it was.
        let mut few = Repainted::new(&[[7; 3]; COLOURS]);
        assert!(!few.before(&all[3]));
        let few = few.palette();
        assert_eq!((few[5], few[6], few[7]), ([7; 3], [40; 3], [7; 3]));
    }
}
