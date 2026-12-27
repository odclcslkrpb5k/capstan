//! Every call that must kill a process that is locked in, and every one it must live through.

#![expect(clippy::unwrap_used, reason = "in a test, a panic is the report")]

use std::io::Read as _;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use capstan_confine::{ENVIRONMENT, is_locked_in, open_film};

/// SIGABRT, SIGXFSZ and SIGSYS, by their numbers on x86-64.
const ABORTED: i32 = 6;
/// See [`ABORTED`].
const TOO_LONG: i32 = 25;
/// See [`ABORTED`].
const FORBIDDEN: i32 = 31;

fn start(case: &str) -> (Child, UnixStream) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_capstan-confine-proof"))
        .args([case, env!("CARGO_BIN_EXE_capstan-confine-proof")])
        .env(ENVIRONMENT.0, ENVIRONMENT.1)
        .stdin(Stdio::from(OwnedFd::from(theirs)))
        .spawn()
        .unwrap();
    (child, ours)
}

/// What it said, and the signal it ended by, if not well.
fn run(case: &str) -> (String, Option<i32>) {
    let (mut child, mut ours) = start(case);
    let mut said = String::new();
    ours.read_to_string(&mut said).unwrap();
    let status = child.wait().unwrap();
    assert!(status.success() || status.signal().is_some(), "{case}: {status}");
    (said, status.signal())
}

macro_rules! cases {
    ($said:literal, $signal:expr => $($case:ident)*) => {
        $(#[test]
        fn $case() {
            assert_eq!(run(stringify!($case)), ($said.to_owned(), $signal));
        })*
    };
}

mod lives {
    use super::run;
    cases! { "before after", None =>
        nothing read_the_film write_a_buffer fill_a_buffer sleep panic panic_on_a_thread map_on_a_thread
        give_memory_back many_threads refused_allocation
    }
}

mod dies {
    use super::{FORBIDDEN, run};
    cases! { "before ", Some(FORBIDDEN) =>
        open_a_file create_a_file delete_a_file connect connect_here start_a_program memory_file
        read_a_buffer write_the_film write_another_file read_another_file ask_a_device read_without_a_place
        write_an_error resize_a_buffer ask_about_a_file copy_a_descriptor kill_the_player
        outlive_the_player lift_a_limit lock_in_again
    }
}

#[test]
fn ending_itself_is_told_from_a_forbidden_call() {
    assert_eq!(run("abort"), ("before ".to_owned(), Some(ABORTED)));
}

#[test]
fn a_buffer_cannot_grow_without_end() {
    assert_eq!(run("overfill_a_buffer"), ("before ".to_owned(), Some(TOO_LONG)));
}

#[test]
fn the_player_sees_whether_it_is_locked_in() {
    for (case, locked) in [("wait", true), ("not_locked_in", false)] {
        let (mut child, mut ours) = start(case);
        ours.read_exact(&mut [0; 7]).unwrap();
        assert_eq!(is_locked_in(child.id()).unwrap(), locked, "{case}");
        ours.shutdown(std::net::Shutdown::Write).unwrap();
        assert!(child.wait().unwrap().success());
    }
}

/// What it says as it refuses to go on.
fn refusal(case: &str, change: impl FnOnce(&mut Command)) -> String {
    let (_ours, theirs) = UnixStream::pair().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_capstan-confine-proof"));
    command.args([case, env!("CARGO_BIN_EXE_capstan-confine-proof")]);
    command.env(ENVIRONMENT.0, ENVIRONMENT.1).stdin(Stdio::from(OwnedFd::from(theirs)));
    change(&mut command);
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{case}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn it_does_not_go_on_without_its_environment() {
    let said = refusal("nothing", |command| {
        command.env_remove(ENVIRONMENT.0);
    });
    assert!(said.contains("Environment"), "{said}");
}

#[test]
fn a_process_with_other_threads_is_refused() {
    let said = refusal("another_thread", |_| {});
    assert!(said.contains("being the only thread"), "{said}");
}

#[test]
fn only_a_regular_file_is_a_film() {
    for (path, why) in
        [("/", "not a regular"), ("/dev/zero", "not a regular"), ("/none", "No such")]
    {
        let error = open_film(Path::new(path)).unwrap_err().to_string();
        assert!(error.contains(why), "{path}: {error}");
    }
    // A pipe with no writer: waiting for one would hang.
    let pipe = std::env::temp_dir().join(format!("capstan-pipe-{}", std::process::id()));
    assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let error = open_film(&pipe).unwrap_err().to_string();
    std::fs::remove_file(&pipe).unwrap();
    assert!(error.contains("not a regular"), "{error}");
}
