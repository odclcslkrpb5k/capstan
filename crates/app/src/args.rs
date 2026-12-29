//! What the command line asks for.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;

use capstan_time::Offset;

pub(crate) const USAGE: &str =
    "usage: capstan [--at TIME] [--paused] [--decode auto|cpu|gpu] [--] FILE..."; // Printed after an error.

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Request {
    /// One at the least, to be played one after the other. As they were given: a file's name need not be text.
    pub(crate) files: Vec<PathBuf>,
    /// Where in the first.
    pub(crate) at: Offset,
    /// It shows its first picture and waits, instead of playing at once.
    pub(crate) is_paused: bool,
    pub(crate) decode: Decode,
}

/// What decodes the film.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Decode {
    /// Whatever does better. So far those are always our own decoders.
    #[default]
    Auto,
    Cpu,
    Gpu,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Error {
    NoFile,
    NoTime,
    SecondTime,
    BadTime(capstan_time::Error),
    NoDecode,
    SecondDecode,
    Unknown(OsString),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFile => f.write_str("no file is named"),
            Self::NoTime => f.write_str("--at needs a time"),
            Self::SecondTime => f.write_str("--at is given twice"),
            Self::BadTime(error) => write!(f, "--at: {error}"),
            Self::NoDecode => f.write_str("--decode needs auto, cpu or gpu"),
            Self::SecondDecode => f.write_str("--decode is given twice"),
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
    let (mut files, mut at, mut decode) = (Vec::new(), None, None);
    let (mut options, mut is_paused) = (true, false);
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
        } else if options && arg == "--paused" {
            // Twice says no more than once.
            is_paused = true;
        } else if options && arg == "--decode" {
            let own = match args.next().as_deref().and_then(OsStr::to_str) {
                Some("auto") => Decode::Auto,
                Some("cpu") => Decode::Cpu,
                Some("gpu") => Decode::Gpu,
                _ => return Err(Error::NoDecode),
            };
            if decode.replace(own).is_some() {
                return Err(Error::SecondDecode);
            }
        } else if options && arg.as_encoded_bytes().starts_with(b"-") {
            return Err(Error::Unknown(arg));
        } else {
            files.push(PathBuf::from(arg));
        }
    }
    if files.is_empty() {
        return Err(Error::NoFile);
    }
    Ok(Request { files, at: at.unwrap_or_default(), is_paused, decode: decode.unwrap_or_default() })
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStringExt as _;

    use super::*;

    fn read(args: &[&str]) -> Result<Request, Error> {
        parse(args.iter().map(OsString::from))
    }

    fn request(file: &str, nanos: u64) -> Request {
        let at = Offset::from_nanos(nanos);
        Request { files: vec![file.into()], at, is_paused: false, decode: Decode::Auto }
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
        assert_eq!(parse([name.clone()]).map(|own| own.files), Ok(vec![name.into()]));
    }

    #[test]
    fn several_files_keep_their_order() {
        let own = read(&["b", "--at", "1", "a", "--", "-c", "b"]).unwrap();
        assert_eq!(own.files, ["b", "a", "-c", "b"].map(PathBuf::from));
    }

    #[test]
    fn a_film_can_be_opened_paused() {
        let is_paused = |args: &[&str]| read(args).map(|own| own.is_paused);
        assert_eq!(is_paused(&["a"]), Ok(false));
        assert_eq!(is_paused(&["--paused", "a"]), Ok(true));
        assert_eq!(is_paused(&["a", "--paused", "--paused"]), Ok(true));
        assert_eq!(is_paused(&["--", "--paused"]), Ok(false));
    }

    #[test]
    fn what_decodes_can_be_chosen() {
        for (word, decode) in [("auto", Decode::Auto), ("cpu", Decode::Cpu), ("gpu", Decode::Gpu)] {
            assert_eq!(read(&["--decode", word, "a"]).map(|own| own.decode), Ok(decode));
        }
    }

    #[test]
    fn anything_else_is_refused_with_its_reason() {
        for (args, reason) in [
            (&[][..], "no file is named"),
            (&["a", "--at"], "--at needs a time"),
            (&["a", "--at", "1", "--at", "1"], "--at is given twice"),
            (&["a", "--at", "soon"], "--at: a time is written as 83, 1:23 or 1:23:45.678"),
            (&["a", "--decode"], "--decode needs auto, cpu or gpu"),
            (&["--decode", "a"], "--decode needs auto, cpu or gpu"),
            (&["a", "--decode", "cpu", "--decode", "cpu"], "--decode is given twice"),
            (&["a", "-x\u{1b}[2J"], "no such option: -x\\u{1b}[2J"),
        ] {
            assert_eq!(read(args).unwrap_err().to_string(), reason);
        }
    }
}
