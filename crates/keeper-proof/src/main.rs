//! A stand-in for the helper, for the tests of capstan-keeper: the name of the film says how it
//! misbehaves. A file `NAME.count` beside it counts how many were started for it.

use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::fd::AsFd as _;
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, process, thread};

use capstan_confine::{Limits, Reach, lock_in, open_film};
use capstan_talk::{
    ABOUT, Answer, Ask, BLOCK_BYTES, Buffer, CHIP, CHIP_LATER, Cue, Cued, Drawing, Glimpse, LENGTH,
    LIST, LONGEST_ABOUT, LONGEST_CUES, Listen, Look, Part, Place, Rate, Reason, SOUND, Size, TEXT,
    Told, Track, Wish, take_over, write_cues, write_drawing,
};
use capstan_time::Offset;

type Done = Result<(), Box<dyn Error>>;

/// Enough for this program, and for the small pictures of the tests.
const LIMITS: Limits = Limits { memory: 1 << 30, buffer: 1 << 20 };

/// Longer than any test waits.
const FOR_EVER: Duration = Duration::from_secs(60);

fn main() -> Done {
    // As the program with the driver: it leaves a sign that it was started.
    let own = PathBuf::from(env::args_os().next().ok_or("no program")?);
    if env::args_os().len() == 1 && own.ends_with("driver") {
        fs::write(own.with_extension("ran"), "")?;
        return Ok(());
    }
    let path = PathBuf::from(env::args_os().nth(1).ok_or("no film")?);
    let case = path.file_name().and_then(|name| name.to_str()).ok_or("no name")?.to_owned();
    let mut count =
        OpenOptions::new().create(true).append(true).open(path.with_extension("count"))?;
    count.write_all(b"x")?;
    let first = count.metadata()?.len() == 1;
    // `NAME_once` misbehaves in the first helper alone.
    let case = match case.strip_suffix("_once") {
        Some(own) if first => own.to_owned(),
        Some(_) => "good".to_owned(),
        None => case,
    };
    match case.as_str() {
        "ends_first" => return Ok(()),
        "hangs_first" => thread::sleep(FOR_EVER),
        _ => {}
    }
    let mut talk = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    if env::args_os().nth(2).is_some_and(|own| own == SOUND) {
        return sound(&case, &path, &mut talk, first);
    }
    if env::args_os().nth(2).is_some_and(|own| own == ABOUT) {
        return about(&case, &path, &mut talk, |bytes| Told::About { bytes });
    }
    if env::args_os().nth(2).is_some_and(|own| own == LIST) {
        return about(&case, &path, &mut talk, |bytes| Told::List { bytes });
    }
    if env::args_os().nth(2).is_some_and(|own| own == TEXT) {
        return texts(&case, &path, &mut talk);
    }
    let is_lent = env::args_os().nth(2).is_some_and(|own| own == CHIP || own == CHIP_LATER);
    let (buffers, _lent) = if is_lent {
        let [one, two, three, four, five, lent @ ..] = take_over::<8>(&talk)?.map(File::from);
        ([one, two, three, four, five], Some(lent))
    } else {
        (take_over(&talk)?.map(File::from), None)
    };
    // `NAME_lent` misbehaves in helpers alone that have the graphics processor.
    let case = match case.strip_suffix("_lent") {
        Some(own) if is_lent => own.to_owned(),
        Some(_) => "good".to_owned(),
        None => case,
    };
    let film = open_film(&path)?;
    if case != "not_locked_in" {
        let each = buffers.each_ref().map(|buffer| buffer.as_fd());
        let reach = Reach {
            talk: talk.as_fd(),
            film: film.as_fd(),
            buffers: &each,
            chip: None,
            device: None,
        };
        lock_in(&reach, LIMITS)?;
    }
    let width = if case == "another_film_later" && !first { 99 } else { 100 };
    let size = Size::new(width, 50).ok_or("no size")?;
    let drawn_of = Rate::new(48_000).filter(|_| case == "drawn");
    let its = Answer::Film { size, length: Offset::from_nanos(1_000), drawn_of };
    match case.as_str() {
        "no_film" => {
            say(&mut talk, Answer::Failed { number: 0, reason: Reason::NoFilm })?;
            thread::sleep(FOR_EVER);
        }
        "nonsense_first" => talk.write_all(&[0xff; LENGTH])?,
        "picture_first" => say(&mut talk, shown(1, 0, size)?)?,
        _ => say(&mut talk, its)?,
    }
    if case == "film_twice" {
        say(&mut talk, its)?;
    }
    if case == "never_reads" {
        thread::sleep(FOR_EVER);
    }
    loop {
        let mut message = [0; LENGTH];
        talk.read_exact(&mut message)?;
        match Ask::read(&message)? {
            Ask::Wish(wish) => answer(&case, &mut talk, &buffers, &wish)?,
            Ask::Glimpse(own) => glimpse(&case, &mut talk, &buffers, own)?,
        }
    }
}

