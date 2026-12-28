//! The driver, by its safe binding: what a [`Job`] says, in the words of VA-API (`va.h` and `va_dec_h264` there).

use std::array;
use std::error::Error;
use std::fs::File;
use std::os::unix::fs::FileExt as _;
use std::path::Path;
use std::rc::Rc;

use capstan_coded::{
    Choice, Codec, Held, Job, Kind, Lines, Order, SURFACES, Slice, Smoothing, Start,
};
use cros_libva::{
    BufferType, Context, Display, H264PicFields, H264SeqFields, IQMatrix, IQMatrixBufferH264,
    Image, Picture, PictureH264, PictureParameter, PictureParameterBufferH264, SliceParameter,
    SliceParameterBufferH264, Surface, UsageHint, VA_FOURCC_NV12, VA_FOURCC_P010,
    VA_INVALID_SURFACE, VA_PICTURE_H264_BOTTOM_FIELD, VA_PICTURE_H264_INVALID,
    VA_PICTURE_H264_LONG_TERM_REFERENCE, VA_PICTURE_H264_SHORT_TERM_REFERENCE,
    VA_PICTURE_H264_TOP_FIELD, VA_RT_FORMAT_YUV420, VA_RT_FORMAT_YUV420_10, VA_SLICE_DATA_FLAG_ALL,
    VAConfigAttrib, VAConfigAttribType, VAEntrypoint, VAImageFormat, VAProfile,
};

/// Pixels of a macroblock, across and down.
const BLOCK: u32 = 16;

/// Quantizers are told as what they are more than this.
const MIDDLE: i8 = 26;

pub(crate) type Failed = Box<dyn Error>;

/// A driver that has started, for pictures of one kind and size.
pub(crate) struct Driver {
    context: Rc<Context>,
    surfaces: Vec<Rc<Surface<()>>>,
    format: VAImageFormat,
    start: Start,
}

impl Driver {
    pub(crate) fn start(device: &Path, start: Start) -> Result<Self, Failed> {
        let [across, down] = [start.width, start.height].map(u32::from);
        let display = Display::open_drm_display(device)?;
        let (profile, stored, image) = match (start.codec, start.is_deep) {
            (Codec::H264, _) => (VAProfile::VAProfileH264High, VA_RT_FORMAT_YUV420, VA_FOURCC_NV12),
            (Codec::Hevc, false) => {
                (VAProfile::VAProfileHEVCMain, VA_RT_FORMAT_YUV420, VA_FOURCC_NV12)
            }
            (Codec::Hevc, true) => {
                (VAProfile::VAProfileHEVCMain10, VA_RT_FORMAT_YUV420_10, VA_FOURCC_P010)
            }
        };
        let format =
            VAConfigAttrib { type_: VAConfigAttribType::VAConfigAttribRTFormat, value: stored };
        let config = display.create_config(vec![format], profile, VAEntrypoint::VAEntrypointVLD)?;
        let use_for = Some(UsageHint::USAGE_HINT_DECODER);
        let all = vec![(); SURFACES.into()];
        let surfaces = display.create_surfaces(stored, None, across, down, use_for, all)?;
        let context = display.create_context(&config, across, down, Some(&surfaces), true)?;
        let mut formats = display.query_image_formats()?.into_iter();
        let format = formats.find(|own| own.fourcc == image).ok_or("no such pictures")?;
        let surfaces = surfaces.into_iter().map(Rc::new).collect();
        Ok(Self { context, surfaces, format, start })
    }

    /// Bytes of a picture: a sample for each pixel, and two colours for each four.
    pub(crate) fn length(&self) -> u64 {
        let pixels = u64::from(self.start.width).saturating_mul(self.start.height.into());
        pixels.saturating_add(pixels / 2).saturating_mul(if self.start.is_deep { 2 } else { 1 })
    }

    /// Has a picture made of a job as it was sent, waits for it, and copies it if there is something to copy it to.
    pub(crate) fn make(&self, job: &[u8], coded: &[u8], to: Option<&File>) -> Result<(), Failed> {
        let length = u32::try_from(coded.len())?;
        let (surface, told) = match self.start.codec {
            Codec::H264 => {
                let job = Job::read(job, length)?;
                (job.surface, self.h264(&job, coded)?)
            }
            Codec::Hevc => {
                let job = capstan_coded::hevc::Job::read(job, length)?;
                (job.surface, self.hevc(&job, coded)?)
            }
        };
        let surface = Rc::clone(self.surface(surface)?);
        // The number is for the caller of the binding, and nothing here asks for it.
        let mut picture = Picture::new(0, Rc::clone(&self.context), Rc::clone(&surface));
        for own in told {
            picture.add_buffer(self.context.create_buffer(own)?);
        }
        drop(picture.begin()?.render()?.end()?);
        surface.sync()?;
        to.map_or(Ok(()), |to| self.copy(&surface, to))
    }

