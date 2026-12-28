//! The graphics processor, as the helper sees it: another program has its driver (`capstan-chip`), and gets pictures to make as numbers that
//! were read and checked here, with their coded blocks. At any error it is not asked again, and all is decoded here: `docs/plan.md`, section 7.

#[path = "chip/h264.rs"]
mod h264;
#[cfg(feature = "hevc")]
#[path = "chip/hevc.rs"]
mod hevc;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use capstan_coded::{Call, Made, SURFACES, Start};

use crate::codec::FAR;
use crate::forward::Forward;

/// It cannot, whatever the reason: nobody can do more about any than decode the film here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cannot;

/// What is still to be decoded for a picture: pictures, and the pixels that they have together.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Needs {
    pub(crate) frames: usize,
    pub(crate) pixels: u64,
}

/// Whether decoding can begin at a sample.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Said {
    pub(crate) begins: bool,
}

/// What the program with the driver is to do for one sample.
pub(crate) struct Work<P> {
    start: Start,
    /// One for the whole picture, or one for each of its fields.
    jobs: Vec<Vec<u8>>,
    part: Part,
    /// The picture without its samples.
    frame: P,
}

/// Samples of a plane, as many bits as they have.
pub(crate) enum Plane {
    Narrow(Vec<u8>),
    Wide(Vec<u16>),
}

/// Our decoder of what the graphics processor can decode too.
pub(crate) trait Decoder {
    type Picture;
    type Error;

    /// That it is wanted no more.
    const STOPPED: Self::Error;

    fn is_stopped(own: &Self::Error) -> bool;
    fn push(&mut self, data: &[u8]) -> Result<Said, Self::Error>;
    fn len(&self) -> usize;
    fn needs(&self, sample: usize) -> Result<Option<Needs>, Self::Error>;
    /// Pixels of the picture of a sample.
    fn pixels(&self, sample: usize) -> u64;
    fn held(&self) -> u64;
    fn let_go_by(&mut self, pixels: u64, worth: impl Fn(usize) -> u64);
    fn set_max_pixels(&mut self, pixels: u64);
    fn picture_told<'d>(
        &mut self,
        sample: usize,
        data: impl Fn(usize) -> &'d [u8],
        stop: &AtomicBool,
        worth: impl Fn(usize) -> u64,
        each: impl Fn(usize),
    ) -> Result<Option<Self::Picture>, Self::Error>;
    /// Reads the headers of a sample, and gives its picture a surface.
    fn read(
        &mut self,
        sample: usize,
        data: &[u8],
        room: &mut Room<'_>,
    ) -> Result<Option<Work<Self::Picture>>, Cannot>;
    /// What the picture of a sample is made of. Something may be missing of it, as [`Self::is_sound`] says.
    fn uses(&self, sample: usize) -> Vec<usize>;
    /// All that it is made of is there.
    fn is_sound(&self, sample: usize) -> bool;
    /// Puts planes into a picture: each with its width and height.
    fn fill(frame: &mut Self::Picture, planes: [(Part, Plane); 3]);
    fn is_same(one: &Self::Picture, other: &Self::Picture) -> bool;
}

/// Both decoders have the same, each with types of its own.
macro_rules! decoder {
    ($codec:ident, $read:expr) => {
        impl Decoder for $codec::Run {
            type Picture = $codec::Picture;
            type Error = $codec::Error;

            const STOPPED: Self::Error = $codec::Error::Stopped;

            fn is_stopped(own: &Self::Error) -> bool {
                *own == Self::STOPPED
            }

            fn push(&mut self, data: &[u8]) -> Result<Said, Self::Error> {
                self.push(data).map(|own| Said { begins: own.begins })
            }

            fn len(&self) -> usize {
                self.len()
            }

            fn needs(&self, sample: usize) -> Result<Option<Needs>, Self::Error> {
                let own = self.needs(sample)?;
                Ok(own.map(|own| Needs { frames: own.frames, pixels: own.pixels }))
            }

            fn pixels(&self, sample: usize) -> u64 {
                let own = self.info(sample);
                own.map_or(0, |own| u64::from(own.width).saturating_mul(own.height.into()))
            }

            fn held(&self) -> u64 {
                self.held()
            }

            fn let_go_by(&mut self, pixels: u64, worth: impl Fn(usize) -> u64) {
                self.let_go_by(pixels, worth);
            }

            fn set_max_pixels(&mut self, pixels: u64) {
                self.set_max_pixels(pixels);
            }

            fn picture_told<'d>(
                &mut self,
                sample: usize,
                data: impl Fn(usize) -> &'d [u8],
                stop: &AtomicBool,
                worth: impl Fn(usize) -> u64,
                each: impl Fn(usize),
            ) -> Result<Option<Self::Picture>, Self::Error> {
                self.picture_told(sample, data, stop, worth, each)
            }

            fn read(
                &mut self,
                sample: usize,
                data: &[u8],
                room: &mut Room<'_>,
            ) -> Result<Option<Work<Self::Picture>>, Cannot> {
                $read(self, sample, data, room)
            }

            fn uses(&self, sample: usize) -> Vec<usize> {
                self.uses(sample).collect()
            }

            fn is_sound(&self, sample: usize) -> bool {
                self.said(sample).sound
            }

            fn fill(frame: &mut Self::Picture, planes: [(Part, Plane); 3]) {
                let layer = |(part, own): (Part, Plane)| $codec::Layer {
                    width: part.width,
                    height: part.height,
                    samples: match own {
                        Plane::Narrow(own) => $codec::Samples::Narrow(own),
                        Plane::Wide(own) => $codec::Samples::Wide(own),
                    },
                };
                frame.planes = planes.into_iter().map(layer).collect();
            }

            fn is_same(one: &Self::Picture, other: &Self::Picture) -> bool {
                one.planes == other.planes
            }
        }
    };
}

decoder!(paranoid_h264, h264::work);
#[cfg(feature = "hevc")]
decoder!(paranoid_hevc, hevc::work);