/// The stand-in for the helper for sound.
fn sound(case: &str, path: &Path, talk: &mut UnixStream, first: bool) -> Done {
    let [shared] = take_over(talk)?.map(File::from);
    let film = open_film(path)?;
    if case != "not_locked_in" {
        lock_in(
            &Reach {
                talk: talk.as_fd(),
                film: film.as_fd(),
                buffers: &[shared.as_fd()],
                chip: None,
                device: None,
            },
            LIMITS,
        )?;
    }
    let rate = if case == "another_film_later" && !first { 44_100 } else { 48_000 };
    let rate = Rate::new(rate).ok_or("no rate")?;
    // Which one it was told to be.
    let number = env::args_os().nth(3).map_or(Ok(0), |own| own.to_string_lossy().parse())?;
    let its = Told::Sound(Track {
        rate,
        number,
        count: number.saturating_add(1),
        language: None,
        is_alone: false,
    });
    let first = match case {
        "no_film" => Told::Nothing(Reason::NoFilm),
        "block_first" => Told::Block { number: 1, is_partial: false },
        _ => its,
    };
    talk.write_all(&first.write())?;
    loop {
        let mut message = [0; LENGTH];
        talk.read_exact(&mut message)?;
        let Listen { number, from } = Listen::read(&message)?;
        match case {
            "aborts" | "another_film_later" => process::abort(),
            "hangs" => thread::sleep(FOR_EVER),
            "nonsense" => talk.write_all(&[0xff; LENGTH])?,
            // The place that was asked for, as the first sample; and what is no sound.
            _ => {
                let from = f32::from(u16::try_from(from)?) / 65_536.0;
                let all = [from, 7.0, -7.0, f32::NAN, f32::INFINITY, -0.5];
                let mut block: Vec<_> = all.iter().flat_map(|own| own.to_le_bytes()).collect();
                block.resize(if case == "short" { 8 } else { BLOCK_BYTES }, 0);
                shared.write_all_at(&block, 0)?;
                // Else all is as it should be, so that nothing but the number tells.
                let more = u64::from(case == "another_number");
                let number = number.saturating_add(more);
                let is_partial = case == "partial";
                talk.write_all(&Told::Block { number, is_partial }.write())?;
            }
        }
    }
}

/// The stand-in for the helper for subtitles.
fn texts(case: &str, path: &Path, talk: &mut UnixStream) -> Done {
    let [shared] = take_over(talk)?.map(File::from);
    let film = open_film(path)?;
    let own = [shared.as_fd()];
    let reach =
        Reach { talk: talk.as_fd(), film: film.as_fd(), buffers: &own, chip: None, device: None };
    lock_in(&reach, LIMITS)?;
    talk.write_all(&Cued::Texts { number: 1, count: 3, language: None }.write())?;
    loop {
        let mut message = [0; LENGTH];
        talk.read_exact(&mut message)?;
        let Look { number, at } = Look::read(&message)?;
        let until = Offset::from_nanos(at.nanos().saturating_add(100));
        let cue = Cue {
            from: at,
            until,
            place: Place::Top,
            is_italic: true,
            colour: None,
            text: "Who?".to_owned(),
        };
        let (mut bytes, _) = write_cues(&[cue], until);
        let (mut told, mut until, mut number) = (u32::try_from(bytes.len())?, until, number);
        match case {
            "aborts" => process::abort(),
            // The last of its letters.
            "no_letters" => *bytes.last_mut().ok_or("no letters")? = 0xff,
            "half_a_text" => told = told.saturating_sub(1),
            "longer_than_it_is" => told = u32::try_from(LONGEST_CUES)?,
            // It would be asked for the same for ever.
            "never_later" => until = at,
            "another_number" => number = number.saturating_add(1),
            _ => {}
        }
        if case.starts_with("drawn") {
            let dots = vec![0, 1];
            let colours = vec![[1, 2, 3, 4], [5, 6, 7, 8]];
            let part = Part { at: (3, 4), size: (2, 1), is_forced: false, colours, dots };
            let own = Drawing { frame: (5, 5), parts: vec![part] };
            bytes = write_drawing(&own).ok_or("no drawing")?;
            told = u32::try_from(bytes.len())?;
            match case {
                "drawn_in_no_colour" => *bytes.last_mut().ok_or("no dots")? = 2,
                "drawn_by_half" => told = told.saturating_sub(1),
                "drawn_nothing" => told = 0,
                "drawn_never_later" => until = at,
                "drawn_for_another" => number = number.saturating_add(1),
                _ => {}
            }
            shared.write_all_at(&bytes, 0)?;
            talk.write_all(&Cued::Drawn { number, bytes: told, until }.write())?;
            continue;
        }
        shared.write_all_at(&bytes, 0)?;
        talk.write_all(&Cued::Cues { number, bytes: told, until }.write())?;
    }
}

