//! From light and two colours to red, green and blue.

use crate::light::{self, Light};
use crate::{PIXEL, Picture};

/// Bits behind the point of the numbers that colours are multiplied by.
const POINT: u32 = 16;

/// Parts that a colour's share of the light is given in: ITU-T H.273 has four digits.
const PARTS: i64 = 10_000;

/// Rows from which on a film that does not say how its colours are mixed is taken for high definition.
const HIGH: usize = 720;

/// The largest number of a painted colour.
const MOST: i64 = 255;

/// What each number is multiplied by.
#[derive(Debug, Clone, Copy)]
enum Way {
    /// Red and blue differ from the light, and green is what is left.
    Shares { red_red: i32, green_blue: i32, green_red: i32, blue_blue: i32 },
    /// The planes are green, blue and red themselves.
    Straight,
    /// Green against the other two, and orange against blue: H.273's number 8.
    Orange { colour: i32 },
}

/// How a picture's numbers become colours.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mix {
    /// What becomes of the colours of high dynamic range.
    high: Option<&'static Light>,
    way: Way,
    light: i32,
    black: i32,
    middle: i32,
}

/// A product with [`POINT`] bits behind the point, of three numbers over two.
fn part(over: [i64; 3], under: [i64; 2]) -> i32 {
    let over = over.into_iter().fold(1_i64 << POINT, i64::saturating_mul);
    let under = under.into_iter().fold(1, i64::saturating_mul);
    let half = under / 2;
    let rounded = over.saturating_add(half).checked_div(under).unwrap_or(0);
    i32::try_from(rounded).unwrap_or(i32::MAX)
}

impl Mix {
    pub(crate) fn new(picture: &Picture<'_>) -> Self {
        let above = u32::from(picture.depth).saturating_sub(8);
        let scaled = |own: i64| own.wrapping_shl(above);
        let whole = scaled(256).saturating_sub(1);
        let straight = picture.colour.matrix == 0 && picture.halved == (false, false);
        // How far apart black and white are, and the ends of a colour.
        let (light, colour) = match (picture.full, straight) {
            (true, _) => (whole, whole),
            (false, true) => (scaled(219), scaled(219)),
            (false, false) => (scaled(219), scaled(224)),
        };
        let small = |own: i64| i32::try_from(own).unwrap_or(0);
        let high = Light::of(picture.colour);
        let most = if high.is_some() { light::MOST.into() } else { MOST };
        Self {
            high,
            way: if straight { Way::Straight } else { way(picture, colour, most) },
            light: part([most, 1, 1], [light, 1]),
            black: if picture.full { 0 } else { small(scaled(16)) },
            middle: small(scaled(128)),
        }
    }

    fn lit(&self, own: i32) -> i32 {
        // Half of a step, so that what is cut off below rounds.
        own.wrapping_sub(self.black).wrapping_mul(self.light).wrapping_add(1 << (POINT - 1))
    }

    /// Paints a row.
    pub(crate) fn row(&self, light: &[i32], blue: &[i32], red: &[i32], out: &mut [u8]) {
        match self.high {
            None => self.each(light, blue, red, out, |own| {
                let [blue, green, red] = own.map(byte);
                [blue, green, red, 0]
            }),
            Some(high) => {
                self.each(light, blue, red, out, |own| light::packed(own.map(code)));
                high.row(out);
            }
        }
    }