    /// An error where a picture has another size than was said at first, for which there are surfaces.
    pub(crate) fn fits(&self, width: u32, height: u32) -> Result<(), Failed> {
        let is_right = [width, height] == [self.start.width, self.start.height].map(u32::from);
        is_right.then_some(()).ok_or_else(|| "a picture of another size".into())
    }

    fn h264(&self, job: &Job, coded: &[u8]) -> Result<Vec<BufferType>, Failed> {
        let [across, down] = [job.sequence.across, job.sequence.down].map(u32::from);
        self.fits(across.saturating_mul(BLOCK), down.saturating_mul(BLOCK))?;
        let weights = IQMatrixBufferH264::new(job.parameters.small, job.parameters.large);
        let mut all = vec![
            BufferType::PictureParameter(PictureParameter::H264(self.picture(job)?)),
            BufferType::IQMatrix(IQMatrix::H264(weights)),
        ];
        for own in &job.slices {
            all.push(BufferType::SliceParameter(SliceParameter::H264(self.slice(job, own)?)));
            all.push(blocks(coded, own.at, own.length)?);
        }
        Ok(all)
    }

    pub(crate) fn surface(&self, own: u8) -> Result<&Rc<Surface<()>>, Failed> {
        self.surfaces.get(usize::from(own)).ok_or_else(|| "no such surface".into())
    }

    /// Hands the picture over, without what the driver has between lines.
    fn copy(&self, surface: &Surface<()>, to: &File) -> Result<(), Failed> {
        let size = (u32::from(self.start.width), u32::from(self.start.height));
        let bytes = if self.start.is_deep { 2 } else { 1 };
        let across = usize::from(self.start.width).saturating_mul(bytes);
        let down = usize::from(self.start.height);
        // The picture itself, if the driver shows that: its copy of it takes twice as long to have.
        let image = Image::derive_from(surface, size)
            .ok()
            .filter(|own| own.image().format.fourcc == self.format.fourcc)
            .map_or_else(|| Image::create_from(surface, self.format, size, size), Ok)?;
        let (bytes, own) = (image.as_ref(), image.image());
        let mut done = 0_u64;
        for ((at, pitch), lines) in own.offsets.iter().zip(own.pitches).zip([down, down / 2]) {
            let plane = bytes.get(usize::try_from(*at)?..).ok_or("a picture that is cut")?;
            let pitch = usize::try_from(pitch)?.max(1);
            // With nothing between lines it is one.
            let (length, lines) =
                if pitch == across { (across.saturating_mul(lines), 1) } else { (across, lines) };
            let mut each = plane.chunks(if lines == 1 { length } else { pitch });
            for _ in 0..lines {
                let line = each.next().and_then(|own| own.get(..length));
                to.write_all_at(line.ok_or("a picture that is cut")?, done)?;
                done = done.saturating_add(u64::try_from(length)?);
            }
        }
        Ok(())
    }

    fn held(&self, own: &Held, lines: Lines) -> Result<PictureH264, Failed> {
        let how = if own.is_long {
            VA_PICTURE_H264_LONG_TERM_REFERENCE
        } else {
            VA_PICTURE_H264_SHORT_TERM_REFERENCE
        };
        let id = self.surface(own.surface)?.id();
        let [upper, lower] = own.order;
        Ok(PictureH264::new(id, own.number.into(), field(lines) | how, upper, lower))
    }

    fn picture(&self, job: &Job) -> Result<PictureParameterBufferH264, Failed> {
        let (all, some) = (&job.sequence, &job.parameters);
        let used = if job.is_used { VA_PICTURE_H264_SHORT_TERM_REFERENCE } else { 0 };
        let id = self.surface(job.surface)?.id();
        let [upper, lower] = job.order;
        let now = PictureH264::new(id, job.number.into(), field(job.lines) | used, upper, lower);
        let held = job.held.iter().map(|own| self.held(own, own.lines));
        let (order, is_silent) = match all.order {
            Order::Told => (0, false),
            Order::Counted => (1, false),
            Order::Silent => (1, true),
            Order::Same => (2, false),
        };
        // Bits of numbers are told as what they are more than 4 (7.4.2.1.1).
        let over = |bits: u8| u32::from(bits.saturating_sub(4));
        let sequence = H264SeqFields::new(
            // Colour for each four pixels, in the planes of one picture.
            1,
            0,
            all.has_gaps.into(),
            all.is_whole.into(),
            all.is_mixed.into(),
            all.is_coarse.into(),
            all.is_large.into(),
            over(all.number_bits),
            order,
            over(all.order_bits),
            is_silent.into(),
        );
        let flags = H264PicFields::new(
            some.is_arithmetic.into(),
            some.is_weighted.into(),
            some.weighting.into(),
            some.has_large.into(),
            (job.lines != Lines::All).into(),
            some.is_strict.into(),
            some.has_order.into(),
            some.has_smoothing.into(),
            some.has_spares.into(),
            job.is_used.into(),
        );
        Ok(PictureParameterBufferH264::new(
            now,
            filled(held)?,
            all.across.saturating_sub(1),
            all.down.saturating_sub(1),
            // Both are 8 bits.
            0,
            0,
            all.frames,
            &sequence,
            // Groups of slices, which such processors do not take.
            0,
            0,
            0,
            some.quantizer.saturating_sub(MIDDLE),
            some.switching.saturating_sub(MIDDLE),
            some.offsets[0],
            some.offsets[1],
            &flags,
            job.number,
        ))
    }