/// What is said of a film, by a helper that nobody can trust.
fn about(case: &str, path: &Path, talk: &mut UnixStream, told: fn(u32) -> Told) -> Done {
    let [shared] = take_over(talk)?.map(File::from);
    let film = open_film(path)?;
    if case != "not_locked_in" {
        let own = [shared.as_fd()];
        let reach = Reach {
            talk: talk.as_fd(),
            film: film.as_fd(),
            buffers: &own,
            chip: None,
            device: None,
        };
        lock_in(&reach, LIMITS)?;
    }
    let text: &[u8] = if case == "no_text" { &[b'a', 0xff, b'b'] } else { b"Head\nName\tValue\n" };
    shared.write_all_at(text, 0)?;
    let bytes = u32::try_from(text.len())?;
    let message = match case {
        "aborts" => process::abort(),
        "ends" => return Ok(()),
        "hangs" => {
            thread::sleep(FOR_EVER);
            return Ok(());
        }
        "no_film" => Told::Nothing(Reason::NoFilm).write(),
        "nonsense" => [0xff; LENGTH],
        "a_block" => Told::Block { number: 1, is_partial: false }.write(),
        // More than was ever written there.
        "longer_than_it_is" => told(u32::try_from(LONGEST_ABOUT)?).write(),
        "the_other" if told(0) == (Told::List { bytes: 0 }) => Told::About { bytes }.write(),
        "the_other" => Told::List { bytes }.write(),
        _ => told(bytes).write(),
    };
    talk.write_all(&message)?;
    thread::sleep(FOR_EVER);
    Ok(())
}

fn say(talk: &mut UnixStream, answer: Answer) -> io::Result<()> {
    talk.write_all(&answer.write())
}

fn shown(number: u64, buffer: u8, size: Size) -> Result<Answer, Box<dyn Error>> {
    let buffer = Buffer::new(buffer).ok_or("no buffer")?;
    let (from, until) = (Offset::from_nanos(10), Offset::from_nanos(20));
    Ok(Answer::Shown { number, buffer, size, from, until })
}

fn glimpse(case: &str, talk: &mut UnixStream, buffers: &[File; 5], own: Glimpse) -> Done {
    let [.., buffer] = buffers;
    let number = own.number();
    match case {
        "glimpse_aborts" => process::abort(),
        "glimpse_hangs" => thread::sleep(FOR_EVER),
        // Nothing was ever put into the buffer.
        "glimpse_is_empty" => {}
        "glimpse_never_asked" => {
            return Ok(say(
                talk,
                Answer::Glimpse { number: number.saturating_add(1), is_there: true },
            )?);
        }
        _ => {
            let colour = u8::try_from(number)?;
            buffer.write_all_at(&[colour; 4 * 8 * 4], 0)?;
        }
    }
    Ok(say(talk, Answer::Glimpse { number, is_there: true })?)
}

fn answer(case: &str, talk: &mut UnixStream, buffers: &[File; 5], wish: &Wish) -> Done {
    let own = shown(wish.number, wish.buffer.number(), wish.size)?;
    let small = Size::new(1, 1).ok_or("no size")?;
    match case {
        "aborts" | "another_film_later" => process::abort(),
        "opens_a_file" => drop(fs::read("/etc/passwd")),
        "ends" => process::exit(0),
        "hangs" => thread::sleep(FOR_EVER),
        "half_an_answer" => {
            let half = own.write();
            talk.write_all(half.split_at(LENGTH / 2).0)?;
            thread::sleep(FOR_EVER);
        }
        "nonsense" => talk.write_all(&[0xff; LENGTH])?,
        "a_wish_never_made" => {
            say(talk, shown(wish.number.saturating_add(1), wish.buffer.number(), wish.size)?)?;
        }
        "another_buffer" => {
            say(talk, shown(wish.number, wish.buffer.number() ^ 1, wish.size)?)?;
        }
        "another_size" => say(talk, shown(wish.number, wish.buffer.number(), small)?)?,
        "same" => say(talk, Answer::Same { number: wish.number })?,
        "too_slow" => {
            if wish.number == 2 {
                say(talk, Answer::Slow)?;
            }
            say(talk, own)?;
        }
        // As often as it likes.
        "drawn" | "more_of_a_film" => {
            say(talk, own)?;
            for _ in 0..100 {
                say(talk, Answer::More)?;
            }
        }
        "alone" => {
            say(talk, Answer::Alone)?;
            say(talk, own)?;
        }
        "damaged" => {
            say(talk, Answer::Failed { number: wish.number, reason: Reason::Damaged })?;
        }
        "slow" => {
            for left in 0..10 {
                say(talk, Answer::Busy { number: wish.number, left })?;
                thread::sleep(Duration::from_millis(60));
            }
            say(talk, own)?;
        }
        _ => {
            let buffer = buffers.get(usize::from(wish.buffer.number())).ok_or("no buffer")?;
            buffer.write_all_at(&wish.number.to_le_bytes(), 0)?;
            say(talk, own)?;
        }
    }
    Ok(())
}
