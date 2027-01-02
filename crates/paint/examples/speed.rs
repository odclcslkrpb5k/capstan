//! Times painting: `speed ROUNDS`. A 1080p picture with halved colours, at its own size and at others, and one of 2160p in smaller windows,
//! on one thread and on four, from samples of 16 bits and of 8. Milliseconds: least, median and 95th percentile. Other
//! programs disturb the first of these least.

#![expect(clippy::print_stdout, reason = "an example that prints")]

use std::error::Error;
use std::num::NonZeroUsize;
use std::time::Instant;

use capstan_paint::{Colour, Fields, PIXEL, Picture, Place, Plane, Samples, paint};

/// Samples that differ from each to the next.
fn samples(count: usize) -> Vec<u8> {
    (0..count).map(|own| u8::try_from(own.wrapping_mul(7919) % 220).unwrap_or(0)).collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let rounds: usize = std::env::args().nth(1).ok_or("speed ROUNDS")?.parse()?;
    let large = [3840 * 2160, 1920 * 1080, 1920 * 1080].map(samples);
    println!("2160p from 8 bits");
    let narrow = large.each_ref().map(|own| Samples::Narrow(own));
    time(narrow, (Fields::One, 1), (3840, 2160), rounds)?;
    let (light, blue, red) = (samples(1920 * 1080), samples(960 * 540), samples(960 * 540));
    println!("2160p from 16 bits, in PQ");
    let wide = large.each_ref().map(|own| own.iter().copied().map(u16::from).collect::<Vec<_>>());
    let wide = wide.each_ref().map(|own| Samples::Wide(own));
    time(wide, (Fields::One, 16), (3840, 2160), rounds)?;
    println!("from 8 bits");
    let narrow = [&light, &blue, &red].map(|own| Samples::Narrow(own));
    time(narrow, (Fields::One, 1), (1920, 1080), rounds)?;
    println!("from 8 bits, in two fields");
    time(narrow, (Fields::UpperFirst, 1), (1920, 1080), rounds)?;
    let wide = [light, blue, red].map(|own| own.into_iter().map(u16::from).collect::<Vec<_>>());
    let wide = wide.each_ref().map(|own| Samples::Wide(own));
    for (name, transfer) in [("from 16 bits", 1), ("the same in PQ", 16), ("the same in HLG", 18)] {
        println!("{name}");
        time(wide, (Fields::One, transfer), (1920, 1080), rounds)?;
    }
    Ok(())
}

fn time(
    [light, blue, red]: [Samples<'_>; 3],
    (fields, transfer): (Fields, u8),
    (across, down): (usize, usize),
    rounds: usize,
) -> Result<(), Box<dyn Error>> {
    let small = |samples| Plane { width: across / 2, height: down / 2, samples };
    let picture = Picture {
        light: Plane { width: across, height: down, samples: light },
        colours: Some([small(blue), small(red)]),
        halved: (true, true),
        depth: 8,
        colour: Colour { transfer, matrix: 1, brightest: 0 },
        full: false,
        place: Place::Left,
        fields,
    };
    for (width, height) in [(1920_usize, 1080_usize), (1280, 720), (2560, 1440)] {
        for threads in [1, 4] {
            let count = NonZeroUsize::new(threads).ok_or("no threads")?;
            let mut out = vec![0; width.saturating_mul(height).saturating_mul(PIXEL)];
            let mut times = Vec::new();
            for _ in 0..rounds {
                let began = Instant::now();
                paint(&picture, (width, height), &mut out, count)?;
                times.push(began.elapsed().as_secs_f64() * 1e3);
            }
            times.sort_unstable_by(f64::total_cmp);
            let at = |percent: usize| {
                let place = times.len().saturating_sub(1).saturating_mul(percent) / 100;
                times.get(place).copied().unwrap_or(0.0)
            };
            println!(
                "{width}x{height}, {threads} threads: {:.2} least, {:.2} median, {:.2} p95",
                at(0),
                at(50),
                at(95)
            );
        }
    }
    Ok(())
}