    fn slice(&self, job: &Job, own: &Slice) -> Result<SliceParameterBufferH264, Failed> {
        let [first, second] = &own.lists;
        let list = |list: &[Choice]| {
            filled(list.iter().map(|own| {
                let held = job.held.get(usize::from(own.held)).ok_or("no such picture")?;
                self.held(held, own.lines)
            }))
        };
        let most = |list: &[Choice]| u8::try_from(list.len().saturating_sub(1));
        // Where a list has no such place, the weight is 1.
        let [light_one, colour_one] =
            own.bits.map(|bits| 1_i16.checked_shl(bits.into()).unwrap_or(1));
        let weight = |list: &[Choice], at: usize, colour: usize, what: usize| {
            let none = match (what, colour) {
                (0, 0) => light_one,
                (0, _) => colour_one,
                _ => 0,
            };
            let own = list.get(at).and_then(|own| own.weights.get(colour)?.get(what));
            own.copied().unwrap_or(none)
        };
        let light = |list, what| array::from_fn(|at| weight(list, at, 0, what));
        let colours = |list, what| {
            array::from_fn(|at| [weight(list, at, 1, what), weight(list, at, 2, what)])
        };
        let kind = match own.kind {
            Kind::One => 0,
            Kind::Two => 1,
            Kind::Own => 2,
        };
        let smoothing = match own.smoothing {
            Smoothing::All => 0,
            Smoothing::Not => 1,
            Smoothing::Inside => 2,
        };
        let one = u8::from(own.is_weighted);
        let two = u8::from(own.is_weighted && own.kind == Kind::Two);
        Ok(SliceParameterBufferH264::new(
            own.length,
            // Each slice has a buffer of its own.
            0,
            VA_SLICE_DATA_FLAG_ALL,
            own.skip,
            own.first,
            kind,
            own.is_spatial.into(),
            most(first)?,
            most(second)?,
            own.table,
            own.quantizer.saturating_sub(job.parameters.quantizer),
            smoothing,
            own.smooth[0],
            own.smooth[1],
            list(first)?,
            list(second)?,
            own.bits[0],
            own.bits[1],
            one,
            light(first, 0),
            light(first, 1),
            one,
            colours(first, 0),
            colours(first, 1),
            two,
            light(second, 0),
            light(second, 1),
            two,
            colours(second, 0),
            colours(second, 1),
        ))
    }
}

/// The coded blocks of a slice, for the driver to have.
pub(crate) fn blocks(coded: &[u8], at: u32, length: u32) -> Result<BufferType, Failed> {
    let (at, length) = (usize::try_from(at)?, usize::try_from(length)?);
    let own = coded.get(at..).and_then(|own| own.get(..length)).ok_or("no blocks")?;
    Ok(BufferType::SliceData(own.to_vec()))
}

fn field(own: Lines) -> u32 {
    match own {
        Lines::All => 0,
        Lines::Upper => VA_PICTURE_H264_TOP_FIELD,
        Lines::Lower => VA_PICTURE_H264_BOTTOM_FIELD,
    }
}

/// These, and then as many that are none as there is room for.
fn filled<const ROOM: usize>(
    own: impl Iterator<Item = Result<PictureH264, Failed>>,
) -> Result<[PictureH264; ROOM], Failed> {
    let none = || PictureH264::new(VA_INVALID_SURFACE, 0, VA_PICTURE_H264_INVALID, 0, 0);
    let mut own: Vec<_> = own.collect::<Result<_, _>>()?;
    if own.len() > ROOM {
        return Err("more pictures than there is room for".into());
    }
    own.resize_with(ROOM, none);
    own.try_into().map_err(|_other| "another number of pictures".into())
}