/// A picture that lies in a surface.
#[derive(Debug, Clone, Copy)]
struct Lies {
    /// Its run and its sample.
    own: (u64, usize),
    surface: u8,
    /// When each of its fields is shown, as its codec counts.
    order: [i32; 2],
}

/// All pictures that lie in surfaces. What was of use last is at the end.
///
/// With each picture a driver is told which others are held, and may forget what it knows of any other, such as its vectors. So no more are here
/// than can be told, and all are told: pictures are made out of turn.
#[derive(Debug, Default)]
pub(crate) struct Surfaces(Vec<Lies>);

impl Surfaces {
    fn of(&self, own: (u64, usize)) -> Option<u8> {
        self.0.iter().find(|other| other.own == own).map(|own| own.surface)
    }

    /// One for a picture, beside no more than so many others. For it those go that were of no use for longest and are not to stay.
    fn take(
        &mut self,
        (own, order): ((u64, usize), [i32; 2]),
        most: usize,
        stays: impl Fn((u64, usize)) -> bool,
    ) -> Option<u8> {
        self.0.retain(|other| other.own != own);
        while self.0.len() > most {
            let at = self.0.iter().position(|own| !stays(own.own))?;
            self.0.remove(at);
        }
        let is_free = |own: &u8| self.0.iter().all(|other| other.surface != *own);
        let surface = (0..SURFACES).find(is_free)?;
        self.0.push(Lies { own, surface, order });
        Some(surface)
    }

    /// Puts what a picture is made of behind all that was of no use for longer.
    fn was_of_use(&mut self, is_used: impl Fn((u64, usize)) -> bool) {
        self.0.sort_by_key(|own| is_used(own.own));
    }
}

/// The surfaces as one run sees them, and which of its pictures are still needed.
pub(crate) struct Room<'a> {
    surfaces: &'a mut Surfaces,
    run: u64,
    needed: &'a BTreeSet<usize>,
}

impl Room<'_> {
    #[cfg(test)]
    fn of(&self, sample: usize) -> Option<u8> {
        self.surfaces.of((self.run, sample))
    }

    /// All that lie somewhere, but for one sample's own: each sample, if it is of this run, with its surface and its order.
    fn others(&self, sample: usize) -> impl Iterator<Item = (Option<usize>, u8, [i32; 2])> {
        let others = self.surfaces.0.iter().filter(move |own| own.own != (self.run, sample));
        others.map(|own| ((own.own.0 == self.run).then_some(own.own.1), own.surface, own.order))
    }

    /// One for a sample with its order, that is made of these, beside no more than so many others.
    fn take(
        &mut self,
        (sample, order): (usize, [i32; 2]),
        held: impl Iterator<Item = usize>,
        most: usize,
    ) -> Result<u8, Cannot> {
        let held: BTreeSet<_> = held.collect();
        let run = self.run;
        self.surfaces.was_of_use(|own| own.0 == run && held.contains(&own.1));
        let needed = self.needed;
        let stays =
            |own: (u64, usize)| own.0 == run && (held.contains(&own.1) || needed.contains(&own.1));
        self.surfaces.take(((run, sample), order), most, stays).ok_or(Cannot)
    }
}

/// The program with the driver, started for pictures of one size.
#[derive(Debug)]
pub(crate) struct Chip {
    talk: UnixStream,
    /// What it reads, and where it puts pictures.
    work: File,
    picture: File,
    start: Start,
    surfaces: Surfaces,
    number: u32,
}

impl Chip {
    /// Waits until it has started its driver and locked itself in.
    pub(crate) fn start(
        talk: UnixStream,
        work: File,
        picture: File,
        start: Start,
        surfaces: Surfaces,
    ) -> Result<Self, Cannot> {
        let mut own = Self { talk, work, picture, start, surfaces, number: 0 };
        let bytes = start.write().map_err(|_malformed| Cannot)?;
        own.talk.write_all(&bytes).map_err(|_gone| Cannot)?;
        own.hear(0)?;
        Ok(own)
    }

    /// Does what is to be done for a sample. The pictures that it is made of have to have been made here before. It is there for
    /// [`Self::planes`] if it is wanted.
    fn picture(&mut self, jobs: &[Vec<u8>], data: &[u8], is_wanted: bool) -> Result<(), Cannot> {
        for (left, own) in (0..jobs.len()).rev().zip(jobs) {
            // Of two fields only the second makes it whole.
            self.make(own, data, is_wanted && left == 0)?;
        }
        Ok(())
    }

    /// The part of the picture that was handed over last that is to be seen: light, and both colours.
    fn planes(&self, part: Part) -> Result<[(Part, Plane); 3], Cannot> {
        let [across, high] = [self.start.width, self.start.height].map(usize::from);
        let half = part.halved();
        let from = (&self.picture, across);
        let place = across.saturating_mul(high);
        // One thread for each half of the bytes or so.
        let (light, colours) = if self.start.is_deep {
            let colours = || half.colours(from, place, wide).map(|own| own.map(Plane::Wide));
            both(|| part.light(from, wide).map(Plane::Wide), colours)?
        } else {
            let colours = || half.colours(from, place, narrow).map(|own| own.map(Plane::Narrow));
            both(|| part.light(from, narrow).map(Plane::Narrow), colours)?
        };
        let [blue, red] = colours;
        Ok([(part, light), (half, blue), (half, red)])
    }

    fn make(&mut self, job: &[u8], data: &[u8], is_wanted: bool) -> Result<(), Cannot> {
        let length = |own: &[u8]| u32::try_from(own.len()).map_err(|_too_many| Cannot);
        self.number = self.number.checked_add(1).ok_or(Cannot)?;
        let call = Call { number: self.number, job: length(job)?, coded: length(data)?, is_wanted };
        let told = call.write().map_err(|_malformed| Cannot)?;
        self.work.write_all_at(job, 0).map_err(|_error| Cannot)?;
        self.work.write_all_at(data, call.job.into()).map_err(|_error| Cannot)?;
        self.talk.write_all(&told).map_err(|_gone| Cannot)?;
        self.hear(self.number)
    }

