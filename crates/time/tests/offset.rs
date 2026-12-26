//! What is a time and what is not, and what holds for any time at all (TS-16).

use capstan_time::{Error, Offset};
use proptest::prelude::*;

fn nanos(text: &str) -> Result<u64, Error> {
    Offset::parse(text).map(Offset::nanos)
}

#[test]
fn a_time_is_read_as_people_write_it() {
    for (text, expected) in [
        ("0", 0),
        ("83", 83_000_000_000),
        ("1:23", 83_000_000_000),
        ("90:00", 5_400_000_000_000),
        ("1:23:45.678", 5_025_678_000_000),
        ("0.000000001", 1),
        ("0.1", 100_000_000),
        ("007.50", 7_500_000_000),
    ] {
        assert_eq!(nanos(text), Ok(expected), "{text}");
    }
}

#[test]
fn what_is_not_a_time_is_refused() {
    for text in [
        "",
        ":",
        "1:",
        ":1",
        ".",
        "1.",
        ".5",
        "-1",
        "+1",
        " 1",
        "1 ",
        "1e3",
        "1.5.5",
        "1:2x",
        "0x10",
        "1:00:00:00",
        "1.-5",
        "\u{661}",
        "1,5",
    ] {
        assert_eq!(nanos(text), Err(Error::NotATime), "{text}");
    }
}

#[test]
fn a_field_after_a_colon_is_two_digits_below_sixty() {
    assert_eq!(nanos("0:59"), Ok(59_000_000_000));
    for text in ["0:60", "1:60:00", "1:5", "1:005", "0:99"] {
        assert_eq!(nanos(text), Err(Error::Sixty), "{text}");
    }
}

#[test]
fn the_limits_hold_at_their_boundaries() {
    assert_eq!(nanos("0.1234567890"), Err(Error::TooFine));
    // The largest number of nanoseconds, and one more.
    assert_eq!(nanos("18446744073.709551615"), Ok(u64::MAX));
    assert_eq!(nanos("18446744073.709551616"), Err(Error::TooFar));
    assert_eq!(nanos("99999999999999999999"), Err(Error::TooFar));
    assert_eq!(nanos("9999999999999999999:00"), Err(Error::TooFar));
}

#[test]
fn every_error_says_what_is_wrong() {
    for (error, text) in [
        (Error::NotATime, "a time is written as 83, 1:23 or 1:23:45.678"),
        (Error::Sixty, "after a colon come two digits, below 60"),
        (Error::TooFine, "a time has at most nine digits after the point"),
        (Error::TooFar, "no film is that long"),
    ] {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn a_time_is_shown_with_hours_and_without_needless_zeros() {
    for (nanos, text) in [
        (0, "0:00:00"),
        (83_000_000_000, "0:01:23"),
        (5_025_678_000_000, "1:23:45.678"),
        (1, "0:00:00.000000001"),
    ] {
        assert_eq!(Offset::from_nanos(nanos).to_string(), text);
    }
}

proptest! {
    #[test]
    fn what_is_shown_is_read_as_the_same_time(nanos in any::<u64>()) {
        let offset = Offset::from_nanos(nanos);
        prop_assert_eq!(Offset::parse(&offset.to_string()), Ok(offset));
    }

    /// Text that is nearly a time, as text drawn at random almost never is one.
    #[test]
    fn what_is_read_is_shown_as_the_same_time(text in "[0-9]{1,3}(:[0-9]{1,3}){0,3}(\\.[0-9]{0,10})?") {
        if let Ok(offset) = Offset::parse(&text) {
            prop_assert_eq!(Offset::parse(&offset.to_string()), Ok(offset));
        }
    }
}
