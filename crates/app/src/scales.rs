//! The numbers at a picture of sound: which are written, and where. The helper draws it, and `capstan-graph` tells both where everything is.

use capstan_graph::{FAINTEST, Layout, SECONDS};
use capstan_talk::Rate;

/// Tones that are named, in Hz: the ends first, then from the middle, as those that would lie over another are left out.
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

/// How loud, in dB: at the tones of the time.
const LOUD: [(f32, &str); 5] =
    [(0.0, "0 dB"), (-120.0, "-120"), (-60.0, "-60"), (-30.0, "-30"), (-90.0, "-90")];

/// Seconds from the time.
const SECONDS_AWAY: [(i32, &str); 4] = [(-4, "-4 s"), (4, "+4 s"), (-2, "-2 s"), (2, "+2 s")];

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
pub(crate) fn marks((width, height): (u32, u32), rate: Rate) -> Vec<Mark> {
    let layout = Layout::new(width, height);
    let (wide, high) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let highest = f64::from(rate.get()) / 2.0;
    let mark = |text, (x, y): (f64, f64), pivot| Mark { text, place: (x / wide, y / high), pivot };
    let mut all = Vec::new();
    // At the left end of the tones around the time.
    let tones = TONES.iter().filter(|own| own.0 <= highest);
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
    all.extend(SECONDS_AWAY.iter().map(|(away, text)| {
        let own = 0.5 + f64::from(*away) / f64::from(SECONDS);
        mark(*text, (own * around, top), (0.5, 0.0))
    }));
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
        let all = marks((1920, 1080), rate);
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
    fn what_cannot_be_heard_is_not_named_and_nothing_is_outside() {
        for (rate, has) in [(48_000, true), (22_050, false)] {
            for size in [(1920, 1080), (320, 240), (1, 1)] {
                let all = marks(size, Rate::new(rate).unwrap());
                assert_eq!(all.iter().any(|own| own.text == "20 kHz"), has);
                let is_in = |own: f64| (0.0..=1.0).contains(&own);
                assert!(all.iter().all(|own| is_in(own.place.0) && is_in(own.place.1)), "{all:?}");
            }
        }
    }
}