    fn hear(&mut self, number: u32) -> Result<(), Cannot> {
        let mut bytes = [0; Made::LENGTH];
        self.talk.read_exact(&mut bytes).map_err(|_gone| Cannot)?;
        (Made::read(&bytes) == Ok(Made { number })).then_some(()).ok_or(Cannot)
    }
}

/// The graphics processor, as all stretches of a film share it.
pub(crate) type Shared = Rc<RefCell<Lent>>;

/// What is there of it.
#[derive(Debug, Default)]
pub(crate) enum Lent {
    /// Nothing, or not any more.
    #[default]
    None,
    /// The program is there. It is told how large pictures are once that is known.
    /// It is not asked for the first picture, which our decoder has sooner than the driver has started (`is_first`), unless that is [`FAR`].
    Offered { talk: UnixStream, work: File, picture: File, is_first: bool },
    /// And whether a picture of it was as ours.
    Running { chip: Chip, is_checked: bool },
}

impl Lent {
    /// Whether a picture of a run is there, for others to be made of it.
    fn has(&self, own: (u64, usize)) -> bool {
        match self {
            Self::Running { chip, .. } => chip.surfaces.of(own).is_some(),
            Self::None | Self::Offered { .. } => false,
        }
    }
}

/// Samples in a row, whose pictures the graphics processor makes; or our decoder, once that cannot.
pub(crate) struct ChipRun<D: Decoder> {
    /// Reads all headers, and is our decoder.
    run: Box<D>,
    lent: Shared,
    number: u64,
    kept: Forward<Arc<D::Picture>>,
}

impl<D: Decoder> ChipRun<D> {
    /// `number` is another for each run of a film.
    pub(crate) fn new(run: Box<D>, lent: Shared, number: u64, most: u64) -> Self {
        Self { run, lent, number, kept: Forward::new(most) }
    }

    fn is_on(&self) -> bool {
        !matches!(*self.lent.borrow(), Lent::None | Lent::Offered { is_first: true, .. })
    }

    /// Whether the processor is asked for a sample. What a picture is made of may be missing, as after a film was entered in the middle: such
    /// ones our decoder makes as well as can be.
    fn is_for_it(&self, sample: usize) -> bool {
        self.run.is_sound(sample)
    }

    /// The samples to be made for a picture, in this order: those that it is made of and that are not there, and itself.
    fn way(&self, lent: &Lent, wanted: usize) -> BTreeSet<usize> {
        way(wanted, |own| self.run.uses(own), |own| lent.has((self.number, own)))
    }

    pub(crate) fn push(&mut self, data: &[u8]) -> Result<Said, D::Error> {
        self.run.push(data)
    }

    pub(crate) fn len(&self) -> usize {
        self.run.len()
    }

    pub(crate) fn needs(&self, sample: usize) -> Result<Option<Needs>, D::Error> {
        let Some(mut own) = self.run.needs(sample)? else { return Ok(None) };
        if self.is_on() && self.is_for_it(sample) {
            own.frames =
                if self.kept.has(sample) { 0 } else { self.way(&self.lent.borrow(), sample).len() };
            // Room is needed for it alone: those that it is made of are with the processor.
            own.pixels = if own.frames > 0 { self.run.pixels(sample) } else { 0 };
        }
        Ok(Some(own))
    }

    pub(crate) fn held(&self) -> u64 {
        // Our decoder may still have some from before the processor was there, or since it is not any more.
        self.kept.held().saturating_add(self.run.held())
    }

    pub(crate) fn let_go_by(&mut self, pixels: u64, worth: impl Fn(usize) -> u64) {
        if self.is_on() {
            self.run.let_go_by(0, |_| 0);
            self.kept.let_go_by(pixels, worth);
        } else {
            self.run.let_go_by(pixels, worth);
        }
    }

    pub(crate) fn set_max_pixels(&mut self, pixels: u64) {
        self.kept.set_most(pixels);
        self.run.set_max_pixels(pixels);
    }

