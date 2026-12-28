//! The numbers at a picture of sound: which are written, and where. The helper draws it, and `capstan-graph` tells both where everything is.

use capstan_graph::{FAINTEST, Layout};
use capstan_talk::{Rate, Scales};

/// Tones that are named where each octave is as high, in Hz: the ends first, then from the middle, as those that would lie over another are left out.
const TONES: [(f64, &str); 10] = [
    (20_000.0, "20 kHz"),
    (20.0, "20 Hz"),
    (1000.0, "1 kHz"),
    (100.0, "100 Hz"),
    (10_000.0, "10 kHz"),
    (5000.0, "5 kHz"),
    (200.0, "200 Hz"),
    (2000.0, "2 kHz"),
    (500.0, "500 Hz"),
    (50.0, "50 Hz"),
];

/// Those where each Hz is. The higher ones are there only in files with more samples a second than most.
const EVEN_TONES: [(f64, &str); 11] = [
    (0.0, "0 Hz"),
    (20_000.0, "20 kHz"),
    (10_000.0, "10 kHz"),
    (5000.0, "5 kHz"),
    (15_000.0, "15 kHz"),
    (40_000.0, "40 kHz"),
    (80_000.0, "80 kHz"),
    (60_000.0, "60 kHz"),
    (30_000.0, "30 kHz"),
    (2000.0, "2 kHz"),
    (1000.0, "1 kHz"),
];

/// How loud, in dB: at the tones of the time.
const LOUD: [(f32, &str); 5] =
    [(0.0, "0 dB"), (-120.0, "-120"), (-60.0, "-60"), (-30.0, "-30"), (-90.0, "-90")];

/// Seconds from the time, all that are ever named: round ones, those farther away first. Which are within the picture depends on how many are seen.
const SECONDS_AWAY: [(f64, &str); 12] = [
    (-10.0, "-10 s"),
    (10.0, "+10 s"),
    (-4.0, "-4 s"),
    (4.0, "+4 s"),
    (-2.0, "-2 s"),
    (2.0, "+2 s"),
    (-1.0, "-1 s"),
    (1.0, "+1 s"),
    (-0.5, "-0.5 s"),
    (0.5, "+0.5 s"),
    (-0.2, "-0.2 s"),
    (0.2, "+0.2 s"),
];

/// None is named that is farther out than this part of the way to the edge, where it would be cut off or lie over others. The nearest are left out
/// that are less than the other part away.
const NAMED: [f64; 2] = [0.15, 0.9];

/// How high a wave is, in dB, and as a part of the highest: above the middle, and below.
const HIGH: [(f64, &str); 3] = [(1.0, "0 dB"), (0.501_187, "-6"), (0.251_189, "-12")];

/// A number, its place as parts of the width and the height, and which point of it goes there, as parts of its own size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mark {
    pub(crate) text: &'static str,
    pub(crate) place: (f64, f64),
    pub(crate) pivot: (f64, f64),
}

/// All numbers at a picture of this size, those first that matter most.
pub(crate) fn marks((width, height): (u32, u32), rate: Rate, scales: Scales) -> Vec<Mark> {
    let layout = Layout::new(width, height).even(scales.is_even);
    let (wide, high) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let highest = f64::from(rate.get()) / 2.0;
    let mark = |text, (x, y): (f64, f64), pivot| Mark { text, place: (x / wide, y / high), pivot };
    let mut all = Vec::new();
    // At the left end of the tones around the time.
    let tones = if scales.is_even { &EVEN_TONES[..] } else { &TONES };
    let tones = tones.iter().filter(|own| own.0 <= highest);
    all.extend(tones.map(|(tone, text)| {
        let row = layout.row(*tone, highest) + f64::from(layout.top);
        mark(*text, (0.0, row.min(high)), (0.0, part(row, high)))
    }));
    let side = f64::from(layout.side);
    let top = f64::from(layout.top);
    all.extend(LOUD.iter().map(|(loud, text)| {
        let own = 1.0 - f64::from(loud / FAINTEST);
        mark(*text, (side + own * (wide - side), top), (own, 0.0))
    }));
    let around = f64::from(layout.around);
    let half = f64::from(scales.seconds()) / 2.0;
    let is_named = |away: f64| (NAMED[0]..=NAMED[1]).contains(&(away.abs() / half));
    let away = SECONDS_AWAY.iter().filter(|own| is_named(own.0));
    all.extend(
        away.map(|(away, text)| mark(*text, ((0.5 + away / half / 2.0) * around, top), (0.5, 0.0))),
    );
    // At the left end of the wave, for each side.
    let each = f64::from(layout.wave.div_euclid(2));
    for first in [0.0, each] {
        all.extend(HIGH.iter().map(|(part, text)| {
            let row = first + (1.0 - part) / 2.0 * each;
            mark(*text, (0.0, row), (0.0, if *part < 1.0 { 0.5 } else { 0.0 }))
        }));
    }
    all
}

