//! A real sound server, with a device that nobody hears, and what it was given recorded: it is the sound of
//! the film, from the place that was wanted, and at the time that was said.
//!
//! The sound of these tests says itself where it is from: the bits of each sample are its place in the film.

#![expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "in a test, a panic is the report"
)]

use std::fs;
use std::io::{self, Read as _};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use capstan_keeper::Why;
use capstan_sound::{Line, News, Run, Source, Voice};
use capstan_talk::{BLOCK, Rate, Reason, Track};
use capstan_time::Offset;
use rustix::time::{ClockId, clock_gettime};

const LONG: Duration = Duration::from_secs(20);
const RATE: u32 = 48_000;
const MS: u64 = 1_000_000;

/// The clock that lines are told by.
fn now() -> u64 {
    let now = clock_gettime(ClockId::Monotonic);
    u64::try_from(now.tv_sec).unwrap() * 1_000_000_000 + u64::try_from(now.tv_nsec).unwrap()
}

/// The bits of a half. Whatever is in the 23 lowest makes it a number from there to 1.
const HALF: u32 = 0x3F00_0000;

/// From this sample on it says that some of it is missing: a minute on.
const PARTIAL: u64 = 60_000 * PER_MS;

struct Counting {
    track: Track,
    /// What its first sample says.
    first: u64,
    /// No more after this sample.
    until: u64,
    is_partial: bool,
}

/// What the source says that it is.
fn track() -> Track {
    let rate = Rate::new(RATE).unwrap();
    Track { rate, number: 0, count: 1, language: None, is_alone: true }
}

impl Counting {
    fn of(track: Track, first: u64) -> Self {
        Self { track, first, until: NO_END, is_partial: false }
    }
}

impl Source for Counting {
    fn track(&mut self) -> Result<Track, Why> {
        Ok(self.track)
    }

    fn block(&mut self, from: u64) -> Result<Vec<f32>, Why> {
        if from > self.until {
            return Err(Why::Said(Reason::Damaged));
        }
        let own = |at| [f32::from_bits(HALF | u32::try_from(self.first + at).unwrap()); 2];
        self.is_partial |= from > PARTIAL;
        Ok((from..).take(BLOCK).flat_map(own).collect())
    }

    fn is_partial(&self) -> bool {
        self.is_partial
    }
}

/// The sample that this one says it is. None for silence.
fn place(own: f32) -> Option<u64> {
    (own.abs() > 0.0).then(|| {
        assert!((0.5..1.0).contains(&own), "{own} is not of the film");
        u64::from(own.to_bits() ^ HALF)
    })
}

/// A server in a folder of its own, which is gone with the test.
struct Server {
    folder: PathBuf,
    child: Option<Child>,
}

impl Server {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("capstan-voice-{}-{name}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let mut own = Self { folder, child: None };
        own.start();
        own
    }

    fn socket(&self) -> PathBuf {
        self.folder.join("pulse/native")
    }

