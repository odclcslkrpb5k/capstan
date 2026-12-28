//! For the tests of capstan-confine: locks itself in, says `before`, does the one thing that is
//! named, and says `after`. `confine-proof CASE FILM`, with a socket as standard input.

use std::collections::HashMap;
use std::error::Error;
use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use std::{env, panic, process, thread};

use capstan_confine::Limits;
use rustix::fs::MemfdFlags;
use rustix::process::{Pid, Resource, Signal};

type Done = Result<(), Box<dyn Error>>;

/// Address space for the process: enough for 64 threads, less than `refused_allocation` asks for.
const LIMITS: Limits = Limits { memory: 2 << 30, buffer: 4096 };

fn main() -> Done {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [case, film] = arguments.as_slice() else { return Err("CASE FILM".into()) };
    let mut talk = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let film = capstan_confine::open_film(Path::new(film))?;
    let buffer = File::from(memory_file()?);
    let other = File::from(memory_file()?);
    let reach = capstan_confine::Reach {
        talk: talk.as_fd(),
        film: film.as_fd(),
        buffers: &[buffer.as_fd()],
        chip: None,
        device: None,
    };
    if case == "another_thread" {
        // It never ends: on a busy machine the lock may take seconds to refuse.
        thread::spawn(|| -> () {
            loop {
                thread::park();
            }
        });
    }
    if case != "not_locked_in" {
        capstan_confine::lock_in(&reach, LIMITS)?;
    }
    talk.write_all(b"before ")?;
    if case == "not_locked_in" || case == "wait" {
        // Until the test has looked, and closes its end.
        talk.read_to_end(&mut Vec::new())?;
        return Ok(());
    }
    act(case, &film, &buffer, &other)?;
    talk.write_all(b"after")?;
    Ok(())
}

fn memory_file() -> rustix::io::Result<OwnedFd> {
    rustix::fs::memfd_create("buffer", MemfdFlags::CLOEXEC)
}

/// Has another thread do something, and its panic be an error.
fn on_thread(work: fn()) -> Done {
    thread::spawn(work).join().map_err(|_panic| "it panicked")?;
    Ok(())
}

fn give_memory_back() {
    let blocks: Vec<Vec<u8>> = (0..100).map(|_| vec![1; 100_000]).collect();
    drop(std::hint::black_box(blocks));
}

#[expect(clippy::panic, reason = "what is tried is a panic")]
fn fail() {
    panic!("on purpose");
}

fn act(case: &str, film: &File, buffer: &File, other: &File) -> Done {
    match case {
        // It must live through these.
        "nothing" => {}
        "read_the_film" => film.read_exact_at(&mut [0; 4], 0)?,
        "write_a_buffer" => buffer.write_all_at(b"pixels", 100)?,
        "fill_a_buffer" => buffer.write_all_at(&[1; 4096], 0)?,
        "sleep" => thread::sleep(Duration::from_millis(1)),
        "panic" => drop(panic::catch_unwind(fail)),
        "panic_on_a_thread" => drop(on_thread(fail)),
        "map_on_a_thread" => on_thread(|| drop(HashMap::from([(1, 2)])))?,
        "give_memory_back" => {
            for _ in 0..4 {
                on_thread(give_memory_back)?;
            }
        }
        "many_threads" => {
            let all: Vec<_> = (0..64).map(|_| thread::spawn(give_memory_back)).collect();
            for one in all {
                one.join().map_err(|_panic| "it panicked")?;
            }
        }
        "refused_allocation" => {
            if Vec::<u8>::new().try_reserve_exact(3 << 30).is_ok() {
                return Err("it was granted".into());
            }
        }
        // It must end itself, and so that this can be told from the rest.
        "abort" => process::abort(),
        "overfill_a_buffer" => drop(buffer.write_at(b"x", 4096)),
        // It must die of these.
        "open_a_file" => drop(File::open("/etc/passwd")),
        "create_a_file" => drop(File::create("/tmp/capstan-confine-proof")),
        "delete_a_file" => drop(std::fs::remove_file("/tmp/capstan-confine-proof")),
        "connect" => drop(std::net::TcpStream::connect("127.0.0.1:9")),
        "connect_here" => drop(UnixStream::connect("/run/user/1000/bus")),
        "start_a_program" => drop(Command::new("/bin/true").spawn()),
        "memory_file" => drop(memory_file()),
        "read_a_buffer" => drop(buffer.read_at(&mut [0; 4], 0)),
        "write_the_film" => drop(film.write_at(b"x", 0)),
        "write_another_file" => drop(other.write_at(b"x", 0)),
        "read_another_file" => drop(other.read_at(&mut [0; 4], 0)),
        "ask_a_device" => drop(rustix::io::ioctl_fionread(other)),
        "read_without_a_place" => drop((&mut &*film).read(&mut [0; 4])),
        "write_an_error" => drop(io::stderr().write_all(b"x")),
        "resize_a_buffer" => drop(buffer.set_len(1)),
        "ask_about_a_file" => drop(film.metadata()),
        "copy_a_descriptor" => drop(film.try_clone()),
        "kill_the_player" => {
            let everyone_here = Pid::from_raw(1).ok_or("no process 1")?;
            rustix::process::kill_process(everyone_here, Signal::KILL)?;
        }
        "outlive_the_player" => drop(rustix::process::set_parent_process_death_signal(None)),
        "lift_a_limit" => drop(rustix::process::getrlimit(Resource::As)),
        "lock_in_again" => {
            let reach = capstan_confine::Reach {
                talk: film.as_fd(),
                film: other.as_fd(),
                buffers: &[],
                chip: None,
                device: None,
            };
            capstan_confine::lock_in(&reach, LIMITS)?;
        }
        _ => return Err("no such case".into()),
    }
    Ok(())
}
