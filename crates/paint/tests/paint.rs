//! Colours against numbers from outside this crate, and sizes of every kind.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "in a test, a panic is the report"
)]

use std::num::NonZeroUsize;

use capstan_paint::{
    Colour, Error, Fields, PIXEL, Part, Picture, Place, Plane, Row, Rows, Samples, Turn, paint,
    paint_part,
};
use proptest::prelude::*;

const ONE: NonZeroUsize = NonZeroUsize::MIN;

/// Colours that are mixed so.
const fn mixed(matrix: u8) -> Colour {
    Colour { matrix, ..Colour::UNSAID }
}

/// Rows as a decoder has them, each by itself.
#[derive(Debug)]
enum Held {
    Narrow(Vec<Vec<u8>>),
    Wide(Vec<Vec<u16>>),
    /// The first of bytes, the others of numbers.
    Mixed(Vec<Vec<u8>>, Vec<Vec<u16>>),
}

impl Rows for Held {
    fn row(&self, number: usize) -> Row<'_> {
        match self {
            Self::Narrow(own) => Row::Narrow(own.get(number).map_or(&[], |own| own)),
            Self::Mixed(own, _) if number == 0 => Row::Narrow(&own[0]),
            Self::Wide(own) | Self::Mixed(_, own) => {
                Row::Wide(own.get(number).map_or(&[], |own| own))
            }
        }
    }
}

fn plane(width: usize, height: usize, samples: &[u16]) -> Plane<'_> {
    Plane { width, height, samples: Samples::Wide(samples) }
}

/// One pixel of these three numbers.
fn dot(numbers: [u16; 3], depth: u8, matrix: u8, full: bool) -> [u8; 3] {
    let [light, blue, red] = numbers.map(|own| [own]);
    let picture = Picture {
        light: plane(1, 1, &light),
        colours: Some([plane(1, 1, &blue), plane(1, 1, &red)]),
        halved: (false, false),
        depth,
        colour: mixed(matrix),
        full,
        place: Place::Left,
        fields: Fields::One,
    };
    let mut out = [9; PIXEL];
    paint(&picture, (1, 1), &mut out, ONE).unwrap();
    let [blue, green, red, unused] = out;
    assert_eq!(unused, 0);
    [red, green, blue]
}

fn is_near(own: [u8; 3], wanted: [u8; 3]) {
    let near = own.iter().zip(&wanted).all(|(a, b)| a.abs_diff(*b) <= 1);
    assert!(near, "{own:?} is not {wanted:?}");
}

/// The bars of ITU-R BT.709 and BT.601 at full strength, in the numbers that those give for 8 bits.
#[test]
fn colours_are_as_the_standards_have_them() {
    for (matrix, numbers, wanted) in [
        (1, [235, 128, 128], [255, 255, 255]),
        (1, [16, 128, 128], [0, 0, 0]),
        (1, [63, 102, 240], [255, 0, 0]),
        (1, [173, 42, 26], [0, 255, 0]),
        (1, [32, 240, 118], [0, 0, 255]),
        (6, [81, 90, 240], [255, 0, 0]),
        (6, [145, 54, 34], [0, 255, 0]),
        (6, [41, 240, 110], [0, 0, 255]),
        (9, [74, 97, 240], [255, 0, 0]),
    ] {
        is_near(dot(numbers, 8, matrix, false), wanted);
        // The same with more bits, and with a depth between them.
        is_near(dot(numbers.map(|own| own << 2), 10, matrix, false), wanted);
        is_near(dot(numbers.map(|own| own << 4), 12, matrix, false), wanted);
    }
}

#[test]
fn all_numbers_are_used_where_the_film_says_so() {
    assert_eq!(dot([0, 128, 128], 8, 6, true), [0, 0, 0]);
    assert_eq!(dot([255, 128, 128], 8, 6, true), [255, 255, 255]);
    assert_eq!(dot([100, 128, 128], 8, 6, true), [100, 100, 100]);
    assert_eq!(dot([1023, 512, 512], 10, 1, true), [255, 255, 255]);
    // JPEG's red.
    is_near(dot([76, 85, 255], 8, 6, true), [254, 0, 0]);
}

