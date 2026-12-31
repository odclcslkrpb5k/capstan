//! The player's window. Nothing here waits: the film is the helper's, which the keeper looks after on
//! a thread of its own.

use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{self, Write as _};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use std::{env, thread};

use capstan_keeper::{Event, Keeper, Listener, Setup, When};
use capstan_sound::{Line, News, Voice, users_server};
use capstan_talk::{Glimpse, LONGEST_GLIMPSE, Quarters, Rate, Scales, Track, Wish};
use capstan_time::Offset;
use paranoid_ui::{
    App, Buffer, Buffers, Button, Dropdown, Entry, FilmNews, Icon, Id, Image, KeepAlive, Key,
    Label, Moment, MouseButton, Options, Panel, Program, Rect, Row, Showing, Shuttle, Shuttling,
    Size, Stills, SubtitlePicture, Surface, SurfaceLabel, Time, Ui, UiError, Window, WindowId, run,
};

use crate::about::{self, Facts};
use crate::args::{Decode, Request};
use crate::loud::{Hearing, MOST, Said, Volume};
use crate::pace::Pace;
use crate::scales::{self, Mark};
use crate::seek::{Asked, Came, Seeker, View, Way};
use crate::subtitles::{self, Subtitles};
use crate::words;

/// The program that reads films, beside this one.
const HELPER: &str = "capstan-helper";
/// The same program, built for processors of x86-64-v3. It decodes and paints faster there, and could not run on others.
const NEWER_HELPER: &str = "capstan-helper-v3";
/// The program that has the driver of the graphics processor. It lies beside the helper where the player was built with it.
const CHIP: &str = "capstan-chip";

/// How long the helper may be silent while it has something to do.
const PATIENCE: Duration = Duration::from_secs(5);

/// The same for its sound. A block takes some milliseconds, so what takes this long is a disk. It is less than the
/// seconds of sound that are decoded ahead.
const PATIENCE_FOR_SOUND: Duration = Duration::from_secs(3);

/// And how long the one may take that says what is known of the film: it may have to go through half a gigabyte, on a slow disk.
const PATIENCE_FOR_WORDS: Duration = Duration::from_secs(20);

/// And one that reads a list of files, before there is a window. After that the list is opened as a film is, with a window that says that it is
/// waited for, and then why it is not played.
const PATIENCE_FOR_LIST: Duration = Duration::from_secs(1);

/// How the names of lists of files end.
const LISTS: [&str; 2] = ["m3u", "m3u8"];

/// After this the window comes without a picture.
const LATE: Duration = Duration::from_millis(250);

/// A window for a film that cannot be shown.
const NO_FILM: Size = Size::new(640, 360);

/// The least that a window shows, so that the controls have room: with a slider and subtitles their row is some 430 wide.
const LEAST: Size = Size::new(440, 180);

/// With more files than one there are two buttons more.
const LEAST_OF_LIST: Size = Size::new(520, 180);

/// A file of a list that cannot be played stands for so long, with the reason, before the next one: so one of many does not end the
/// music, and what is said can be read.
const SKIP: Duration = Duration::from_secs(3);

/// The controls go with the pointer, after this long without a movement.
const REST: Duration = Duration::from_secs(2);

/// How high the film strip is, in pixels: enough to know a scene by, and little beside the film.
const STRIP: i32 = 36;

/// Nanoseconds of what the shuttle counts in.
const STEP: u64 = 1_000_000;

/// The longest time that can be typed, in bytes: any that has a meaning is shorter.
const LONGEST: usize = 40;

/// How far the arrow keys go, in nanoseconds.
const LEAP: u64 = 5_000_000_000;

/// How far a wheel goes that is turned over the picture by a 120th of a step, in nanoseconds: a step is as far as an arrow key goes.
const BY_WHEEL: i64 = 5_000_000_000 / 120;

/// The same for fingers on a touchpad: an inch is some 15 seconds, as the owner wants it. Of 29 swipes of an inch on a laptop, the median was
/// 2738 of these, which is 180 for a second (measured 2026-12-27).
const BY_FINGERS: i64 = 1_000_000_000 / 180;

/// With Shift both go so many times slower, to find a place precisely (the owner's number, to be tried).
const SLOWER: i64 = 10;

/// Of the subtitles.
#[derive(Debug, Clone)]
enum Texts {
    /// The next ones, or none after the last.
    Next,
    /// Those with this key among the choices.
    Choose(u64),
    /// What the thread for them says, of the film that was opened as this one.
    News(u64, subtitles::News),
}

#[derive(Clone, Debug)]
enum Message {
    /// Of the film that was opened as this one, counted from 0.
    Helper(u64, Event),
    Screen(FilmNews),
    /// From the voice with this number.
    Sound(u64, News),
    /// To hear another track.
    NextTrack,
    /// Of subtitles; or to see the next ones.
    Subtitles(Texts),
    Late,
    Shuttle(Shuttling),
    /// Play, or stop.
    Play,
    /// Louder, or softer.
    Volume(bool),
    /// The slider for it.
    Slide(Shuttling),
    Mute,
    Stills(Stills),
    /// To the picture beside, forwards or back.
    Step(bool),
    /// Some seconds on, or back.
    Leap(bool),
    /// So many nanoseconds on, or back if it is below 0.
    Scroll(i64),
    Begin,
    End,
    /// To type a time, which begins with this digit if there is one.
    Ask(Option<char>),
    /// The time was typed.
    Typed,
    /// It is not to be typed after all.
    Leave,
    Fullscreen,
    /// Clockwise, or back.
    Turn(bool),
    /// To draw sound by other scales, made of those that are there.
    Scales(fn(Scales) -> Scales),
    /// What is known of the film: to see it, or not any more.
    About,
    /// It is there. With the key that asked for it.
    Known(u64, Result<String, capstan_keeper::Why>, Option<Moment>),
    /// To the next film of the list, or the one before.
    Film(bool),
    /// The film that was opened as this one could not be shown some time ago.
    Skip(u64),
    /// To have the value on the clipboard that is selected there.
    /// Or all of it.
    Copy(bool),
    /// The menu of a row there, which is at this place.
    AboutRow(Rect),
    /// Its window is gone.
    AboutGone,
    Quit,
    Rest(bool),
}

/// The widgets of the window.
#[derive(Clone, Copy)]
struct Widgets {
    surface: Id<Surface<Message>>,
    notice: Id<Panel>,
    text: Id<Label>,
    /// Where a time is typed, and what is wrong with it.
    asking: Id<Panel>,
    typed: Id<Entry<Message>>,
    wrong: Id<Label>,
    controls: Id<Panel>,
    shuttle: Id<Shuttle<Message>>,
    clock: Id<Label>,
    play: Id<Button<Message>>,
    /// To the film before, and the next.
    beside: [Id<Button<Message>>; 2],
    sound: Id<Button<Message>>,
    volume: Id<Shuttle<Message>>,
    /// How loud that is, in words.
    value: Id<Label>,
    /// Which sound is heard, where there are others, and a way to the next.
    track: Id<Button<Message>>,
    /// Which subtitles are seen, and a way to the next.
    texts: Id<Dropdown<Message>>,
    /// Why nothing is heard.
    note: Id<Label>,
}

/// What the film strip still has no picture of.
#[derive(Default)]
struct Strip {
    /// How large each is to be.
    size: Size,
    /// The places on the shuttle. The first one was asked for.
    left: VecDeque<i64>,
    /// The number that it was asked for by.
    number: u64,
}

