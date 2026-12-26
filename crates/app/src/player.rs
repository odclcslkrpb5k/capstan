//! The player's window. Nothing here waits: the film is the helper's, which the keeper looks after on
//! a thread of its own.

use std::cell::Cell;
use std::io::{self, Write as _};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use std::{env, thread};

use capstan_keeper::{Event, Keeper, Setup};
use capstan_talk::{Which, Wish};
use capstan_time::Offset;
use paranoid_ui::{
    App, Buffer, Buffers, FilmNews, Id, KeepAlive, Label, Options, Panel, Program, Showing, Size,
    Surface, UiError, Window, WindowId, run,
};

use crate::args::Request;
use crate::words;

/// The program that reads films, beside this one.
const HELPER: &str = "capstan-helper";

/// How long the helper may be silent while it has something to do.
const PATIENCE: Duration = Duration::from_secs(5);

/// After this the window comes without a picture.
const LATE: Duration = Duration::from_millis(250);

/// A window for a film that cannot be shown.
const NO_FILM: Size = Size::new(640, 360);

#[derive(Clone, Debug)]
enum Message {
    Helper(Event),
    Screen(FilmNews),
    Late,
}

/// The widgets of the window.
struct Shown {
    window: WindowId,
    surface: Id<Surface<Message>>,
    notice: Id<Panel>,
    text: Id<Label>,
}

struct Player {
    keeper: Keeper,
    buffers: Buffers,
    name: String,
    at: Offset,
    film: Option<Size>,
    /// How much room the window has for pictures, once there is one.
    room: Option<Size>,
    /// The number of the last wish.
    number: u64,
    /// The buffer that the helper may be writing to.
    asked: Option<Buffer>,
    /// Those that neither the helper nor the X server has.
    free: Vec<Buffer>,
    /// A picture is wanted as soon as a buffer is free.
    is_owed: bool,
    /// The first picture, which waits for the window.
    waiting: Option<Showing>,
    shown: Option<Shown>,
    /// Until there is a window.
    alive: Option<KeepAlive>,
    /// Whether anything went wrong, for the status at the end.
    failed: Rc<Cell<bool>>,
}

