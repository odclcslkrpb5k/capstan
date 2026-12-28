//! Capstan's helper: the only program that reads a film. `capstan-helper FILM` makes pictures of it, and
//! `capstan-helper FILM sound [NUMBER]` sound: two processes, so that neither waits for the other or ends with it.
//! `capstan-helper FILM about` says what is known of it, in words, and does nothing else.
//! `capstan-helper FILM text [NUMBER]` reads its subtitles, or those of a file that has nothing else.
//! The player starts each, with a socket to it as standard input. Each locks itself in before it reads
//! a byte, and then answers until the player goes away: `docs/plan.md`, section 3.

mod about;
mod alone;
#[cfg(feature = "chip")]
mod chip;
mod codec;
#[cfg(test)]
mod drag;
mod film;
mod forward;
mod index;
mod order;
mod slow;
mod sound;
mod texts;
mod voice;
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
use std::time::{Duration, Instant};
use std::{env, panic, thread};

use capstan_confine::{Chip, Limits, Reach, lock_in, open_film};
use capstan_paint::{PIXEL, Turn, paint};
use capstan_talk::{
    ABOUT, Answer, BLOCK_BYTES, CHIP, CHIP_LATER, Cued, LONGEST_ABOUT, LONGEST_CUES, LONGEST_SIDE,
    Reason, SOUND, Size, TEXT, Told, Which, Wish, take_over,
};
use capstan_time::Offset;

use codec::Picture;
use film::{Film, Found, Look};
use slow::Slow;
use wishes::Wishes;

/// Address space: for the frames of [`film::Room`], what is made of them, and each thread's stack.
const MEMORY: u64 = 4 << 30;

/// Address space of the helpers for sound and for words: for the index, which is 64 MiB at the most and for a moment twice that,
/// and little else.
const MEMORY_OF_SOUND: u64 = 512 << 20;

/// How often in a row the helper works ahead for one wish, some frames each time. All there is to do takes
/// less. Should frames ever drive each other out, this ends it, and not the battery.
const MOST_TURNS: u32 = 128;

/// More threads than this gain nothing: `docs/trials.md`.
const MOST_THREADS: usize = 4;

fn main() -> ExitCode {
    let mut told = env::args_os().skip(1);
    let done = match (told.next(), told.next(), told.next()) {
        (Some(path), None, _) => run(&path, None),
        (Some(path), Some(what), None) if what == CHIP => run(&path, Some(When::AtOnce)),
        (Some(path), Some(what), None) if what == CHIP_LATER => run(&path, Some(When::Slow)),
        (Some(path), Some(what), wanted) if what == SOUND => {
            // What is no number is as none: the player hears which it is.
            listen(&path, wanted.and_then(|own| own.to_str()?.parse().ok()))
        }
        (Some(path), Some(what), None) if what == ABOUT => tell(&path),
        (Some(path), Some(what), wanted) if what == TEXT => {
            spell(&path, wanted.and_then(|own| own.to_str()?.parse().ok()))
        }
        _ => return ExitCode::FAILURE,
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        // Nobody can be told: the player sees that it ended.
        Err(_) => ExitCode::FAILURE,
    }
}

/// Opens a film, and locks this process in with that and the socket, and what is shared with the player.
/// None where it cannot be opened: that is said from behind the lock too, or the player would not listen.
fn lock<const COUNT: usize>(
    path: &OsStr,
    talk: &UnixStream,
    shared: &[File; COUNT],
    chip: Option<&(UnixStream, File, File)>,
    limits: Limits,
) -> Result<Option<(File, u64)>, Box<dyn Error>> {
    let opened = open_film(Path::new(path)).and_then(|file| {
        let length = file.metadata()?.len();
        Ok((file, length))
    });
    let opened = opened.ok();
    let each = shared.each_ref().map(|own| own.as_fd());
    // With no film there is nothing to read, and the socket's number in its place allows nothing new.
    let film = opened.as_ref().map_or(talk.as_fd(), |(file, _)| file.as_fd());
    let chip = chip.map(|(talk, work, picture)| Chip {
        talk: talk.as_fd(),
        work: work.as_fd(),
        picture: picture.as_fd(),
    });
    lock_in(&Reach { talk: talk.as_fd(), film, buffers: &each, chip, device: None }, limits)?;
    Ok(opened)
}