/// What all films of the list have in common.
#[derive(Clone)]
struct List {
    films: Rc<[PathBuf]>,
    /// The program that reads them.
    helper: PathBuf,
    decode: Decode,
    buffers: Rc<Buffers>,
    /// Whether anything went wrong, for the status at the end.
    failed: Rc<Cell<bool>>,
}

impl List {
    /// What the keeper of a film needs.
    fn setup(&self, film: &Path) -> Result<Setup, String> {
        let buffers = files(&self.buffers);
        let buffers = buffers.map_err(|error| format!("no more files can be open: {error}"))?;
        Ok(Setup {
            chip: chip(self.decode, &self.helper),
            program: self.helper.clone(),
            film: film.into(),
            buffers,
            patience: PATIENCE,
        })
    }

    /// That the graphics processor has no part in it is news only to who asked for that.
    fn is_news(decode: Decode, event: &Event) -> bool {
        decode == Decode::Gpu || *event != Event::Alone
    }
}

/// A film that is played, and the window, which stays for the next one: [`Player::open`] says what else does.
struct Player {
    list: List,
    /// Its place in the list.
    place: usize,
    /// So many were opened before it.
    opened: u64,
    /// The window says why nothing is seen of the film that was opened as this one.
    broken: Option<u64>,
    keeper: Keeper,
    /// What reads the film's sound, and the film.
    source: (PathBuf, PathBuf),
    /// No sound was looked for yet: nothing is to keep the first picture waiting.
    is_silent: bool,
    voice: Option<Voice>,
    /// Counts them, as one that is done with may still say something.
    voices: u64,
    /// The one that is heard, or looked for.
    track: Option<Track>,
    /// The graphics processor was to decode, and does not.
    is_alone: bool,
    /// So many tracks further was asked for before that was known.
    early: u8,
    volume: Volume,
    hearing: Hearing,
    /// Whether some of the sound is missing, of the track that is heard.
    is_partial: bool,
    subtitles: Subtitles,
    /// What the controls say already.
    said: Option<Said>,
    name: String,
    seeker: Seeker,
    /// As large as it is seen, turned as the user wants it.
    film: Option<Size>,
    /// If it has no pictures, and what is seen is drawn from its sound, of so many samples a second: as large as the room, whatever its shape.
    drawn_of: Option<Rate>,
    /// By which scales that is drawn, and the size and scales of what has its numbers.
    scales: Scales,
    scaled: Option<(Size, Scales)>,
    turn: Quarters,
    /// How much room the window has for pictures, once there is one.
    room: Option<Size>,
    /// The buffer that the helper may be writing to.
    asked: Option<Buffer>,
    pace: Pace,
    /// The one that the window has and that is not on the screen yet, and where it is in the film.
    coming: Option<(Buffer, Offset)>,
    /// The one after that, while the film plays, and where it is in the film: the window takes only one at a time,
    /// and it may have to wait for the sound.
    next: Option<(Showing, Offset)>,
    strip: Strip,
    /// Those that neither the helper nor the X server has.
    free: Vec<Buffer>,
    /// The first picture, which waits for the window.
    waiting: Option<(Showing, Offset)>,
    /// The window and what is in it.
    shown: Option<(WindowId, Widgets)>,
    about: about::Page<Message>,
    /// Until there is a window.
    alive: Option<KeepAlive>,
}

/// Plays a film until its window is closed. The status is a failure if anything of it could not be shown,
/// which was said by then.
///
/// # Errors
/// The program that has the driver of the graphics processor, beside the helper, and when it is started. No driver runs where it is not
/// asked for, or not needed.
fn chip(decode: Decode, helper: &Path) -> Option<(PathBuf, When)> {
    let when = match decode {
        Decode::Gpu => When::AtOnce,
        Decode::Auto => When::Slow,
        Decode::Cpu => return None,
    };
    Some((helper.with_file_name(CHIP), when))
}

