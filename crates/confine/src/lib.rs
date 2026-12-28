//! Locks a process in before it reads a film: `docs/plan.md`, section 3.
//!
//! Afterwards a call to the system that is not on the list kills the process. What glibc does
//! unasked, and would die of, is done beforehand or prevented: `docs/trials.md`.

mod filter;

use std::fs::File;
use std::os::fd::{BorrowedFd, RawFd};
use std::path::Path;
use std::time::Duration;
use std::{env, fmt, fs, io, panic, thread};

use rustix::fs::{FileType, Mode, OFlags};
use rustix::process::{DumpableBehavior, Resource, Rlimit, Signal};

/// A variable that whoever starts the process must set, and its value. With more pools of memory than
/// this, glibc would count the processors by reading a file. [`lock_in`] refuses to go on without it.
pub const ENVIRONMENT: (&str, &str) = ("GLIBC_TUNABLES", "glibc.malloc.arena_max=8");

/// Filters that [`lock_in`] turns on. A thread with fewer is not locked in.
const FILTERS: u32 = 2;

/// Blocks a thread allocates and frees so that glibc gives memory back once, and what each holds:
/// together over the 128 KiB from which on it does, each below the size that gets a mapping of its own.
const TRIAL_BLOCKS: usize = 8;
/// See [`TRIAL_BLOCKS`].
const TRIAL_BLOCK: usize = 100_000;

/// How often it is looked whether another thread has ended, and how long is waited in between: a
/// second in all, where some microseconds are usual.
const LOOKS: u32 = 20_000;
/// See [`LOOKS`].
const BETWEEN_LOOKS: Duration = Duration::from_micros(50);

/// All that a locked process can still reach.
#[derive(Debug, Clone, Copy)]
pub struct Reach<'a> {
    /// The socket to the player: read and written.
    pub talk: BorrowedFd<'a>,
    /// The film: read, at a place that is named each time.
    pub film: BorrowedFd<'a>,
    /// The frame buffers: written, at a place that is named each time.
    pub buffers: &'a [BorrowedFd<'a>],
    /// The program that has the driver of the graphics processor, for the one process that asks it for pictures.
    pub chip: Option<Chip<'a>>,
    /// The graphics processor, for the one process that has its driver: mapped, and told what a driver that has
    /// started still tells it. That is far more than the rest, and why no other process has it.
    /// By its number, as the driver opened it.
    pub device: Option<RawFd>,
}

/// What a process shares with the program that has a driver.
#[derive(Debug, Clone, Copy)]
pub struct Chip<'a> {
    /// The socket to it: read and written.
    pub talk: BorrowedFd<'a>,
    /// What it is to do: written, at a place that is named each time.
    pub work: BorrowedFd<'a>,
    /// What it made: read, at a place that is named each time.
    pub picture: BorrowedFd<'a>,
}

/// What a locked process can take of the machine, in bytes.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Address space, and so memory of its own.
    pub memory: u64,
    /// The length of a frame buffer. The buffers are memory that `memory` does not count, and writing
    /// behind the end of one makes it longer. Whoever tries to go beyond this is killed.
    pub buffer: u64,
}

/// Why a process is not locked in. It must end then.
#[derive(Debug)]
pub enum Error {
    /// [`ENVIRONMENT`] is not set.
    Environment,
    /// The system refused one of the steps, which is named.
    Refused(&'static str, io::Error),
    /// The filter could not be built or turned on.
    Filter(seccompiler::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Environment => write!(f, "{} is not {}", ENVIRONMENT.0, ENVIRONMENT.1),
            Self::Refused(step, error) => write!(f, "{step}: {error}"),
            Self::Filter(error) => write!(f, "the filter: {error}"),
        }
    }
}

impl std::error::Error for Error {}

/// Opens a film for reading, without waiting for whoever is at the other end of a pipe.
///
/// # Errors
/// As the system says, and where it is no regular file.
pub fn open_film(path: &Path) -> io::Result<File> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
    let film = rustix::fs::open(path, flags, Mode::empty())?;
    if FileType::from_raw_mode(rustix::fs::fstat(&film)?.st_mode) != FileType::RegularFile {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file"));
    }
    Ok(film.into())
}

/// Locks in this process, which may have one thread so far, for good.
///
/// It dies with the thread that started it. Threads that it makes later are locked in as well. Panics
/// are silent from here on, as the message would be written where nothing may be written any more.
///
/// # Errors
/// As [`Error`] says. The process may be locked in half, and must end.
pub fn lock_in(reach: &Reach<'_>, limits: Limits) -> Result<(), Error> {
    if env::var_os(ENVIRONMENT.0).is_none_or(|own| own != ENVIRONMENT.1) {
        return Err(Error::Environment);
    }
    panic::set_hook(Box::new(|_| {}));
    let refused = |step| move |error: rustix::io::Errno| Error::Refused(step, error.into());
    rustix::process::set_parent_process_death_signal(Some(Signal::KILL))
        .map_err(refused("dying with the player"))?;
    // No image of a crashed helper is stored: it would hold parts of the film, and takes long.
    rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable)
        .map_err(refused("leaving no core"))?;
    settle_glibc()?;
    let limit = |what, most, step| {
        let most = Rlimit { current: Some(most), maximum: Some(most) };
        rustix::process::setrlimit(what, most).map_err(refused(step))
    };
    limit(Resource::As, limits.memory, "the limit of memory")?;
    limit(Resource::Fsize, limits.buffer, "the limit of a buffer")?;
    filter::turn_on(reach).map_err(Error::Filter)
}

/// Has glibc do what it does once in a process and may not do later: a signal handler for the first
/// thread, and a look at how the system promises memory as a thread first gives some back.
fn settle_glibc() -> Result<(), Error> {
    let trial = || {
        let blocks: Vec<Vec<u8>> = (0..TRIAL_BLOCKS).map(|_| vec![1; TRIAL_BLOCK]).collect();
        // Seen from outside, or the compiler may leave out what nothing uses.
        drop(std::hint::black_box(blocks));
    };
    let first = thread::Builder::new()
        .spawn(trial)
        .map_err(|error| Error::Refused("a first thread", error))?;
    first.join().map_err(|_panic| Error::Refused("a first thread", io::ErrorKind::Other.into()))?;
    be_alone().map_err(|error| Error::Refused("being the only thread", error))
}

/// Waits until this is the only thread. One that was joined is still there for a moment, and as it
/// ends it gets no filter: the player would see a thread that is not locked in.
fn be_alone() -> io::Result<()> {
    for _ in 0..LOOKS {
        if fs::read_dir("/proc/self/task")?.count() == 1 {
            return Ok(());
        }
        thread::sleep(BETWEEN_LOOKS);
    }
    Err(io::ErrorKind::TimedOut.into())
}

/// Whether every thread of a process is locked in by [`lock_in`], as the system itself says.
///
/// # Errors
/// As the system says, for example because the process has ended.
pub fn is_locked_in(process: u32) -> io::Result<bool> {
    let mut threads = 0_usize;
    for thread in fs::read_dir(format!("/proc/{process}/task"))? {
        let status = fs::read_to_string(thread?.path().join("status"))?;
        let field = |name: &str| {
            let own = status.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?;
            own.trim().parse::<u32>().ok()
        };
        // 2 is a filter, and 1 only the oldest way, which has none.
        let filtered = field("Seccomp") == Some(2) && field("Seccomp_filters") >= Some(FILTERS);
        if !filtered || field("NoNewPrivs") != Some(1) {
            return Ok(false);
        }
        threads = threads.saturating_add(1);
    }
    Ok(threads > 0)
}
