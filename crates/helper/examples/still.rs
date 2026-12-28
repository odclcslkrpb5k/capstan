//! Writes a picture of a film as the player would get it: `still HELPER FILM MILLISECONDS WIDTH HEIGHT OUT [WAIT [KEYS]]`, as a PPM. With so many ms to
//! wait, it is asked for once more after these: what the helper does meanwhile is seen in it.

use std::error::Error;
use std::fs::File;
use std::io::Write as _;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;
use std::sync::mpsc::channel;
use std::time::Duration;
use std::{env, thread};

use capstan_keeper::{Event, Keeper, Setup};
use capstan_talk::{Buffer, Quarters, Scales, Size, Which, Wish};
use capstan_time::Offset;
use rustix::fs::MemfdFlags;

fn main() -> Result<(), Box<dyn Error>> {
    let told: Vec<String> = env::args().skip(1).collect();
    let [program, film, at, width, height, out, rest @ ..] = told.as_slice() else {
        return Err("still HELPER FILM MILLISECONDS WIDTH HEIGHT OUT [WAIT [KEYS]]".into());
    };
    let size = Size::new(width.parse()?, height.parse()?).ok_or("no such size")?;
    let mut buffers = Vec::new();
    for _ in 0..4 {
        buffers.push(rustix::fs::memfd_create("still", MemfdFlags::CLOEXEC)?);
    }
    let buffers: [OwnedFd; 4] = buffers.try_into().map_err(|_all| "not four")?;
    let seen = File::from(buffers[0].try_clone()?);
    let (say, heard) = channel();
    let patience = Duration::from_secs(20);
    let setup = Setup { program: program.into(), film: film.into(), chip: None, buffers, patience };
    let keeper = Keeper::start(setup, move |event| say.send(event).unwrap_or(()))?;
    let wait = rest.first().map(|own| own.parse()).transpose()?;
    // As the keys of the player: `l`, `+` and `-`, as many as are wanted.
    let keys = rest.get(1).map_or("", String::as_str);
    let scales = keys.chars().fold(Scales::default(), |own, key| match key {
        'l' => own.other(),
        '+' => own.zoomed(true),
        '-' => own.zoomed(false),
        _ => own,
    });
    for number in 1..=if wait.is_some() { 2 } else { 1 } {
        if number == 2 {
            thread::sleep(Duration::from_millis(wait.unwrap_or(0)));
        }
        let at = Offset::from_nanos(at.parse::<u64>()?.saturating_mul(1_000_000));
        let buffer = Buffer::new(0).ok_or("no buffer")?;
        let (which, turn) = (Which::Exact, Quarters::default());
        keeper.want(Wish { number, at, which, buffer, size, turn, scales, shown: None });
        loop {
            match heard.recv_timeout(patience)? {
                Event::Shown { .. } => break,
                Event::None { why, .. } => return Err(format!("{why:?}").into()),
                Event::Over(_) => return Err("the helper is gone".into()),
                Event::Film { .. }
                | Event::Alone
                | Event::More
                | Event::Same { .. }
                | Event::Glimpse { .. } => {}
            }
        }
    }
    let pixels = u64::from(size.width()).saturating_mul(size.height().into());
    let mut bytes = vec![0; usize::try_from(pixels.saturating_mul(4))?];
    seen.read_exact_at(&mut bytes, 0)?;
    let colours = bytes.as_chunks::<4>().0.iter().flat_map(|own| [own[2], own[1], own[0]]);
    let mut out = File::create(out)?;
    write!(out, "P6\n{width} {height}\n255\n")?;
    out.write_all(&colours.collect::<Vec<u8>>())?;
    Ok(())
}
