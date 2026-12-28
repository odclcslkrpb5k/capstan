//! The graphics processor, as the helper sees it: another program has its driver (`capstan-chip`), and gets pictures to make as numbers that
//! were read and checked here, with their coded blocks. At any error it is not asked again, and all is decoded here: `docs/plan.md`, section 7.

use std::array;
use std::cell::RefCell;
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use capstan_coded::{
    self as coded, Call, Choice, Held, Job, Made, Order, Parameters, SURFACES, Sequence, Slice,
    Start,
};
use paranoid_h264::{
    Coded, CodedSlice, Error, Info, Kept, Kind, Layer, Lines, Needs, Picture, Run, Said, Samples,
};

use crate::forward::{Forward, way};

/// It cannot, whatever the reason: nobody can do more about any than decode the film here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cannot;

/// Pixels of a macroblock in a row.
const SIDE: usize = 16;

/// So many of the first macroblock's levels let the driver know that blocks of two others are of 8 by 8 at the least: from 3.1 on (A.3.3).
const LARGE_FROM: u8 = 31;

/// Which sample's picture lies in which surface.
#[derive(Debug, Default)]
struct Surfaces(Vec<(usize, u8)>);

impl Surfaces {
    /// One for a sample, once all are free that nothing held needs.
    fn take(&mut self, sample: usize, held: &[Kept]) -> Result<u8, Cannot> {
        self.0.retain(|own| held.iter().any(|held| held.sample == Some(own.0)));
        let is_free = |own: &u8| self.0.iter().all(|other| other.1 != *own);
        let own = (0..SURFACES).find(is_free).ok_or(Cannot)?;
        self.0.push((sample, own));
        Ok(own)
    }

    fn of(&self, sample: usize) -> Option<u8> {
        self.0.iter().find(|own| own.0 == sample).map(|own| own.1)
    }
}

/// The program with the driver, started for pictures of one size.
#[derive(Debug)]
pub(crate) struct Chip {
    talk: UnixStream,
    /// What it reads, and where it puts pictures.
    work: File,
    picture: File,
    size: Start,
    surfaces: Surfaces,
    number: u32,
}

impl Chip {
    /// Waits until it has started its driver and locked itself in.
    pub(crate) fn start(
        talk: UnixStream,
        work: File,
        picture: File,
        size: Start,
    ) -> Result<Self, Cannot> {
        let mut own = Self { talk, work, picture, size, surfaces: Surfaces::default(), number: 0 };
        let bytes = size.write().map_err(|_malformed| Cannot)?;
        own.talk.write_all(&bytes).map_err(|_gone| Cannot)?;
        own.hear(0)?;
        Ok(own)
    }

