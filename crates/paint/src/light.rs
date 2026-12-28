//! High dynamic range, shown in the ordinary one.
//!
//! Such films say how much light each number is (ITU-R BT.2100-3), up to fifty times that of white paper. Here white paper is as bright as BT.2408-9
//! has it, and that is the brightest that the screen can do: a desktop's gives about as much (its annexes 9 and 10 call that "hybrid-linear").
//! What is darker than two fifths of that is shown as it is (or less, in films with brighter lights). What is brighter comes together below the brightest, by the curve of its annex 5, applied to
//! the strongest of the three colours, so that none changes its hue. Colours that the screen has not are the nearest that it has in each of the three.
//!
//! All this is in tables, made once.

use std::sync::LazyLock;

use crate::{Colour, PIXEL};

/// So much light is 1: that of white paper, in candela per square metre (BT.2408-9, Table 1).
const PAPER: f64 = 203.0;

/// The brightest that films are taken to have, in candela per square metre: what screens that they are made on can mostly do, and what HLG is defined
/// at. One that says more has the tables of the next of [`BRIGHTER`]. What is brighter still is shown as the brightest.
const BRIGHTEST: f64 = 1000.0;

/// What other screens can do that films are made on, and at last all that PQ can say, in candela per square metre.
const BRIGHTER: [f64; 3] = [2000.0, 4000.0, 10_000.0];

/// How a screen turns numbers into light: with this power (ITU-R BT.1886).
const SCREEN: f64 = 2.4;

/// As many bits of a colour are looked up: three of these are kept where the pixel will be. On a screen one step of them is less than one of its own.
const BITS: u32 = 10;

/// The largest number of so many bits.
pub(crate) const MOST: i32 = (1 << BITS) - 1;

/// As many numbers a colour has.
const CODES: usize = 1 << BITS;

/// As many pixels are done at once: each step is taken for all of them before the next, which processors do several at a time.
const RUN: usize = 64;

/// Room for a table: the longest has 256 places for each of 22 powers of 2. A power of 2 itself, so that no place can be beyond.
const ROOM: usize = 1 << 13;

/// Bits behind the highest one that a place in a table tells apart: steps of 1/256 make less than half a step on the screen.
const FINE: u32 = 8;

/// The powers of 2 that tables begin at: the factor by which light comes together is 1 up to a ninth or more, and what is below the other is shown as black,
/// the first step of the screen being from (0.5 / 255) ^ 2.4, which is about 2 ^ -21.6.
const FROM_SIXTEENTH: f32 = 0.0625;
const FROM_BLACK: f32 = 1.0 / 4_194_304.0;

/// Red, green and blue of BT.709, each from those of BT.2020: the inverse of the matrix of ITU-R BT.2087.
const TO_ORDINARY: [[f32; 3]; 3] =
    [[1.6605, -0.5876, -0.0728], [-0.1246, 1.1329, -0.0083], [-0.0182, -0.1006, 1.1187]];

/// What red, green and blue of BT.2020 have of the light.
const SHARES: [f32; 3] = [0.2627, 0.6780, 0.0593];

/// Values for some light, 1 being that of [`PAPER`]: as many between each power of 2 and the next.
#[derive(Debug)]
struct Table<T> {
    /// The places of the first and the last.
    ends: (i32, i32),
    values: Box<[T; ROOM]>,
}

/// The bits of a number of this kind are its power of 2 and then what is behind its highest bit, so that the first of them are a place already.
/// Light below nothing, which is a colour that a screen has not, has places below nothing.
const fn place(own: f32) -> i32 {
    own.to_bits().cast_signed() >> (f32::MANTISSA_DIGITS - 1 - FINE)
}

impl<T: Copy + Default> Table<T> {
    fn new(from: f32, until: f32, value: impl Fn(f64) -> T) -> Self {
        let low = |own: i32| {
            let bits = own << (f32::MANTISSA_DIGITS - 1 - FINE);
            f64::from(f32::from_bits(bits.cast_unsigned()))
        };
        let (from, until) = (place(from), place(until));
        let values = Box::new(std::array::from_fn(|own| {
            let own = from.saturating_add(i32::try_from(own).unwrap_or(0)).min(until);
            value(f64::midpoint(low(own), low(own.saturating_add(1))))
        }));
        Self { ends: (from, until), values }
    }

    /// Where its value for some light is. For less than it knows that is the least, and for more the most.
    #[inline]
    fn place(&self, light: f32) -> i32 {
        let (from, until) = self.ends;
        place(light).max(from).min(until).wrapping_sub(from)
    }

    #[inline]
    fn at(&self, place: i32) -> T {
        let place = usize::try_from(place).unwrap_or(0) % ROOM;
        self.values.get(place).copied().unwrap_or_default()
    }
}