/// In the middle at its place, but wholly within the picture at the end.
fn part(row: f64, high: f64) -> f64 {
    if row >= high - 1.0 { 1.0 } else { 0.5 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_number_is_where_the_helper_draws_what_it_tells() {
        let rate = Rate::new(48_000).unwrap();
        let all = marks((1920, 1080), rate, Scales::default());
        let of = |text: &str| all.iter().find(|own| own.text == text).unwrap().place;
        let layout = Layout::new(1920, 1080);
        // The row whose tones have it.
        let tone = usize::try_from(1000 * 4096 / 48_000).unwrap();
        let row = (0..layout.rows()).find(|own| layout.tones(*own, 48_000, 4096).contains(&tone));
        let seen = f64::from(row.unwrap() + layout.top) / 1080.0;
        assert!((of("1 kHz").1 - seen).abs() < 0.005, "{} for {seen}", of("1 kHz").1);
        // -60 dB is half as long as 0 dB.
        let (none, half, all_of_it) = (of("-120").0, of("-60").0, 1.0);
        assert!((half - f64::midpoint(none, all_of_it)).abs() < 1e-9);
        assert!((none - f64::from(layout.side) / 1920.0).abs() < 1e-9);
        // The time is in the middle between the two.
        let middle = f64::midpoint(of("-4 s").0, of("+4 s").0);
        assert!((middle - f64::from(layout.around) / 2.0 / 1920.0).abs() < 1e-9);
    }

    #[test]
    fn numbers_go_with_the_scales() {
        let rate = Rate::new(48_000).unwrap();
        let of = |scales| {
            move |text: &str| {
                let all = marks((1920, 1080), rate, scales).into_iter();
                all.filter(|own| own.text == text).map(|own| own.place).next()
            }
        };
        let usual = Scales::default();
        let even = of(usual.other());
        // From none at the bottom to 24 kHz, below the wave.
        let (top, zero) =
            (f64::from(Layout::new(1920, 1080).top) / 1080.0, even("0 Hz").unwrap().1);
        assert!((zero - 1.0).abs() < 1e-9 && of(usual)("0 Hz").is_none());
        let high = (zero - even("10 kHz").unwrap().1) / (zero - top);
        assert!((high - 10.0 / 24.0).abs() < 1e-9, "{high}");
        // A second is so much of the width, and what is outside has no number.
        for (is_in, seconds, named, not) in
            [(true, 5.0, "+2 s", "+4 s"), (false, 30.0, "+10 s", "+2 s")]
        {
            let own = of(usual.zoomed(is_in));
            let width = f64::from(Layout::new(1920, 1080).around) / 1920.0;
            let far = own(named).unwrap().0 - width / 2.0;
            let away: f64 = named.trim_matches(['+', ' ', 's']).parse().unwrap();
            assert!((far - away / seconds * width).abs() < 1e-9, "{named}: {far}");
            assert_eq!(own(not), None);
        }
    }

    #[test]
    fn what_cannot_be_heard_is_not_named_and_nothing_is_outside() {
        for (rate, has) in [(48_000, true), (22_050, false)] {
            for size in [(1920, 1080), (320, 240), (1, 1)] {
                let all = marks(size, Rate::new(rate).unwrap(), Scales::default());
                assert_eq!(all.iter().any(|own| own.text == "20 kHz"), has);
                let is_in = |own: f64| (0.0..=1.0).contains(&own);
                assert!(all.iter().all(|own| is_in(own.place.0) && is_in(own.place.1)), "{all:?}");
            }
        }
    }
}
