//! Whatever a helper does, the player hears of it in time and goes on.

#![expect(clippy::unwrap_used, reason = "in a test, a panic is the report")]

use std::fs::{self, File};
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use capstan_keeper::{Broken, Event, Keeper, Setup, When, Why};
use capstan_talk::{Buffer, Glimpse, Quarters, Reason, Scales, Size, Which, Wish};
use capstan_time::Offset;
use rustix::fs::MemfdFlags;

/// How long the helpers of these tests may be silent.
const PATIENCE: Duration = Duration::from_millis(400);

/// Longer than anything here may take.
const LONG: Duration = Duration::from_secs(10);

struct Player {
    keeper: Option<Keeper>,
    heard: Receiver<Event>,
    buffers: [File; 4],
    folder: PathBuf,
    case: String,
}

impl Player {
    fn new(case: &str) -> Self {
        Self::lent(case, None)
    }

    fn lent(case: &str, chip: Option<(PathBuf, When)>) -> Self {
        /// Two players of one case would share a folder without it.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("capstan-{}-{number}-{case}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).unwrap();
        let film = folder.join(case);
        fs::write(&film, "film").unwrap();
        let program = env!("CARGO_BIN_EXE_capstan-keeper-proof").into();
        let buffers =
            [0; 4].map(|_| File::from(rustix::fs::memfd_create("b", MemfdFlags::CLOEXEC).unwrap()));
        let theirs = buffers.each_ref().map(|own| OwnedFd::from(own.try_clone().unwrap()));
        let (say, heard) = channel();
        let setup = Setup { program, film, chip, buffers: theirs, patience: PATIENCE };
        let keeper = Keeper::start(setup, move |event| say.send(event).unwrap_or(())).unwrap();
        Self { keeper: Some(keeper), heard, buffers, folder, case: case.to_owned() }
    }

    /// One that has heard what the film is.
    fn with_film(case: &str) -> Self {
        let own = Self::new(case);
        assert_eq!(own.hear(), film());
        own
    }

    fn hear(&self) -> Event {
        self.heard.recv_timeout(LONG).unwrap()
    }

    fn want(&self, number: u64) {
        self.keeper.as_ref().unwrap().want(wish(number));
    }