/// What the numbers of a film mean, and what is shown for it.
#[derive(Debug)]
pub(crate) struct Light {
    /// The light for each number of a colour. That of HLG is the light before the camera, of which the brightest is 1.
    of: Box<[f32; CODES]>,
    /// For HLG: the factor from there to light on a screen, by how light a pixel is.
    screen: Option<Table<f32>>,
    /// The factor by which light comes together, by the strongest colour.
    together: Table<f32>,
    /// What the screen is told for some light.
    told: Table<u8>,
}

/// PQ and HLG, made when the first film needs them, which takes about a millisecond.
static PQ: LazyLock<Light> = LazyLock::new(|| Light::of_pq(BRIGHTEST));
static BRIGHTER_PQ: [LazyLock<Light>; 3] = [
    LazyLock::new(|| Light::of_pq(BRIGHTER[0])),
    LazyLock::new(|| Light::of_pq(BRIGHTER[1])),
    LazyLock::new(|| Light::of_pq(BRIGHTER[2])),
];
static HLG: LazyLock<Light> = LazyLock::new(|| {
    // BT.2100-3, Table 5: the light of a pixel to the power of 1.2 at 1,000 candela, and so 0.2 for the factor.
    Light::new(BRIGHTEST, hlg, Some(|own: f64| BRIGHTEST / PAPER * own.powf(0.2)))
});

/// Light in candela per square metre for a number from 0 to 1 (BT.2100-3, Table 4).
fn pq(own: f64) -> f64 {
    let own = own.powf(1.0 / PQ_M2);
    10_000.0 * ((own - PQ_C1).max(0.0) / PQ_C3.mul_add(-own, PQ_C2)).powf(1.0 / PQ_M1)
}

/// The other way.
fn to_pq(own: f64) -> f64 {
    let own = (own / 10_000.0).powf(PQ_M1);
    (PQ_C2.mul_add(own, PQ_C1) / PQ_C3.mul_add(own, 1.0)).powf(PQ_M2)
}

/// The constants of PQ, by their names there.
const PQ_M1: f64 = 2610.0 / 16_384.0;
const PQ_M2: f64 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f64 = 2392.0 / 4096.0 * 32.0;

/// The constants of HLG, a, b and c there: with them the upper half, a logarithm, goes on from the lower without a jump or a bend.
const HLG_A: f64 = 0.178_832_77;
const HLG_B: f64 = 0.284_668_92;
const HLG_C: f64 = 0.559_910_73;

/// Light before the camera for a number, both from 0 to 1 (BT.2100-3, Table 5, with its constants).
fn hlg(own: f64) -> f64 {
    if own <= 0.5 { own * own / 3.0 } else { (((own - HLG_C) / HLG_A).exp() + HLG_B) / 12.0 }
}

/// Light on a screen that can do [`PAPER`], for light on one that can do `brightest`: BT.2408-9, annex 5, whose letters these are. Black stays black.
fn together(own: f64, brightest: f64) -> f64 {
    let whole = to_pq(brightest);
    let most = to_pq(PAPER) / whole;
    let knee = 1.5 * most - 0.5;
    let e = (to_pq(own) / whole).min(1.0);
    if e < knee {
        return own;
    }
    let t = (e - knee) / (1.0 - knee);
    let (t2, t3) = (t * t, t * t * t);
    let e = (2.0 * t3 - 3.0 * t2 + 1.0) * knee
        + (t3 - 2.0 * t2 + t) * (1.0 - knee)
        + (3.0 * t2 - 2.0 * t3) * most;
    pq(e * whole)
}

/// As tables have it.
fn short(own: f64) -> f32 {
    #[expect(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        reason = "24 bits are more than a screen shows"
    )]
    let own = own as f32;
    own
}

/// The nearest number that a screen is told, for light from 0 to 1.
fn told(own: f64) -> u8 {
    #[expect(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it stays within the bounds of the type, and what is no number is 0"
    )]
    let own = (own.min(1.0).powf(1.0 / SCREEN) * 255.0).round() as u8;
    own
}