#[test]
fn some_films_mix_nothing_or_otherwise() {
    // Green, blue, red as they are.
    assert_eq!(dot([10, 20, 30], 8, 0, true), [30, 10, 20]);
    // Light 100, green 10 more, orange 5 more.
    assert_eq!(dot([100, 138, 133], 8, 8, true), [95, 110, 85]);
}

/// What is lighter than white or darker than black stays there.
#[test]
fn nothing_wraps_around() {
    assert_eq!(dot([255, 128, 128], 8, 1, false), [255, 255, 255]);
    assert_eq!(dot([0, 128, 128], 8, 1, false), [0, 0, 0]);
    // More than the depth allows, which a decoder should never give.
    for depth in [8, 10, 12] {
        dot([u16::MAX; 3], depth, 1, false);
        dot([0, u16::MAX, 0], depth, 9, true);
    }
}

/// A film that says nothing is taken for what films of its size are.
#[test]
fn what_is_not_said_is_guessed_from_the_height() {
    let shade = |rows: usize| {
        let (light, blue, red) = (vec![63; rows], vec![102; rows], vec![240; rows]);
        let picture = Picture {
            light: plane(1, rows, &light),
            colours: Some([plane(1, rows, &blue), plane(1, rows, &red)]),
            halved: (false, false),
            depth: 8,
            colour: mixed(2),
            full: false,
            place: Place::Left,
            fields: Fields::One,
        };
        let mut out = vec![0; rows * PIXEL];
        paint(&picture, (1, rows), &mut out, ONE).unwrap();
        [out[2], out[1], out[0]]
    };
    is_near(shade(720), [255, 0, 0]);
    assert!(shade(719)[0] < 240);
}

fn greys(light: Plane<'_>, size: (usize, usize)) -> Vec<u8> {
    let picture = Picture {
        light,
        colours: None,
        halved: (true, true),
        depth: 8,
        colour: mixed(1),
        full: true,
        place: Place::Left,
        fields: Fields::One,
    };
    let mut out = vec![0; size.0 * size.1 * PIXEL];
    paint(&picture, size, &mut out, ONE).unwrap();
    out.chunks(PIXEL).map(|own| own[0]).collect()
}

#[test]
fn a_picture_of_its_own_size_is_not_touched() {
    let own: Vec<u16> = (0..=255).collect();
    let bytes: Vec<u8> = (0..=255).collect();
    assert_eq!(greys(plane(16, 16, &own), (16, 16)), bytes);
}

#[test]
fn a_larger_picture_has_shades_in_between() {
    // Pixels of four lie at 1/8, 3/8, 5/8 and 7/8 of two samples.
    assert_eq!(greys(plane(2, 1, &[0, 200]), (4, 1)), [0, 50, 150, 200]);
    assert_eq!(greys(plane(1, 2, &[0, 200]), (1, 4)), [0, 50, 150, 200]);
}

#[test]
fn a_smaller_picture_is_the_average() {
    let lines: Vec<u16> = [0, 200].repeat(32);
    // Thin lines become grey, and do not come and go.
    assert_eq!(greys(plane(16, 4, &lines), (4, 1)), [100; 4]);
    assert_eq!(greys(plane(16, 4, &lines), (1, 1)), [100]);
    // One in four, which the two samples nearest to a pixel's middle do not see.
    let rare: Vec<u16> = [200, 0, 0, 0].repeat(16);
    assert_eq!(greys(plane(16, 4, &rare), (4, 1)), [50; 4]);
    let rows: Vec<u16> = [[200; 4], [0; 4], [0; 4], [0; 4]].concat();
    assert_eq!(greys(plane(4, 4, &rows), (4, 1)), [50; 4]);
}