    fn start(&mut self) {
        fs::create_dir_all(self.folder.join("pulse")).unwrap();
        let socket = self.socket();
        let child = Command::new("pulseaudio")
            .args(["-n", "--daemonize=no", "--use-pid-file=no", "--exit-idle-time=-1"])
            .args(["--disable-shm=yes", "--log-level=error"])
            .arg(format!(
                "--load=module-native-protocol-unix socket={} auth-anonymous=1",
                socket.display()
            ))
            .arg("--load=module-null-sink sink_name=none format=float32le rate=48000 channels=2")
            .env("HOME", &self.folder)
            .env("XDG_RUNTIME_DIR", &self.folder)
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.child = Some(child);
        let begun = Instant::now();
        while !socket.exists() {
            assert!(begun.elapsed() < LONG, "the server does not start");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn signal(&self, name: &str) {
        let id = self.child.as_ref().unwrap().id().to_string();
        assert!(Command::new("kill").args([name, &id]).status().unwrap().success());
    }

    fn kill(&mut self) {
        let mut child = self.child.take().unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        fs::remove_file(self.socket()).unwrap();
    }

    /// What the device is given, from now on: each piece with the time at which it came. The device takes pieces as
    /// long as the recorder wants them.
    fn record(&self, ms: u32) -> Recorder {
        let mut child = Command::new("parec")
            .args(["--device=none.monitor", "--format=float32le", "--rate=48000", "--channels=2"])
            .args([&format!("--latency-msec={ms}"), "--raw"])
            .env("PULSE_SERVER", format!("unix:{}", self.socket().display()))
            .env("HOME", &self.folder)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut from = child.stdout.take().unwrap();
        let (say, heard) = channel();
        thread::spawn(move || {
            let mut rest = Vec::new();
            let mut bytes = [0; 4096];
            while let Ok(count @ 1..) = from.read(&mut bytes) {
                let time = now();
                rest.extend(bytes.iter().take(count));
                let (all, more) = rest.as_chunks::<8>();
                let places = all.iter().map(|own| {
                    let [left, right] = [0, 4].map(|at| own.get(at..at + 4).unwrap());
                    assert_eq!(left, right);
                    place(f32::from_le_bytes(left.try_into().unwrap()))
                });
                let piece = (time, places.collect());
                rest = more.to_vec();
                if say.send(piece).is_err() {
                    return;
                }
            }
        });
        Recorder { child, heard }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.child.is_some() {
            self.kill();
        }
        fs::remove_dir_all(&self.folder).unwrap();
    }
}

struct Recorder {
    child: Child,
    heard: Receiver<(u64, Vec<Option<u64>>)>,
}

impl Recorder {
    /// The pieces from the first sound on, for some time.
    fn sound(&self, long: Duration) -> Vec<(u64, Vec<Option<u64>>)> {
        let mut all = Vec::new();
        let (asked, mut begun) = (Instant::now(), None);
        while begun.is_none_or(|own: Instant| own.elapsed() < long) {
            assert!(asked.elapsed() < LONG, "nothing is heard");
            let own = self.heard.recv_timeout(LONG).unwrap();
            if begun.is_none() && own.1.iter().all(Option::is_none) {
                continue;
            }
            begun.get_or_insert_with(Instant::now);
            all.push(own);
        }
        all
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}

/// A voice, and what it says.
struct Player {
    voice: Voice<Counting>,
    heard: Receiver<News>,
}

impl Player {
    fn new(server: &Server, until: u64) -> Self {
        let (say, heard) = channel();
        let open = move || Ok::<_, io::Error>(Counting { until, ..Counting::of(track(), 0) });
        let socket = server.socket();
        let find = move || Some(socket.clone());
        let voice = Voice::start(open, find, move |own| say.send(own).unwrap_or(())).unwrap();
        Self { voice, heard }
    }

    /// Another film to go on into after so many samples.
    fn offer(&self, film: u64, end: u64, track: Track, first: u64) {
        let end = Offset::from_nanos(end * 1_000_000_000 / u64::from(RATE));
        self.voice.offer(film, end, move || Ok(Counting::of(track, first)));
    }

    /// Until the next film is heard, or for some time.
    fn next(&self, long: Duration) -> Option<(u64, Line)> {
        let begun = Instant::now();
        while let Some(left) = long.checked_sub(begun.elapsed()) {
            if let Ok(News::Next { number, line, .. }) = self.heard.recv_timeout(left) {
                return Some((number, line));
            }
        }
        None
    }

    fn hear(&self) -> News {
        self.heard.recv_timeout(LONG).unwrap()
    }

    fn play(&self, number: u64, ms: u64) {
        self.voice.want(Some(Run { number, from: Offset::from_nanos(ms * MS), film: 0 }));
    }

    /// The next line of a run.
    fn line(&self, wanted: u64) -> Line {
        loop {
            if let News::Heard { number, line } = self.hear()
                && number == wanted
            {
                return line;
            }
        }
    }
}

/// Pieces so long, in milliseconds, that a server on a busy machine keeps up with them, without the priority that a
/// desktop gives it. (Of 10 ms it lost a quarter of the sound there, and of 200 nothing.)
const CALM: u32 = 100;

/// Samples in a millisecond.
const PER_MS: u64 = 48;

/// Never without its end.
const NO_END: u64 = u64::MAX;

#[test]
fn what_is_played_is_what_the_film_has_from_there_on() {
    let server = Server::new("exact");
    let recorder = server.record(CALM);
    let player = Player::new(&server, NO_END);
    assert_eq!(player.hear(), News::Found(track()));
    let mut before = 0..0;
    for (number, ms) in [(1, 0), (2, 61_500), (3, 3_250)] {
        player.play(number, ms);
        let wanted = ms * PER_MS;
        let heard = recorder.sound(Duration::from_millis(700));
        let all: Vec<u64> = heard.into_iter().flat_map(|own| own.1).flatten().collect();
        // The piece in which a run begins may have been recorded before that as the silence it was, or some of it. (That nothing is lost on this side: `what_goes_in_comes_out_in_whole_moments`.)
        let first =
            all.iter().position(|own| (wanted..=wanted + u64::from(CALM) * PER_MS).contains(own));
        let (last, own) = all.split_at(first.unwrap());
        assert!(own.len() > 300 * 48, "{}", own.len());
        // No sample is missing, there twice or changed.
        let from = *own.first().unwrap();
        assert!(own.iter().zip(from..).all(|(own, wanted)| *own == wanted), "run {number}");
        // The server may still have had some of the last run.
        assert!(last.iter().all(|own| before.contains(own)), "run {number}");
        before = wanted..wanted + 5_000 * PER_MS;
    }
}

/// What the first samples of the films after the first say.
const SECOND: u64 = 3_000_000;
/// See [`SECOND`].
const THIRD: u64 = 6_000_000;

/// Neither end is where a block ends, or a millisecond.
#[test]
fn a_film_goes_on_into_the_next_without_a_seam() {
    let server = Server::new("seam");
    let recorder = server.record(CALM);
    let player = Player::new(&server, NO_END);
    let (first, second) = (70_001, 250_003);
    player.offer(0, first, track(), SECOND);
    player.play(1, 0);
    let (number, line) = player.next(LONG).unwrap();
    // It is said of the next film, and soon.
    assert!(number == 1 && line.film.nanos() < 500 * MS, "{line:?}");
    assert!(player.voice.goes_on());
    player.voice.want(Some(Run { number, from: line.film, film: 1 }));
    assert!(!player.voice.goes_on());
    player.offer(1, second, track(), THIRD);
    let own = player.line(1).at(line.seen).nanos().abs_diff(line.film.nanos()) / MS;
    assert!(own < 40, "{own} ms from the line that was told first");
    assert!(player.next(LONG).is_some());
    let heard = recorder.sound(Duration::from_millis(300));
    let all: Vec<_> = heard.into_iter().flat_map(|own| own.1).skip_while(Option::is_none).collect();
    let from = all.first().copied().flatten().unwrap();
    let films = (from..first).chain((SECOND..).take(250_003)).chain(THIRD..);
    assert!(all.len() > 300_000, "{}", all.len());
    let wrong = all.iter().zip(films).position(|(own, wanted)| *own != Some(wanted));
    assert_eq!(wrong, None);
}

/// The next film was heard, but by then somebody had gone back.
#[test]
fn whoever_goes_elsewhere_stays_with_the_film() {
    let server = Server::new("back");
    let recorder = server.record(CALM);
    let player = Player::new(&server, NO_END);
    player.offer(0, 48_000, track(), SECOND);
    player.play(1, 0);
    assert!(player.next(LONG).is_some());
    player.play(2, 250);
    // And at the end of that it goes on into the next once more.
    assert!(player.next(LONG).is_some());
    let heard = recorder.sound(Duration::from_millis(200));
    let all: Vec<u64> = heard.into_iter().flat_map(|own| own.1).flatten().collect();
    let seams = all.windows(2).filter(|own| own[1] != own[0] + 1);
    let seams: Vec<_> = seams.map(|own| (own[0], own[1])).collect();
    let [one, (from, back), two] = seams[..] else { panic!("{seams:?}") };
    assert_eq!([one, two], [(47_999, SECOND); 2]);
    assert!(from >= SECOND && (12_000..12_000 + 48 * u64::from(CALM)).contains(&back), "{seams:?}");
}

/// It is as if nothing was offered.
#[test]
fn other_films_do_not_go_on_into_each_other() {
    let server = Server::new("other");
    let slow = Track { rate: Rate::new(44_100).unwrap(), ..track() };
    let seen = Track { is_alone: false, ..track() };
    for next in [slow, seen] {
        let player = Player::new(&server, NO_END);
        player.offer(0, 30_000, next, SECOND);
        player.play(1, 0);
        assert_eq!(player.next(Duration::from_millis(1_500)), None, "{next:?}");
        assert!(!player.voice.goes_on());
    }
}

/// It is said once, however long it goes on, and not of what is all there.
#[test]
fn that_some_of_it_is_missing_is_said_once() {
    let server = Server::new("partial");
    let player = Player::new(&server, NO_END);
    let count = |number, ms| {
        player.play(number, ms);
        let mut said = 0;
        for _ in 0..12 {
            said += u32::from(player.hear() == News::Partial);
        }
        said
    };
    assert_eq!([count(1, 1_000), count(2, 90_000), count(3, 91_000)], [0, 1, 0]);
}

/// A device that nobody hears says of itself when it would be heard. So this is what the server says, and not what an
/// ear would.
#[test]
fn the_time_that_is_said_is_the_time_it_is_heard() {
    let server = Server::new("time");
    let recorder = server.record(10);
    let player = Player::new(&server, NO_END);
    player.play(1, 5_000);
    let heard = recorder.sound(Duration::from_millis(1_500));
    let line = player.line(1);
    let off = heard.iter().filter_map(|(time, piece)| {
        let own = piece.last().copied().flatten()?;
        Some((own * MS / PER_MS).abs_diff(line.at(*time).nanos()))
    });
    let mut off: Vec<_> = off.collect();
    off.sort_unstable();
    // The middle one, as a busy machine reads some late. Mostly it is less than 10 ms.
    let own = off.get(off.len() / 2).unwrap() / MS;
    assert!(own <= 25, "{own} ms");
}

/// It is silent as soon as that is wanted, and it is the server that says so.
#[test]
fn it_stops_at_once() {
    let server = Server::new("stops");
    let recorder = server.record(CALM);
    let player = Player::new(&server, NO_END);
    player.play(1, 0);
    recorder.sound(Duration::from_millis(500));
    player.voice.want(None);
    let stopped = now();
    let heard = std::iter::from_fn(|| recorder.heard.recv_timeout(LONG).ok());
    let last = heard
        .take_while(|(time, _)| *time < stopped + 1_000 * MS)
        .filter(|(_, piece)| piece.iter().any(Option::is_some))
        .map(|(time, _)| (time - stopped.min(time)) / MS)
        .max();
    // What the device had already.
    assert!(last.unwrap_or(0) < 300, "{last:?} ms");
}

/// The film goes on without a server, and its sound comes back where the film is by then.
#[test]
fn a_server_that_goes_away_is_found_again() {
    let mut server = Server::new("lost");
    let player = Player::new(&server, NO_END);
    player.play(1, 0);
    assert_eq!(player.hear(), News::Found(track()));
    let before = player.line(1);
    server.kill();
    while player.hear() != News::Unheard {}
    server.start();
    // Said once, however often it was looked for. The next is of the new server.
    let News::Heard { number: 1, line } = player.hear() else { panic!("no sound again") };
    let (now, film) = (line.seen, line.film.nanos());
    let off = film.abs_diff(before.at(now).nanos()) / MS;
    // Behind by what it takes to begin anew.
    assert!(off < 600, "{off} ms");
    assert!(now - before.seen > 1_500 * MS, "it did not wait before it looked again");
}

#[test]
fn a_film_goes_on_without_any_server() {
    let mut server = Server::new("none");
    server.kill();
    let player = Player::new(&server, NO_END);
    player.play(1, 0);
    assert_eq!([player.hear(), player.hear()], [News::Found(track()), News::Unheard]);
    // Again for each run, as somebody may wait for it.
    player.play(2, 0);
    assert_eq!(player.hear(), News::Unheard);
    // For the folder.
    server.start();
}

#[test]
fn the_end_of_all_sound_is_said() {
    let server = Server::new("over");
    let player = Player::new(&server, 48_000);
    player.play(1, 0);
    let last = std::iter::from_fn(|| player.heard.recv_timeout(LONG).ok()).last();
    assert_eq!(last, Some(News::Over(Why::Said(Reason::Damaged))));
}

/// On a busy machine the server wakes late, and takes at once what it missed. It has enough in hand for that.
#[test]
fn a_server_that_wakes_late_is_not_heard() {
    let server = Server::new("late");
    let recorder = server.record(CALM);
    let player = Player::new(&server, NO_END);
    player.play(1, 0);
    recorder.sound(Duration::from_millis(500));
    for _ in 0..3 {
        server.signal("-STOP");
        thread::sleep(Duration::from_millis(250));
        server.signal("-CONT");
        let heard = recorder.sound(Duration::from_millis(600));
        let all: Vec<Option<u64>> = heard.into_iter().flat_map(|own| own.1).collect();
        let from = all.first().copied().flatten().unwrap();
        assert!(all.iter().zip(from..).all(|(own, wanted)| *own == Some(wanted)), "from {from}");
    }
}

/// Neither one that hangs while it plays, nor one that never answered at all.
#[test]
fn nobody_waits_for_ever_for_a_server() {
    let server = Server::new("hangs");
    let player = Player::new(&server, NO_END);
    player.play(1, 0);
    player.line(1);
    server.signal("-STOP");
    let begun = Instant::now();
    while player.hear() != News::Unheard {}
    assert!(begun.elapsed() < Duration::from_secs(6), "{:?}", begun.elapsed());
    // The one that is looked for next is the same, and it takes who comes and says nothing.
    player.play(2, 0);
    assert_eq!(player.hear(), News::Unheard);
    assert!(begun.elapsed() < Duration::from_secs(12), "{:?}", begun.elapsed());
    server.signal("-CONT");
    player.line(2);
}
