//! What the command line asks for.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use capstan_time::Offset;

pub(crate) const USAGE: &str = "usage: capstan [--at TIME] [--] FILE"; // Printed after an error.

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Request {
    /// As it was given: a file's name need not be text.
    pub(crate) file: PathBuf,
    pub(crate) at: Offset,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Error {
    NoFile,
    SecondFile,
    NoTime,
    SecondTime,
    BadTime(capstan_time::Error),
    Unknown(OsString),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFile => f.write_str("no file is named"),
            Self::SecondFile => f.write_str("only one file can be played"),
            Self::NoTime => f.write_str("--at needs a time"),
            Self::SecondTime => f.write_str("--at is given twice"),
            Self::BadTime(error) => write!(f, "--at: {error}"),
            // Escaped, as an argument can hold what a terminal obeys.
            Self::Unknown(option) => {
                write!(f, "no such option: {}", option.to_string_lossy().escape_debug())
            }
        }
    }
}

impl std::error::Error for Error {}

/// Reads the arguments that follow the program's name.
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Request, Error> {
    let mut args = args.into_iter();
    let (mut file, mut at) = (None, None);
    let mut options = true;
    while let Some(arg) = args.next() {
        if options && arg == "--" {
            options = false;
        } else if options && arg == "--at" {
            let time = args.next().ok_or(Error::NoTime)?;
            // What is not text is no time either.
            let time = time.to_str().unwrap_or_default();
            let time = Offset::parse(time).map_err(Error::BadTime)?;
            if at.replace(time).is_some() {
                return Err(Error::SecondTime);
            }
        } else if options && arg.as_encoded_bytes().starts_with(b"-") {
            return Err(Error::Unknown(arg));
        } else if file.replace(PathBuf::from(arg)).is_some() {
            return Err(Error::SecondFile);
        }
    }
    Ok(Request { file: file.ok_or(Error::NoFile)?, at: at.unwrap_or_default() })
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStringExt as _;

    use super::*;

    fn read(args: &[&str]) -> Result<Request, Error> {
        parse(args.iter().map(OsString::from))
    }

    fn request(file: &str, nanos: u64) -> Request {
        Request { file: file.into(), at: Offset::from_nanos(nanos) }
    }

    #[test]
    fn a_file_and_a_time_in_either_order() {
        assert_eq!(read(&["a.mp4"]), Ok(request("a.mp4", 0)));
        assert_eq!(read(&["--at", "1:23", "a.mp4"]), Ok(request("a.mp4", 83_000_000_000)));
        assert_eq!(read(&["a.mp4", "--at", "1:23"]), Ok(request("a.mp4", 83_000_000_000)));
    }

    #[test]
    fn a_file_may_be_named_like_an_option_or_not_be_text() {
        assert_eq!(read(&["--", "--at"]), Ok(request("--at", 0)));
        assert_eq!(read(&["--", "--"]), Ok(request("--", 0)));
        let name = OsString::from_vec(b"\xff.mp4".to_vec());
        assert_eq!(parse([name.clone()]).map(|own| own.file), Ok(name.into()));
    }

    #[test]
    fn anything_else_is_refused_with_its_reason() {
        for (args, reason) in [
            (&[][..], "no file is named"),
            (&["a", "b"], "only one file can be played"),
            (&["a", "--at"], "--at needs a time"),
            (&["a", "--at", "1", "--at", "1"], "--at is given twice"),
            (&["a", "--at", "soon"], "--at: a time is written as 83, 1:23 or 1:23:45.678"),
            (&["a", "-x\u{1b}[2J"], "no such option: -x\\u{1b}[2J"),
        ] {
            assert_eq!(read(args).unwrap_err().to_string(), reason);
        }
    }
}
