//! Whatever the helper for subtitles does, the player gets texts that can be shown, or none.

#![expect(clippy::unwrap_used, reason = "in a test, a panic is the report")]

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use capstan_keeper::{Broken, Seen, Speller, Why};
use capstan_time::Offset;

/// How long the helpers of these tests may be silent.
const PATIENCE: Duration = Duration::from_millis(400);

struct Player(PathBuf, String);

impl Player {
    fn new(case: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("capstan-speller-{}-{case}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join(case), "film").unwrap();
        Self(folder, case.to_owned())
    }

    fn speller(&self) -> Speller {
        let program = env!("CARGO_BIN_EXE_capstan-keeper-proof").into();
        Speller::new(program, self.0.join(&self.1), None, PATIENCE).unwrap()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn texts_are_what_was_asked_for() {
    let player = Player::new("good");
    let mut speller = player.speller();
    let its = speller.texts().unwrap();
    assert_eq!((its.number, its.count, its.language), (1, 3, None));
    for at in [5, 0, 7_000].map(Offset::from_nanos) {
        let (Seen::Texts(cues), until) = speller.look(at).unwrap().unwrap() else {
            panic!("no texts");
        };
        assert_eq!(until.nanos(), at.nanos().saturating_add(100));
        assert_eq!(cues.iter().map(|own| own.text.as_str()).collect::<Vec<_>>(), ["Who?"]);
        assert_eq!(cues.first().map(|own| own.from), Some(at));
    }
}

#[test]
fn drawings_are_what_was_asked_for() {
    let at = Offset::from_nanos(5);
    let player = Player::new("drawn");
    let (seen, until) = player.speller().look(at).unwrap().unwrap();
    assert_eq!(until.nanos(), 105);
    let Seen::Drawing(Some(own)) = seen else { panic!("no drawing") };
    assert_eq!((own.frame, own.parts[0].at, &own.parts[0].dots[..]), ((5, 5), (3, 4), &[0, 1][..]));
    let player = Player::new("drawn_nothing");
    assert_eq!(player.speller().look(at), Ok(Some((Seen::Drawing(None), until))));
}

#[test]
fn what_makes_no_sense_is_not_shown_and_in_the_end_there_are_none() {
    for (case, how) in [
        ("aborts", Broken::Ended),
        ("no_letters", Broken::Nonsense),
        ("half_a_text", Broken::Nonsense),
        ("longer_than_it_is", Broken::Nonsense),
        ("never_later", Broken::Nonsense),
        ("another_number", Broken::Nonsense),
        ("drawn_in_no_colour", Broken::Nonsense),
        ("drawn_by_half", Broken::Nonsense),
        ("drawn_never_later", Broken::Nonsense),
        ("drawn_for_another", Broken::Nonsense),
    ] {
        let player = Player::new(case);
        let mut speller = player.speller();
        let at = Offset::from_nanos(5);
        assert_eq!(speller.look(at), Ok(None), "{case}");
        assert_eq!(speller.look(at), Err(Why::Broke(how)), "{case}");
    }
}