    /// As that of our decoder.
    pub(crate) fn picture_told<'d>(
        &mut self,
        sample: usize,
        data: impl Fn(usize) -> &'d [u8],
        stop: &AtomicBool,
        worth: impl Fn(usize) -> u64,
        each: impl Fn(usize),
    ) -> Result<Option<Arc<D::Picture>>, D::Error> {
        if let Lent::Offered { is_first, .. } = &mut *self.lent.borrow_mut()
            && self.run.needs(sample)?.is_some_and(|own| own.pixels >= FAR)
        {
            *is_first = false;
        }
        if self.is_on() && self.is_for_it(sample) {
            match self.go(sample, &data, stop, &worth, &each) {
                Ok(()) if self.kept.has(sample) => return Ok(self.kept.get(sample).cloned()),
                // There was no room for it. Our decoder says so too, or finds a way.
                Ok(()) => {}
                Err(None) => return Err(D::STOPPED),
                Err(Some(Cannot)) => {
                    // Not again for this film. The socket is closed by this, and that ends the program.
                    *self.lent.borrow_mut() = Lent::None;
                    self.kept.let_go_by(0, |_| 0);
                }
            }
        }
        if let Lent::Offered { is_first, .. } = &mut *self.lent.borrow_mut() {
            *is_first = false;
        }
        Ok(self.run.picture_told(sample, data, stop, worth, each)?.map(Arc::new))
    }

    /// Has all made that is on the way to a picture. An error with nothing in it is that this is wanted no more.
    fn go<'d>(
        &mut self,
        wanted: usize,
        data: &impl Fn(usize) -> &'d [u8],
        stop: &AtomicBool,
        worth: &impl Fn(usize) -> u64,
        each: &impl Fn(usize),
    ) -> Result<(), Option<Cannot>> {
        if self.kept.has(wanted) {
            return Ok(());
        }
        let lent = Rc::clone(&self.lent);
        let mut lent = lent.borrow_mut();
        let way = self.way(&lent, wanted);
        let needed = needed(&way, |own| self.run.uses(own));
        let pixels = self.run.pixels(wanted);
        let worthy = self.kept.worthy(&way, pixels, worth);
        for (done, (sample, needed)) in needed.into_iter().enumerate() {
            if stop.load(Ordering::Acquire) {
                return Err(None);
            }
            each(way.len().saturating_sub(done));
            match self.make(&mut lent, (sample, &needed), worthy.contains(&sample), data, stop)? {
                Done::Shown(own) => {
                    self.kept.keep(sample, Some((Arc::new(own), pixels)), wanted, worth);
                }
                Done::None => {
                    self.kept.keep(sample, None, wanted, worth);
                }
                Done::There => {}
            }
        }
        Ok(())
    }

    /// Makes the picture of the next sample.
    fn make<'d>(
        &mut self,
        lent: &mut Lent,
        (sample, needed): (usize, &BTreeSet<usize>),
        is_wanted: bool,
        data: &impl Fn(usize) -> &'d [u8],
        stop: &AtomicBool,
    ) -> Result<Done<D::Picture>, Option<Cannot>> {
        let mut fresh = Surfaces::default();
        let surfaces = match lent {
            Lent::Running { chip, .. } => &mut chip.surfaces,
            Lent::None | Lent::Offered { .. } => &mut fresh,
        };
        let mut room = Room { surfaces, run: self.number, needed };
        let Some(work) = self.run.read(sample, data(sample), &mut room)? else {
            return Ok(Done::None);
        };
        // What was made of an earlier one of this sample is no longer right for others, as [`way`] says.
        room.surfaces
            .0
            .retain(|own| own.own.0 != self.number || !self.run.uses(own.own.1).contains(&sample));
        if !matches!(lent, Lent::Running { .. }) {
            let Lent::Offered { talk, work: memory, picture, .. } = std::mem::take(lent) else {
                return Err(Some(Cannot));
            };
            let chip = Chip::start(talk, memory, picture, work.start, fresh)?;
            *lent = Lent::Running { chip, is_checked: false };
        }
        let Lent::Running { chip, is_checked } = lent else { return Err(Some(Cannot)) };
        let is_wanted = is_wanted || !*is_checked;
        if chip.start != work.start {
            return Err(Some(Cannot));
        }
        chip.picture(&work.jobs, data(sample), is_wanted)?;
        if !is_wanted {
            return Ok(Done::There);
        }
        let mut made = work.frame;
        D::fill(&mut made, chip.planes(work.part)?);
        // The formats say exactly what each sample is. A processor that has another once is not asked again.
        if !*is_checked {
            let ours = match self.run.picture_told(sample, data, stop, |_| 0, |_| ()) {
                Err(error) if D::is_stopped(&error) => {
                    // Nothing is wrong. It is looked at with the next one.
                    return Err(None);
                }
                own => own.ok().flatten().ok_or(Cannot)?,
            };
            if !D::is_same(&ours, &made) {
                return Err(Some(Cannot));
            }
            *is_checked = true;
        }
        Ok(Done::Shown(made))
    }
}

/// The samples to be made for a picture. What is there stays as it is, but where something that it was made of is made again: of H.264 a driver
/// knows by its place in memory what the vectors of a picture point to, and the new one has another place.
fn way(
    wanted: usize,
    uses: impl Fn(usize) -> Vec<usize>,
    is_there: impl Fn(usize) -> bool,
) -> BTreeSet<usize> {
    let mut again = BTreeSet::new();
    loop {
        let (mut way, mut there) = (BTreeSet::from([wanted]), BTreeSet::new());
        let mut rest = vec![wanted];
        while let Some(own) = rest.pop() {
            for own in uses(own) {
                if is_there(own) && !again.contains(&own) {
                    there.insert(own);
                } else if way.insert(own) {
                    rest.push(own);
                }
            }
        }
        let known = again.len();
        again
            .extend(there.into_iter().filter(|own| uses(*own).iter().any(|own| way.contains(own))));
        // Each time there are more of them, of the few that there are.
        if again.len() == known {
            return way;
        }
    }
}

/// For each sample of a way, what it and those after it are made of.
fn needed(
    way: &BTreeSet<usize>,
    uses: impl Fn(usize) -> Vec<usize>,
) -> BTreeMap<usize, BTreeSet<usize>> {
    let mut all = BTreeSet::new();
    let mut from = |sample: &usize| {
        all.extend(uses(*sample));
        // Also those that come after it: they may be there already.
        (*sample, all.clone())
    };
    way.iter().rev().map(&mut from).collect()
}

/// What came of a sample.
enum Done<P> {
    Shown(P),
    /// It is there for others that are made of it.
    There,
    /// It shows nothing.
    None,
}

/// The part of a plane that is to be seen.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Part {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
}

impl Part {
    /// Of the brightness, where so much is not shown at the left, the right, above and below.
    fn new((width, height): (u32, u32), hidden: [u32; 4]) -> Result<Self, Cannot> {
        let [left, right, top, bottom] = hidden;
        let width = width.saturating_sub(left.saturating_add(right));
        let height = height.saturating_sub(top.saturating_add(bottom));
        let [left, top, width, height] = [left, top, width, height].map(usize::try_from);
        let all = (|| Ok(Self { left: left?, top: top?, width: width?, height: height? }))();
        all.map_err(|_too_many: std::num::TryFromIntError| Cannot)
    }

    /// Of a colour.
    fn halved(self) -> Self {
        Self {
            left: self.left / 2,
            top: self.top / 2,
            width: self.width.div_ceil(2),
            height: self.height.div_ceil(2),
        }
    }

    /// Reads the brightness from a picture that has so many samples in a line. `sample` makes one of its bytes.
    fn light<T, const BYTES: usize>(
        self,
        from: (&File, usize),
        sample: impl Fn([u8; BYTES]) -> T,
    ) -> Result<Vec<T>, Cannot> {
        let mut to = self.room()?;
        self.pieces(from, 0, BYTES, |bytes| {
            to.extend(bytes.as_chunks().0.iter().map(|own| sample(*own)));
        })?;
        Ok(to)
    }

