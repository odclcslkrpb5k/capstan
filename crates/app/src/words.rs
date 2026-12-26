//! What is said to the user.

use std::path::Path;

use capstan_keeper::{Broken, Why};
use capstan_talk::Reason;
use capstan_time::Offset;

/// Characters of a name that are shown.
const LONGEST: usize = 120;

/// A film's name for a title or a message: no longer than has room there, and with everything that is
/// invisible, turns the direction of writing or is obeyed by a terminal shown as its number.
pub(crate) fn name(file: &Path) -> String {
    let own = file.file_name().unwrap_or(file.as_os_str()).to_string_lossy();
    let mut shown = String::new();
    for sign in own.chars().take(LONGEST) {
        if matches!(sign, '\'' | '"' | '\\') {
            shown.push(sign);
        } else {
            shown.extend(sign.escape_debug());
        }
    }
    if own.chars().nth(LONGEST).is_some() {
        shown.push('…');
    }
    shown
}

/// A time with all its digits, so that it is as wide as any other.
pub(crate) fn clock(at: Offset) -> String {
    let all = at.nanos() / 1_000_000;
    let (seconds, thousandths) = (all / 1000, all % 1000);
    let (minutes, second) = (seconds / 60, seconds % 60);
    let (hour, minute) = (minutes / 60, minutes % 60);
    format!("{hour}:{minute:02}:{second:02}.{thousandths:03}")
}

pub(crate) fn why(why: Why) -> &'static str {
    match why {
        Why::Said(Reason::Unreadable) => "it cannot be read, or is no file",
        Why::Said(Reason::NoFilm) => "it is no film of a kind that is known here",
        Why::Said(Reason::Unsupported) => "it needs something that is not there yet",
        Why::Said(Reason::Damaged) => "it is damaged",
        Why::Said(Reason::TooMuch) => "it needs more memory or work than a film may have",
        Why::Broke(Broken::Hung) => "nothing came of it for too long",
        Why::Broke(Broken::Ended | Broken::Nonsense) => "the reading of it failed each time",
        Why::Broke(Broken::NotLockedIn) => "this system does not let the reading of it be confined",
        Why::NotStarted => "capstan-helper, which reads films, could not be started",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_has_all_its_digits() {
        let own = |nanos| clock(Offset::from_nanos(nanos));
        assert_eq!(own(0), "0:00:00.000");
        assert_eq!(own(5_025_678_999_999), "1:23:45.678");
    }

    #[test]
    fn a_name_cannot_disguise_itself() {
        let shown = |own: &str| name(Path::new(own));
        assert_eq!(shown("/films/It's \"ü\".ivf"), "It's \"ü\".ivf");
        assert_eq!(
            shown("a\u{202e}fvi.exe\n\u{1b}[2J\u{200b}"),
            "a\\u{202e}fvi.exe\\n\\u{1b}[2J\\u{200b}"
        );
        assert_eq!(shown(&"x".repeat(500)), format!("{}…", "x".repeat(LONGEST)));
        assert_eq!(shown(&"x".repeat(LONGEST)), "x".repeat(LONGEST));
        assert_eq!(shown("/"), "/");
    }
}
