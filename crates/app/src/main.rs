//! Capstan, a video player. So far it shows any picture of a film: docs/plan.md, section 9.

mod about;
mod args;
mod loud;
mod pace;
mod player;
mod seek;
mod subtitles;
mod words;

use std::env;
use std::io::{self, Write as _};
use std::process::ExitCode;

fn main() -> ExitCode {
    let done = match args::parse(env::args_os().skip(1)) {
        Ok(args::Request { decode: args::Decode::Gpu, .. }) => {
            Err("decoding on the graphics processor is not there yet: --decode auto or cpu"
                .to_owned())
        }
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