    /// Reads both colours, that come in turn, from a place on: where the brightness ends, of which a line is as long.
    fn colours<T, const BYTES: usize>(
        self,
        from: (&File, usize),
        place: usize,
        sample: impl Fn([u8; BYTES]) -> T,
    ) -> Result<[Vec<T>; 2], Cannot> {
        let (mut blue, mut red) = (self.room()?, self.room()?);
        let pairs =
            Self { left: self.left.saturating_mul(2), width: self.width.saturating_mul(2), ..self };
        pairs.pieces(from, place, BYTES, |bytes| {
            let (own, _) = bytes.as_chunks::<BYTES>().0.as_chunks::<2>();
            blue.extend(own.iter().map(|own| sample(own[0])));
            red.extend(own.iter().map(|own| sample(own[1])));
        })?;
        Ok([blue, red])
    }

    /// Room for its samples.
    fn room<T>(self) -> Result<Vec<T>, Cannot> {
        let mut to = Vec::new();
        to.try_reserve_exact(self.width.saturating_mul(self.height)).map_err(|_error| Cannot)?;
        Ok(to)
    }

    /// Reads it from a plane that begins at a place, with so many samples in a line and bytes in a sample, and hands on one piece after another.
    fn pieces(
        self,
        (from, across): (&File, usize),
        place: usize,
        bytes: usize,
        mut each: impl FnMut(&[u8]),
    ) -> Result<(), Cannot> {
        let mut piece = Vec::new();
        piece.try_reserve_exact(PIECE).map_err(|_error| Cannot)?;
        piece.resize(PIECE, 0);
        // With nothing to leave out between lines they are read as one.
        let (lines, length) = if self.width == across {
            (1, self.width.saturating_mul(self.height))
        } else {
            (self.height, self.width)
        };
        for line in 0..lines {
            let at = self.top.saturating_add(line).saturating_mul(across);
            let at = at.saturating_add(self.left).saturating_add(place).saturating_mul(bytes);
            let end = at.saturating_add(length.saturating_mul(bytes));
            for at in (at..end).step_by(PIECE) {
                let to = piece.get_mut(..end.saturating_sub(at).min(PIECE)).ok_or(Cannot)?;
                let at = u64::try_from(at).map_err(|_too_far| Cannot)?;
                from.read_exact_at(to, at).map_err(|_error| Cannot)?;
                each(to);
            }
        }
        Ok(())
    }
}

/// So many bytes of a picture are read at a time: few enough that they are still in the processor's own memory (256 KiB in those of 2015) as
/// they are taken apart, and enough that asking the system for them costs next to nothing. Two samples of two bytes fit whole.
const PIECE: usize = 1 << 16;

/// A sample of 8 bits.
fn narrow([own]: [u8; 1]) -> u8 {
    own
}

/// A sample of 10 bits, which are the upper ones of two bytes.
fn wide(own: [u8; 2]) -> u16 {
    /// Bits below those that count.
    const EMPTY: u32 = 6;
    u16::from_le_bytes(own) >> EMPTY
}

/// Does the first on a thread of its own, and the other here meanwhile. Without a thread there is no picture.
fn both<A: Send, B>(
    first: impl FnOnce() -> Result<A, Cannot> + Send,
    other: impl FnOnce() -> Result<B, Cannot>,
) -> Result<(A, B), Cannot> {
    thread::scope(|scope| {
        let there = thread::Builder::new().spawn_scoped(scope, first).map_err(|_error| Cannot)?;
        let here = other();
        Ok((there.join().map_err(|_panic| Cannot)??, here?))
    })
}

#[cfg(test)]
#[expect(clippy::print_stdout, reason = "it measures")]
#[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
mod tests {
    use std::os::fd::{AsFd as _, OwnedFd};
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    use capstan_coded::Codec;
    use paranoid_h264::{Limits, Run};

    use super::*;
    use crate::index::{Index, Most};

    /// What was of no use for longest goes, but never what is still needed; and without any that may go there is none.
    #[test]
    fn surfaces_go_by_their_last_use() {
        const MOST: usize = 4;
        let mut own = Surfaces::default();
        let nothing = BTreeSet::new();
        for sample in 0..=MOST {
            let mut room = Room { surfaces: &mut own, run: 0, needed: &nothing };
            // Each is made of the first one.
            assert!(room.take((sample, [0; 2]), [0].into_iter(), MOST).is_ok());
        }
        let needed = BTreeSet::from([1]);
        let mut room = Room { surfaces: &mut own, run: 0, needed: &needed };
        assert!(room.take((5, [0; 2]), [0].into_iter(), MOST).is_ok());
        let there: Vec<_> = (0..6).map(|sample| room.of(sample).is_some()).collect();
        assert_eq!(there, [true, true, false, true, true, true]);
        // The same sample of another run is another picture.
        assert_eq!(Room { surfaces: &mut own, run: 1, needed: &nothing }.of(0), None);
        let all: BTreeSet<_> = (0..6).collect();
        let mut room = Room { surfaces: &mut own, run: 0, needed: &all };
        assert_eq!(room.take((6, [0; 2]), [].into_iter(), MOST), Err(Cannot));
    }

    /// 4 is made of 0, and 2 of both. If 0 is made again, so is 4; and what has nothing to do with it stays.
    #[test]
    fn what_was_made_of_another_one_is_made_again() {
        let uses = |own: usize| match own {
            1 => vec![0],
            4 => vec![0, 1],
            2 | 3 => vec![0, 4],
            6 => vec![4, 5],
            _ => Vec::new(),
        };
        let way =
            |wanted, there: &[usize]| Vec::from_iter(way(wanted, uses, |own| there.contains(&own)));
        assert_eq!(way(2, &[0, 1, 4]), [2]);
        assert_eq!(way(2, &[4]), [0, 1, 2, 4]);
        assert_eq!(way(2, &[1, 4]), [0, 1, 2, 4]);
        assert_eq!(way(6, &[4]), [5, 6]);
        assert_eq!(way(6, &[]), [0, 1, 4, 5, 6]);
    }

    /// Where 10 is there already, 9 and 11 are still to be made: 10 has to stay while 9 is made.
    #[test]
    fn what_later_ones_are_made_of_is_needed_until_then() {
        let uses = |own: usize| match own {
            11 => vec![1, 10, 9],
            9 => vec![1, 6],
            _ => Vec::new(),
        };
        let own = needed(&BTreeSet::from([9, 11]), uses);
        let own: Vec<_> = own.into_iter().map(|own| (own.0, Vec::from_iter(own.1))).collect();
        assert_eq!(own, [(9, vec![1, 6, 9, 10]), (11, vec![1, 9, 10])]);
    }

