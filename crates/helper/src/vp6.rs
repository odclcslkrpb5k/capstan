//! VP6 as films have it. Its frames do not say all: in AVI the file says how large the picture is, and the lowest row comes first; Flash has a byte before
//! each frame that says what is to be left out, and films with transparency, which have two frames in each sample.

use std::sync::atomic::AtomicBool;

use paranoid_vp6::{Error, Limits, Needs, Part, Picture, Run, Said, Shape, flash, split};

/// What a sample of a film has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    /// A frame, whose lowest row comes first, as in AVI: `VP60`, `VP61` and `VP62`.
    Turned,
    /// That byte, and a frame: `VP6F`.
    Flash,
    /// That byte, and two frames, the second of which says how much the first one covers: `VP6A`. We have nothing below it to show, so only the first is
    /// decoded.
    Covering,
}

impl Form {
    pub(crate) fn of(codec: [u8; 4]) -> Self {
        match &codec.map(|own| own.to_ascii_lowercase()) {
            b"vp6f" => Self::Flash,
            b"vp6a" => Self::Covering,
            _ => Self::Turned,
        }
    }

    /// What is to be shown of the picture, if the sample says it, and the frame. A sample that is too short has none, which a decoder is told as well: it
    /// counts them.
    fn frame(self, sample: &[u8]) -> (Option<Part>, &[u8]) {
        let read = |sample| flash(sample).map_or((None, &[][..]), |(part, own)| (Some(part), own));
        match self {
            Self::Turned => (None, sample),
            Self::Flash => read(sample),
            Self::Covering => {
                let (part, both) = read(sample);
                (part, split(both).map_or(&[][..], |own| own.0))
            }
        }
    }
}

/// A decoder of such samples.
pub(crate) struct Film {
    run: Run,
    limits: Limits,
    form: Form,
}

impl Film {
    /// `size` is what the file says of the picture.
    pub(crate) fn new(limits: Limits, codec: [u8; 4], (width, height): (u32, u32)) -> Self {
        let form = Form::of(codec);
        let has_size = form == Form::Turned && width > 0 && height > 0;
        let part = if has_size { Part::Most { width, height } } else { Part::All };
        let shape = Shape { from_below: form == Form::Turned, part };
        Self { run: Run::new(limits, shape), limits, form }
    }

    /// Reads the headers of the next sample. What the first one says is to be left out is so for all: another size would be another film.
    pub(crate) fn push(&mut self, sample: &[u8]) -> Result<Said, Error> {
        let (part, frame) = self.form.frame(sample);
        if let Some(part) = part.filter(|_| self.run.is_empty()) {
            self.run = Run::new(self.limits, Shape { from_below: false, part });
        }
        self.run.push(frame)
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
    ) -> Result<Option<Picture>, Error> {
        let form = self.form;
        self.run.picture_told(sample, |own| form.frame(data(own)).1, stop, worth, each)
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