impl Light {
    /// None for a film of ordinary range.
    pub(crate) fn of(colour: Colour) -> Option<&'static Self> {
        match colour.transfer {
            16 => {
                let brightest = f64::from(colour.brightest);
                let mut brighter = BRIGHTER.into_iter().zip(&BRIGHTER_PQ);
                if brightest <= BRIGHTEST {
                    return Some(&PQ);
                }
                let own = brighter.find(|own| brightest <= own.0);
                own.map(|own| &**own.1).or(BRIGHTER_PQ.last().map(|own| &**own))
            }
            18 => Some(&HLG),
            _ => None,
        }
    }

    fn of_pq(brightest: f64) -> Self {
        Self::new(brightest, |own| pq(own) / PAPER, None::<fn(f64) -> f64>)
    }

    fn new(
        brightest: f64,
        light: impl Fn(f64) -> f64,
        screen: Option<impl Fn(f64) -> f64>,
    ) -> Self {
        Self {
            of: Box::new(std::array::from_fn(|own| {
                short(light(f64::from(u32::try_from(own).unwrap_or(0)) / f64::from(MOST)))
            })),
            screen: screen.map(|own| Table::new(FROM_BLACK, 1.0, |light| short(own(light)))),
            together: Table::new(FROM_SIXTEENTH, short(10_000.0 / PAPER), |own| {
                short(together(own * PAPER, brightest) / (own * PAPER))
            }),
            told: Table::new(FROM_BLACK, 1.0, told),
        }
    }

    /// Paints a row whose pixels are [`packed`] ones.
    pub(crate) fn row(&self, out: &mut [u8]) {
        for out in out.as_chunks_mut::<PIXEL>().0.chunks_mut(RUN) {
            self.run(out);
        }
    }

    fn run(&self, out: &mut [[u8; PIXEL]]) {
        // Light of red, green and blue.
        let mut all = [[0.0_f32; RUN]; 3];
        for (own, place) in all.iter_mut().zip([2 * BITS, BITS, 0]) {
            for (own, out) in own.iter_mut().zip(&*out) {
                let code = u32::from_le_bytes(*out) >> place;
                let code = usize::try_from(code).unwrap_or(0) % CODES;
                *own = self.of.get(code).copied().unwrap_or_default();
            }
        }
        let [red, green, blue] = &all;
        let light = || red.iter().zip(green).zip(blue).map(|((r, g), b)| [*r, *g, *b]);
        let mut factors = [1.0_f32; RUN];
        let mut places = [0; RUN];
        if let Some(screen) = &self.screen {
            for (place, own) in places.iter_mut().zip(light()) {
                *place = screen.place(mix(SHARES, own));
            }
            for (factor, place) in factors.iter_mut().zip(places) {
                *factor = screen.at(place);
            }
        }
        for ((place, factor), [red, green, blue]) in places.iter_mut().zip(factors).zip(light()) {
            *place = self.together.place(larger(larger(red, green), blue) * factor);
        }
        for (factor, place) in factors.iter_mut().zip(places) {
            *factor *= self.together.at(place);
        }
        let ([mut reds, mut greens, mut blues], told) = ([[0; RUN]; 3], &self.told);
        let places = reds.iter_mut().zip(&mut greens).zip(&mut blues);
        for ((((r, g), b), factor), own) in places.zip(factors).zip(light()) {
            [*r, *g, *b] = TO_ORDINARY.map(|by| told.place(mix(by, own) * factor));
        }
        for (out, ((red, green), blue)) in
            out.iter_mut().zip(reds.into_iter().zip(greens).zip(blues))
        {
            *out = [self.told.at(blue), self.told.at(green), self.told.at(red), 0];
        }
    }
}

/// The larger, without a thought for what is no number: there is none here.
fn larger(one: f32, other: f32) -> f32 {
    if one > other { one } else { other }
}

/// So much of each of three colours, together.
fn mix(by: [f32; 3], own: [f32; 3]) -> f32 {
    own[0] * by[0] + own[1] * by[1] + own[2] * by[2]
}

/// Blue, green and red, each from 0 to [`MOST`], as they are kept where the pixel will be.
#[inline]
pub(crate) const fn packed([blue, green, red]: [i32; 3]) -> [u8; PIXEL] {
    (blue | green << BITS | red << (2 * BITS)).to_le_bytes()
}

#[cfg(test)]
#[expect(clippy::float_cmp, reason = "these are to be exact")]
mod tests {
    use super::*;

    /// Table 1 of BT.2408-9: white paper and others, in candela, and their numbers in percent.
    #[test]
    fn numbers_mean_the_light_that_the_standard_has() {
        let screen = |own: f64| BRIGHTEST * hlg(own).powf(1.2);
        for (candela, of_pq, of_hlg) in
            [(26.0, 0.38, 0.38), (162.0, 0.56, 0.71), (179.0, 0.57, 0.73), (203.0, 0.58, 0.75)]
        {
            assert!((to_pq(candela) - of_pq).abs() < 0.005, "{candela}: {}", to_pq(candela));
            // They are rounded to a percent, up and down of which the light is this.
            let bounds = screen(of_hlg - 0.005)..screen(of_hlg + 0.005);
            assert!(bounds.contains(&candela), "{candela}: {bounds:?}");
        }
        assert_eq!((pq(0.0), pq(1.0)), (0.0, 10_000.0));
        assert!((hlg(1.0) - 1.0).abs() < 1e-6 && hlg(0.0) == 0.0);
        assert!((hlg(0.5) - hlg(0.500_001)).abs() < 1e-5);
    }

