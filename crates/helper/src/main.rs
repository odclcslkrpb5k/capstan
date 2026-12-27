//! Capstan's helper: the only process that reads a film. `capstan-helper FILM`, started by the
//! player, with a socket to it as standard input. It locks itself in before it reads a byte, and then
//! answers wishes for pictures until the player goes away: `docs/plan.md`, section 3.

#[cfg(test)]
mod drag;
mod film;
mod wishes;

use std::error::Error;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Write as _};
use std::num::NonZeroUsize;
use std::os::fd::AsFd as _;
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::process::ExitCode;
use std::{env, panic, thread};

use capstan_confine::{Limits, Reach, lock_in, open_film};
use capstan_paint::{PIXEL, Place, Plane, Turn, paint};
use capstan_talk::{Answer, Ask, Glimpse, LONGEST_SIDE, Reason, Size, Wish, take_over};
use capstan_time::Offset;
use paranoid_av1::Picture;

use film::{Film, Found, Look};
use wishes::Wishes;

/// Address space: for the frames of [`film::Room`], what is made of them, and each thread's stack.
const MEMORY: u64 = 4 << 30;

/// How often in a row the helper works ahead for one wish, some frames each time. All there is to do takes
/// less. Should frames ever drive each other out, this ends it, and not the battery.
const MOST_TURNS: u32 = 128;

/// More threads than this gain nothing: `docs/trials.md`.
const MOST_THREADS: usize = 4;

fn main() -> ExitCode {
    let Some(path) = env::args_os().nth(1) else { return ExitCode::FAILURE };
    match run(&path) {
        Ok(()) => ExitCode::SUCCESS,
        // Nobody can be told: the player sees that it ended.
        Err(_) => ExitCode::FAILURE,
    }
}

/// Ends well when the player closes the socket.
fn run(path: &OsStr) -> Result<(), Box<dyn Error>> {
    // It looks into files, so it is asked before the lock.
    let threads = thread::available_parallelism().map_or(1, NonZeroUsize::get).min(MOST_THREADS);
    let threads = NonZeroUsize::new(threads).unwrap_or(NonZeroUsize::MIN);
    let talk = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let buffers = take_over(&talk)?.map(File::from);
    let opened = open_film(Path::new(path)).and_then(|file| {
        let length = file.metadata()?.len();
        Ok((file, length))
    });
    // A file that cannot be opened is said from behind the lock too, or the player would not listen.
    let (file, length) = match opened {
        Ok((file, length)) => (Some(file), length),
        Err(_) => (None, 0),
    };
    let each = buffers.each_ref().map(|buffer| buffer.as_fd());
    let side = u64::from(LONGEST_SIDE);
    let buffer = side.saturating_mul(side).saturating_mul(u64::try_from(PIXEL)?);
    // With no film there is nothing to read, and the socket's number in its place allows nothing new.
    let reach = Reach {
        talk: talk.as_fd(),
        film: file.as_ref().map_or(talk.as_fd(), |file| file.as_fd()),
        buffers: &each,
    };
    lock_in(&reach, Limits { memory: MEMORY, buffer })?;

    let mut out = &talk;
    let none = |reason| Answer::Failed { number: 0, reason }.write();
    let Some(file) = file else { return Ok(out.write_all(&none(Reason::Unreadable))?) };
    let mut playing = match Film::read(&file, length, threads) {
        Ok(own) => own,
        Err(reason) => return Ok(out.write_all(&none(reason))?),
    };
    out.write_all(&Answer::Film { size: playing.size(), length: playing.length() }.write())?;

    let wishes = Wishes::default();
    thread::scope(|scope| {
        // It ends with the socket, and the scope waits for it.
        thread::Builder::new().spawn_scoped(scope, || wishes.listen(&talk))?;
        let mut canvas = [Vec::new(), Vec::new()];
        while let Some(ask) = wishes.next() {
            let wish = match ask {
                Ask::Wish(wish) => wish,
                Ask::Glimpse(own) => {
                    let made =
                        contained(|| Ok(glimpse(&playing, &wishes, own, &buffers, &mut canvas)));
                    let is_there = match made.unwrap_or(Err(Some(Reason::Damaged))) {
                        Err(None) => {
                            wishes.put_back(own);
                            continue;
                        }
                        made => made.is_ok(),
                    };
                    out.write_all(&Answer::Glimpse { number: own.number(), is_there }.write())?;
                    continue;
                }
            };
            let busy = |left| {
                let answer = Answer::Busy { number: wish.number, left };
                // If the player is gone, listening will notice.
                drop((&talk).write_all(&answer.write()));
            };
            let made = contained(|| {
                let found = playing.picture(&wish, wishes.stop(), &busy)?;
                let look = playing.look();
                Ok(found.map(|found| {
                    let (Found::Picture { from, until, .. } | Found::Same { from, until }) = found;
                    (show(&wish, &found, look, &buffers, &mut canvas, threads), Some((from, until)))
                }))
            });
            let (answer, shown) = match made {
                Ok(Some(own)) => own,
                // Another wish is there.
                Ok(None) => continue,
                Err(reason) => (Answer::Failed { number: wish.number, reason }, None),
            };
            out.write_all(&answer.write())?;
            if let Some(shown) = shown {
                // Nobody waits for this, so nobody is told if it goes wrong. It will show when it is wanted.
                contained(|| {
                    work_ahead(&mut playing, &wishes, shown);
                    Ok(())
                })
                .unwrap_or(());
            }
        }
        Ok(())
    })
}