/// What to tell the user, where there was no window to say it in.
pub(crate) fn play(request: &Request) -> Result<ExitCode, String> {
    let buffers = Buffers::new().map_err(|error| format!("no memory for pictures: {error}"))?;
    let (say, heard) = channel();
    let program = helper().map_err(|error| format!("where is {HELPER}? {error}"))?;
    let films: Rc<[_]> = files_of(&program, &request.files).into();
    let film = films.first().cloned().unwrap_or_default();
    let (decode, failed) = (request.decode, Rc::new(Cell::new(false)));
    let list = List {
        films,
        helper: program,
        decode,
        buffers: Rc::new(buffers),
        failed: Rc::clone(&failed),
    };
    // Before anything else: the film is read while the window system is asked for.
    let hear = move |event| {
        if List::is_news(decode, &event) {
            say.send(event).unwrap_or_default();
        }
    };
    let keeper = Keeper::start(list.setup(&film)?, hear)
        .map_err(|error| format!("the film cannot be read: {error}"))?;
    let (at, is_on) = (request.at, !request.is_paused);
    let player = |program: &mut Program<Message>| {
        forward(program, heard)?;
        let mut own = Player::new(list, film, keeper, at, is_on);
        own.alive = Some(program.keep_alive());
        Ok(own)
    };
    run(Options::new("capstan"), player).map_err(|error| error.to_string())?;
    Ok(if failed.get() { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

/// With the files of a list where that was. One that names none, or cannot be read, stays as it is, so that the window says why it is not played.
/// So does a list in a list: none can name itself without end.
fn files_of(helper: &Path, given: &[PathBuf]) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for file in given {
        let end = file.extension().unwrap_or_default();
        let is_list = LISTS.iter().any(|own| end.eq_ignore_ascii_case(own));
        let own = is_list.then(|| capstan_keeper::list(helper, file, PATIENCE_FOR_LIST));
        match own {
            Some(Ok(own)) if !own.is_empty() => {
                let folder = file.parent().unwrap_or(Path::new(""));
                all.extend(own.into_iter().map(|own| folder.join(own)));
            }
            _ => all.push(file.clone()),
        }
    }
    all
}

fn helper() -> io::Result<PathBuf> {
    Ok(helper_beside(&env::current_exe()?, is_newer()))
}

/// The helper beside this program that suits the processor, of those that were installed.
fn helper_beside(own: &Path, is_newer: bool) -> PathBuf {
    let newer = own.with_file_name(NEWER_HELPER);
    if is_newer && newer.is_file() { newer } else { own.with_file_name(HELPER) }
}

/// Whether the processor, and the system on it, can do all that programs for x86-64-v3 use.
fn is_newer() -> bool {
    #[cfg(target_arch = "x86_64")]
    let can = is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("bmi1")
        && is_x86_feature_detected!("bmi2")
        && is_x86_feature_detected!("f16c")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("lzcnt")
        && is_x86_feature_detected!("movbe");
    #[cfg(not(target_arch = "x86_64"))]
    let can = false;
    can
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
            if proxy.send(Message::Helper(0, event)).is_err() {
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

/// The place of a time on the shuttle.
fn place(at: Offset) -> i64 {
    i64::try_from(at.nanos() / STEP).unwrap_or(i64::MAX)
}

/// The time of a place on the shuttle.
fn time(place: i64) -> Offset {
    Offset::from_nanos(u64::try_from(place).unwrap_or(0).saturating_mul(STEP))
}

/// What a key does.
fn key(own: Key) -> Option<Message> {
    Some(match own {
        Key::Char(' ') => Message::Play,
        Key::Up => Message::Volume(true),
        Key::Down => Message::Volume(false),
        Key::Char('m') => Message::Mute,
        Key::Char('a') => Message::NextTrack,
        Key::Char('v') => Message::Subtitles(Texts::Next),
        Key::Left => Message::Leap(false),
        Key::Right => Message::Leap(true),
        Key::Char(',') => Message::Step(false),
        Key::Char('.') => Message::Step(true),
        Key::Char('n') | Key::PageDown => Message::Film(true),
        Key::Char('p') | Key::PageUp => Message::Film(false),
        Key::Home => Message::Begin,
        Key::End => Message::End,
        Key::Char('f') => Message::Fullscreen,
        Key::Char('q') => Message::Quit,
        Key::Char('r') => Message::Turn(false),
        Key::Char('R') => Message::Turn(true),
        Key::Char('l') => Message::Scales(Scales::other),
        // The first is what a key says without Shift, on many keyboards.
        Key::Char('=' | '+') => Message::Scales(|own| own.zoomed(true)),
        Key::Char('-') => Message::Scales(|own| own.zoomed(false)),
        Key::Char('g') => Message::Ask(None),
        Key::Char('i') => Message::About,
        Key::Char(own) if own.is_ascii_digit() => Message::Ask(Some(own)),
        Key::Escape => Message::Leave,
        Key::Char(_)
        | Key::Tab
        | Key::Enter
        | Key::Backspace
        | Key::Delete
        | Key::Menu
        | Key::F(_) => return None,
    })
}

/// Fills the window.
/// The slider for the volume is so wide at the least: with it, the row still fits in the smallest window.
const NARROW: i32 = 50;

/// The list of subtitles is as wide as the widest of its names in the user's own font, but no wider than this: a film can call them what
/// it likes, and the row has to have room for the rest. "Subtitles off" needs 134 where all letters are 8 pixels wide. What is too long
/// is cut, and shown whole in the list.
const CHOICE: i32 = 200;

/// And so wide at the most, which is enough to set it to a hundredth or two.
const WIDE: i32 = 150;

/// A notch of the wheel over it is so many hundredths, as is a press of a key.
const NOTCH: i64 = 5;

fn build(ui: &mut Ui<Message>, list: &List) -> Result<Widgets, UiError> {
    ui.set_margin(0);
    let is_list = list.films.len() > 1;
    let least = if is_list { LEAST_OF_LIST } else { LEAST };
    let twice =
        |button, count| (button == MouseButton::Left && count == 2).then_some(Message::Fullscreen);
    let surface =
        Surface::new(&list.buffers).least(least).on_news(Message::Screen).on_press(twice).on_wheel(
            |own| Some(Message::Scroll(scrolled(own.amount, own.by_fingers, own.held.shift))),
        );
    let surface = ui.add_expanding(ui.root(), surface)?;
    let notice = ui.add(surface, Panel::raised())?;
    let text = ui.add(notice, Label::new("").shortened(200))?;
    let asking = ui.add(surface, Panel::raised())?;
    let row = ui.add(asking, Row::new())?;
    ui.add(row, Label::new("Go to"))?;
    let typed = Entry::new().hint("1:23:45.678").max_bytes(LONGEST).on_submit(Message::Typed);
    let typed = ui.add_expanding(row, typed)?;
    let wrong = ui.add(asking, Label::new(""))?;
    let controls = ui.add(surface, Panel::raised())?;
    let note = ui.add(controls, Label::new("").dim().shortened(200))?;
    ui.set_visible(note, false)?;
    // Above the shuttle and not beside it: that has all the width, and the window can still be small.
    let row = ui.add(controls, Row::new())?;
    let before = ui.add(row, Button::new("", Message::Film(false)).icon(Icon::Previous))?;
    let play = ui.add(row, Button::new("", Message::Play).icon(Icon::Play))?;
    let next = ui.add(row, Button::new("", Message::Film(true)).icon(Icon::Next))?;
    for (own, tip) in [(before, "Previous file"), (next, "Next file")] {
        ui.set_tip(own, tip)?;
        ui.set_visible(own, is_list)?;
    }
    let sound = ui.add(row, Button::new("", Message::Mute).icon(Icon::Sound))?;
    let volume = Shuttle::new(MOST.into()).on_move(Message::Slide).wheel(NOTCH);
    let volume = ui.add_view(row, volume, Size::new(NARROW, 0))?;
    ui.limit_width(volume, WIDE)?;
    let value = ui.add(row, Label::new(""))?;
    let track = ui.add(row, Button::new("", Message::NextTrack))?;
    ui.set_tip(track, "Next sound track")?;
    ui.set_visible(track, false)?;
    let texts = Dropdown::new(Vec::new())
        .fitting(CHOICE)
        .on_change(|keys| Message::Subtitles(Texts::Choose(keys.first().copied().unwrap_or(0))));
    let texts = ui.add_view(row, texts, Size::new(0, 0))?;
    // No more than it needs: a dropdown takes a share of what is left otherwise.
    ui.limit_width(texts, 0)?;
    ui.set_visible(texts, false)?;
    let clock = ui.add_expanding(row, Label::new(words::clock(Offset::default())))?;
    let shuttle = Shuttle::new(0).on_move(Message::Shuttle).on_stills(Message::Stills);
    let shuttle = ui.add_view(controls, shuttle, Size::new(100, 0))?;
    ui.keep_from_keyboard(controls)?;
    ui.set_visible(notice, false)?;
    ui.set_visible(asking, false)?;
    // The controls are there at first, and go as soon as the pointer rests.
    ui.on_key(|own, _| key(own));
    ui.hide_pointer(REST, |is_hidden| Some(Message::Rest(is_hidden)));
    Ok(Widgets {
        surface,
        notice,
        text,
        asking,
        typed,
        wrong,
        controls,
        shuttle,
        clock,
        play,
        beside: [before, next],
        sound,
        volume,
        value,
        track,
        texts,
        note,
    })
}

/// How far a wheel or fingers over the picture go: down and to the right is on, as in anything that is read.
fn scrolled(amount: i32, by_fingers: bool, is_slow: bool) -> i64 {
    let each = if by_fingers { BY_FINGERS } else { BY_WHEEL };
    i64::from(amount).saturating_mul(if is_slow { each / SLOWER } else { each })
}

/// A size once it is turned.
fn turned(size: Size, by: Quarters) -> Size {
    if by.is_sideways() { Size::new(size.h(), size.w()) } else { size }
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
    /// A film that nothing is known of yet.
    fn new(list: List, film: PathBuf, keeper: Keeper, at: Offset, is_on: bool) -> Self {
        let mut pace = Pace::default();
        pace.set_on(is_on);
        Self {
            place: 0,
            opened: 0,
            broken: None,
            keeper,
            name: words::name(&film),
            source: (list.helper.clone(), film),
            list,
            is_silent: true,
            voice: None,
            voices: 0,
            track: None,
            is_alone: false,
            early: 0,
            volume: Volume::default(),
            hearing: Hearing::default(),
            is_partial: false,
            subtitles: Subtitles::default(),
            said: None,
            seeker: Seeker::new(at),
            film: None,
            drawn_of: None,
            scales: Scales::default(),
            scaled: None,
            turn: Quarters::default(),
            room: None,
            asked: None,
            pace,
            coming: None,
            next: None,
            strip: Strip::default(),
            free: Buffer::ALL.to_vec(),
            waiting: None,
            shown: None,
            about: about::Page::Closed,
            alive: None,
        }
    }

    /// The place of the film beside this one in the list, if there is one.
    fn beside(&self, is_next: bool) -> Option<usize> {
        let own = if is_next { self.place.checked_add(1) } else { self.place.checked_sub(1) };
        own.filter(|own| *own < self.list.films.len())
    }

    /// Goes to the film beside this one, if there is one. It plays if this one did, to its end or not.
    fn open(&mut self, program: &mut Program<Message>, is_next: bool) -> Result<(), UiError> {
        let Some(place) = self.beside(is_next) else { return Ok(()) };
        let Some(film) = self.list.films.get(place).cloned() else { return Ok(()) };
        let (opened, decode) = (self.opened.saturating_add(1), self.list.decode);
        let proxy = program.proxy();
        let hear = move |event| {
            if List::is_news(decode, &event) {
                proxy.send(Message::Helper(opened, event)).unwrap_or_default();
            }
        };
        let setup = self.list.setup(&film);
        let keeper = setup.and_then(|own| {
            self.keeper.follow(own, hear).map_err(|error| format!("no film can be read: {error}"))
        });
        let keeper = match keeper {
            Ok(own) => own,
            Err(why) => return self.fail(program, &why),
        };
        if let about::Page::Open(window, _) = self.about {
            program.close(window);
        }
        let is_on = self.pace.is_on() || self.is_at_end();
        let mut own = Self::new(self.list.clone(), film, keeper, Offset::default(), is_on);
        // All that is not named here begins anew.
        (own.place, own.opened, own.voices) = (place, opened, self.voices);
        (own.volume, own.scales) = (self.volume, self.scales);
        (own.shown, own.room, own.alive) = (self.shown, self.room, self.alive.take());
        // The window gives back those that it has. The helper that had one is gone before there is another.
        let made = [self.next.take(), self.waiting.take()].into_iter().flatten();
        own.free = std::mem::take(&mut self.free);
        own.free.extend(self.asked.take().into_iter().chain(made.map(|own| own.0.buffer)));
        *self = own;
        self.leave(program)?;
        self.say(program, None)?;
        self.set_beside(program)?;
        self.set_controls(program)?;
        self.set_choices(program)?;
        self.set_subtitles(program)
    }

    /// Lets the window tell of this film, and forget the one before.
    fn set_beside(&self, program: &mut Program<Message>) -> Result<(), UiError> {
        let Some((window, own)) = self.shown else { return Ok(()) };
        let Some(ui) = program.window(window) else { return Ok(()) };
        ui.set_title(self.name.clone());
        ui.set_labels(own.surface, Vec::new())?;
        ui.update_view(own.shuttle, Shuttle::clear_stills)?;
        ui.update_view(own.shuttle, |shuttle| shuttle.set_film_strip(None))?;
        for (button, is_next) in own.beside.into_iter().zip([false, true]) {
            ui.set_enabled(button, self.beside(is_next).is_some())?;
        }
        Ok(())
    }

    /// The window, which opens if it is not there yet. None once it is closed.
    fn window<'a>(
        &mut self,
        program: &'a mut Program<Message>,
    ) -> Result<Option<(&'a mut Ui<Message>, Widgets)>, UiError> {
        if self.shown.is_none() {
            let window = Window::new(self.name.clone());
            let window = window.size(self.film.unwrap_or(NO_FILM)).fitting();
            self.shown = program.open(window, |ui| build(ui, &self.list))?;
            self.alive = None;
            self.set_beside(program)?;
            self.set_strip(program)?;
            // Before anyone can press on the shuttle: without an end it does not move.
            self.set_controls(program)?;
        }
        let Some((window, own)) = self.shown else { return Ok(None) };
        Ok(program.window(window).map(|ui| (ui, own)))
    }

    /// Says something in the window, or nothing any more.
    fn say(&mut self, program: &mut Program<Message>, what: Option<&str>) -> Result<(), UiError> {
        self.broken = None;
        let Some((ui, own)) = self.window(program)? else { return Ok(()) };
        if let Some(what) = what {
            ui.set_text(own.text, what)?;
        }
        ui.set_visible(own.notice, what.is_some())
    }

    /// Puts the shuttle where the user wants to be, and the clock at the picture that is shown.
    fn set_controls(&self, program: &mut Program<Message>) -> Result<(), UiError> {
        let Some((window, own)) = self.shown else { return Ok(()) };
        let Some(ui) = program.window(window) else { return Ok(()) };
        let last = self.seeker.length().map_or(0, place);
        let at = place(self.seeker.at());
        ui.update_view(own.shuttle, |shuttle| shuttle.set_end(last))?;
        ui.update_view(own.shuttle, |shuttle| shuttle.set_position(at))?;
        let shown = self.seeker.shown().unwrap_or(self.seeker.at());
        ui.set_text(own.clock, &words::clock(shown))
    }

    /// Lets the controls say what is so, if they do not yet.
    fn set_said(&mut self, program: &mut Program<Message>) -> Result<(), UiError> {
        let said = Said::new(
            self.pace.is_on(),
            self.volume,
            self.hearing,
            self.track,
            self.is_alone,
            self.is_partial,
        );
        let Some((window, own)) = self.shown else { return Ok(()) };
        let Some(ui) = program.window(window) else { return Ok(()) };
        if self.said.as_ref() == Some(&said) {
            return Ok(());
        }
        ui.set_icon(own.play, if said.is_on { Icon::Pause } else { Icon::Play })?;
        ui.set_tip(own.play, said.play)?;
        ui.set_icon(own.sound, if said.is_silent { Icon::Muted } else { Icon::Sound })?;
        ui.set_tip(own.sound, said.sound)?;
        ui.set_visible(own.volume, said.level.is_some())?;
        if let Some(level) = said.level {
            ui.update_view(own.volume, |slider| slider.set_position(level))?;
        }
        ui.set_text(own.value, &said.value)?;
        ui.set_visible(own.value, said.level.is_some())?;
        ui.set_text(own.track, said.track.as_deref().unwrap_or_default())?;
        ui.set_visible(own.track, said.track.is_some())?;
        ui.set_text(own.note, said.note.as_deref().unwrap_or_default())?;
        ui.set_visible(own.note, said.note.is_some())?;
        self.said = Some(said);
        Ok(())
    }

    /// Gives the film strip pictures in the shape of the film, once that is known.
    fn set_strip(&self, program: &mut Program<Message>) -> Result<(), UiError> {
        // Pictures of sound this small would tell nothing.
        let film = self.film.filter(|_| self.drawn_of.is_none());
        let (Some((window, own)), Some(film)) = (self.shown, film) else { return Ok(()) };
        let Some(ui) = program.window(window) else { return Ok(()) };
        let most = i32::try_from(LONGEST_GLIMPSE).unwrap_or(STRIP);
        // As wide as it likes, but for films that are far wider than any screen.
        let still = fitted(film, Size::new(most, STRIP));
        ui.update_view(own.shuttle, |shuttle| shuttle.set_film_strip(Some(still)))
    }

    /// Asks for the next still of the film strip, if one is missing.
    fn want_still(&mut self) {
        let Some(at) = self.strip.left.front() else { return };
        self.strip.number = self.strip.number.saturating_add(1);
        let own = theirs(self.strip.size)
            .and_then(|size| Glimpse::new(self.strip.number, time(*at), size))
            .map(|own| own.with(self.turn));
        if let Some(own) = own {
            self.keeper.glimpse(own);
        }
    }

    /// Puts a still in its place.
    fn hear_still(
        &mut self,
        program: &mut Program<Message>,
        pixels: Option<Vec<u8>>,
    ) -> Result<(), UiError> {
        let at = self.strip.left.pop_front();
        self.want_still();
        let colours = |own: &[u8; 4]| [own[2], own[1], own[0], u8::MAX];
        let image = pixels.and_then(|own| {
            Image::new(self.strip.size, own.as_chunks::<4>().0.iter().map(colours).collect())
        });
        let (Some(at), Some(image), Some((window, own))) = (at, image, self.shown) else {
            return Ok(());
        };
        let Some(ui) = program.window(window) else { return Ok(()) };
        ui.update_view(own.shuttle, |shuttle| shuttle.set_still(at, &image))
    }

    fn fail(&mut self, program: &mut Program<Message>, why: &str) -> Result<(), UiError> {
        self.list.failed.set(true);
        let what = format!("{}: {why}", self.name);
        drop(writeln!(io::stderr(), "capstan: {what}"));
        self.say(program, Some(&what))?;
        self.broken = Some(self.opened);
        let (proxy, opened) = (program.proxy(), self.opened);
        // Without a thread it stands there until somebody goes on.
        let skip = thread::Builder::new().spawn(move || {
            thread::sleep(SKIP);
            proxy.send(Message::Skip(opened)).unwrap_or_default();
        });
        drop(skip);
        Ok(())
    }

    /// As large as there is room for it, in the shape of the film if that has one.
    fn fitted(&self, film: Size, room: Size) -> Size {
        if self.drawn_of.is_some() { room } else { fitted(film, room) }
    }

    /// Asks for the picture that is wanted now, if any, as large as there is room for it.
    fn want(&mut self) {
        let Some(film) = self.film else { return };
        // The helper does one wish after the other, so one it may still be at can share its buffer. If
        // there is none, this is called again when one is free.
        let Some(own) = self.asked.or_else(|| self.free.last().copied()) else { return };
        let size = self.room.map_or(film, |room| self.fitted(film, room));
        let (Some(buffer), Some(size)) = (buffer_of(own), theirs(size)) else { return };
        let (turn, scales) = (self.turn, self.scales);
        let view = View { size, turn, scales };
        let Some(asked) = self.seeker.ask(view) else { return };
        let (Asked { number, which, shown, .. }, at) = (asked, self.seeker.told(asked));
        self.free.retain(|free| *free != own);
        self.asked = Some(own);
        self.keeper.want(Wish { number, at, which, buffer, size, turn, scales, shown });
    }

    /// Looks for what is known of the film, on a thread as it takes its time; or closes the window with it.
    fn ask_about(&mut self, program: &mut Program<Message>) {
        match self.about {
            about::Page::Open(window, _) => program.close(window),
            about::Page::Coming => {}
            about::Page::Closed => {
                let (helper, film) = self.source.clone();
                let (proxy, moment, opened) = (program.proxy(), program.moment(), self.opened);
                let look = move || {
                    let own = capstan_keeper::about(&helper, &film, PATIENCE_FOR_WORDS);
                    proxy.send(Message::Known(opened, own, moment)).unwrap_or_default();
                };
                if thread::Builder::new().name("about".into()).spawn(look).is_ok() {
                    self.about = about::Page::Coming;
                }
            }
        }
    }

    fn show_about(
        &mut self,
        program: &mut Program<Message>,
        told: &Result<String, capstan_keeper::Why>,
        moment: Option<Moment>,
    ) -> Result<(), UiError> {
        self.about = about::Page::Closed;
        let Some((film, _)) = self.shown else { return Ok(()) };
        let facts = Facts::new(&self.source.1, told.as_deref().map_err(|why| *why));
        let window = Window::new(format!("About {}", self.name)).follows(film).answers(moment);
        let window = window.on_closed(Message::AboutGone);
        let own = program.open(window, |ui| {
            ui.on_key(|own, held| about_key(own, held.ctrl));
            about::build(ui, facts, Message::Copy, Message::AboutRow)
        })?;
        if let Some((window, sheet)) = own {
            self.about = about::Page::Open(window, sheet);
        }
        Ok(())
    }

    /// Something in the window with what is known of the film, if it is there.
    fn in_about(
        &self,
        program: &mut Program<Message>,
        act: impl FnOnce(&mut Ui<Message>, about::Sheet<Message>) -> Result<(), UiError>,
    ) -> Result<(), UiError> {
        let about::Page::Open(window, sheet) = self.about else { return Ok(()) };
        program.window(window).map_or(Ok(()), |ui| act(ui, sheet))
    }

    /// Turns the film by a quarter, within the window as it is. What was made for the other way is of no use.
    fn turn(&mut self, program: &mut Program<Message>, is_back: bool) -> Result<(), UiError> {
        // The wave of a sound has no other way up.
        let Some(film) = self.film.filter(|_| self.drawn_of.is_none()) else { return Ok(()) };
        self.film = Some(Size::new(film.h(), film.w()));
        self.turn = self.turn.turned(is_back);
        self.subtitles.turn(self.turn);
        self.look_anew();
        // A small one that is still on its way is known by its number.
        self.strip.number = self.strip.number.saturating_add(1);
        self.strip.left.clear();
        if let Some((window, own)) = self.shown
            && let Some(ui) = program.window(window)
        {
            ui.update_view(own.shuttle, Shuttle::clear_stills)?;
        }
        self.set_strip(program)
    }

    /// Has the picture made again in another way. What was made in the way before is of no use.
    fn look_anew(&mut self) {
        let made = [self.next.take(), self.waiting.take()];
        self.free.extend(made.into_iter().flatten().map(|own| own.0.buffer));
        self.seeker.lost();
        self.want();
    }

    /// As if the user had closed the window.
    fn quit(&self, program: &mut Program<Message>) {
        if let Some((window, _)) = self.shown {
            program.close(window);
        }
    }

    /// To the next picture, or the one before, and stops there.
    fn step(&mut self, program: &mut Program<Message>, is_forward: bool) -> Result<(), UiError> {
        self.pace.set_on(false);
        self.hurry(program)?;
        self.seeker.step(is_forward);
        self.want();
        self.set_controls(program)
    }

    /// Draws sound by other scales. A film has none.
    fn rescale(&mut self, other: fn(Scales) -> Scales) {
        let scales = other(self.scales);
        if self.drawn_of.is_some() && scales != self.scales {
            self.scales = scales;
            self.look_anew();
        }
    }

    /// Plays, or stops at the picture that is there.
    fn play(&mut self, program: &mut Program<Message>) -> Result<(), UiError> {
        self.pace.set_on(!self.pace.is_on());
        self.hurry(program)?;
        if self.pace.is_on() && self.is_at_end() {
            return self.go(program, Offset::default(), Way::Jump);
        }
        Ok(())
    }

    fn is_at_end(&self) -> bool {
        self.seeker.settled().is_some_and(|own| Some(own.1) >= self.seeker.length())
    }

    /// Asks for the next picture, if the film plays and there is room for it. Whether it has just played to its end.
    fn roll(&mut self) -> bool {
        let Some(own) = self.seeker.settled() else { return false };
        // The first one waits for the window, and it is that one that the film begins with.
        if !self.pace.runs() || self.next.is_some() || self.waiting.is_some() {
            return false;
        }
        if self.is_at_end() {
            let length = self.seeker.length().unwrap_or_default();
            // Where its sound goes on into the next film, that is said as it is heard.
            let goes_on = self.voice.as_ref().is_some_and(Voice::goes_on);
            let is_over = self.pace.is_over(length, Time::now().nanos()) && !goes_on;
            if is_over {
                self.pace.set_on(false);
            }
            return is_over;
        }
        let (at, way) = self.pace.next(own, Time::now().nanos());
        // Pictures of sound cost as much one by one as with others between them.
        self.seeker.go(at, if self.drawn_of.is_some() { Way::Step } else { way });
        self.want();
        false
    }

    /// Shows at once what was to come in its time: so the last picture that came is the one that is seen.
    fn hurry(&mut self, program: &mut Program<Message>) -> Result<(), UiError> {
        match self.next.take() {
            Some(own) => self.show(program, own),
            None => Ok(()),
        }
    }

    /// Gives the window the next picture of the film that plays, if it has room for one and it is known when that
    /// is due.
    fn show_next(&mut self, program: &mut Program<Message>) -> Result<(), UiError> {
        let Some((own, from)) = self.next.filter(|_| self.coming.is_none()) else { return Ok(()) };
        let Some(due) = self.pace.due(from, Time::now().nanos()) else { return Ok(()) };
        self.next = None;
        let own = Showing { not_before: Some(Time::from_nanos(due)), ..own };
        self.show(program, (own, from))
    }

    /// Goes to a time.
    fn go(&mut self, program: &mut Program<Message>, at: Offset, way: Way) -> Result<(), UiError> {
        self.pace.begin_anew();
        self.hurry(program)?;
        self.seeker.go(at, way);
        self.want();
        self.set_controls(program)
    }

    /// Opens the field for a time, with a digit that was typed already. One that comes before the field has
    /// the keyboard is added.
    fn ask(&mut self, program: &mut Program<Message>, digit: Option<char>) -> Result<(), UiError> {
        let Some((ui, own)) = self.window(program)? else { return Ok(()) };
        let mut text = ui.get(own.typed)?.text().to_owned();
        text.extend(digit);
        ui.set_text(own.typed, &text)?;
        ui.set_visible(own.asking, true)?;
        ui.set_visible(own.wrong, false)?;
        ui.focus(own.typed)
    }

    /// Closes it.
    fn leave(&mut self, program: &mut Program<Message>) -> Result<(), UiError> {
        let Some((ui, own)) = self.window(program)? else { return Ok(()) };
        ui.set_text(own.typed, "")?;
        ui.set_visible(own.asking, false)
    }

    /// Goes to the time that was typed, or says what is wrong with it.
    fn go_typed(&mut self, program: &mut Program<Message>) -> Result<(), UiError> {
        let Some((ui, own)) = self.window(program)? else { return Ok(()) };
        let text = ui.get(own.typed)?.text().trim().to_owned();
        if text.is_empty() {
            return self.leave(program);
        }
        match Offset::parse(&text) {
            Ok(at) => {
                self.leave(program)?;
                self.go(program, at, Way::Jump)
            }
            Err(error) => {
                ui.set_text(own.wrong, &format!("{error}"))?;
                ui.set_visible(own.wrong, true)
            }
        }
    }

    /// Shows a picture, if it is as large as it should be by now. If not, another is asked for.
    fn show(
        &mut self,
        program: &mut Program<Message>,
        (picture, from): (Showing, Offset),
    ) -> Result<(), UiError> {
        let Some((window, own)) = self.shown else { return Ok(()) };
        let (Some(room), Some(film)) = (self.room, self.film) else {
            let before = self.waiting.replace((picture, from));
            self.free.extend(before.map(|own| own.0.buffer));
            return Ok(());
        };
        if picture.size != self.fitted(film, room) {
            self.free.push(picture.buffer);
            self.seeker.lost();
            self.want();
            return Ok(());
        }
        self.want();
        let Some(ui) = program.window(window) else { return Ok(()) };
        let size = picture.size;
        ui.show_film(own.surface, picture)?;
        if let Some(rate) = self.drawn_of
            && self.scaled.replace((size, self.scales)) != Some((size, self.scales))
        {
            let size = theirs(size).map_or((1, 1), |own| (own.width(), own.height()));
            let label = |own: Mark| {
                let ((across, down), (right, low)) = (own.place, own.pivot);
                SurfaceLabel::new(own.text, across, down).pivot(right, low)
            };
            let labels = scales::marks(size, rate, self.scales).into_iter().map(label);
            ui.set_labels(own.surface, labels.collect())?;
        }
        self.coming = Some((picture.buffer, from));
        self.set_controls(program)
    }

    fn hear(&mut self, program: &mut Program<Message>, event: Event) -> Result<(), UiError> {
        match event {
            Event::Film { size, length, drawn_of } => {
                self.drawn_of = drawn_of;
                self.film = Some(turned(ours(size), self.turn));
                self.seeker.set_length(length);
                self.offer_next();
                // It is decoded while the window opens, which then says how large it is to be: so it is made only once.
                self.want();
                self.window(program)?;
                self.set_strip(program)?;
                self.set_controls(program)
            }
            Event::Glimpse { number, .. } if number != self.strip.number => Ok(()),
            Event::Glimpse { pixels, .. } => self.hear_still(program, pixels),
            Event::Shown { number, size, from, until, .. } => {
                let came = self.seeker.came(number, from, until);
                let Some(buffer) = self.asked.take_if(|_| came != Came::Late) else {
                    return Ok(());
                };
                if came == Came::Against {
                    self.free.push(buffer);
                    self.want();
                    return Ok(());
                }
                self.say(program, None)?;
                // While the film plays, and unless there is still something better to come.
                let picture = Showing { buffer, size: ours(size), not_before: None };
                if self.pace.runs() && self.seeker.settled().is_some() {
                    self.next = Some((picture, from));
                    return self.show_next(program);
                }
                self.show(program, (picture, from))
            }
            Event::Same { number } => {
                if !self.seeker.is_same(number) {
                    return Ok(());
                }
                self.free.extend(self.asked.take());
                self.want();
                self.say(program, None)?;
                self.set_controls(program)
            }
            Event::None { number, why } => {
                if !self.seeker.failed(number) {
                    return Ok(());
                }
                self.free.extend(self.asked.take());
                self.want();
                // If something else is on its way, that may do better.
                if self.asked.is_some() { Ok(()) } else { self.fail(program, words::why(why)) }
            }
            Event::More => {
                // While it plays, the next picture has it anyway.
                if !self.pace.runs() {
                    self.seeker.lost();
                    self.want();
                }
                Ok(())
            }
            Event::Alone => {
                self.is_alone = true;
                self.set_said(program)
            }
            Event::Over(why) => self.fail(program, words::why(why)),
        }
    }

    /// Hears of subtitles, or goes to the next ones.
    fn hear_subtitles(
        &mut self,
        program: &mut Program<Message>,
        news: Texts,
    ) -> Result<(), UiError> {
        match news {
            Texts::News(_, own) => {
                self.subtitles.hear(own);
                self.set_choices(program)?;
            }
            Texts::Next => self.subtitles.next(),
            Texts::Choose(key) => self.subtitles.choose(key),
        }
        self.set_subtitles(program)
    }

    /// Lets the list say what there is and what is chosen, whoever chose it.
    fn set_choices(&self, program: &mut Program<Message>) -> Result<(), UiError> {
        let Some((window, own)) = self.shown else { return Ok(()) };
        let Some(ui) = program.window(window) else { return Ok(()) };
        let (all, key) = (self.subtitles.choices(), self.subtitles.chosen_key());
        ui.set_visible(own.texts, !all.is_empty())?;
        let chosen: Vec<_> = all.iter().filter(|own| own.key() == key).cloned().collect();
        ui.update_view(own.texts, |list| list.set_choices(all))?;
        ui.update_view(own.texts, |list| list.set_chosen(chosen))
    }

    /// Those that go with the picture that is seen. The toolkit does nothing if they are there already.
    fn set_subtitles(&self, program: &mut Program<Message>) -> Result<(), UiError> {
        let Some((window, own)) = self.shown else { return Ok(()) };
        let Some(ui) = program.window(window) else { return Ok(()) };
        let [above, below] = self.subtitles.shown();
        ui.set_subtitles(own.surface, above, below)?;
        let drawn = self.film.map(|film| self.subtitles.overlays(film)).unwrap_or_default();
        let drawn = drawn.into_iter().map(|own| SubtitlePicture::new(own.image, own.place, own.of));
        ui.set_subtitle_pictures(own.surface, drawn.collect())
    }

    /// Has the sound go on into the next film, if there is one and it can.
    fn offer_next(&self) {
        let film = self.beside(true).and_then(|own| self.list.films.get(own));
        let (Some(voice), Some(length), Some(film)) = (&self.voice, self.seeker.length(), film)
        else {
            return;
        };
        let (helper, film) = (self.list.helper.clone(), film.clone());
        let open = move || Listener::new(helper, film, None, PATIENCE_FOR_SOUND);
        voice.offer(self.pace.film(), length, open);
    }

    /// The sound went on into the next film, so the window follows it.
    fn go_on(
        &mut self,
        program: &mut Program<Message>,
        (number, track, line): (u64, Track, Line),
    ) -> Result<(), UiError> {
        // Whoever has gone elsewhere meanwhile stays with this one.
        let Some(pace) = self.pace.follow(number, line) else { return Ok(()) };
        let (voice, opened) = (self.voice.take(), self.opened);
        self.open(program, true)?;
        if self.opened != opened {
            (self.voice, self.pace, self.track) = (voice, pace, Some(track));
            self.hearing = Hearing::Sound;
        }
        self.set_controls(program)
    }

    /// Looks for the film's sound and subtitles, the first time.
    fn begin_sound(&mut self, program: &Program<Message>) {
        if std::mem::take(&mut self.is_silent) {
            // It may be heard already.
            if self.voice.is_none() {
                self.listen(program, None);
            }
            let (helper, film) = self.source.clone();
            let (proxy, opened) = (program.proxy(), self.opened);
            let hear = move |own| {
                proxy.send(Message::Subtitles(Texts::News(opened, own))).unwrap_or_default();
            };
            self.subtitles.start(helper, film, hear);
        }
    }

    /// Goes so many tracks on, if there are others. After the last comes the first. Before it is known which there are, that is
    /// kept until then.
    fn next_track(&mut self, program: &Program<Message>, by: u8) {
        let Some(own) = &mut self.track else {
            self.early = self.early.saturating_add(by);
            return;
        };
        let next = own.number.saturating_add(by).checked_rem(own.count).unwrap_or(0);
        if next == own.number {
            return;
        }
        // Even if that one breaks, the one after it can be had.
        (own.number, own.language) = (next, None);
        self.pace.seek_sound();
        self.listen(program, Some(next));
    }

    /// Looks for a track, or for the one that is meant for all. What was heard is over.
    fn listen(&mut self, program: &Program<Message>, track: Option<u8>) {
        let (helper, film) = self.source.clone();
        let open = move || Listener::new(helper, film, track, PATIENCE_FOR_SOUND);
        self.voices = self.voices.saturating_add(1);
        let number = self.voices;
        let proxy = program.proxy();
        // Once the window is gone nobody listens, and nobody needs to.
        let hear = move |news| proxy.send(Message::Sound(number, news)).unwrap_or_default();
        // With no thread to be had, the film is silent.
        self.voice = Voice::start(open, users_server, hear).ok();
        if self.voice.is_none() {
            self.pace.end_sound(Time::now().nanos());
        }
    }

    fn hear_sound(&mut self, program: &mut Program<Message>, news: News) -> Result<(), UiError> {
        let now = Time::now().nanos();
        self.hearing = match news {
            News::Found(_) | News::Heard { .. } | News::Next { .. } | News::Partial => {
                Hearing::Sound
            }
            News::Unheard => Hearing::Unheard,
            News::Over(why) => Hearing::None(why),
        };
        match news {
            News::Found(track) => {
                self.track = Some(track);
                self.is_partial = false;
                self.pace.find_sound();
                self.offer_next();
                match std::mem::take(&mut self.early) {
                    0 => {}
                    by => self.next_track(program, by),
                }
            }
            News::Heard { number, line } => self.pace.hear(number, line),
            News::Next { number, track, line } => self.go_on(program, (number, track, line))?,
            News::Unheard => self.pace.hear_nothing(now),
            News::Partial => self.is_partial = true,
            News::Over(_) => self.pace.end_sound(now),
        }
        // One may have waited for this.
        self.show_next(program)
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
                self.coming.take_if(|own| own.0 == buffer);
                self.want();
                Ok(())
            }
            FilmNews::Refused(buffer) => {
                self.free.push(buffer);
                self.coming.take_if(|own| own.0 == buffer);
                let why = "the X server takes no pictures from memory, as on a remote display";
                self.fail(program, why)
            }
            FilmNews::Shown { buffer, .. } => {
                // It may be the last one of the film before.
                let Some((_, at)) = self.coming.take_if(|own| own.0 == buffer) else {
                    return Ok(());
                };
                self.begin_sound(program);
                self.subtitles.see(at);
                self.set_subtitles(program)?;
                self.show_next(program)
            }
        }
    }
}

/// The same buffer for the helper.
fn buffer_of(buffer: Buffer) -> Option<capstan_talk::Buffer> {
    capstan_talk::Buffer::new(u8::try_from(buffer.number()).ok()?)
}

/// The keys of the window with what is known of the film.
fn about_key(own: Key, is_with_ctrl: bool) -> Option<Message> {
    if own == Key::Char('c') && is_with_ctrl {
        Some(Message::Copy(false))
    } else {
        matches!(own, Key::Escape | Key::Char('i' | 'q')).then_some(Message::About)
    }
}

impl App for Player {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        _from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        self.act(program, message)?;
        // Whatever it was, there may be room now for the next picture. After the last one comes the next film.
        if self.roll() {
            self.open(program, true)?;
        }
        // And what is heard goes with what is seen, by the one rule for both.
        if let Some(voice) = &self.voice {
            voice.want(self.pace.sound());
            voice.set_share(self.volume.share());
        }
        self.set_said(program)
    }
}

