//! Whatever the helper does that says what is known of a film, the player gets text or a reason, in time.

use std::fs;
use std::time::{Duration, Instant};

use capstan_keeper::{Broken, Why, about, list};
use capstan_talk::Reason;

/// How long the helpers of these tests may be silent.
const PATIENCE: Duration = Duration::from_millis(400);

/// Far more than starting and ending one takes, on a loaded machine too.
const LONG: Duration = Duration::from_secs(20);

#[test]
fn what_is_known_of_a_film_is_text_or_a_reason() {
    let folder = std::env::temp_dir().join(format!("capstan-about-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let broke = |own| Err(Why::Broke(own));
    for (case, wanted) in [
        ("good", Ok("Head\nName\tValue\n".to_owned())),
        ("no_film", Err(Why::Said(Reason::NoFilm))),
        ("aborts", broke(Broken::Ended)),
        ("ends", broke(Broken::Ended)),
        ("hangs", broke(Broken::Hung)),
        ("nonsense", broke(Broken::Nonsense)),
        ("a_block", broke(Broken::Nonsense)),
        ("the_other", broke(Broken::Nonsense)),
        ("no_text", broke(Broken::Nonsense)),
        ("longer_than_it_is", broke(Broken::Nonsense)),
        ("not_locked_in", broke(Broken::NotLockedIn)),
    ] {
        let film = folder.join(case);
        fs::write(&film, "film").unwrap();
        let begun = Instant::now();
        let own = about(env!("CARGO_BIN_EXE_capstan-keeper-proof").as_ref(), &film, PATIENCE);
        assert_eq!(own, wanted, "{case}");
        // The list of files comes the same way. It need not be text.
        fs::remove_file(film.with_extension("count")).unwrap();
        let list = list(env!("CARGO_BIN_EXE_capstan-keeper-proof").as_ref(), &film, PATIENCE);
        let is_same = list.as_ref().err() == wanted.as_ref().err() || case == "no_text";
        assert!(is_same, "{case}: {list:?}");
        // None of them is waited for to end by itself.
        assert!(begun.elapsed() < LONG, "{case}");
        // And it is tried once.
        assert_eq!(fs::metadata(film.with_extension("count")).unwrap().len(), 1, "{case}");
    }
    fs::remove_dir_all(&folder).unwrap();
}