    fn helpers(&self) -> u64 {
        fs::metadata(self.folder.join(&self.case).with_extension("count")).unwrap().len()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        drop(self.keeper.take());
        // That does not wait for the helper to end, which may still be writing that it was started.
        let begun = Instant::now();
        while let Err(error) = fs::remove_dir_all(&self.folder) {
            assert!(begun.elapsed() < LONG, "{error}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn film() -> Event {
    Event::Film {
        size: Size::new(100, 50).unwrap(),
        length: Offset::from_nanos(1_000),
        drawn_of: None,
    }
}

fn wish(number: u64) -> Wish {
    let buffer = Buffer::new(u8::try_from(number % 4).unwrap()).unwrap();
    let (at, size) = (Offset::from_nanos(15), Size::new(8, 4).unwrap());
    Wish {
        number,
        at,
        which: Which::Exact,
        buffer,
        size,
        turn: Quarters::default(),
        scales: Scales::default(),
        shown: None,
    }
}

fn shown(number: u64) -> Event {
    let Wish { buffer, size, .. } = wish(number);
    Event::Shown {
        number,
        buffer,
        size,
        from: Offset::from_nanos(10),
        until: Offset::from_nanos(20),
    }
}

#[test]
fn a_wish_is_answered_in_its_buffer() {
    let player = Player::with_film("good");
    for number in 1..=8 {
        player.want(number);
        assert_eq!(player.hear(), shown(number));
        let mut bytes = [0; 8];
        let buffer = &player.buffers[usize::try_from(number % 4).unwrap()];
        buffer.read_exact_at(&mut bytes, 0).unwrap();
        assert_eq!(u64::from_le_bytes(bytes), number);
    }
    assert_eq!(player.helpers(), 1);
}

#[test]
fn the_same_picture_is_believed_only_where_one_is_shown() {
    let player = Player::with_film("same");
    let shown = Some(Offset::from_nanos(10));
    player.keeper.as_ref().unwrap().want(Wish { shown, ..wish(1) });
    assert_eq!(player.hear(), Event::Same { number: 1 });
    assert_eq!(player.helpers(), 1);
}

#[test]
fn a_wish_made_before_the_film_is_known_is_kept() {
    let player = Player::new("good");
    player.want(1);
    assert_eq!((player.hear(), player.hear()), (film(), shown(1)));
}

/// However it breaks over a wish, the next helper answers it and the player notices nothing.
#[test]
fn a_helper_that_breaks_once_is_replaced_unseen() {
    for case in ["aborts", "opens_a_file", "ends", "hangs", "half_an_answer", "nonsense"] {
        let player = Player::with_film(&format!("{case}_once"));
        player.want(1);
        assert_eq!(player.hear(), shown(1), "{case}");
        assert_eq!(player.helpers(), 2, "{case}");
    }
}

/// It may be the driver that hangs, or what it made that was wrong. The film goes on without it, and nobody notices.
#[test]
fn a_helper_that_breaks_with_the_graphics_processor_is_replaced_by_one_without() {
    // One that ends at once, as it is told nothing, and one that is not there.
    for program in [env!("CARGO_BIN_EXE_capstan-keeper-proof"), "/none"] {
        for (case, helpers) in [("good", 1), ("hangs_lent", 2), ("aborts_lent", 2)] {
            let player = Player::lent(case, Some((program.into(), When::AtOnce)));
            assert_eq!(player.hear(), film(), "{case}");
            for number in 1..=8 {
                player.want(number);
                if number == 1 && helpers == 2 {
                    assert_eq!(player.hear(), Event::Alone, "{case}");
                }
                assert_eq!(player.hear(), shown(number), "{case}");
            }
            assert_eq!(player.helpers(), helpers, "{case}");
        }
    }
}

/// The program with the driver runs once the helper says that it is too slow, and not before. Where nothing waits for that, it is nonsense.
#[test]
fn a_driver_waits_until_the_helper_is_too_slow() {
    let folder = std::env::temp_dir().join(format!("capstan-driver-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let (driver, ran) = (folder.join("driver"), folder.join("driver.ran"));
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_capstan-keeper-proof"), &driver).unwrap();
    // Helpers that break without having asked for it are no reason to do without it, or to say so.
    for case in ["good", "aborts_once"] {
        let player = Player::lent(case, Some((driver.clone(), When::Slow)));
        assert_eq!(player.hear(), film(), "{case}");
        for number in 1..=3 {
            player.want(number);
            assert_eq!(player.hear(), shown(number), "{case}");
        }
        drop(player);
        assert!(!ran.exists(), "{case}");
    }
    let player = Player::lent("too_slow", Some((driver.clone(), When::Slow)));
    assert_eq!(player.hear(), film());
    player.want(1);
    assert_eq!(player.hear(), shown(1));
    assert!(!ran.exists());
    player.want(2);
    assert_eq!(player.hear(), shown(2));
    let begun = Instant::now();
    while !ran.exists() {
        assert!(begun.elapsed() < LONG, "it was never started");
        std::thread::sleep(Duration::from_millis(5));
    }
    let player = Player::lent("too_slow", Some((driver, When::AtOnce)));
    assert_eq!(player.hear(), film());
    player.want(2);
    let why = Why::Broke(Broken::Nonsense);
    assert_eq!((player.hear(), player.hear()), (Event::Alone, Event::None { number: 2, why }));
    fs::remove_dir_all(&folder).unwrap();
}

/// The helper says so where it has the graphics processor. Where it has none that is nonsense.
#[test]
fn that_the_graphics_processor_does_nothing_is_heard() {
    let player = Player::lent("alone", Some(("/none".into(), When::AtOnce)));
    assert_eq!(player.hear(), film());
    player.want(1);
    assert_eq!((player.hear(), player.hear()), (Event::Alone, shown(1)));
    assert_eq!(player.helpers(), 1);
    let player = Player::with_film("alone");
    player.want(1);
    let why = Why::Broke(Broken::Nonsense);
    assert_eq!(player.hear(), Event::None { number: 1, why });
}

/// However often it is said that there is more to see, the player hears it once for each picture; and never of a film that has pictures.
#[test]
fn that_there_is_more_to_see_is_heard_once_for_a_picture() {
    let player = Player::new("drawn");
    assert!(matches!(player.hear(), Event::Film { drawn_of: Some(_), .. }));
    for number in 1..=3 {
        player.want(number);
        assert_eq!((player.hear(), player.hear()), (shown(number), Event::More));
    }
    assert_eq!(
        (player.heard.recv_timeout(PATIENCE), player.helpers()),
        (Err(RecvTimeoutError::Timeout), 1)
    );
    let player = Player::with_film("more_of_a_film");
    player.want(1);
    assert_eq!(player.hear(), shown(1));
    player.want(2);
    assert_ne!(player.hear(), Event::More);
    assert!(player.helpers() > 1);
}

#[test]
fn a_wish_that_breaks_every_helper_is_given_up_and_in_the_end_the_film() {
    for (case, how) in [
        ("aborts", Broken::Ended),
        ("opens_a_file", Broken::Ended),
        ("ends", Broken::Ended),
        ("hangs", Broken::Hung),
        ("half_an_answer", Broken::Hung),
        ("never_reads", Broken::Hung),
        ("nonsense", Broken::Nonsense),
        ("a_wish_never_made", Broken::Nonsense),
        ("another_buffer", Broken::Nonsense),
        ("another_size", Broken::Nonsense),
        ("same", Broken::Nonsense),
    ] {
        let player = Player::with_film(case);
        player.want(1);
        assert_eq!(player.hear(), Event::None { number: 1, why: Why::Broke(how) }, "{case}");
        // The next one may have begun by now.
        assert!((2..=3).contains(&player.helpers()), "{case}");
        player.want(2);
        assert_eq!(player.hear(), Event::Over(Why::Broke(how)), "{case}");
        assert_eq!(player.helpers(), 4, "{case}");
        // The thread has ended, and nothing more can come.
        assert_eq!(player.heard.recv_timeout(LONG), Err(RecvTimeoutError::Disconnected), "{case}");
    }
}

#[test]
fn a_helper_that_never_begins_is_the_end() {
    for (case, how) in [
        ("ends_first", Broken::Ended),
        ("hangs_first", Broken::Hung),
        ("nonsense_first", Broken::Nonsense),
        ("picture_first", Broken::Nonsense),
        ("not_locked_in", Broken::NotLockedIn),
    ] {
        let player = Player::new(case);
        assert_eq!(player.hear(), Event::Over(Why::Broke(how)), "{case}");
        assert_eq!(player.helpers(), 4, "{case}");
    }
}

#[test]
fn a_film_does_not_become_another() {
    let player = Player::with_film("another_film_later");
    player.want(1);
    let why = Why::Broke(Broken::Nonsense);
    assert_eq!(player.hear(), Event::None { number: 1, why });
    let player = Player::with_film("film_twice");
    assert_eq!(player.hear(), Event::Over(why));
}

#[test]
fn what_the_helper_says_of_the_film_is_passed_on() {
    let player = Player::new("no_film");
    assert_eq!(player.hear(), Event::Over(Why::Said(Reason::NoFilm)));
    let player = Player::with_film("damaged");
    for number in 1..=8 {
        player.want(number);
        assert_eq!(player.hear(), Event::None { number, why: Why::Said(Reason::Damaged) });
    }
    assert_eq!(player.helpers(), 1);
}

fn ask_glimpse(player: &Player, number: u64) -> Event {
    let (at, size) = (Offset::from_nanos(5), Size::new(8, 4).unwrap());
    player.keeper.as_ref().unwrap().glimpse(Glimpse::new(number, at, size).unwrap());
    player.hear()
}

#[test]
fn a_glimpse_comes_with_its_pixels() {
    let player = Player::with_film("good");
    for number in 1..=3 {
        let pixels = Some(vec![u8::try_from(number).unwrap(); 8 * 4 * 4]);
        assert_eq!(ask_glimpse(&player, number), Event::Glimpse { number, pixels });
        player.want(number);
        assert_eq!(player.hear(), shown(number));
    }
    assert_eq!(player.helpers(), 1);
}

/// However the helper breaks over one, the film goes on, and no other helper is risked.
#[test]
fn a_film_does_not_end_over_a_glimpse() {
    for (case, helpers) in [
        ("glimpse_aborts", 2),
        ("glimpse_hangs", 2),
        ("glimpse_never_asked", 2),
        ("glimpse_is_empty", 1),
    ] {
        let player = Player::with_film(case);
        for number in 1..=8 {
            if case == "glimpse_hangs" {
                // One that hangs is found as soon as a picture is wanted.
                let (at, size) = (Offset::from_nanos(5), Size::new(8, 4).unwrap());
                let own = Glimpse::new(number, at, size).unwrap();
                player.keeper.as_ref().unwrap().glimpse(own);
                std::thread::sleep(PATIENCE / 8);
                player.want(number);
                assert_eq!(player.hear(), Event::Glimpse { number, pixels: None });
            } else {
                assert_eq!(ask_glimpse(&player, number), Event::Glimpse { number, pixels: None });
                player.want(number);
            }
            assert_eq!(player.hear(), shown(number), "{case} {number}");
        }
        assert_eq!(player.helpers(), helpers, "{case}");
    }
}

/// 600 ms, which is more than the patience: but it says that it is at work.
#[test]
fn a_helper_that_is_busy_is_left_alone() {
    let player = Player::with_film("slow");
    player.want(1);
    assert_eq!(player.hear(), shown(1));
    assert_eq!(player.helpers(), 1);
}

#[test]
fn a_helper_with_nothing_to_do_may_be_silent() {
    let player = Player::with_film("good");
    assert_eq!(player.heard.recv_timeout(PATIENCE * 2), Err(RecvTimeoutError::Timeout));
    player.want(1);
    assert_eq!(player.hear(), shown(1));
    assert_eq!(player.helpers(), 1);
}

/// As a dragged shuttle does it. Only the last has to be answered, and wanting never waits, though
/// nobody reads.
#[test]
fn many_wishes_wait_for_nobody_and_the_last_is_answered() {
    for (case, answered) in [("good", true), ("never_reads", false)] {
        let player = Player::with_film(case);
        let begun = Instant::now();
        for number in 1..=20_000 {
            player.want(number);
        }
        assert!(begun.elapsed() < Duration::from_secs(1), "{case}: {:?}", begun.elapsed());
        while answered && player.hear() != shown(20_000) {}
    }
}

#[test]
fn no_program_is_the_end() {
    let buffers = [0; 4].map(|_| rustix::fs::memfd_create("b", MemfdFlags::CLOEXEC).unwrap());
    let (say, heard) = channel();
    let setup = Setup {
        program: "/none".into(),
        film: "/none".into(),
        chip: None,
        buffers,
        patience: PATIENCE,
    };
    let keeper = Keeper::start(setup, move |event| say.send(event).unwrap_or(())).unwrap();
    assert_eq!(heard.recv_timeout(LONG).unwrap(), Event::Over(Why::NotStarted));
    // It does nothing, and does not fail.
    keeper.want(wish(1));
}

/// How many helpers run for a film, by what the system says of all processes.
fn running(film: &Path) -> usize {
    let all = fs::read_dir("/proc").unwrap().filter_map(Result::ok);
    all.filter(|own| {
        let line = fs::read(own.path().join("cmdline")).unwrap_or_default();
        String::from_utf8_lossy(&line).split('\0').nth(1) == film.to_str()
    })
    .count()
}

/// Waits until that is so many.
fn await_running(player: &Player, count: usize) {
    let film = player.folder.join(&player.case);
    let running = || running(&film);
    let begun = Instant::now();
    while running() != count {
        assert!(begun.elapsed() < LONG, "{} run", running());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Though it hangs, and the player lives on.
#[test]
fn a_helper_that_is_replaced_is_gone() {
    let player = Player::with_film("hangs_once");
    player.want(1);
    assert_eq!((player.hear(), player.helpers()), (shown(1), 2));
    await_running(&player, 1);
}

/// The helper and the thread are gone soon after, though the helper hangs.
#[test]
fn a_keeper_that_is_dropped_ends_its_helper() {
    let mut player = Player::with_film("never_reads");
    await_running(&player, 1);
    let begun = Instant::now();
    drop(player.keeper.take());
    assert!(begun.elapsed() < PATIENCE / 4);
    assert_eq!(player.heard.recv_timeout(LONG), Err(RecvTimeoutError::Disconnected));
    await_running(&player, 0);
}

/// They write to the same buffers. The first keeper takes its time here, as its thread may on a busy machine.
#[test]
fn the_helper_of_one_film_is_gone_before_that_of_the_next_begins() {
    let mut player = Player::new("good");
    let (one, next) = (player.folder.join("good"), player.folder.join("good_once"));
    fs::write(&next, "film").unwrap();
    let setup = |film: &Path| Setup {
        program: env!("CARGO_BIN_EXE_capstan-keeper-proof").into(),
        film: film.into(),
        chip: None,
        buffers: player.buffers.each_ref().map(|own| OwnedFd::from(own.try_clone().unwrap())),
        patience: PATIENCE,
    };
    drop(player.keeper.take());
    let (say, heard) = channel();
    let slow = move |event| {
        say.send(event).unwrap_or(());
        std::thread::sleep(PATIENCE);
    };
    let mut first = Keeper::start(setup(&one), slow).unwrap();
    assert_eq!(heard.recv_timeout(LONG).unwrap(), film());
    assert!(running(&one) > 0);
    let (say, heard) = channel();
    let left = move |event| say.send((event, running(&one))).unwrap_or(());
    let second = first.follow(setup(&next), left).unwrap();
    assert_eq!(heard.recv_timeout(LONG).unwrap(), (film(), 0));
    // The first is over, and the second goes on without it.
    first.want(wish(1));
    drop(first);
    second.want(wish(2));
    assert_eq!(heard.recv_timeout(LONG).unwrap(), (shown(2), 0));
}
