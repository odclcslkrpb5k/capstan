//! Capstan, a video player. So far it shows any picture of a film: docs/plan.md, section 9.

mod about;
mod args;
mod loud;
mod overlays;
mod pace;
mod player;
mod scales;
mod seek;
mod subtitles;
mod words;

use std::env;
use std::io::{self, Write as _};
use std::process::ExitCode;

fn main() -> ExitCode {
    let done = match args::parse(env::args_os().skip(1)) {
        Ok(request) => player::play(&request),
        Err(error) => Err(format!("{error}\n{}", args::USAGE)),
    };
    match done {
        Ok(status) => status,
        Err(message) => {
            // If standard error is gone as well, the status still says it.
            drop(writeln!(io::stderr(), "capstan: {message}"));
            ExitCode::FAILURE
        }
    }
}