/// Colours of half the size: the edge between two of them lies where it does in the light.
#[test]
fn halved_colours_lie_where_they_should() {
    let light = [128; 8];
    let red = [128, 128, 228, 228];
    let row = |place, halved: (bool, bool)| {
        let (wide, high) = if halved.0 { (8, 1) } else { (1, 8) };
        let small = if halved.0 { (4, 1) } else { (1, 4) };
        let picture = Picture {
            light: plane(wide, high, &light),
            colours: Some([plane(small.0, small.1, &[128; 4]), plane(small.0, small.1, &red)]),
            halved,
            depth: 8,
            colour: mixed(6),
            full: true,
            place,
            fields: Fields::One,
        };
        let mut out = [0; 8 * PIXEL];
        paint(&picture, (wide, high), &mut out, ONE).unwrap();
        // 1.402 times the colour, more or less than the light.
        let reds = out.chunks(PIXEL).map(|own| f64::from(own[2] - 128) / 1.402);
        reds.map(|own| (own / 25.0).round()).collect::<Vec<_>>()
    };
    // Each at the first of its two: the third colour is at pixel 4, and pixel 3 is half way. In
    // quarters of the step; the last is cut off at 255.
    let across = row(Place::Left, (true, false));
    assert_eq!(across[..4], [0.0, 0.0, 0.0, 2.0]);
    assert_eq!(row(Place::Corner, (false, true)), across);
    // Between its two: at 4.5, so pixels 3 and 4 are a quarter and three quarters of the way.
    let between = [0.0, 0.0, 0.0, 1.0, 3.0];
    assert_eq!(row(Place::Left, (false, true))[..5], between);
    assert_eq!(row(Place::Middle, (false, true))[..5], between);
    assert_eq!(row(Place::Middle, (true, false))[..5], between);
}

/// Colours of a quarter of the size lie in the middle of their four pixels: the second at 5.5 and the third at 9.5, so the pixels between them are an eighth,
/// three, five and seven of the way.
#[test]
fn colours_of_four_by_four_lie_in_the_middle_of_them() {
    let small = [128, 128, 228, 228].repeat(4);
    let picture = Picture {
        light: plane(16, 16, &[128; 256]),
        colours: Some([plane(4, 4, &[128; 16]), plane(4, 4, &small)]),
        halved: (true, true),
        depth: 8,
        colour: mixed(6),
        full: true,
        place: Place::Fours,
        fields: Fields::One,
    };
    let mut out = [0; 256 * PIXEL];
    paint(&picture, (16, 16), &mut out, ONE).unwrap();
    for row in out.chunks(16 * PIXEL) {
        let reds = row.chunks(PIXEL).map(|own| f64::from(own[2] - 128) / 1.402);
        let eighths: Vec<_> = reds.map(|own| (own / 12.5).round()).collect();
        assert_eq!(eighths[..10], [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 3.0, 5.0, 7.0]);
    }
}

#[test]
fn what_does_not_fit_is_refused() {
    let good = Picture {
        light: plane(2, 2, &[0; 4]),
        colours: Some([plane(1, 1, &[0]), plane(1, 1, &[0])]),
        halved: (true, true),
        depth: 8,
        colour: mixed(1),
        full: false,
        place: Place::Left,
        fields: Fields::One,
    };
    let mut out = [0; 16];
    let mut on = |picture: Picture<'_>, size| paint(&picture, size, &mut out, ONE);
    assert_eq!(on(good, (2, 2)), Ok(()));
    for size in [(0, 2), (2, 0), (2, 1), (4, 4), (usize::MAX, 2)] {
        assert_eq!(on(good, size), Err(Error::Room), "{size:?}");
    }
    let wrong = plane(1, 2, &[0; 2]);
    for picture in [
        Picture { light: plane(2, 2, &[0; 3]), ..good },
        Picture { light: plane(0, 0, &[]), ..good },
        Picture { colours: Some([plane(1, 1, &[0]), wrong]), ..good },
        Picture { halved: (false, false), ..good },
        Picture { depth: 7, ..good },
        Picture { depth: 13, ..good },
    ] {
        assert_eq!(on(picture, (2, 2)), Err(Error::Picture), "{picture:?}");
    }
}

