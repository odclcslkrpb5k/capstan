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

/// The largest a window opens, until the toolkit says how large the screen is.
const LARGEST: (u32, u32) = (1280, 720);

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
    size: Option<Size>,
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
            size: None,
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

/// As large as the film, or smaller in the same shape.
fn fitted(film: capstan_talk::Size) -> Size {
    let (width, height) = (film.width(), film.height());
    let (most_wide, most_high) = LARGEST;
    let side = |own: u32| i32::try_from(own.max(1)).unwrap_or(1);
    if width <= most_wide && height <= most_high {
        return Size::new(side(width), side(height));
    }
    let share = |own: u32, most: u32, over: u32| {
        let all = u64::from(own).saturating_mul(u64::from(most));
        u32::try_from(all.checked_div(u64::from(over)).unwrap_or(0)).unwrap_or(most)
    };
    let high = share(height, most_wide, width);
    if high <= most_high {
        Size::new(side(most_wide), side(high))
    } else {
        Size::new(side(share(width, most_high, height)), side(most_high))
    }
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
            let opened = program.open(window.size(self.size.unwrap_or(NO_FILM)), |ui| {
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

    fn hear(&mut self, program: &mut Program<Message>, event: Event) -> Result<(), UiError> {
        match event {
            Event::Film { size, .. } => {
                let own = fitted(size);
                self.size = Some(own);
                let (Some(size), [buffer, ..]) = (theirs(own), Buffer::ALL) else { return Ok(()) };
                let Some(buffer) = buffer_of(buffer) else { return Ok(()) };
                self.keeper.want(Wish {
                    number: 1,
                    at: self.at,
                    which: Which::Exact,
                    buffer,
                    size,
                });
                Ok(())
            }
            Event::Shown { buffer, size, .. } => {
                let pixels = |own: u32| i32::try_from(own).unwrap_or(0);
                let size = Size::new(pixels(size.width()), pixels(size.height()));
                let buffer = Buffer::from_number(usize::from(buffer.number()));
                self.say(program, None)?;
                let (Some(own), Some(buffer)) = (&self.shown, buffer) else { return Ok(()) };
                let Some(ui) = program.window(own.window) else { return Ok(()) };
                ui.show_film(own.surface, Showing { buffer, size, not_before: None })
            }
            Event::None { why, .. } | Event::Over(why) => self.fail(program, words::why(why)),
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
            Message::Screen(FilmNews::Refused(_)) => self.fail(
                program,
                "the X server takes no pictures from memory, as on a remote display",
            ),
            Message::Late | Message::Screen(FilmNews::Shown { .. } | FilmNews::Free(_)) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_film_is_fitted_in_its_shape() {
        let own = |width, height| fitted(capstan_talk::Size::new(width, height).unwrap());
        assert_eq!(own(64, 48), Size::new(64, 48));
        assert_eq!(own(1280, 720), Size::new(1280, 720));
        assert_eq!(own(3840, 2160), Size::new(1280, 720));
        assert_eq!(own(4096, 1716), Size::new(1280, 536));
        assert_eq!(own(1080, 1920), Size::new(405, 720));
        assert_eq!(own(16384, 1), Size::new(1280, 1));
        assert_eq!(own(1, 16384), Size::new(1, 720));
    }
}
