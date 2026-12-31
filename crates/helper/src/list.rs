//! Which files a list has (`.m3u`, `.m3u8`): a line for each, and remarks after a `#`. Its words may be anybody's, and so may the files that they
//! name. Here they are only read; each is opened by a helper that is locked in with it.

use std::borrow::Cow;
use std::fs::File;
use std::os::unix::fs::FileExt as _;

use capstan_talk::{LONGEST_LIST, Reason};

/// How some programs of Windows begin a text in UTF-8.
const MARK: &[u8] = b"\xef\xbb\xbf";

/// How a name begins that is written as an address, with some of its letters as numbers.
const ADDRESS: &[u8] = b"file://";

/// The names, with a zero between them.
pub(crate) fn files(file: &File, length: u64) -> Result<Vec<u8>, Reason> {
    let length = usize::try_from(length).ok().filter(|own| *own <= LONGEST_LIST);
    let mut text = vec![0; length.ok_or(Reason::TooMuch)?];
    file.read_exact_at(&mut text, 0).map_err(|_error| Reason::Unreadable)?;
    Ok(names(&text))
}

/// Never longer than the text.
fn names(text: &[u8]) -> Vec<u8> {
    let text = text.strip_prefix(MARK).unwrap_or(text);
    let lines = text.split(|own| matches!(own, b'\n' | b'\r')).map(<[u8]>::trim_ascii);
    let names = lines.filter(|own| !own.starts_with(b"#")).map(name);
    // No file can have a zero in its name.
    let names: Vec<_> = names.filter(|own| !own.is_empty() && !own.contains(&0)).collect();
    names.join(&0)
}

fn name(line: &[u8]) -> Cow<'_, [u8]> {
    if let Some((begin, rest)) = line.split_at_checked(ADDRESS.len())
        && begin.eq_ignore_ascii_case(ADDRESS)
    {
        // Before the path there may be the name of the computer, which is this one.
        let path = rest.iter().position(|own| *own == b'/').and_then(|own| rest.get(own..));
        return Cow::Owned(letters(path.unwrap_or_default()));
    }
    // Written on Windows, where that is what lies between folders.
    if line.contains(&b'\\') && !line.contains(&b'/') {
        let own = line.iter().map(|own| if *own == b'\\' { b'/' } else { *own });
        return Cow::Owned(own.collect());
    }
    Cow::Borrowed(line)
}

/// With the letters that are written as a `%` and two digits.
fn letters(mut rest: &[u8]) -> Vec<u8> {
    let digit = |own: u8| char::from(own).to_digit(16).and_then(|own| u8::try_from(own).ok());
    let mut own = Vec::with_capacity(rest.len());
    while let [first, after @ ..] = rest {
        let coded = match after {
            [high, low, after @ ..] if *first == b'%' => {
                digit(*high).zip(digit(*low)).map(|(high, low)| (high << 4 | low, after))
            }
            _ => None,
        };
        let (letter, after) = coded.unwrap_or((*first, after));
        own.push(letter);
        rest = after;
    }
    own
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn each_line_that_is_no_remark_names_a_file() {
        let text = b"\xef\xbb\xbf#EXTM3U\r\n#EXTINF:12,A song\r\nA song.mp3\r\n\r\n  ../b \xff.ogg \n/c/d.flac\nhttp://e/f";
        assert_eq!(names(text), b"A song.mp3\0../b \xff.ogg\0/c/d.flac\0http://e/f");
        assert_eq!(names(b""), b"");
        assert_eq!(names(b"# nothing\n\n"), b"");
        assert_eq!(names(b"a\0b\nc"), b"c");
    }

    #[test]
    fn a_name_may_be_an_address_or_from_windows() {
        let text = b"file:///a%20b/%C3%a9.mp3\nFILE://localhost/c%2\nfile:///d%zz%41\nfile:///e%00\nfile://";
        assert_eq!(names(text), "/a b/\u{e9}.mp3\0/c%2\0/d%zzA".as_bytes());
        // Where both are, the one is a letter as any other.
        assert_eq!(names(b"Music\\a.mp3\nb/c\\d"), b"Music/a.mp3\0b/c\\d");
    }

    proptest! {
        /// So it always has room where the player reads it.
        #[test]
        fn names_are_never_longer_than_the_list(text in prop::collection::vec(any::<u8>(), 0..200)) {
            prop_assert!(names(&text).len() <= text.len());
        }
    }
}
