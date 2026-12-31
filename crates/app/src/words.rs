//! What is said to the user.

use std::path::Path;

use capstan_keeper::{Broken, Why};
use capstan_talk::{Language, Listed, Reason, Track};
use capstan_time::Offset;

/// Characters of a name that are shown.
const LONGEST: usize = 120;

/// A film's name for a title or a message: no longer than has room there, and with everything that is
/// invisible, turns the direction of writing or is obeyed by a terminal shown as its number.
pub(crate) fn name(file: &Path) -> String {
    let own = file.file_name().unwrap_or(file.as_os_str()).to_string_lossy();
    let first: String = own.chars().take(LONGEST).collect();
    let mut shown = harmless(&first);
    if own.chars().nth(LONGEST).is_some() {
        shown.push('…');
    }
    shown
}

/// Text of anybody's, with everything in it that is invisible, turns the direction of writing or is obeyed by a terminal shown as its number.
pub(crate) fn harmless(own: &str) -> String {
    let mut shown = String::new();
    for sign in own.chars() {
        if matches!(sign, '\'' | '"' | '\\') {
            shown.push(sign);
        } else {
            shown.extend(sign.escape_debug());
        }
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

/// Languages by the letters that films have for them: some have two, the second of which is of the language's own name. All others are shown
/// by their letters.
const LANGUAGES: [(&str, &str); 33] = [
    ("ara", "Arabic"),
    ("ces", "Czech"),
    ("chi", "Chinese"),
    ("cze", "Czech"),
    ("dan", "Danish"),
    ("deu", "German"),
    ("dut", "Dutch"),
    ("ell", "Greek"),
    ("eng", "English"),
    ("fin", "Finnish"),
    ("fra", "French"),
    ("fre", "French"),
    ("ger", "German"),
    ("gre", "Greek"),
    ("heb", "Hebrew"),
    ("hin", "Hindi"),
    ("hun", "Hungarian"),
    ("ita", "Italian"),
    ("jpn", "Japanese"),
    ("kor", "Korean"),
    ("nld", "Dutch"),
    ("nor", "Norwegian"),
    ("pol", "Polish"),
    ("por", "Portuguese"),
    ("ron", "Romanian"),
    ("rum", "Romanian"),
    ("rus", "Russian"),
    ("spa", "Spanish"),
    ("swe", "Swedish"),
    ("tur", "Turkish"),
    ("ukr", "Ukrainian"),
    ("vie", "Vietnamese"),
    ("zho", "Chinese"),
];

fn language(own: Language) -> String {
    let letters: String = own.letters().iter().collect();
    let known = LANGUAGES.iter().find(|(own, _)| *own == letters);
    known.map_or(letters, |(_, name)| (*name).to_owned())
}

/// Which sound it is, of how many: short, as it is in the row of the controls.
pub(crate) fn track(own: Track) -> String {
    let which = format!("{}/{}", own.number.saturating_add(1), own.count);
    match own.language {
        Some(own) => format!("{} {which}", language(own)),
        None => which,
    }
}

/// What a film's subtitles are called: by their language, whether they are only the forced ones, and with a number where there are several of one, or it is not known.
pub(crate) fn subtitles(all: &[Listed]) -> Vec<String> {
    let name = |own: &Listed| match (own.language.map(language), own.is_forced) {
        (Some(own), true) => Some(format!("{own} (forced)")),
        (None, true) => Some("Forced".to_owned()),
        (own, false) => own,
    };
    let all: Vec<_> = all.iter().map(name).collect();
    let name = |(at, own): (usize, &Option<String>)| {
        // Some languages have two codes, so it is the names that are counted.
        let count = |until| all.iter().take(until).filter(|other| *other == own).count();
        let number = count(at.saturating_add(1));
        match own {
            Some(own) if count(all.len()) == 1 => own.clone(),
            Some(own) => format!("{own} {number}"),
            None => format!("Unnamed {number}"),
        }
    };
    all.iter().enumerate().map(name).collect()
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
    fn no_two_subtitles_have_the_same_name() {
        let all = [b"fre", b"eng", b"und", b"fra", b"xyz", b"und"].map(|own| Language::new(*own));
        let named = ["French 1", "English", "Unnamed 1", "French 2", "xyz", "Unnamed 2"];
        let listed = |language| Listed { language, ..Listed::default() };
        assert_eq!(subtitles(&all.map(listed)), named);
        let forced = |own| Listed { is_forced: true, ..listed(own) };
        let both = [listed(all[0]), forced(all[0]), forced(None)];
        let name = &named[0];
        let name = name.trim_end_matches(" 1");
        assert_eq!(
            subtitles(&both),
            [name.to_owned(), format!("{name} (forced)"), "Forced".into()]
        );
    }

    #[test]
    fn a_time_has_all_its_digits() {
        let own = |nanos| clock(Offset::from_nanos(nanos));
        assert_eq!(own(0), "0:00:00.000");
        assert_eq!(own(5_025_678_999_999), "1:23:45.678");
    }

    #[test]
    fn a_track_is_named_by_its_language() {
        let rate = capstan_talk::Rate::new(48_000).unwrap();
        let own = |letters: &[u8; 3]| {
            let language = Language::new(*letters);
            track(Track { rate, number: 1, count: 3, language, is_alone: false })
        };
        assert_eq!(own(b"ger"), "German 2/3");
        assert_eq!(own(b"tlh"), "tlh 2/3");
        assert_eq!(own(b"und"), "2/3");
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