/// A picture of three by two pixels: 1 2 3 over 4 5 6.
#[test]
fn a_picture_is_turned_clockwise() {
    let from: Vec<u8> = (1..=6).flat_map(|own| [own; PIXEL]).collect();
    for (quarters, is_mirrored, wanted) in [
        (0, false, [1, 2, 3, 4, 5, 6]),
        (1, false, [4, 1, 5, 2, 6, 3]),
        (2, false, [6, 5, 4, 3, 2, 1]),
        (3, false, [3, 6, 2, 5, 1, 4]),
        (0, true, [3, 2, 1, 6, 5, 4]),
        (1, true, [6, 3, 5, 2, 4, 1]),
    ] {
        let mut to = vec![0; from.len()];
        Turn { quarters, is_mirrored }.turn(&from, (3, 2), &mut to);
        let own: Vec<u8> = to.chunks(PIXEL).map(|own| own[0]).collect();
        assert_eq!(own, wanted, "{quarters}, {is_mirrored}");
    }
}

proptest! {
    /// One colour stays that colour at any size, on any number of threads.
    #[test]
    fn a_plain_picture_is_plain_at_any_size(
        from in (1..40_usize, 1..40_usize), to in (1..90_usize, 1..90_usize),
        halved in any::<(bool, bool)>(), corner in any::<bool>(), threads in 1..7_usize,
    ) {
        let part = |own: usize, half: bool| if half { own.div_ceil(2) } else { own };
        let small = (part(from.0, halved.0), part(from.1, halved.1));
        let (light, blue, red) =
            (vec![63; from.0 * from.1], vec![102; small.0 * small.1], vec![240; small.0 * small.1]);
        let picture = Picture {
            light: plane(from.0, from.1, &light),
            colours: Some([plane(small.0, small.1, &blue), plane(small.0, small.1, &red)]),
            halved,
            depth: 8,
            colour: mixed(1),
            full: false,
            place: if corner { Place::Corner } else { Place::Left },
            fields: Fields::One,
        };
        let mut out = vec![7; to.0 * to.1 * PIXEL];
        paint(&picture, to, &mut out, NonZeroUsize::new(threads).unwrap()).unwrap();
        let [red, green, blue] = dot([63, 102, 240], 8, 1, false);
        prop_assert!(out.chunks(PIXEL).all(|own| own == [blue, green, red, 0]));
    }

    /// Any picture is painted the same by one thread and by many.
    #[test]
    fn threads_change_nothing(
        light in prop::collection::vec(0..256_u16, 12 * 10), to in (1..40_usize, 1..40_usize),
        threads in 2..9_usize,
    ) {
        let picture = Picture {
            light: plane(12, 10, &light),
            colours: Some([plane(6, 5, &light[..30]), plane(6, 5, &light[30..60])]),
            halved: (true, true), depth: 8, colour: mixed(1), full: false, place: Place::Left, fields: Fields::One,
        };
        let (mut one, mut many) = (vec![1; to.0 * to.1 * PIXEL], vec![2; to.0 * to.1 * PIXEL]);
        paint(&picture, to, &mut one, ONE).unwrap();
        paint(&picture, to, &mut many, NonZeroUsize::new(threads).unwrap()).unwrap();
        prop_assert_eq!(one, many);
    }
}