    /// Makes the picture of a sample, whose headers are `all`: of its frame, or of both its fields. Those that it is made of have to have been
    /// made here before. It is there for [`Self::planes`] if it is wanted.
    pub(crate) fn picture(
        &mut self,
        sample: usize,
        all: &[Coded<'_>],
        data: &[u8],
        is_wanted: bool,
    ) -> Result<(), Cannot> {
        let first = all.first().ok_or(Cannot)?;
        let surface = self.surfaces.take(sample, &first.held)?;
        for (left, own) in (0..all.len()).rev().zip(all) {
            let job = job(own, &self.surfaces, surface).ok_or(Cannot)?;
            // Of two fields only the second makes it whole.
            self.make(job, data, is_wanted && left == 0)?;
        }
        Ok(())
    }

    /// The part of the picture that was handed over last that is to be seen, as our decoder has it.
    fn planes(&self, own: &paranoid_h264::Sequence) -> Result<Vec<Layer>, Cannot> {
        let part = Part::new(own)?;
        let across = usize::from(self.size.across).saturating_mul(SIDE);
        let high = usize::from(self.size.down).saturating_mul(SIDE);
        let light = part.read(&self.picture, (0, across))?;
        // A row has both colours of a pair of pixels, and then of the next.
        let half = part.halved();
        let both =
            Part { width: half.width.saturating_mul(2), left: half.left.saturating_mul(2), ..half };
        let both = both.read(&self.picture, (across.saturating_mul(high), across))?;
        let mut colours = [Vec::new(), Vec::new()];
        for own in &mut colours {
            own.try_reserve_exact(both.len() / 2).map_err(|_error| Cannot)?;
        }
        let [blue, red] = &mut colours;
        let (pairs, _) = both.as_chunks::<2>();
        blue.extend(pairs.iter().map(|own| own[0]));
        red.extend(pairs.iter().map(|own| own[1]));
        let layer = |part: Part, own| Layer {
            width: part.width,
            height: part.height,
            samples: Samples::Narrow(own),
        };
        let [blue, red] = colours;
        Ok(vec![layer(part, light), layer(half, blue), layer(half, red)])
    }

    fn make(&mut self, job: Job, data: &[u8], is_wanted: bool) -> Result<(), Cannot> {
        let bytes = job.write().map_err(|_malformed| Cannot)?;
        let length = |own: &[u8]| u32::try_from(own.len()).map_err(|_too_many| Cannot);
        self.number = self.number.checked_add(1).ok_or(Cannot)?;
        let call =
            Call { number: self.number, job: length(&bytes)?, coded: length(data)?, is_wanted };
        let told = call.write().map_err(|_malformed| Cannot)?;
        self.work.write_all_at(&bytes, 0).map_err(|_error| Cannot)?;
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
    /// It is not asked for the first picture, which our decoder has sooner than the driver has started (`is_first`).
    Offered { talk: UnixStream, work: File, picture: File, is_first: bool },
    /// The run that it is at, and that run's next sample; and whether a picture of it was as ours.
    Running { chip: Chip, at: Option<(u64, usize)>, is_checked: bool },
}

impl Lent {
    /// The next sample that it can make of a run, if it is at that.
    fn next(&self, run: u64) -> Option<usize> {
        match self {
            Self::Running { at: Some((own, next)), .. } if *own == run => Some(*next),
            Self::None | Self::Offered { .. } | Self::Running { .. } => None,
        }
    }
}

/// Samples in a row, whose pictures the graphics processor makes; or our decoder, once that cannot.
pub(crate) struct ChipRun {
    /// Reads all headers, and is our decoder.
    run: Box<Run>,
    lent: Shared,
    number: u64,
    kept: Forward<Rc<Picture>>,
}

impl ChipRun {
    /// `number` is another for each run of a film.
    pub(crate) fn new(run: Box<Run>, lent: Shared, number: u64, most: u64) -> Self {
        Self { run, lent, number, kept: Forward::new(most) }
    }

    fn is_on(&self) -> bool {
        !matches!(*self.lent.borrow(), Lent::None | Lent::Offered { is_first: true, .. })
    }

    pub(crate) fn push(&mut self, data: &[u8]) -> Result<Said, Error> {
        self.run.push(data)
    }

    pub(crate) fn len(&self) -> usize {
        self.run.len()
    }

    pub(crate) fn needs(&self, sample: usize) -> Result<Option<Needs>, Error> {
        let Some(mut own) = self.run.needs(sample)? else { return Ok(None) };
        if self.is_on() {
            own.frames = self.kept.needs(self.lent.borrow().next(self.number), sample);
            // Room is needed for it alone: those that it is made of are with the processor.
            let info = self.run.info(sample).filter(|_| own.frames > 0);
            own.pixels =
                info.map_or(0, |own| u64::from(own.width).saturating_mul(own.height.into()));
        }
        Ok(Some(own))
    }

    pub(crate) fn held(&self) -> u64 {
        // Our decoder may still have some from before the processor was there, or since it is not any more.
        self.kept.held().saturating_add(self.run.held())
    }

    pub(crate) fn let_go_by(&mut self, pixels: u64, worth: impl Fn(usize) -> u64) {
        if self.is_on() {
            self.run.let_go(0);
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
    ) -> Result<Option<Rc<Picture>>, Error> {
        if self.is_on() {
            match self.go(sample, &data, stop, &worth, &each) {
                Ok(()) if self.kept.has(sample) => return Ok(self.kept.get(sample).cloned()),
                // There was no room for it. Our decoder says so too, or finds a way.
                Ok(()) => {}
                Err(None) => return Err(Error::Stopped),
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
        Ok(self.run.picture_told(sample, data, stop, worth, each)?.map(Rc::new))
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
        let way = way(lent.next(self.number), wanted);
        let pixels = self
            .run
            .info(wanted)
            .map_or(0, |own| u64::from(own.width).saturating_mul(own.height.into()));
        let worthy = self.kept.worthy(way.clone(), pixels, worth);
        for sample in way {
            if stop.load(Ordering::Acquire) {
                return Err(None);
            }
            each(wanted.saturating_sub(sample).saturating_add(1));
            match self.make(&mut lent, sample, worthy.contains(&sample), data, stop)? {
                Done::Shown(own) => {
                    self.kept.keep(sample, Some((Rc::new(own), pixels)), wanted, worth);
                }
                Done::None => self.kept.keep(sample, None, wanted, worth),
                Done::There => {}
            }
        }
        Ok(())
    }

    /// Makes the picture of the next sample.
    fn make<'d>(
        &mut self,
        lent: &mut Lent,
        sample: usize,
        is_wanted: bool,
        data: &impl Fn(usize) -> &'d [u8],
        stop: &AtomicBool,
    ) -> Result<Done, Option<Cannot>> {
        let all = self.run.coded(sample, data(sample)).map_err(|_error| Cannot)?;
        let next = Some((self.number, sample.saturating_add(1)));
        let Some(first) = all.first() else {
            if let Lent::Running { at, .. } = lent {
                *at = next;
            }
            return Ok(Done::None);
        };
        if !matches!(lent, Lent::Running { .. }) {
            let Lent::Offered { talk, work, picture, .. } = std::mem::take(lent) else {
                return Err(Some(Cannot));
            };
            let blocks = |own: u32| u16::try_from(own).map_err(|_too_large| Cannot);
            let [across, down] = [blocks(first.sequence.across)?, blocks(first.sequence.down)?];
            let chip = Chip::start(talk, work, picture, Start { across, down })?;
            *lent = Lent::Running { chip, at: None, is_checked: false };
        }
        let Lent::Running { chip, at, is_checked } = lent else { return Err(Some(Cannot)) };
        let is_wanted = is_wanted || !*is_checked;
        chip.picture(sample, &all, data(sample), is_wanted)?;
        *at = next;
        if !is_wanted {
            return Ok(Done::There);
        }
        let made = picture(&all, chip.planes(first.sequence)?)?;
        drop(all);
        // The formats say exactly what each sample is. A processor that has another once is not asked again.
        if !*is_checked {
            let ours = match self.run.picture(sample, data, stop) {
                Err(Error::Stopped) => {
                    // Nothing is wrong. It is looked at with the next one, from a beginning.
                    *at = None;
                    return Err(None);
                }
                own => own.ok().flatten().ok_or(Cannot)?,
            };
            if ours.planes != made.planes {
                return Err(Some(Cannot));
            }
            *is_checked = true;
        }
        Ok(Done::Shown(made))
    }
}

/// What came of a sample.
enum Done {
    Shown(Picture),
    /// It is there for others that are made of it.
    There,
    /// It shows nothing.
    None,
}

/// The part of a plane that is to be seen.
#[derive(Debug, Clone, Copy)]
struct Part {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
}

impl Part {
    /// Of the brightness.
    fn new(own: &paranoid_h264::Sequence) -> Result<Self, Cannot> {
        let [left, right, top, bottom] = own.crop;
        let side = |blocks: u32, cut: u32| blocks.saturating_mul(16).saturating_sub(cut);
        let width = side(own.across, left.saturating_add(right));
        let height = side(own.down, top.saturating_add(bottom));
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

    /// Reads it from a plane that begins at a place, with so many samples in a line.
    fn read(self, from: &File, (place, across): (usize, usize)) -> Result<Vec<u8>, Cannot> {
        let mut to = Vec::new();
        let length = self.width.saturating_mul(self.height);
        to.try_reserve_exact(length).map_err(|_error| Cannot)?;
        to.resize(length, 0);
        // With nothing to leave out between lines they are read as one.
        let each = if self.width == across { length } else { self.width };
        for (lines, to) in to.chunks_mut(each.max(1)).enumerate() {
            let at = self.top.saturating_add(lines).saturating_mul(across);
            let at = at.saturating_add(self.left).saturating_add(place);
            let at = u64::try_from(at).map_err(|_too_far| Cannot)?;
            from.read_exact_at(to, at).map_err(|_error| Cannot)?;
        }
        Ok(to)
    }
}

/// What the processor made, as our decoder has it.
fn picture(all: &[Coded<'_>], planes: Vec<Layer>) -> Result<Picture, Cannot> {
    let first = all.first().ok_or(Cannot)?;
    let own = first.sequence;
    let side = |own: usize| u32::try_from(own).map_err(|_too_large| Cannot);
    let light = planes.first().ok_or(Cannot)?;
    let (width, height) = (side(light.width)?, side(light.height)?);
    // Of a field only its own time counts.
    let mut order = first.order;
    if let Some(second) = all.get(1) {
        match second.lines {
            Lines::Upper => order[0] = second.order[0],
            Lines::Lower => order[1] = second.order[1],
            Lines::All => {}
        }
    }
    let is_apart = first.lines != Lines::All || order[0] != order[1];
    let earlier = if order[0] <= order[1] { Lines::Upper } else { Lines::Lower };
    Ok(Picture {
        info: Info {
            width,
            height,
            chroma: own.chroma,
            depths: own.depths,
            pixel: own.pixel,
            rate: own.rate,
            colour: own.colour,
            is_full_range: own.is_full_range,
            chroma_place: own.chroma_place,
        },
        planes,
        fields: (is_apart && !own.is_whole).then_some(earlier),
        complete: true,
    })
}

/// None where a film has what such processors do not take, or what cannot be.
fn job(own: &Coded<'_>, surfaces: &Surfaces, surface: u8) -> Option<Job> {
    let first = own.slices.first().filter(|_| own.is_whole)?;
    let one = own.sequence;
    // Pictures of 8 bits, with a colour for each four pixels.
    if one.chroma != 1 || one.is_apart || one.depths != [8; 2] {
        return None;
    }
    // Of those that are missing, or were made elsewhere, the driver has none.
    let there = own.held.iter().filter_map(|own| Some((own, surfaces.of(own.sample?)?)));
    let there: Vec<_> = there.collect();
    let held = there.iter().map(|(own, surface)| held(own, *surface)).collect::<Option<_>>()?;
    let slices = own.slices.iter().map(|own| slice(own, &there)).collect::<Option<_>>()?;
    let (order, order_bits) = match one.order {
        paranoid_h264::Order::Told { bits } => (Order::Told, bits),
        paranoid_h264::Order::Counted { is_silent: true, .. } => (Order::Silent, LEAST_BITS),
        paranoid_h264::Order::Counted { .. } => (Order::Counted, LEAST_BITS),
        paranoid_h264::Order::Same => (Order::Same, LEAST_BITS),
    };
    let sequence = Sequence {
        across: one.across.try_into().ok()?,
        down: one.down.try_into().ok()?,
        frames: one.frames,
        has_gaps: one.has_gaps,
        is_whole: one.is_whole,
        is_mixed: one.is_mixed,
        is_coarse: one.is_coarse,
        is_large: one.level >= LARGE_FROM,
        number_bits: one.number_bits.try_into().ok()?,
        order_bits: order_bits.try_into().ok()?,
        order,
    };
    let some = first.parameters;
    let [own_large, others_large, ..] = some.weights.large;
    let parameters = Parameters {
        is_arithmetic: some.is_arithmetic,
        has_order: some.has_order,
        is_weighted: some.is_weighted,
        weighting: some.weighting,
        quantizer: some.quantizer,
        switching: some.switching,
        offsets: some.offsets,
        has_smoothing: some.has_smoothing,
        is_strict: some.is_strict,
        has_spares: some.has_spares,
        has_large: some.has_large,
        small: some.weights.small.map(|own| in_rows(&own, 4)),
        large: [own_large, others_large].map(|own| in_rows(&own, 8)),
    };
    Some(Job {
        sequence,
        parameters,
        surface,
        number: own.number.try_into().ok()?,
        lines: lines(own.lines),
        order: own.order,
        is_used: first.header.is_used,
        held,
        slices,
    })
}

/// What is said of bits that a film does not have: the fewest there can be.
const LEAST_BITS: u32 = 4;

/// Weights as they are stored, the lowest frequencies first from corner to corner (6.4.1), put into rows of so many.
fn in_rows<const COUNT: usize>(stored: &[u8; COUNT], side: usize) -> [u8; COUNT] {
    let mut all = [0; COUNT];
    for (place, own) in crosswise(side).zip(stored) {
        if let Some(to) = all.get_mut(place) {
            *to = *own;
        }
    }
    all
}

/// The places of a square, by rows, in the order in which its diagonals go to and fro (Figure 6-8).
fn crosswise(side: usize) -> impl Iterator<Item = usize> {
    (0..side.saturating_mul(2)).flat_map(move |sum| {
        let place = move |step: usize| {
            // Every other one goes up.
            let (a, b) = (step, sum.checked_sub(step)?);
            let (row, column) = if sum.is_multiple_of(2) { (b, a) } else { (a, b) };
            (a < side && b < side).then_some(row.saturating_mul(side).saturating_add(column))
        };
        (0..side).filter_map(place)
    })
}

fn lines(own: Lines) -> coded::Lines {
    match own {
        Lines::All => coded::Lines::All,
        Lines::Upper => coded::Lines::Upper,
        Lines::Lower => coded::Lines::Lower,
    }
}

fn held(own: &Kept, surface: u8) -> Option<Held> {
    let is_long = own.long != 0;
    let number = if is_long { own.place } else { own.number };
    let lines = match own.short | own.long {
        1 => coded::Lines::Upper,
        2 => coded::Lines::Lower,
        _ => coded::Lines::All,
    };
    Some(Held { surface, number: number.try_into().ok()?, lines, is_long, order: own.order })
}

fn slice(own: &CodedSlice<'_>, there: &[(&Kept, u8)]) -> Option<Slice> {
    /// Bits of the byte that says what a unit is.
    const KIND: usize = 8;
    let header = &own.header;
    let kind = match header.kind {
        Kind::One => coded::Kind::One,
        Kind::Two => coded::Kind::Two,
        Kind::Own => coded::Kind::Own,
        // Those that switch between streams, which no film has.
        Kind::SwitchOne | Kind::SwitchOwn => return None,
    };
    let [first, second] = array::from_fn(|which| {
        let list = own.lists.get(which)?.iter().enumerate();
        list.map(|(place, from)| {
            let held = there.iter().position(|own| own.0.sample == Some(from.sample))?;
            let weights = match &header.balance {
                Some(own) => own.all.get(which)?.get(place)?.map(|(by, more)| [by, more]),
                None => [[0; 2]; 3],
            };
            Some(Choice { held: held.try_into().ok()?, lines: lines(from.lines), weights })
        })
        .collect::<Option<Vec<_>>>()
    });
    let smoothing = if !header.smoothing.is_on {
        coded::Smoothing::Not
    } else if header.smoothing.is_inside {
        coded::Smoothing::Inside
    } else {
        coded::Smoothing::All
    };
    Some(Slice {
        at: own.at.start.try_into().ok()?,
        length: own.at.len().try_into().ok()?,
        skip: own.skip.checked_add(KIND)?.try_into().ok()?,
        first: header.first.try_into().ok()?,
        kind,
        is_spatial: header.is_spatial,
        lists: [first?, second?],
        is_weighted: header.balance.is_some(),
        bits: header.balance.map_or([0; 2], |own| own.bits),
        table: header.table.saturating_sub(1),
        quantizer: header.quantizer,
        smoothing,
        smooth: header.smoothing.offsets.map(|own| own / 2),
    })
}

#[cfg(test)]
#[expect(clippy::print_stdout, reason = "it measures")]
#[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
mod tests {
    use std::os::fd::{AsFd as _, OwnedFd};
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::Instant;

    use paranoid_h264::Limits;

    use super::*;
    use crate::index::{Index, Most};

    #[test]
    fn weights_go_from_corner_to_corner() {
        let own: Vec<_> = crosswise(4).collect();
        assert_eq!(own, [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15]);
        let mut own: Vec<_> = crosswise(8).collect();
        assert_eq!(own[..10], [0, 1, 8, 16, 9, 2, 3, 10, 17, 24]);
        own.sort_unstable();
        assert_eq!(own, (0..64).collect::<Vec<_>>());
    }

    #[test]
    fn a_surface_is_free_once_nothing_needs_it() {
        let mut own = Surfaces::default();
        for sample in 0..100 {
            assert_eq!(own.take(sample, &[]), Ok(0));
            assert_eq!((own.of(sample), own.of(sample + 1)), (Some(0), None));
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

    /// Our decoder with all of a film, and the film's samples.
    fn film() -> (impl Fn() -> Box<Run>, Vec<Vec<u8>>) {
        let film = include_str!("../films/h264.mp4.hex");
        let digits: Vec<_> = film.chars().filter_map(|own| own.to_digit(16)).collect();
        let bytes: Vec<_> =
            digits.chunks(2).map(|two| u8::try_from(two[0] * 16 + two[1]).unwrap()).collect();
        let shared = memory("film");
        shared.write_all_at(&bytes, 0).unwrap();
        let length = u64::try_from(bytes.len()).unwrap();
        let (index, _) = Index::open(&shared, length, Most::default()).unwrap();
        let setup = index.film().tracks()[0].setup(*b"avcC").unwrap().to_vec();
        let samples: Vec<_> = (0..index.film().count(0))
            .map(|number| {
                let mut own = Vec::new();
                index.load(0, number, &mut own).unwrap();
                own
            })
            .collect();
        let all = samples.clone();
        let run = move || {
            let mut run = Box::new(Run::new(Limits::default()));
            run.setup(&setup).unwrap();
            for own in &all {
                run.push(own).unwrap();
            }
            run
        };
        (run, samples)
    }

    /// Does what the program does, with our decoder for a driver. It is asked for one sample after another, from the first on.
    fn stand_in(case: Case, mut talk: UnixStream, picture: &File) {
        let mut first = [0; Start::LENGTH];
        talk.read_exact(&mut first).unwrap();
        let size = Start::read(&first).unwrap();
        if case == Case::NeverThere {
            return;
        }
        talk.write_all(&Made { number: 0 }.write().unwrap()).unwrap();
        let (run, samples) = film();
        let mut run = run();
        let across = usize::from(size.across) * SIDE;
        let mut bytes = [0; Call::LENGTH];
        while talk.read_exact(&mut bytes).is_ok() {
            let number = Call::read(&bytes).unwrap().number;
            if case == Case::EndsAt(number) {
                return;
            }
            let sample = usize::try_from(number).unwrap() - 1;
            let own = run.picture(sample, |own| &samples[own], &AtomicBool::new(false));
            let own = own.unwrap().unwrap();
            let [light, blue, red] = [0, 1, 2].map(|own_plane: usize| {
                let Samples::Narrow(all) = &own.planes[own_plane].samples else { panic!() };
                all.chunks(own.planes[own_plane].width).collect::<Vec<_>>()
            });
            let colours = blue.iter().zip(red).map(|(blue, red)| {
                blue.iter().zip(red).flat_map(|(blue, red)| [*blue, *red]).collect::<Vec<_>>()
            });
            let after = usize::from(size.down) * SIDE;
            let lines = light.iter().map(|own| own.to_vec()).enumerate();
            let lines = lines.chain(colours.enumerate().map(|own| (own.0 + after, own.1)));
            for (line, mut own) in lines {
                own[0] ^= u8::from(case == Case::WrongPicture && line == 0);
                if case != Case::NoPicture {
                    picture.write_all_at(&own, u64::try_from(line * across).unwrap()).unwrap();
                }
            }
            let number = number + u32::from(case == Case::WrongNumber);
            talk.write_all(&Made { number }.write().unwrap()).unwrap();
        }
    }

    /// Whatever the program does, each picture is what our decoder makes; and one that failed is not asked again.
    #[test]
    fn a_program_that_fails_costs_no_picture() {
        let (new, samples) = film();
        for (case, stays) in [
            (Case::Good, true),
            (Case::NeverThere, false),
            (Case::EndsAt(1), false),
            (Case::EndsAt(20), false),
            (Case::WrongPicture, false),
            (Case::WrongNumber, false),
            (Case::NoPicture, false),
        ] {
            let (talk, theirs) = UnixStream::pair().unwrap();
            let (work, picture) = (memory("work"), memory("picture"));
            let seen = picture.try_clone().unwrap();
            let own = thread::spawn(move || stand_in(case, theirs, &seen));
            let lent =
                Rc::new(RefCell::new(Lent::Offered { talk, work, picture, is_first: false }));
            let mut run = ChipRun::new(new(), Rc::clone(&lent), 0, 60_000_000);
            let mut ours = new();
            let never = AtomicBool::new(false);
            for number in 0..samples.len() {
                let data = |own: usize| samples[own].as_slice();
                let made = run.picture_told(number, data, &never, |_| 0, |_| ()).unwrap().unwrap();
                let wanted = ours.picture(number, data, &never).unwrap().unwrap();
                assert!(made.planes == wanted.planes, "{case:?}: picture {number}");
                assert_eq!((made.info, made.fields), (wanted.info, wanted.fields), "{case:?}");
            }
            assert_eq!(matches!(*lent.borrow(), Lent::Running { .. }), stays, "{case:?}");
            assert_eq!(matches!(*lent.borrow(), Lent::None), !stays, "{case:?}");
            // By this its socket is closed, and it ends.
            drop(run);
            drop(lent);
            own.join().unwrap();
        }
    }

    /// Every sample of every picture is what our decoder makes. It needs a graphics processor, which the gate has not: run it by hand, with the
    /// program as `CAPSTAN_CHIP` and a stream of H.264 as `FILM`.
    #[test]
    #[ignore = "needs a graphics processor"]
    fn the_processor_makes_the_same_pictures() {
        let of = |name| std::env::var_os(name).unwrap();
        let film = std::fs::read(of("FILM")).unwrap();
        let samples = samples(&film);
        let mut run = Run::new(Limits::default());
        for own in &samples {
            run.push(own).unwrap();
        }
        let (talk, theirs) = UnixStream::pair().unwrap();
        let program = of("CAPSTAN_CHIP");
        let mut child = Command::new(Path::new(&program))
            .env(capstan_confine::ENVIRONMENT.0, capstan_confine::ENVIRONMENT.1)
            .stdin(Stdio::from(OwnedFd::from(theirs)))
            .spawn()
            .unwrap();
        let (work, picture) = (memory("work"), memory("picture"));
        capstan_talk::hand_over(&talk, &[work.as_fd(), picture.as_fd()]).unwrap();
        let lent = Rc::new(RefCell::new(Lent::Offered { talk, work, picture, is_first: true }));
        let mut runs = [0, 1].map(|number| {
            let mut own = Run::new(Limits::default());
            for data in &samples {
                own.push(data).unwrap();
            }
            ChipRun::new(Box::new(own), Rc::clone(&lent), number, 60_000_000)
        });
        let never = AtomicBool::new(false);
        let data = |own: usize| samples[own];
        // On; back; and to and fro between two stretches, each of which takes the processor from the other.
        let count = samples.len();
        let to_and_fro = (0..20).map(|own| (own % 2, own * 37 % count));
        let way =
            (0..count).map(|own| (0, own)).chain((count - 30..count).rev().map(|own| (0, own)));
        let mut times = Vec::new();
        for (which, number) in way.chain(to_and_fro) {
            let begun = Instant::now();
            let own = runs[which].picture_told(
                number,
                data,
                &never,
                |own| u64::MAX - u64::try_from(number.abs_diff(own)).unwrap(),
                |_| (),
            );
            let own = own.unwrap().unwrap();
            times.push(begun.elapsed());
            assert!(!matches!(*lent.borrow(), Lent::None), "given up at {number}");
            let ours = run.picture(number, data, &never).unwrap().unwrap();
            assert!(own.planes == ours.planes, "picture {number}");
            assert_eq!((own.info, own.fields), (ours.info, ours.fields), "picture {number}");
        }
        println!("the first after {:?}", times[0]);
        let mut on = times[1..count].to_vec();
        on.sort_unstable();
        let at = |part: usize| on[(on.len() - 1) * part / 100];
        println!("{} pictures on: median {:?}, p95 {:?}", on.len(), at(50), at(95));
        drop(runs);
        drop(lent);
        let end = child.wait().unwrap();
        assert!(end.success(), "{end:?}");
    }
}