/// Makes a small picture and puts it into the last buffer. An error with no reason is that a wish came.
fn glimpse(
    playing: &Film<'_>,
    wishes: &Wishes,
    own: Glimpse,
    buffers: &[File; 5],
    canvas: &mut [Vec<u8>; 2],
) -> Result<(), Option<Reason>> {
    let picture = playing.glimpse(own.at(), wishes.stop())?;
    let [.., buffer] = buffers;
    // It is so small that threads would only cost time.
    Ok(put(own.size(), &picture, playing.look(), buffer, canvas, NonZeroUsize::MIN)?)
}

/// Until the next wish: decodes what is likely wanted then.
fn work_ahead(playing: &mut Film<'_>, wishes: &Wishes, shown: (Offset, Offset)) {
    let mut last = None;
    let mut turns = 0..MOST_TURNS;
    while let Some(aim) = wishes.meanwhile(playing.still(shown, wishes.stop())) {
        if last.replace(aim) != Some(aim) {
            turns = 0..MOST_TURNS;
        }
        let between = |is_enough| wishes.between(is_enough);
        if turns.next().is_none() || !playing.ahead(aim, wishes.stop(), &between) {
            return;
        }
    }
}

/// A panic over one picture costs that picture, and no more. Without this the helper would wait for the
/// thread that listens, and only the player's patience would end it. The film gives up what it was at.
fn contained<T>(work: impl FnOnce() -> Result<T, Reason>) -> Result<T, Reason> {
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(Reason::Damaged))
}

/// Paints a picture into the buffer of a wish.
fn show(
    wish: &Wish,
    found: &Found,
    look: Look,
    buffers: &[File; 5],
    canvas: &mut [Vec<u8>; 2],
    threads: NonZeroUsize,
) -> Answer {
    let (number, buffer, size) = (wish.number, wish.buffer, wish.size);
    let Found::Picture { picture, from, until } = found else {
        return Answer::Same { number };
    };
    let Some(to) = buffers.get(usize::from(buffer.number())) else {
        return Answer::Failed { number, reason: Reason::Damaged };
    };
    match put(size, picture, look, to, canvas, threads) {
        Ok(()) => Answer::Shown { number, buffer, size, from: *from, until: *until },
        Err(reason) => Answer::Failed { number, reason },
    }
}

/// Makes a canvas of so many bytes.
fn room(canvas: &mut Vec<u8>, length: usize) -> Result<(), Reason> {
    canvas.clear();
    canvas.try_reserve_exact(length).map_err(|_error| Reason::TooMuch)?;
    canvas.resize(length, 0);
    Ok(())
}

/// Paints a picture in some size into a buffer.
fn put(
    size: Size,
    picture: &Picture,
    look: Look,
    buffer: &File,
    canvas: &mut [Vec<u8>; 2],
    threads: NonZeroUsize,
) -> Result<(), Reason> {
    let pixels = |own: u32| usize::try_from(own).unwrap_or(0);
    let size = (pixels(size.width()), pixels(size.height()));
    let length = size.0.saturating_mul(size.1).saturating_mul(PIXEL);
    let [canvas, turned] = canvas;
    room(canvas, length)?;
    // It is painted as it lies in the film, and turned after.
    let lying = if look.turn.is_sideways() { (size.1, size.0) } else { size };
    let plane = |own: &'_ paranoid_av1::Layer| (own.width, own.height);
    let layer = |own| {
        let (width, height) = plane(own);
        Plane { width, height, samples: own.samples.as_slice() }
    };
    let format = picture.format;
    let (light, colours) = match picture.planes.as_slice() {
        [light] => (light, None),
        [light, blue, red] => (light, Some([layer(blue), layer(red)])),
        _ => return Err(Reason::Damaged),
    };
    let own = capstan_paint::Picture {
        light: layer(light),
        colours,
        halved: format.halved,
        depth: format.depth,
        matrix: look.matrix(format.matrix),
        full: format.full,
        place: if format.place == 2 { Place::Corner } else { Place::Left },
    };
    paint(&own, lying, canvas, threads).map_err(|error| match error {
        capstan_paint::Error::Memory => Reason::TooMuch,
        capstan_paint::Error::Picture | capstan_paint::Error::Room => Reason::Damaged,
    })?;
    let done = if look.turn == Turn::default() {
        canvas
    } else {
        room(turned, length)?;
        look.turn.turn(canvas, lying, turned);
        turned
    };
    buffer.write_all_at(done, 0).map_err(|_error| Reason::TooMuch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_over_a_picture_is_an_answer() {
        assert_eq!(contained::<()>(|| panic!("over a picture")), Err(Reason::Damaged));
        assert_eq!(contained(|| Ok(3)), Ok(3));
    }
}