/// However a decoder stores samples of 8 bits, they are painted the same, at any size.
#[test]
fn bytes_are_painted_as_numbers_are() {
    let bytes: Vec<u8> =
        (0..24_u32 * 18).map(|own| u8::try_from(own * 7919 % 251).unwrap()).collect();
    let numbers: Vec<u16> = bytes.iter().map(|own| u16::from(*own)).collect();
    let painted = |samples: [Samples<'_>; 3], size: (usize, usize)| {
        let [light, blue, red] = samples;
        let small = |samples| Plane { width: 12, height: 9, samples };
        let picture = Picture {
            light: Plane { width: 24, height: 18, samples: light },
            colours: Some([small(blue), small(red)]),
            halved: (true, true),
            depth: 8,
            colour: mixed(1),
            full: false,
            place: Place::Left,
            fields: Fields::One,
        };
        let mut out = vec![0; size.0 * size.1 * PIXEL];
        paint(&picture, size, &mut out, ONE).unwrap();
        out
    };
    // Its own size, larger, smaller, and so small that blocks are averaged.
    for size in [(24, 18), (50, 31), (17, 13), (7, 5), (3, 9), (1, 1)] {
        let narrow = [&bytes[..], &bytes[..108], &bytes[200..308]].map(Samples::Narrow);
        let wide = [&numbers[..], &numbers[..108], &numbers[200..308]].map(Samples::Wide);
        assert_eq!(painted(narrow, size), painted(wide, size), "{size:?}");
        let widths = [24, 12, 12];
        let by_rows = |own: [Held; 3]| painted(own.each_ref().map(|own| Samples::Rows(own)), size);
        let parts = [0..432, 0..108, 200..308];
        let narrow_rows = [0, 1, 2].map(|own: usize| {
            let rows = bytes[parts[own].clone()].chunks(widths[own]);
            Held::Narrow(rows.map(<[u8]>::to_vec).collect())
        });
        let wide_rows = [0, 1, 2].map(|own: usize| {
            let rows = numbers[parts[own].clone()].chunks(widths[own]);
            Held::Wide(rows.map(<[u16]>::to_vec).collect())
        });
        assert_eq!(by_rows(narrow_rows), painted(wide, size), "rows of bytes, {size:?}");
        assert_eq!(by_rows(wide_rows), painted(wide, size), "rows of numbers, {size:?}");
    }
}

/// A decoder that gives too few rows, one that is too short, or some of another kind.
#[test]
fn rows_that_do_not_fit_are_refused() {
    let on = |rows: &Held| {
        let light = Plane { width: 2, height: 2, samples: Samples::Rows(rows) };
        let picture = Picture {
            light,
            colours: None,
            halved: (false, false),
            depth: 8,
            colour: mixed(1),
            full: false,
            place: Place::Left,
            fields: Fields::One,
        };
        paint(&picture, (2, 2), &mut [0; 16], ONE)
    };
    assert_eq!(on(&Held::Narrow(vec![vec![1, 2], vec![3, 4]])), Ok(()));
    for rows in [
        Held::Narrow(vec![vec![1, 2]]),
        Held::Narrow(vec![]),
        Held::Wide(vec![vec![1, 2], vec![3]]),
        Held::Wide(vec![vec![1], vec![3, 4]]),
        Held::Mixed(vec![vec![1, 2]], vec![vec![], vec![3, 4]]),
    ] {
        assert_eq!(on(&rows), Err(Error::Picture), "{rows:?}");
    }
}

/// As it is painted at this size, where rows were taken at two times.
fn of_two_times(light: Plane<'_>, fields: Fields, size: (usize, usize)) -> Vec<u8> {
    let picture = Picture {
        light,
        colours: None,
        halved: (true, true),
        depth: 8,
        colour: mixed(1),
        full: true,
        place: Place::Left,
        fields,
    };
    let mut out = vec![0; size.0 * size.1 * PIXEL];
    paint(&picture, size, &mut out, ONE).unwrap();
    out.chunks(PIXEL).map(|own| own[0]).collect()
}

/// A block that went to the right between the two times is where it was first, and has no teeth: at its own size and at others.
#[test]
fn what_moved_is_where_it_was_first() {
    const SIZE: (usize, usize) = (24, 17);
    let block = |from: usize, shift: &dyn Fn(usize) -> usize| -> Vec<u16> {
        let pixels = (0..SIZE.0 * SIZE.1).map(|own| (own % SIZE.0, own / SIZE.0));
        let is_in = |(x, y)| (from + shift(y)..from + shift(y) + 9).contains(&x);
        pixels.map(|own| if is_in(own) { 200 } else { 40 }).collect()
    };
    for (fields, later) in [(Fields::UpperFirst, 1), (Fields::LowerFirst, 0)] {
        let (woven, first) = (block(3, &|y| if y % 2 == later { 5 } else { 0 }), block(3, &|_| 0));
        for size in [SIZE, (24, 40), (30, 11), (12, 17)] {
            let [woven, first] = [(&woven, fields), (&first, Fields::One)]
                .map(|(own, fields)| of_two_times(plane(SIZE.0, SIZE.1, own), fields, size));
            assert_eq!(woven, first, "{fields:?} at {size:?}");
        }
    }
}

