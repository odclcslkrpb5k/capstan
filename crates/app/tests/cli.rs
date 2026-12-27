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
    fn the_graphics_processor_is_refused_and_not_replaced_unsaid() {
        let said =
            "capstan: decoding on the graphics processor is not there yet: --decode auto or cpu\n";
        assert_eq!(run(&["a.mp4", "--decode", "gpu"]), (said.to_owned(), Some(1)));
    }

    #[test]
    fn a_bad_command_line_ends_the_program_with_a_reason() {
        let said = "capstan: no file is named\nusage: capstan [--at TIME] [--paused] [--decode auto|cpu|gpu] [--] FILE\n";
        assert_eq!(run(&[]), (said.to_owned(), Some(1)));
    }
}