/// The helper for sound. Ends well when the player closes the socket.
fn listen(path: &OsStr, wanted: Option<u8>) -> Result<(), Box<dyn Error>> {
    let mut talk = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let shared = take_over(&talk)?.map(File::from);
    let limits = Limits { memory: MEMORY_OF_SOUND, buffer: u64::try_from(BLOCK_BYTES)? };
    let film = lock(path, &talk, &shared, None, limits)?;
    let opened = film
        .as_ref()
        .ok_or(Reason::Unreadable)
        .and_then(|(file, length)| contained(|| sound::Sound::read(file, *length, wanted)));
    let mut sound = match opened {
        Ok(own) => own,
        Err(reason) => return Ok(talk.write_all(&Told::Nothing(reason).write())?),
    };
    talk.write_all(&Told::Sound(sound.track()).write())?;
    let [shared] = shared;
    sound.serve(&mut talk, &shared)
}

/// The helper for subtitles. Ends well when the player closes the socket.
fn spell(path: &OsStr, wanted: Option<u8>) -> Result<(), Box<dyn Error>> {
    let mut talk = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let shared = take_over(&talk)?.map(File::from);
    let limits = Limits { memory: MEMORY_OF_SOUND, buffer: u64::try_from(LONGEST_CUES)? };
    let film = lock(path, &talk, &shared, None, limits)?;
    let opened = film
        .as_ref()
        .ok_or(Reason::Unreadable)
        .and_then(|(file, length)| contained(|| texts::Texts::open(file, *length, wanted)));
    let mut texts = match opened {
        Ok(own) => own,
        Err(reason) => return Ok(talk.write_all(&Cued::Nothing(reason).write())?),
    };
    let [shared] = shared;
    shared.write_all_at(&texts.languages(), 0)?;
    talk.write_all(&texts.its().write())?;
    texts.serve(&mut talk, &shared)
}

/// The helper that says what is known of a film. Ends well when the player closes the socket: until then it stays, as the player wants to see
/// that it is locked in.
fn tell(path: &OsStr) -> Result<(), Box<dyn Error>> {
    let mut talk = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let shared = take_over(&talk)?.map(File::from);
    let limits = Limits { memory: MEMORY_OF_SOUND, buffer: u64::try_from(LONGEST_ABOUT)? };
    let film = lock(path, &talk, &shared, None, limits)?;
    let [shared] = shared;
    let own = film.as_ref().ok_or(Reason::Unreadable);
    let told = match own.and_then(|(file, length)| contained(|| about::text(file, *length))) {
        Ok(text) => {
            shared.write_all_at(text.as_bytes(), 0)?;
            Told::About { bytes: u32::try_from(text.len())? }
        }
        Err(reason) => Told::Nothing(reason),
    };
    talk.write_all(&told.write())?;
    // Nothing more is said to it, so that this is its end.
    io::copy(&mut talk, &mut io::sink())?;
    Ok(())
}

/// When the graphics processor is used, if there is a way to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum When {
    AtOnce,
    /// Once the film is too slow without.
    Slow,
}

/// The way to the graphics processor: the socket of the program with the driver, and what is shared with that.
type Way = (UnixStream, File, File);

/// Has a film decoded by the graphics processor from now on.
#[cfg(feature = "chip")]
fn lend(playing: &mut Film<'_>, (talk, work, picture): Way, is_first: bool) {
    playing.lend(chip::Lent::Offered { talk, work, picture, is_first });
}