/// Where nothing moved all rows are of use: lines of one row, edges and slopes stay as they are. A line on a slope may lose as much as the
/// slope has from one row to the next: 4 here.
#[test]
fn what_stays_keeps_its_thin_lines() {
    let mut samples: Vec<u16> = (0..16 * 24).map(|own| 40 + own / 16 * 4 + own % 16).collect();
    // Lines in rows of either kind, and an edge.
    for y in [6, 11] {
        samples[y * 16..(y + 1) * 16].fill(250);
    }
    samples[17 * 16..].fill(9);
    let light = plane(16, 24, &samples);
    let bytes: Vec<u8> = samples.iter().map(|own| u8::try_from(*own).unwrap()).collect();
    for fields in [Fields::One, Fields::UpperFirst, Fields::LowerFirst] {
        let own = of_two_times(light, fields, (16, 24));
        let most = own.iter().zip(&bytes).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(most <= if fields == Fields::One { 0 } else { 4 }, "{fields:?}: {most}");
    }
}

proptest! {
    /// Rows of the first time are never touched, and the others stay within what is beside and what they were.
    #[test]
    fn only_later_rows_are_changed(
        (width, height) in (1..9_usize, 1..12_usize), seed in any::<u64>(), upper in any::<bool>(),
    ) {
        let one = |own: usize| (seed.rotate_left(u32::try_from(own % 61).unwrap()) ^ u64::try_from(own * own).unwrap()) % 256;
        let samples: Vec<u16> = (0..width * height).map(|own| u16::try_from(one(own)).unwrap()).collect();
        let narrow: Vec<u8> = samples.iter().map(|own| u8::try_from(*own).unwrap()).collect();
        let (fields, later) = if upper { (Fields::UpperFirst, 1) } else { (Fields::LowerFirst, 0) };
        let out = of_two_times(plane(width, height, &samples), fields, (width, height));
        let light = Plane { width, height, samples: Samples::Narrow(&narrow) };
        prop_assert_eq!(&out, &of_two_times(light, fields, (width, height)));
        for (at, own) in out.iter().enumerate() {
            let y = at / width;
            if y % 2 != later {
                prop_assert_eq!(*own, narrow[at]);
                continue;
            }
            let near = [y.checked_sub(1), Some(y), Some(y + 1).filter(|own| *own < height)];
            let near = near.into_iter().flatten().map(|y| narrow[y * width + at % width]);
            prop_assert!((near.clone().min()..=near.max()).contains(&Some(*own)));
        }
    }
}