    /// What is to be seen of a picture is read sample by sample, however large it is and whatever is left out at its sides.
    #[test]
    fn a_part_of_a_picture_is_read_as_it_lies() {
        for (across, high) in [(64_usize, 48_usize), (400, 200)] {
            // Two bytes for each sample, with nothing in the lower 6 bits, and half as many again for the colours.
            let count = across * high / 2 * 3;
            let bytes: Vec<u8> = (0..count)
                .flat_map(|own| (u16::try_from(own * 7919 % 1021).unwrap() << 6).to_le_bytes())
                .collect();
            let file = memory("picture");
            file.write_all_at(&bytes, 0).unwrap();
            let byte = |at: usize| bytes[at];
            let number = |at: usize| u16::from_le_bytes([bytes[2 * at], bytes[2 * at + 1]]) >> 6;
            for (left, top, width, height) in
                [(0, 0, across, high), (0, 4, across, high - 8), (6, 2, across - 10, high - 2)]
            {
                let part = Part { left, top, width, height };
                let half = part.halved();
                let place = |x: usize, y: usize| (top + y) * across + left + x;
                let light: Vec<_> =
                    (0..height).flat_map(|y| (0..width).map(move |x| place(x, y))).collect();
                let colour = |second: usize| {
                    let row = move |y: usize| (high + top / 2 + y) * across + left + second;
                    (0..half.height)
                        .flat_map(move |y| (0..half.width).map(move |x| row(y) + 2 * x))
                        .collect::<Vec<_>>()
                };
                let from = (&file, across);
                let own = part.light(from, narrow).unwrap();
                assert!(own.iter().copied().eq(light.iter().map(|at| byte(*at))));
                let own = part.light(from, wide).unwrap();
                assert!(own.iter().copied().eq(light.iter().map(|at| number(*at))));
                let own = half.colours(from, across * high, narrow).unwrap();
                assert_eq!(
                    own,
                    [0, 1].map(|own| colour(own).into_iter().map(byte).collect::<Vec<_>>())
                );
                let own = half.colours(from, across * high, wide).unwrap();
                assert_eq!(
                    own,
                    [0, 1].map(|own| colour(own).into_iter().map(number).collect::<Vec<_>>())
                );
            }
        }
    }

    fn memory(name: &str) -> File {
        rustix::fs::memfd_create(name, rustix::fs::MemfdFlags::CLOEXEC).unwrap().into()
    }

    /// The samples of a stream that has a unit of kind 9 before each.
    fn samples(film: &[u8]) -> Vec<&[u8]> {
        let is_first = |own: &[u8]| own[..4] == [0, 0, 0, 1] && own[4] & 31 == 9;
        let begins = film.windows(5).enumerate().filter(|own| is_first(own.1)).map(|own| own.0);
        let mut at: Vec<_> = begins.collect();
        at.push(film.len());
        at.windows(2).map(|own| &film[own[0]..own[1]]).collect()
    }

