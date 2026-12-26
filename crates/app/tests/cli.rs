//! Runs the real program.

// A module of tests, so that clippy.toml's exemptions reach its helpers too.
#[cfg(test)]
mod cli {
    use std::process::Command;

    /// What the program says, and its exit status.
    fn run(args: &[&str]) -> (String, Option<i32>) {
        let output = Command::new(env!("CARGO_BIN_EXE_capstan")).args(args).output().unwrap();
        assert_eq!(output.stdout, b"");
        (String::from_utf8(output.stderr).unwrap(), output.status.code())
    }

    #[test]
    fn it_says_that_it_cannot_play_yet() {
        let said = "capstan: cannot play yet: \"a\\u{1b}b.mp4\" at 0:01:23.5\n";
        assert_eq!(run(&["a\u{1b}b.mp4", "--at", "1:23.5"]), (said.to_owned(), Some(1)));
    }

    #[test]
    fn a_bad_command_line_ends_the_program_with_a_reason() {
        let said = "capstan: no file is named\nusage: capstan [--at TIME] [--] FILE\n";
        assert_eq!(run(&[]), (said.to_owned(), Some(1)));
    }
}