/// Greys of high dynamic range: black; a grey card and white paper, that BT.2408-9 has at 38% and 58% or 75%; and the brightest. Between them all is
/// darker than it is, and neither has a colour. In PQ and in HLG they are the same.
#[test]
fn high_dynamic_range_is_brought_into_the_ordinary_one() {
    let shown = |transfer: u8, percent: f64| {
        // 10 bits, from 64 to 940.
        let light = [u16::try_from(
            (0..=940).rev().find(|own| f64::from(*own) <= 64.0 + 8.76 * percent).unwrap(),
        )
        .unwrap()];
        let picture = Picture {
            light: plane(1, 1, &light),
            colours: Some([plane(1, 1, &[512]), plane(1, 1, &[512])]),
            halved: (false, false),
            depth: 10,
            colour: Colour { transfer, matrix: 9, brightest: 0 },
            full: false,
            place: Place::Left,
            fields: Fields::One,
        };
        let mut out = [9; PIXEL];
        paint(&picture, (1, 1), &mut out, ONE).unwrap();
        let mut grey = [9; PIXEL];
        paint(&Picture { colours: None, ..picture }, (1, 1), &mut grey, ONE).unwrap();
        let [blue, green, red, _] = out;
        assert!(blue.abs_diff(red) <= 1 && green.abs_diff(red) <= 1, "{out:?}");
        assert!(grey[0].abs_diff(green) <= 1, "{out:?} {grey:?}");
        green
    };
    // 26 candela are (26 / 203) ^ (1 / 2.4) of the most, and paper is brought down by the curve to 159.
    for (transfer, levels) in [(16, [0.0, 38.0, 58.0, 75.2]), (18, [0.0, 38.0, 75.0, 100.0])] {
        let own = levels.map(|own| shown(transfer, own));
        for (own, wanted) in own.into_iter().zip([0_u8, 108, 230, 255]) {
            assert!(own.abs_diff(wanted) <= 3, "{transfer}: {own}, not {wanted}");
        }
    }
    // The same numbers in an ordinary film are what they were.
    assert!(shown(1, 75.0).abs_diff(191) <= 1);
}

/// Colours below the light from which on it is brought together, against what zimg makes of them (ffmpeg's `zscale`, to linear light of BT.709 with
/// 203 candela as 1, and then to the power of 1 / 2.4). Those that a screen has not are 0 there. For HLG it takes each colour to the power of 1.2, which
/// BT.2100-3 has as an approximation (note 5e); so those with a colour are worked out by its Table 5 instead, by hand.
#[test]
fn colours_of_high_dynamic_range_are_those_that_others_find() {
    for (transfer, numbers, wanted) in [
        (16, [300, 512, 512], [62, 62, 62]),
        (16, [350, 560, 480], [0, 90, 139]),
        (16, [330, 480, 560], [129, 56, 47]),
        (16, [420, 500, 530], [152, 114, 107]),
        (16, [280, 540, 540], [79, 42, 77]),
        (18, [300, 512, 512], [77, 77, 77]),
        (18, [350, 560, 480], [65, 98, 119]),
        (18, [350, 440, 600], [148, 76, 49]),
        (18, [380, 600, 430], [0, 116, 151]),
        (18, [280, 540, 540], [89, 62, 86]),
    ] {
        let [light, blue, red] = numbers.map(|own: u16| [own]);
        let picture = Picture {
            light: plane(1, 1, &light),
            colours: Some([plane(1, 1, &blue), plane(1, 1, &red)]),
            halved: (false, false),
            depth: 10,
            colour: Colour { transfer, matrix: 9, brightest: 0 },
            full: false,
            place: Place::Left,
            fields: Fields::One,
        };
        let mut out = [9; PIXEL];
        paint(&picture, (1, 1), &mut out, ONE).unwrap();
        let [blue, green, red, _] = out;
        for (own, wanted) in [red, green, blue].into_iter().zip(wanted) {
            assert!(own.abs_diff(wanted) <= 2, "{transfer} {numbers:?}: {out:?}, not {wanted}");
        }
    }
}

/// Some of the rows and columns of a plane.
fn cut_out(own: &[u16], across: usize, (x, y): (usize, usize), size: (usize, usize)) -> Vec<u16> {
    own.chunks(across).skip(y).take(size.1).flat_map(|row| row[x..x + size.0].to_vec()).collect()
}