/// Plays a film until its window is closed. The status is a failure if anything of it could not be shown,
/// which was said by then.
///
/// # Errors
/// What to tell the user, where there was no window to say it in.
pub(crate) fn play(request: &Request) -> Result<ExitCode, String> {
    let buffers = Buffers::new().map_err(|error| format!("no memory for pictures: {error}"))?;
    let (say, heard) = channel();
    let program = helper().map_err(|error| format!("where is {HELPER}? {error}"))?;
    let files = files(&buffers).map_err(|error| format!("no more files can be open: {error}"))?;
    let setup = Setup { program, film: request.file.clone(), buffers: files, patience: PATIENCE };
    // Before anything else: the film is read while the window system is asked for.
    let keeper = Keeper::start(setup, move |event| say.send(event).unwrap_or_default())
        .map_err(|error| format!("the film cannot be read: {error}"))?;
    let failed = Rc::new(Cell::new(false));
    let player = |program: &mut Program<Message>| {
        forward(program, heard)?;
        Ok(Player {
            keeper,
            buffers,
            name: words::name(&request.file),
            at: request.at,
            film: None,
            room: None,
            number: 0,
            asked: None,
            free: Buffer::ALL.to_vec(),
            is_owed: false,
            waiting: None,
            shown: None,
            alive: Some(program.keep_alive()),
            failed: Rc::clone(&failed),
        })
    };
    run(Options::new("capstan"), player).map_err(|error| error.to_string())?;
    Ok(if failed.get() { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

fn helper() -> io::Result<PathBuf> {
    Ok(env::current_exe()?.with_file_name(HELPER))
}

/// The buffers for the helper, in the order of their numbers.
fn files(buffers: &Buffers) -> io::Result<[OwnedFd; 4]> {
    let [first, second, third, fourth] = Buffer::ALL;
    let file = |buffer| buffers.file(buffer).try_clone_to_owned();
    Ok([file(first)?, file(second)?, file(third)?, file(fourth)?])
}

/// Hands on what the keeper says, and once that it is late.
fn forward(program: &Program<Message>, heard: Receiver<Event>) -> Result<(), UiError> {
    let proxy = program.proxy();
    let listener = thread::Builder::new().spawn(move || {
        for event in heard {
            if proxy.send(Message::Helper(event)).is_err() {
                return;
            }
        }
    });
    let proxy = program.proxy();
    let clock = thread::Builder::new().spawn(move || {
        thread::sleep(LATE);
        proxy.send(Message::Late).unwrap_or_default();
    });
    // Without them nothing would ever come.
    if listener.is_ok() && clock.is_ok() { Ok(()) } else { Err(UiError::Gone) }
}

/// As large as there is room for, in the shape of the film.
fn fitted(film: Size, room: Size) -> Size {
    let scaled = |own: i32, over: i32, under: i32| {
        let all = i64::from(own).saturating_mul(i64::from(over));
        let rounded = all.saturating_add(i64::from(under / 2)).checked_div(i64::from(under));
        i32::try_from(rounded.unwrap_or(1)).unwrap_or(i32::MAX).max(1)
    };
    let room = Size::new(room.w().max(1), room.h().max(1));
    let high = scaled(film.h(), room.w(), film.w());
    if high <= room.h() {
        Size::new(room.w(), high)
    } else {
        Size::new(scaled(film.w(), room.h(), film.h()).min(room.w()), room.h())
    }
}

/// The size that the helper says, for the toolkit.
fn ours(size: capstan_talk::Size) -> Size {
    let pixels = |own: u32| i32::try_from(own).unwrap_or(1);
    Size::new(pixels(size.width()), pixels(size.height()))
}

/// The same size for the helper.
fn theirs(size: Size) -> Option<capstan_talk::Size> {
    capstan_talk::Size::new(u32::try_from(size.w()).ok()?, u32::try_from(size.h()).ok()?)
}

impl Player {
    /// The window, which opens if it is not there yet.
    fn window(&mut self, program: &mut Program<Message>) -> Result<Option<&Shown>, UiError> {
        if self.shown.is_none() {
            let window = Window::new(format!("{} - Capstan", self.name));
            let opened =
                program.open(window.size(self.film.unwrap_or(NO_FILM)).fitting(), |ui| {
                    ui.set_margin(0);
                    let surface = Surface::new(&self.buffers).on_news(Message::Screen);
                    let surface = ui.add_expanding(ui.root(), surface)?;
                    let notice = ui.add(surface, Panel::raised())?;
                    let text = ui.add(notice, Label::new("").shortened(200))?;
                    ui.set_visible(notice, false)?;
                    Ok((surface, notice, text))
                })?;
            self.alive = None;
            self.shown = opened.map(|(window, (surface, notice, text))| Shown {
                window,
                surface,
                notice,
                text,
            });
        }
        Ok(self.shown.as_ref())
    }

    /// Says something in the window, or nothing any more.
    fn say(&mut self, program: &mut Program<Message>, what: Option<&str>) -> Result<(), UiError> {
        let Some(own) = self.window(program)? else { return Ok(()) };
        let (window, notice, text) = (own.window, own.notice, own.text);
        // It may have been closed.
        let Some(ui) = program.window(window) else { return Ok(()) };
        if let Some(what) = what {
            ui.set_text(text, what)?;
        }
        ui.set_visible(notice, what.is_some())
    }

    fn fail(&mut self, program: &mut Program<Message>, why: &str) -> Result<(), UiError> {
        self.failed.set(true);
        let what = format!("{}: {why}", self.name);
        drop(writeln!(io::stderr(), "capstan: {what}"));
        self.say(program, Some(&what))
    }

    /// Asks for the picture, as large as there is room for it.
    fn want(&mut self) {
        let Some(film) = self.film else { return };
        // The helper does one wish after the other, so one it may still be at can share its buffer.
        let Some(own) = self.asked.or_else(|| self.free.pop()) else {
            self.is_owed = true;
            return;
        };
        self.asked = Some(own);
        self.is_owed = false;
        let size = self.room.map_or(film, |room| fitted(film, room));
        let (Some(buffer), Some(size)) = (buffer_of(own), theirs(size)) else { return };
        self.number = self.number.saturating_add(1);
        let (number, at) = (self.number, self.at);
        self.keeper.want(Wish { number, at, which: Which::Exact, buffer, size });
    }

    /// Shows a picture, if it is as large as it should be by now. If not, another is asked for.
    fn show(&mut self, program: &mut Program<Message>, picture: Showing) -> Result<(), UiError> {
        let Some(own) = &self.shown else { return Ok(()) };
        let (Some(room), Some(film)) = (self.room, self.film) else {
            self.waiting = Some(picture);
            return Ok(());
        };
        if picture.size != fitted(film, room) {
            self.free.push(picture.buffer);
            self.want();
            return Ok(());
        }
        let Some(ui) = program.window(own.window) else { return Ok(()) };
        ui.show_film(own.surface, picture)
    }

    fn hear(&mut self, program: &mut Program<Message>, event: Event) -> Result<(), UiError> {
        match event {
            Event::Film { size, .. } => {
                self.film = Some(ours(size));
                self.want();
                Ok(())
            }
            Event::Shown { size, .. } => {
                let Some(buffer) = self.asked.take() else { return Ok(()) };
                self.say(program, None)?;
                self.show(program, Showing { buffer, size: ours(size), not_before: None })
            }
            Event::None { why, .. } | Event::Over(why) => {
                self.free.extend(self.asked.take());
                self.fail(program, words::why(why))
            }
        }
    }

    fn hear_screen(
        &mut self,
        program: &mut Program<Message>,
        news: FilmNews,
    ) -> Result<(), UiError> {
        match news {
            FilmNews::Room(room) => {
                self.room = Some(room);
                if let Some(picture) = self.waiting.take() {
                    return self.show(program, picture);
                }
                self.want();
                Ok(())
            }
            FilmNews::Free(buffer) => {
                self.free.push(buffer);
                if self.is_owed {
                    self.want();
                }
                Ok(())
            }
            FilmNews::Refused(buffer) => {
                self.free.push(buffer);
                let why = "the X server takes no pictures from memory, as on a remote display";
                self.fail(program, why)
            }
            FilmNews::Shown { .. } => Ok(()),
        }
    }
}

/// The same buffer for the helper.
fn buffer_of(buffer: Buffer) -> Option<capstan_talk::Buffer> {
    capstan_talk::Buffer::new(u8::try_from(buffer.number()).ok()?)
}

impl App for Player {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        _from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        match message {
            Message::Helper(event) => self.hear(program, event),
            Message::Late if self.shown.is_none() => {
                self.say(program, Some("Looking for the picture"))
            }
            Message::Screen(news) => self.hear_screen(program, news),
            Message::Late => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fills_the_room_in_its_shape() {
        for (film, room, wanted) in [
            ((64, 48), (64, 48), (64, 48)),
            ((1919, 1079), (1919, 1079), (1919, 1079)),
            ((3840, 2160), (1280, 1000), (1280, 720)),
            ((4096, 1716), (1280, 720), (1280, 536)),
            ((1080, 1920), (1280, 720), (405, 720)),
            ((64, 48), (640, 1000), (640, 480)),
            ((16384, 1), (100, 100), (100, 1)),
            ((1, 16384), (100, 100), (1, 100)),
            ((64, 48), (0, 0), (1, 1)),
        ] {
            let size = |own: (i32, i32)| Size::new(own.0, own.1);
            assert_eq!(fitted(size(film), size(room)), size(wanted), "{film:?} in {room:?}");
        }
    }
}