impl Player {
    /// Some seconds on, or back.
    fn leap(&mut self, program: &mut Program<Message>, is_forward: bool) -> Result<(), UiError> {
        let at = self.seeker.at().nanos();
        let to = if is_forward { at.saturating_add(LEAP) } else { at.saturating_sub(LEAP) };
        self.go(program, Offset::from_nanos(to), Way::Jump)
    }

    /// To the whole screen, or back.
    fn fullscreen(&mut self, program: &mut Program<Message>) -> Result<(), UiError> {
        if let Some((ui, _)) = self.window(program)? {
            ui.set_fullscreen(!ui.is_fullscreen());
        }
        Ok(())
    }

    fn act(&mut self, program: &mut Program<Message>, message: Message) -> Result<(), UiError> {
        if let Message::Shuttle(own) = &message {
            self.pace.set_held(matches!(own, Shuttling::Pressed(_) | Shuttling::Dragged(_)));
        }
        match message {
            Message::Play => self.play(program),
            Message::Turn(is_back) => self.turn(program, is_back),
            Message::Scales(other) => {
                self.rescale(other);
                Ok(())
            }
            Message::About => {
                self.ask_about(program);
                Ok(())
            }
            Message::Known(opened, told, moment) if opened == self.opened => {
                self.show_about(program, &told, moment)
            }
            Message::Film(is_next) => self.open(program, is_next),
            Message::Skip(opened) if self.broken == Some(opened) && self.pace.is_on() => {
                self.open(program, true)
            }
            Message::Copy(is_all) => self.in_about(program, |ui, own| about::copy(ui, own, is_all)),
            Message::AboutRow(part) => {
                self.in_about(program, |ui, own| about::open_menu(ui, own, part, Message::Copy))
            }
            Message::AboutGone => {
                self.about = about::Page::Closed;
                Ok(())
            }
            Message::Quit => {
                self.quit(program);
                Ok(())
            }
            Message::Volume(is_louder) => {
                self.volume.step(is_louder);
                Ok(())
            }
            Message::Slide(
                Shuttling::Pressed(to)
                | Shuttling::Dragged(to)
                | Shuttling::Released(to)
                | Shuttling::Stepped(to),
            ) => {
                self.volume.set(to);
                Ok(())
            }
            Message::Mute => {
                self.volume.mute();
                Ok(())
            }
            Message::Helper(opened, event) if opened == self.opened => self.hear(program, event),
            Message::Late if self.shown.is_none() => {
                self.say(program, Some("Looking for the picture"))
            }
            Message::Screen(news) => self.hear_screen(program, news),
            Message::Sound(number, news) if number == self.voices => self.hear_sound(program, news),
            Message::Subtitles(Texts::News(opened, _)) if opened != self.opened => Ok(()),
            Message::Subtitles(own) => self.hear_subtitles(program, own),
            Message::NextTrack => {
                self.next_track(program, 1);
                Ok(())
            }
            // Some of these are of a film before this one.
            Message::Late
            | Message::Known(..)
            | Message::Skip(_)
            | Message::Helper(..)
            | Message::Sound(..)
            | Message::Shuttle(Shuttling::Cancelled)
            | Message::Slide(Shuttling::Cancelled) => Ok(()),
            Message::Shuttle(
                Shuttling::Pressed(to)
                | Shuttling::Dragged(to)
                | Shuttling::Released(to)
                | Shuttling::Stepped(to),
            ) => self.go(program, time(to), Way::Jump),
            Message::Stills(own) => {
                (self.strip.size, self.strip.left) = (own.size, own.times.into());
                self.want_still();
                Ok(())
            }
            Message::Step(is_forward) => self.step(program, is_forward),
            Message::Leap(is_forward) => self.leap(program, is_forward),
            Message::Scroll(far) => {
                let at = self.seeker.at().nanos().saturating_add_signed(far);
                self.go(program, Offset::from_nanos(at), Way::Jump)
            }
            Message::Begin => self.go(program, Offset::default(), Way::Jump),
            Message::End => self.go(program, Offset::from_nanos(u64::MAX), Way::Jump),
            Message::Ask(digit) => self.ask(program, digit),
            Message::Typed => self.go_typed(program),
            Message::Leave => self.leave(program),
            Message::Fullscreen => self.fullscreen(program),
            Message::Rest(is_hidden) => match self.window(program)? {
                Some((ui, own)) => ui.set_visible(own.controls, !is_hidden),
                None => Ok(()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use paranoid_ui::theme::CLASSIC;
    use paranoid_ui::{Fonts, TextSize};

    use super::*;

    #[test]
    fn a_driver_runs_only_where_it_is_asked_for() {
        let of = |decode| chip(decode, Path::new("/a/capstan-helper"));
        assert_eq!(of(Decode::Cpu), None);
        assert_eq!(of(Decode::Auto), Some(("/a/capstan-chip".into(), When::Slow)));
        assert_eq!(of(Decode::Gpu), Some(("/a/capstan-chip".into(), When::AtOnce)));
    }

    /// The one for newer processors only where there is such a processor, and only if it was installed.
    #[test]
    fn the_helper_suits_the_processor() {
        let folder = env::temp_dir().join(format!("capstan-helpers-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let own = folder.join("capstan");
        let name = |is_newer| helper_beside(&own, is_newer).file_name().unwrap().to_owned();
        assert_eq!([name(true), name(false)], [HELPER, HELPER]);
        std::fs::write(folder.join(NEWER_HELPER), "").unwrap();
        assert_eq!([name(true), name(false)], [NEWER_HELPER, HELPER]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// A player of these files without a screen, that has heard how large the first is. (No program reads any of them.)
    fn unseen(films: &[&str]) -> (Program<Message>, Player) {
        let films: Rc<[PathBuf]> = films.iter().map(PathBuf::from).collect();
        let list = List {
            films: Rc::clone(&films),
            helper: "/bin/false".into(),
            decode: Decode::Cpu,
            buffers: Rc::new(Buffers::new().unwrap()),
            failed: Rc::default(),
        };
        let keeper = Keeper::start(list.setup(&films[0]).unwrap(), |_| ()).unwrap();
        let fonts = Fonts::system("sans-serif", TextSize::pixels(13)).unwrap();
        let mut program = Program::new(fonts, CLASSIC).unwrap();
        let mut own = Player::new(list, films[0].clone(), keeper, Offset::default(), false);
        let size = capstan_talk::Size::new(1920, 1080).unwrap();
        let film = Event::Film { size, length: Offset::from_nanos(1), drawn_of: None };
        own.act(&mut program, Message::Helper(0, film)).unwrap();
        (program, own)
    }

    /// Else the first picture of a film larger than the screen is made twice: as large as the film, and then as the window.
    #[test]
    fn the_window_opens_before_the_first_picture_is_made() {
        let (program, own) = unseen(&["a film"]);
        assert!(own.asked.is_some());
        assert_eq!(program.windows().len(), 1);
    }

    /// Each that is lost is one less for all films after it, until none can be seen.
    #[test]
    fn the_buffer_of_a_picture_that_is_being_made_goes_to_the_next_film() {
        let (mut program, mut own) = unseen(&["a film", "another"]);
        assert!(own.asked.is_some() && own.free.len() < Buffer::ALL.len());
        own.open(&mut program, true).unwrap();
        assert_eq!((own.place, own.asked), (1, None));
        let mut free: Vec<_> = own.free.iter().map(|own| own.number()).collect();
        free.sort_unstable();
        assert_eq!(free, Buffer::ALL.map(Buffer::number));
    }

    /// A swipe of an inch, in the many small parts that a touchpad sends it in; and a step of a wheel.
    #[test]
    fn an_inch_is_fifteen_seconds_and_a_step_five() {
        let inch = |is_slow| (0..1369).map(|_| scrolled(2, true, is_slow)).sum::<i64>();
        assert_eq!((inch(false) / 1_000_000_000, inch(true) / 100_000_000), (15, 15));
        assert!(LEAP.cast_signed() - scrolled(120, false, false) < 1000);
        assert!(scrolled(-1, true, true) < 0 && scrolled(-1, false, false) < 0);
    }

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
