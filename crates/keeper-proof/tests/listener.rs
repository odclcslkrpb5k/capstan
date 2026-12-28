//! Whatever the helper for sound does, the player's thread for sound gets a block or silence, in time.

#![expect(clippy::unwrap_used, reason = "in a test, a panic is the report")]

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use capstan_keeper::{Broken, Listener, Why};
use capstan_talk::{BLOCK, CHANNELS, Reason};

/// How long the helpers of these tests may be silent.
const PATIENCE: Duration = Duration::from_millis(400);

struct Player {
    listener: Listener,
    folder: PathBuf,
    case: String,
}

impl Player {
    fn new(case: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("capstan-listener-{}-{case}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let film = folder.join(case);
        fs::write(&film, "film").unwrap();
        let program = env!("CARGO_BIN_EXE_capstan-keeper-proof").into();
        let listener = Listener::new(program, film, Some(3), PATIENCE).unwrap();
        Self { listener, folder, case: case.to_owned() }
    }

    fn helpers(&self) -> u64 {
        fs::metadata(self.folder.join(&self.case).with_extension("count")).unwrap().len()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.folder).unwrap();
    }
}

/// What the stand-in makes for a place, once it is made harmless.
fn heard(from: f32) -> [f32; 6] {
    [from / 65_536.0, 1.0, -1.0, 0.0, 0.0, -0.5]
}

#[test]
fn a_block_is_what_was_asked_for_and_never_too_loud() {
    let mut player = Player::new("good");
    assert_eq!(player.listener.track().map(|own| (own.rate.get(), own.number)), Ok((48_000, 3)));
    for (from, own) in [(1, 1.0), (4096, 4096.0), (7, 7.0)] {
        let block = player.listener.block(from).unwrap();
        assert_eq!(block.len(), BLOCK * CHANNELS);
        assert_eq!(block[..6], heard(own));
    }
    assert_eq!(player.helpers(), 1);
}

/// Not before a block is there that says so.
#[test]
fn that_some_of_the_sound_is_missing_is_known() {
    for (case, wanted) in [("good", false), ("partial", true)] {
        let mut player = Player::new(case);
        assert!(!player.listener.is_partial(), "{case}");
        assert_eq!(player.listener.block(1).unwrap()[..6], heard(1.0), "{case}");
        assert_eq!(player.listener.is_partial(), wanted, "{case}");
    }
}

#[test]
fn a_helper_for_sound_that_breaks_once_is_replaced_unheard() {
    for case in ["aborts", "hangs", "nonsense", "another_number", "short", "ends_first"] {
        let mut player = Player::new(&format!("{case}_once"));
        assert_eq!(player.listener.block(3).unwrap()[..6], heard(3.0), "{case}");
        assert_eq!(player.helpers(), 2, "{case}");
    }
}

#[test]
fn a_block_that_breaks_helpers_is_silent_and_in_the_end_there_is_no_sound() {
    for (case, how) in [
        ("aborts", Broken::Ended),
        ("hangs", Broken::Hung),
        ("nonsense", Broken::Nonsense),
        ("another_film_later", Broken::Nonsense),
    ] {
        let mut player = Player::new(case);
        assert_eq!(player.listener.block(1), Ok(vec![0.0; BLOCK * CHANNELS]), "{case}");
        assert_eq!(player.listener.block(2), Err(Why::Broke(how)), "{case}");
        assert_eq!(player.helpers(), 4, "{case}");
    }
}

#[test]
fn a_helper_for_sound_that_is_not_locked_in_is_not_believed() {
    for (case, how) in [
        ("not_locked_in", Broken::NotLockedIn),
        ("block_first", Broken::Nonsense),
        ("hangs_first", Broken::Hung),
    ] {
        let mut player = Player::new(case);
        assert_eq!(player.listener.track(), Err(Why::Broke(how)), "{case}");
    }
}

#[test]
fn that_there_is_no_sound_is_said_at_once() {
    let mut player = Player::new("no_film");
    assert_eq!(player.listener.track(), Err(Why::Said(Reason::NoFilm)));
    assert_eq!(player.helpers(), 1);
}