    /// Nothing changes up to the knee, the brightest is the brightest, and nothing in between is out of order or jumps.
    #[test]
    fn light_comes_together_smoothly() {
        // The knees were worked out apart from this: 1.5 times the PQ of paper less half of that of the brightest.
        for (brightest, knee) in [(1000.0, 87.8), (2000.0, 59.7), (4000.0, 40.2), (10_000.0, 23.5)]
        {
            let own = |own: i32| (f64::from(own), together(f64::from(own), brightest));
            let all: Vec<_> = (1..=12_000).map(own).collect();
            for (light, shown) in &all {
                assert_eq!(*light < knee, light == shown, "{brightest}: {light}, {shown}");
                assert!(*shown <= light.min(PAPER + 1e-6), "{brightest}: {light}, {shown}");
            }
            assert!(all.windows(2).all(|own| {
                let step = own[1].1 - own[0].1;
                (-1e-9..=1.0 + 1e-9).contains(&step)
            }));
            assert!((together(brightest, brightest) - PAPER).abs() < 1e-6);
        }
    }

    /// Each film has the tables of the first screen that can do all that it says.
    #[test]
    fn a_brighter_film_has_a_curve_of_its_own() {
        let of = |brightest| Light::of(Colour { transfer: 16, matrix: 9, brightest }).unwrap();
        let [two, four, ten] = &BRIGHTER_PQ;
        for (brightest, wanted) in [
            (0, &*PQ),
            (400, &PQ),
            (1000, &PQ),
            (1001, two),
            (2000, two),
            (2001, four),
            (4000, four),
            (4001, ten),
            (10_000, ten),
            (u16::MAX, ten),
        ] {
            assert!(std::ptr::eq(of(brightest), wanted), "{brightest}");
        }
    }

    #[test]
    fn a_place_stands_for_what_is_near_it() {
        let table = Table::new(FROM_BLACK, 1.0, |own| own);
        for own in 1..=u16::MAX {
            let light = f32::from(own) / 65_536.0;
            let near = table.at(table.place(light));
            assert!((near / f64::from(light) - 1.0).abs() <= 1.0 / 512.0, "{light}: {near}");
        }
        assert!(table.at(table.place(-1.0)) < 1e-6 && table.at(table.place(7.0)) > 0.99);
    }

    /// Against the same without tables, for all kinds of colours: at most a step off.
    #[test]
    fn tables_give_what_the_formulas_give() {
        let shown = |own: [f64; 3], strongest: f64| {
            let strongest = strongest.max(1e-9) * PAPER;
            let factor = together(strongest, BRIGHTEST) / strongest;
            let matrix = [
                [1.6605, -0.5876, -0.0728],
                [-0.1246, 1.1329, -0.0083],
                [-0.0182, -0.1006, 1.1187],
            ];
            matrix.map(|by| {
                let light = own.iter().zip(by).map(|own| own.0 * own.1).sum::<f64>() * factor;
                light.clamp(0.0, 1.0).powf(1.0 / SCREEN) * 255.0
            })
        };
        let some = [0_i32, 1, 10, 75, 225, 375, 512, 594, 725, 768, 900, 1023];
        let count = some.len();
        for own in 0..count.pow(3) {
            let [r, g, b] =
                [own / count / count, own / count % count, own % count].map(|at| some[at]);
            let number = |own: i32| f64::from(own) / 1023.0;
            let of_pq = [r, g, b].map(|own| pq(number(own)) / PAPER);
            let scene = [r, g, b].map(|own| hlg(number(own)));
            let light = 0.2627 * scene[0] + 0.6780 * scene[1] + 0.0593 * scene[2];
            let of_hlg = scene.map(|own| BRIGHTEST / PAPER * light.powf(0.2) * own);
            for (own, wanted) in [(&PQ, of_pq), (&HLG, of_hlg)] {
                let wanted = shown(wanted, wanted.into_iter().fold(0.0, f64::max));
                let mut out = packed([b, g, r]);
                own.row(&mut out);
                let [blue, green, red, _] = out;
                for (own, wanted) in [red, green, blue].into_iter().zip(wanted) {
                    assert!((f64::from(own) - wanted).abs() <= 1.5, "{r} {g} {b}: {own}, {wanted}");
                }
            }
        }
    }
}