/// Without that in this build the socket is closed here, and by this the program with the driver ends.
#[cfg(not(feature = "chip"))]
fn lend(_: &mut Film<'_>, chip: Way, _: bool) {
    drop(chip);
}

/// The helper for pictures, which may get a way to the graphics processor. Ends well when the player closes the socket.
fn run(path: &OsStr, when: Option<When>) -> Result<(), Box<dyn Error>> {
    // It looks into files, so it is asked before the lock.
    let threads = thread::available_parallelism().map_or(1, NonZeroUsize::get).min(MOST_THREADS);
    let threads = NonZeroUsize::new(threads).unwrap_or(NonZeroUsize::MIN);
    let talk = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let (buffers, chip) = if when.is_some() {
        let [one, two, three, four, five, chip, work, picture] = take_over(&talk)?;
        let chip = (UnixStream::from(chip), File::from(work), File::from(picture));
        ([one, two, three, four, five], Some(chip))
    } else {
        (take_over(&talk)?, None)
    };
    let buffers = buffers.map(File::from);
    let side = u64::from(LONGEST_SIDE);
    let buffer = side.saturating_mul(side).saturating_mul(u64::try_from(PIXEL)?);
    let opened = lock(path, &talk, &buffers, chip.as_ref(), Limits { memory: MEMORY, buffer })?;

    let mut out = &talk;
    let none = |reason| Answer::Failed { number: 0, reason }.write();
    let Some((file, length)) = opened else { return Ok(out.write_all(&none(Reason::Unreadable))?) };
    let mut playing = match Film::read(&file, length, threads) {
        Ok(own) => own,
        Err(reason) => return Ok(out.write_all(&none(reason))?),
    };
    let mut held = None;
    match (chip, when) {
        (Some(own), Some(When::Slow)) => held = playing.suits_a_chip().then_some(own),
        (Some(own), Some(When::AtOnce)) => lend(&mut playing, own, true),
        (_, None) | (None, Some(_)) => {}
    }
    out.write_all(&Answer::Film { size: playing.size(), length: playing.length() }.write())?;

    let wishes = Wishes::default();
    thread::scope(|scope| {
        // It ends with the socket, and the scope waits for it.
        thread::Builder::new().spawn_scoped(scope, || wishes.listen(&talk))?;
        // Without a thread there is no film strip, and that is all.
        drop(
            thread::Builder::new()
                .spawn_scoped(scope, || strip(&file, length, &wishes, &buffers, &talk)),
        );
        let mut easel =
            Easel { buffers: &buffers, talk: &talk, canvas: [Vec::new(), Vec::new()], threads };
        let mut is_told = when != Some(When::AtOnce);
        let mut slow = Slow::default();
        // When the last picture begins.
        let mut last = None;
        while let Some((wish, came)) = wishes.next() {
            let busy = |left| {
                let answer = Answer::Busy { number: wish.number, left };
                // If the player is gone, listening will notice.
                drop((&talk).write_all(&answer.write()));
            };
            let found = match contained(|| playing.picture(&wish, wishes.stop(), &busy)) {
                Ok(Some(own)) => own,
                // Another wish is there.
                Ok(None) => continue,
                Err(reason) => {
                    out.write_all(&Answer::Failed { number: wish.number, reason }.write())?;
                    continue;
                }
            };
            let look = playing.look().turned(wish.turn);
            let (Found::Picture { from, until, .. } | Found::Same { from, until }) = found;
            let before = last.replace(from).filter(|_| wish.which == Which::Exact);
            let plays = before.is_some_and(|own| slow::on(own, from).is_some());
            // Nobody waits for what is made ahead, so nobody is told if it goes wrong. It will show when it is wanted.
            let ahead = |playing: &mut Film<'_>| {
                contained(|| {
                    work_ahead(playing, &wishes, (from, until));
                    Ok(())
                })
                .unwrap_or(());
            };
            // Where the film plays and the graphics processor decodes it, the next one is made while this one is painted. Our decoder would only
            // take the threads from painting: that was slower (docs/trials.md). And anywhere else all is for the one that is waited for: the
            // first of a film, those of a drag, and other places.
            let is_beside = plays && !playing.is_alone();
            let waited = if is_beside {
                beside(|| easel.tell(&wish, came, &found, look), || ahead(&mut playing))?
            } else {
                easel.tell(&wish, came, &found, look)?
            };
            if !is_told && playing.is_alone() {
                out.write_all(&Answer::Alone.write())?;
                is_told = true;
            }
            // The graphics processor makes what follows the next key picture. No driver runs before this.
            if held.is_some()
                && slow.see(wish.which, from, waited)
                && let Some(own) = held.take()
            {
                out.write_all(&Answer::Slow.write())?;
                lend(&mut playing, own, false);
                is_told = false;
            }
            if !is_beside {
                ahead(&mut playing);
            }
        }
        Ok(())
    })
}

