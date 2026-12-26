//! Capstan, a video player. So far it only reads its command line: docs/plan.md, section 9.

mod args;

use std::env;
use std::io::{self, Write as _};
use std::process::ExitCode;

fn main() -> ExitCode {
    let message = match args::parse(env::args_os().skip(1)) {
        // Escaped, as a file's name can hold what a terminal obeys.
        Ok(args::Request { file, at }) => {
            let file = file.to_string_lossy();
            format!("cannot play yet: \"{}\" at {at}", file.escape_debug())
        }
        Err(error) => format!("{error}\n{}", args::USAGE),
    };
    // If standard error is gone as well, the status still says it.
    drop(writeln!(io::stderr(), "capstan: {message}"));
    ExitCode::FAILURE
}