    /// How a stand-in for the program with the driver behaves.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Case {
        Good,
        /// It ends before it has said that it is there.
        NeverThere,
        /// It ends when it is asked for this one.
        EndsAt(u32),
        /// One sample of its first picture is not as it should be.
        WrongPicture,
        /// It answers something that was not asked.
        WrongNumber,
        /// It says that a picture is there, and there is none.
        NoPicture,
    }

    /// How many bytes a line has, and all of them.
    type Lines = (usize, Vec<u8>);

    /// A film, by its digits; where its setup is; and our decoder with that.
    struct Known<D: Decoder> {
        digits: &'static str,
        code: [u8; 4],
        begin: fn(&[u8]) -> D,
        planes: fn(&D::Picture) -> Vec<Lines>,
        is_same: fn(&D::Picture, &D::Picture) -> bool,
    }

    /// Each plane as a processor stores it: how many bytes a line has, and all of them.
    macro_rules! planes {
        ($codec:ident) => {
            |own| {
                let bytes = |own: &$codec::Layer| match &own.samples {
                    $codec::Samples::Narrow(all) => (own.width, all.clone()),
                    $codec::Samples::Wide(all) => (
                        own.width * 2,
                        all.iter().flat_map(|own| (own << 6).to_le_bytes()).collect(),
                    ),
                };
                own.planes.iter().map(bytes).collect()
            }
        };
    }

    const H264: Known<paranoid_h264::Run> = Known {
        digits: include_str!("../films/h264.mp4.hex"),
        code: *b"avcC",
        begin: |setup| {
            let mut run = paranoid_h264::Run::new(paranoid_h264::Limits::default());
            run.setup(setup).unwrap();
            run
        },
        planes: planes!(paranoid_h264),
        is_same: |one, other| {
            one.planes == other.planes && (one.info, one.fields) == (other.info, other.fields)
        },
    };

    #[cfg(feature = "hevc")]
    const fn hevc(digits: &'static str) -> Known<paranoid_hevc::Run> {
        Known {
            digits,
            code: *b"hvcC",
            begin: |setup| {
                let mut run = paranoid_hevc::Run::new(paranoid_hevc::Limits::default());
                run.setup(setup).unwrap();
                run
            },
            planes: planes!(paranoid_hevc),
            is_same: |one, other| one == other,
        }
    }

    /// Our decoder with a film from a sample on, and the film's samples from there.
    fn film<D: Decoder>(known: &Known<D>, from: usize) -> (impl Fn() -> Box<D>, Vec<Vec<u8>>) {
        let digits: Vec<_> = known.digits.chars().filter_map(|own| own.to_digit(16)).collect();
        let bytes: Vec<_> =
            digits.chunks(2).map(|two| u8::try_from(two[0] * 16 + two[1]).unwrap()).collect();
        let shared = memory("film");
        shared.write_all_at(&bytes, 0).unwrap();
        let length = u64::try_from(bytes.len()).unwrap();
        let (index, _) = Index::open(&shared, length, Most::default()).unwrap();
        let setup = index.film().tracks()[0].setup(known.code).unwrap().to_vec();
        let samples: Vec<_> = (from..index.film().count(0))
            .map(|number| {
                let mut own = Vec::new();
                index.load(0, number, &mut own).unwrap();
                own
            })
            .collect();
        let all = samples.clone();
        let begin = known.begin;
        let run = move || {
            let mut run = Box::new(begin(&setup));
            for own in &all {
                assert!(D::push(&mut run, own).is_ok());
            }
            run
        };
        (run, samples)
    }

    /// Does what the program does, with our decoder for a driver. It is asked for these samples, one after another.
    fn stand_in<D: Decoder>(
        case: Case,
        mut talk: UnixStream,
        memory: [&File; 2],
        (known, from, asked): (&Known<D>, usize, &[usize]),
    ) {
        let [work, picture] = memory;
        let mut first = [0; Start::LENGTH];
        talk.read_exact(&mut first).unwrap();
        let start = Start::read(&first).unwrap();
        if case == Case::NeverThere {
            return;
        }
        talk.write_all(&Made { number: 0 }.write().unwrap()).unwrap();
        let (run, samples) = film(known, from);
        let mut run = run();
        let across = usize::from(start.width) * if start.is_deep { 2 } else { 1 };
        let mut bytes = [0; Call::LENGTH];
        while talk.read_exact(&mut bytes).is_ok() {
            let call = Call::read(&bytes).unwrap();
            if case == Case::EndsAt(call.number) {
                return;
            }
            // What it is told can be read by the one that has the driver.
            let mut job = vec![0; usize::try_from(call.job).unwrap()];
            work.read_exact_at(&mut job, 0).unwrap();
            match start.codec {
                Codec::H264 => assert!(capstan_coded::Job::read(&job, call.coded).is_ok()),
                Codec::Hevc => assert!(capstan_coded::hevc::Job::read(&job, call.coded).is_ok()),
            }
            let sample = asked[usize::try_from(call.number).unwrap() - 1];
            let never = AtomicBool::new(false);
            let own = D::picture_told(&mut run, sample, |own| &samples[own], &never, |_| 0, |_| ());
            let own = own.ok().unwrap().unwrap();
            let [light, blue, red]: [_; 3] = (known.planes)(&own).try_into().unwrap();
            let bytes = if start.is_deep { 2 } else { 1 };
            let colours = blue.1.chunks(blue.0).zip(red.1.chunks(red.0)).map(|(blue, red)| {
                let pairs = blue.chunks(bytes).zip(red.chunks(bytes));
                pairs.flat_map(|(blue, red)| [blue, red].concat()).collect::<Vec<_>>()
            });
            let after = usize::from(start.height);
            let lines = light.1.chunks(light.0).map(<[u8]>::to_vec).enumerate();
            let lines = lines.chain(colours.enumerate().map(|own| (own.0 + after, own.1)));
            for (line, mut own) in lines {
                own[bytes - 1] ^= u8::from(case == Case::WrongPicture && line == 0);
                if case != Case::NoPicture {
                    picture.write_all_at(&own, u64::try_from(line * across).unwrap()).unwrap();
                }
            }
            let number = call.number + u32::from(case == Case::WrongNumber);
            talk.write_all(&Made { number }.write().unwrap()).unwrap();
        }
    }

    /// Each picture is what our decoder makes, whatever the program does. It is to be asked for those that it can make, and is still there at the
    /// end if it did nothing wrong.
    fn costs_no_picture<D: Decoder + 'static>(
        known: &Known<D>,
        from: usize,
        case: Case,
        asked: &[usize],
    ) {
        let (new, samples) = film(known, from);
        let (talk, theirs) = UnixStream::pair().unwrap();
        let (work, picture) = (memory("work"), memory("picture"));
        let seen = [&work, &picture].map(|own| own.try_clone().unwrap());
        thread::scope(|scope| {
            scope.spawn(move || stand_in(case, theirs, seen.each_ref(), (known, from, asked)));
            let lent =
                Rc::new(RefCell::new(Lent::Offered { talk, work, picture, is_first: false }));
            let mut run = ChipRun::new(new(), Rc::clone(&lent), 0, 60_000_000);
            let mut ours = new();
            let never = AtomicBool::new(false);
            for number in 0..samples.len() {
                let data = |own: usize| samples[own].as_slice();
                let made = run.picture_told(number, data, &never, |_| 0, |_| ()).ok().unwrap();
                let wanted = D::picture_told(&mut ours, number, data, &never, |_| 0, |_| ());
                match (made, wanted.ok().unwrap()) {
                    (Some(made), Some(wanted)) => {
                        assert!((known.is_same)(&made, &wanted), "{case:?}: picture {number}");
                    }
                    (made, wanted) => assert!(made.is_none() && wanted.is_none(), "{number}"),
                }
            }
            let stays = case == Case::Good;
            assert_eq!(matches!(*lent.borrow(), Lent::Running { .. }), stays, "{case:?}");
            assert_eq!(matches!(*lent.borrow(), Lent::None), !stays, "{case:?}");
            // By this its socket is closed, and it ends.
            drop(run);
            drop(lent);
        });
    }

    /// One that failed is not asked again.
    #[test]
    fn a_program_that_fails_costs_no_picture() {
        let asked: Vec<_> = (0..1000).collect();
        for case in [
            Case::Good,
            Case::NeverThere,
            Case::EndsAt(1),
            Case::EndsAt(20),
            Case::WrongPicture,
            Case::WrongNumber,
            Case::NoPicture,
        ] {
            costs_no_picture(&H264, 0, case, &asked);
        }
    }

    #[cfg(feature = "hevc")]
    #[test]
    fn it_costs_none_of_hevc_either() {
        let asked: Vec<_> = (0..1000).collect();
        for digits in
            [include_str!("../films/hevc.mp4.hex"), include_str!("../films/hevc-ten.mp4.hex")]
        {
            for case in [Case::Good, Case::EndsAt(3), Case::WrongPicture] {
                costs_no_picture(&hevc(digits), 0, case, &asked);
            }
        }
    }

    /// Entered in the middle, a film has pictures that are made of some from before. The processor is not asked for these, and goes on after them.
    #[cfg(feature = "hevc")]
    #[test]
    fn pictures_made_of_what_was_never_there_are_left_to_our_decoder() {
        let known = hevc(include_str!("../films/hevc-open.mp4.hex"));
        let (run, samples) = film(&known, 0);
        let run = run();
        let from = (1..samples.len()).find(|own| run.said(*own).begins).unwrap();
        let (run, samples) = film(&known, from);
        let run = run();
        let asked: Vec<_> = (0..samples.len()).filter(|own| run.said(*own).sound).collect();
        assert!(asked.len() < samples.len(), "none is made of what was before");
        costs_no_picture(&known, from, Case::Good, &asked);
    }

    /// What a slice adds to the steps of colours is told apart from what its picture adds. The driver takes both together.
    #[cfg(feature = "hevc")]
    #[test]
    fn steps_of_colours_are_told_once() {
        let known = hevc(include_str!("../films/hevc-offsets.mp4.hex"));
        let (run, samples) = film(&known, 0);
        let mut run = run();
        let (mut surfaces, nothing) = (Surfaces::default(), BTreeSet::new());
        for (number, data) in samples.iter().enumerate() {
            let mut room = Room { surfaces: &mut surfaces, run: 0, needed: &nothing };
            let own = Decoder::read(&mut *run, number, data, &mut room).unwrap().unwrap();
            let coded = u32::try_from(data.len()).unwrap();
            let job = capstan_coded::hevc::Job::read(&own.jobs[0], coded).unwrap();
            assert_eq!(job.settings.colour_steps, [3, -5]);
            assert!(job.slices.iter().all(|own| own.colour_steps == [0; 2]), "picture {number}");
            // The usual weights: the first of blocks of 8 by 8, and one far from it (Table 7-6).
            let weights = job.settings.weights.unwrap();
            assert_eq!((weights.middle[0][0], weights.middle[0][63]), (16, 115));
            assert_eq!((weights.middle[0][7], weights.middle[0][56]), (24, 24));
        }
    }

    /// Every sample of every picture is what our decoder makes. It needs a graphics processor, which the gate has not: run it by hand, with the
    /// program as `CAPSTAN_CHIP` and a stream of H.264 as `FILM`, or one of HEVC as `HEVC`.
    #[test]
    #[ignore = "needs a graphics processor"]
    fn the_processor_makes_the_same_pictures() {
        if let Some(film) = std::env::var_os("FILM") {
            let film = std::fs::read(film).unwrap();
            let begin = || Run::new(Limits::default());
            makes_the_same(&samples(&film), begin, H264.is_same);
        }
        #[cfg(feature = "hevc")]
        if let Some(film) = std::env::var_os("HEVC") {
            let film = std::fs::read(film).unwrap();
            let begin = || paranoid_hevc::Run::new(paranoid_hevc::Limits::default());
            makes_the_same(&paranoid_hevc::cut(&film).collect::<Vec<_>>(), begin, hevc("").is_same);
        }
    }

    fn makes_the_same<D: Decoder>(
        samples: &[&[u8]],
        begin: impl Fn() -> D,
        is_same: fn(&D::Picture, &D::Picture) -> bool,
    ) {
        let new = || {
            let mut own = Box::new(begin());
            for data in samples {
                assert!(D::push(&mut own, data).is_ok());
            }
            own
        };
        let mut run = new();
        let (talk, theirs) = UnixStream::pair().unwrap();
        let program = std::env::var_os("CAPSTAN_CHIP").unwrap();
        let mut child = Command::new(Path::new(&program))
            .env(capstan_confine::ENVIRONMENT.0, capstan_confine::ENVIRONMENT.1)
            .stdin(Stdio::from(OwnedFd::from(theirs)))
            .spawn()
            .unwrap();
        let (work, picture) = (memory("work"), memory("picture"));
        capstan_talk::hand_over(&talk, &[work.as_fd(), picture.as_fd()]).unwrap();
        let lent = Rc::new(RefCell::new(Lent::Offered { talk, work, picture, is_first: true }));
        let mut runs =
            [0, 1].map(|number| ChipRun::new(new(), Rc::clone(&lent), number, 60_000_000));
        let never = AtomicBool::new(false);
        let data = |own: usize| samples[own];
        // On; back; and to and fro between two stretches, each of which takes the processor from the other.
        let count = samples.len();
        let to_and_fro = (0..100).map(|own| (own % 2, own * 37 % count));
        let way = (0..count)
            .map(|own| (0, own))
            .chain((count.saturating_sub(30)..count).rev().map(|own| (0, own)));
        let mut times = Vec::new();
        for (which, number) in way.chain(to_and_fro) {
            let started = Instant::now();
            let own = runs[which].picture_told(
                number,
                data,
                &never,
                |own| u64::MAX - u64::try_from(number.abs_diff(own)).unwrap(),
                |_| (),
            );
            let own = own.ok().unwrap();
            times.push(started.elapsed());
            assert!(!matches!(*lent.borrow(), Lent::None), "given up at {number}");
            let ours = D::picture_told(&mut run, number, data, &never, |_| 0, |_| ());
            match (own, ours.ok().unwrap()) {
                (Some(own), Some(ours)) => assert!(is_same(&own, &ours), "picture {number}"),
                // It is not to be seen, or not there.
                (own, ours) => assert!(own.is_none() && ours.is_none(), "picture {number}"),
            }
        }
        println!("the first after {:?}", times[0]);
        let mut on = times[1..count].to_vec();
        on.sort_unstable();
        // Of a film of one picture there is no more to say.
        let at = |part: usize| on.get(on.len().saturating_sub(1) * part / 100);
        println!("{} pictures on: median {:?}, p95 {:?}", on.len(), at(50), at(95));
        drop(runs);
        drop(lent);
        let end = child.wait().unwrap();
        assert!(end.success(), "{end:?}");
    }
}