/// Does the one on a thread of its own, and the other here meanwhile. Without a thread they come one after the other.
fn beside<T: Send>(
    mut own: impl FnMut() -> io::Result<T> + Send,
    meanwhile: impl FnOnce(),
) -> io::Result<T> {
    let made = thread::scope(|scope| {
        let there = thread::Builder::new().spawn_scoped(scope, &mut own).ok()?;
        meanwhile();
        // Its panics are contained within.
        Some(there.join().unwrap_or_else(|_panic| Err(io::ErrorKind::Other.into())))
    });
    made.unwrap_or_else(own)
}

/// What is needed to paint a picture and to say that it is there.
struct Easel<'a> {
    buffers: &'a [File; 5],
    talk: &'a UnixStream,
    canvas: [Vec<u8>; 2],
    threads: NonZeroUsize,
}

impl Easel<'_> {
    /// Answers a wish with what was found for it, and says how long that was waited for.
    fn tell(
        &mut self,
        wish: &Wish,
        came: Instant,
        found: &Found,
        look: Look,
    ) -> io::Result<Duration> {
        let Self { buffers, talk, canvas, threads } = self;
        let made = contained(|| Ok(show(wish, found, look, buffers, canvas, *threads)));
        let answer = made.unwrap_or_else(|reason| Answer::Failed { number: wish.number, reason });
        (&**talk).write_all(&answer.write())?;
        Ok(came.elapsed())
    }
}

/// Makes the small pictures for the film strip, on a thread of its own and with a film of its own: what plays or is dragged is never waited
/// for, and never waits. One thread, as those of the film have more to do.
fn strip(file: &File, length: u64, wishes: &Wishes, buffers: &[File; 5], talk: &UnixStream) {
    let (mut playing, mut canvas) = (None, [Vec::new(), Vec::new()]);
    let [.., buffer] = buffers;
    while let Some(own) = wishes.next_glimpse() {
        // The error in it that has no reason is that a drag began.
        let made = contained(|| {
            if playing.is_none() {
                playing = Some(Film::read(file, length, NonZeroUsize::MIN)?);
            }
            let playing = playing.as_ref().ok_or(Reason::Damaged)?;
            let picture = match playing.glimpse(own.at(), wishes.drag()) {
                Ok(picture) => picture,
                Err(None) => return Ok(false),
                Err(Some(reason)) => return Err(reason),
            };
            let look = playing.look().turned(own.turn());
            put(own.size(), &picture, look, buffer, &mut canvas, NonZeroUsize::MIN)?;
            Ok(true)
        });
        if made == Ok(false) {
            wishes.put_back(own);
            continue;
        }
        let answer = Answer::Glimpse { number: own.number(), is_there: made.is_ok() };
        // The system takes so short a message whole, whoever else sends one. If the player is gone, the thread that listens says so.
        drop((&*talk).write_all(&answer.write()));
    }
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
    let own = picture.to_paint(|own| look.matrix(own))?;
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