    /// Mixes the colours of a row, and has a pixel made of each blue, green and red.
    #[inline]
    fn each(
        &self,
        light: &[i32],
        blue: &[i32],
        red: &[i32],
        out: &mut [u8],
        paint: impl Fn([i32; 3]) -> [u8; PIXEL],
    ) {
        let own = light.iter().zip(blue).zip(red).zip(out.as_chunks_mut::<PIXEL>().0.iter_mut());
        // One loop for each way, so that none is chosen for each pixel.
        match self.way {
            Way::Shares { red_red, green_blue, green_red, blue_blue } => {
                for (((light, blue), red), pixel) in own {
                    let lit = self.lit(*light);
                    let blue = blue.wrapping_sub(self.middle);
                    let red = red.wrapping_sub(self.middle);
                    let green =
                        blue.wrapping_mul(green_blue).wrapping_add(red.wrapping_mul(green_red));
                    *pixel = paint([
                        lit.wrapping_add(blue.wrapping_mul(blue_blue)),
                        lit.wrapping_sub(green),
                        lit.wrapping_add(red.wrapping_mul(red_red)),
                    ]);
                }
            }
            Way::Straight => {
                for (((green, blue), red), pixel) in own {
                    *pixel = paint([self.lit(*blue), self.lit(*green), self.lit(*red)]);
                }
            }
            Way::Orange { colour } => {
                for (((light, green), orange), pixel) in own {
                    let lit = self.lit(*light);
                    let green = green.wrapping_sub(self.middle).wrapping_mul(colour);
                    let orange = orange.wrapping_sub(self.middle).wrapping_mul(colour);
                    let rest = lit.wrapping_sub(green);
                    *pixel = paint([
                        rest.wrapping_sub(orange),
                        lit.wrapping_add(green),
                        rest.wrapping_add(orange),
                    ]);
                }
            }
        }
    }

    /// Paints a row that has no colours.
    pub(crate) fn grey_row(&self, light: &[i32], out: &mut [u8]) {
        for (light, pixel) in light.iter().zip(out.as_chunks_mut::<PIXEL>().0.iter_mut()) {
            let own = [self.lit(*light); 3];
            *pixel = if self.high.is_some() {
                light::packed(own.map(code))
            } else {
                let [blue, green, red] = own.map(byte);
                [blue, green, red, 0]
            };
        }
        if let Some(high) = self.high {
            high.row(out);
        }
    }
}

/// Cuts off what is behind the point, and what is too dark or too light.
fn byte(own: i32) -> u8 {
    u8::try_from(own.wrapping_shr(POINT).clamp(0, 255)).unwrap_or(0)
}

/// The same for high dynamic range.
fn code(own: i32) -> i32 {
    own.wrapping_shr(POINT).clamp(0, light::MOST)
}

/// What a mixture that is not known is taken for, by how many rows the whole picture has.
pub(crate) const fn guessed(rows: usize) -> u8 {
    if rows >= HIGH { 1 } else { 6 }
}

/// The same number where [`shares`] knows it, and else what is guessed.
pub(crate) const fn known(matrix: u8, rows: usize) -> u8 {
    if matches!(matrix, 1 | 4..=10) { matrix } else { guessed(rows) }
}

/// Red's and blue's share of the light, in [`PARTS`], by the number that H.273 gives the mixture.
fn shares(matrix: u8, rows: usize) -> (i64, i64) {
    match matrix {
        1 => (2126, 722),
        4 => (3000, 1100),
        5 | 6 => (2990, 1140),
        7 => (2120, 870),
        9 | 10 => (2627, 593),
        _ => shares(guessed(rows), rows),
    }
}

/// `colour` is how far apart the ends of a colour are, and `most` the largest number that comes of them.
fn way(picture: &Picture<'_>, colour: i64, most: i64) -> Way {
    if picture.colour.matrix == 8 {
        return Way::Orange { colour: part([most, 1, 1], [colour, 1]) };
    }
    let (red, blue) = shares(picture.colour.matrix, picture.light.height);
    let green = PARTS.saturating_sub(red).saturating_sub(blue);
    // Twice what the other colours have of the light.
    let rest = |own: i64| PARTS.saturating_sub(own).saturating_mul(2);
    Way::Shares {
        red_red: part([rest(red), most, 1], [PARTS, colour]),
        blue_blue: part([rest(blue), most, 1], [PARTS, colour]),
        green_red: part([rest(red), red, most], [PARTS.saturating_mul(green), colour]),
        green_blue: part([rest(blue), blue, most], [PARTS.saturating_mul(green), colour]),
    }
}
