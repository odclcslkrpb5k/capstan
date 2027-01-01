//! How the pictures of `DNxHD`, `DNxHR`, `CineForm` and APV are painted, which editors work with.

use capstan_paint::{Colour, Place, Plane, Samples};
use capstan_talk::Reason;

use crate::codec::{fields, parts, said};

/// The number that `DNxHR` has for its kind with a colour for each pixel (`Compression ID`, ST 2019-1).
const DNXHR_444: u32 = 1270;

/// A picture of `DNxHD`. What its film says of its range, it does not say itself.
pub(crate) fn dnx(
    own: &paranoid_dnxhd::Picture,
    is_full: bool,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let info = own.info;
    // FFmpeg's films of red, green and blue say of themselves that they have light and two colours, and only the file tells of all numbers.
    // Their planes are green, blue and red already.
    let is_mistaken = info.kind == DNXHR_444 && !info.is_rgb && is_full;
    let (mut light, mut colours) = parts(&own.planes, |own| Plane {
        width: own.width,
        height: own.height,
        samples: Samples::Wide(&own.samples),
    })?;
    let said = colour(said!(info.colour));
    Ok(capstan_paint::Picture {
        colour: if info.is_rgb {
            plain(&mut light, &mut colours, said)
        } else if is_mistaken {
            Colour { matrix: 0, ..said }
        } else {
            said
        },
        light,
        colours,
        halved: match info.chroma {
            paranoid_dnxhd::Chroma::Quarter => (true, true),
            paranoid_dnxhd::Chroma::Half => (true, false),
            paranoid_dnxhd::Chroma::Full => (false, false),
        },
        depth: u8::try_from(info.depth).map_err(|_too_many| Reason::Unsupported)?,
        full: is_full,
        place: Place::Left,
        // The first line is always of the earlier time.
        fields: fields(info.is_progressive, true),
    })
}

/// A picture of `CineForm`. Which field is the earlier one, it does not say itself.
pub(crate) fn cineform(
    own: &paranoid_cineform::Picture,
    is_upper_first: bool,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let info = own.info;
    // What a sensor saw is no picture yet.
    if info.kind == paranoid_cineform::Kind::Sensor {
        return Err(Reason::Unsupported);
    }
    // (How much is seen through it, the fourth, is not asked for.)
    let planes = own.planes.get(..3).unwrap_or_default();
    let (mut light, mut colours) = parts(planes, |own| Plane {
        width: own.width,
        height: own.height,
        samples: Samples::Wide(&own.samples),
    })?;
    let is_plain = info.kind != paranoid_cineform::Kind::Half;
    let said = colour(Colour { matrix: info.colour.matrix, ..Colour::UNSAID });
    Ok(capstan_paint::Picture {
        colour: if is_plain { plain(&mut light, &mut colours, said) } else { said },
        light,
        colours,
        halved: (!is_plain, false),
        depth: u8::try_from(info.depth).map_err(|_too_many| Reason::Unsupported)?,
        full: info.colour.is_full,
        place: Place::Left,
        fields: fields(info.is_progressive, is_upper_first),
    })
}

/// A picture of APV. It tells its colours itself, and its film has a say only where it does not.
pub(crate) fn apv(
    own: &paranoid_apv::Picture,
    is_full: bool,
    colour: impl Fn(Colour) -> Colour,
) -> Result<capstan_paint::Picture<'_>, Reason> {
    let info = own.info;
    // (How opaque it is, the fourth, is not asked for.)
    let planes = own.planes.get(..info.kind.planes().min(3)).unwrap_or_default();
    let (light, colours) = parts(planes, |own| Plane {
        width: own.width,
        height: own.height,
        samples: Samples::Wide(&own.samples),
    })?;
    let said = said!(info.colour);
    Ok(capstan_paint::Picture {
        light,
        colours,
        halved: (info.kind == paranoid_apv::Kind::Half, false),
        // No profile has more than 12 bits, which is as much as is painted.
        depth: u8::try_from(info.depth).ok().filter(|own| *own <= 12).ok_or(Reason::Unsupported)?,
        full: if said == Colour::UNSAID { is_full } else { info.colour.is_full },
        colour: colour(said),
        place: Place::Left,
        fields: capstan_paint::Fields::One,
    })
}

/// Without the lines and columns that a picture has more than the film.
pub(crate) fn cut(
    mut own: paranoid_cineform::Picture,
    size: (usize, usize),
) -> paranoid_cineform::Picture {
    let [width, ..] = own.planes.each_ref().map(|own| own.width);
    for plane in &mut own.planes {
        // (Colours may have half the columns.)
        let wide = if plane.width < width { size.0.div_ceil(2) } else { size.0 };
        let (wide, high) = (plane.width.min(wide), plane.height.min(size.1));
        plane.samples.truncate(plane.width.saturating_mul(high));
        if wide < plane.width {
            let (mut at, all) = (0_usize, plane.width);
            plane.samples.retain(|_sample| {
                let is_seen = at < wide;
                at = at.saturating_add(1);
                at = if at < all { at } else { 0 };
                is_seen
            });
        }
        (plane.width, plane.height) = (wide, high);
    }
    own
}

/// Planes that come as red, green and blue are painted from green, blue and red. What that is as a colour.
pub(crate) fn plain<'p>(
    light: &mut Plane<'p>,
    colours: &mut Option<[Plane<'p>; 2]>,
    said: Colour,
) -> Colour {
    if let Some([blue, red]) = colours {
        std::mem::swap(light, blue);
        std::mem::swap(blue, red);
    }
    Colour { matrix: 0, ..said }
}