proptest! {
    /// It is as if the picture had never had more. What is left out at the upper left is known from the colours and the two times.
    #[test]
    fn a_part_is_painted_as_if_it_were_all(
        (wide, high) in (12_usize..40, 12_usize..40),
        (left, up, right, down) in (0_usize..6, 0_usize..6, 0_usize..5, 0_usize..5),
        halved in any::<(bool, bool)>(),
        (is_two, is_fours) in any::<(bool, bool)>(),
        kind in 0..3,
        seed in any::<u16>(),
    ) {
        let numbers = |count: usize, by: u16| -> Vec<u16> {
            (0_u16..).take(count).map(|own| own.wrapping_mul(by).wrapping_add(seed) & 255).collect()
        };
        let step = |is_halved: bool| if !is_halved { 1 } else if is_fours { 4 } else { 2 };
        let steps = (step(halved.0), step(halved.1));
        let small = (wide.div_ceil(steps.0), high.div_ceil(steps.1));
        let all = [numbers(wide * high, 151), numbers(small.0 * small.1, 67), numbers(small.0 * small.1, 91)];
        let bytes = all.each_ref().map(|own| own.iter().map(|own| u8::try_from(*own).unwrap()).collect::<Vec<_>>());
        let widths = [wide, small.0, small.0];
        let held: [Held; 3] = std::array::from_fn(|own| Held::Wide(all[own].chunks(widths[own]).map(<[_]>::to_vec).collect()));
        let samples: [Samples<'_>; 3] = std::array::from_fn(|own| match kind {
            0 => Samples::Narrow(&bytes[own]),
            1 => Samples::Wide(&all[own]),
            _ => Samples::Rows(&held[own]),
        });
        let [light, blue, red] = samples;
        let colour = |samples| Plane { width: small.0, height: small.1, samples };
        let picture = Picture {
            light: Plane { width: wide, height: high, samples: light },
            colours: Some([colour(blue), colour(red)]),
            halved,
            depth: 8,
            colour: mixed(1),
            full: false,
            place: if is_fours { Place::Fours } else { Place::Left },
            fields: if is_two { Fields::UpperFirst } else { Fields::One },
        };
        let own = Part { x: left, y: up, width: wide - left - right, height: high - up - down };
        let from = (left.next_multiple_of(steps.0), up.next_multiple_of(if is_two { steps.1 * 2 } else { steps.1 }));
        prop_assume!(from.0 < wide - right && from.1 < high - down);
        let size = (wide - right - from.0, high - down - from.1);
        let few = (size.0.div_ceil(steps.0), size.1.div_ceil(steps.1));
        let light = cut_out(&all[0], wide, from, size);
        let [blue, red] = [1, 2].map(|own| cut_out(&all[own], small.0, (from.0 / steps.0, from.1 / steps.1), few));
        let alone = Picture {
            light: plane(size.0, size.1, &light),
            colours: Some([plane(few.0, few.1, &blue), plane(few.0, few.1, &red)]),
            ..picture
        };
        let (mut out, mut wanted) = (vec![7; 9 * 7 * PIXEL], vec![9; 9 * 7 * PIXEL]);
        paint_part(&picture, own, (9, 7), &mut out, ONE).unwrap();
        paint(&alone, (9, 7), &mut wanted, ONE).unwrap();
        prop_assert_eq!(out, wanted);
    }
}

#[test]
fn a_part_is_mixed_as_the_whole_and_one_of_another_picture_is_left() {
    // So many rows are high definition, and so few of them are not.
    let (light, colour) = (vec![120; 4 * 720], vec![180; 4 * 720]);
    let picture = Picture {
        light: plane(4, 720, &light),
        colours: Some([plane(4, 720, &colour), plane(4, 720, &colour)]),
        halved: (false, false),
        depth: 8,
        colour: Colour::UNSAID,
        full: false,
        place: Place::Left,
        fields: Fields::One,
    };
    let mut wanted = [0; PIXEL];
    paint(&picture, (1, 1), &mut wanted, ONE).unwrap();
    let whole = Part { x: 0, y: 0, width: 4, height: 720 };
    for part in [
        Part { x: 1, y: 100, width: 2, height: 400 },
        Part { x: 3, ..whole },
        Part { height: 721, ..whole },
        Part { width: 0, ..whole },
        Part { y: usize::MAX, ..whole },
    ] {
        let mut out = [9; PIXEL];
        assert_eq!(paint_part(&picture, part, (1, 1), &mut out, ONE), Ok(()));
        assert_eq!(out, wanted, "{part:?}");
    }
    assert_eq!(paint_part(&picture, whole, (2, 1), &mut [9; PIXEL], ONE), Err(Error::Room));
}
