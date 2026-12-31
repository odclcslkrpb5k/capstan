//! What is written is read as the same, and nothing else is read at all.

#![expect(clippy::unwrap_used, reason = "in a test, a panic is the report")]

use capstan_talk::{
    Answer, Ask, BUFFERS, Buffer, Glimpse, LENGTH, LONGEST_ABOUT, LONGEST_GLIMPSE, LONGEST_LIST,
    LONGEST_SIDE, Language, Listen, Malformed, Message, Quarters, Rate, Reason, Scales, Size, Told,
    Track, Which, Wish,
};
use capstan_time::Offset;
use proptest::prelude::*;

fn sizes() -> impl Strategy<Value = Size> {
    let side = || prop_oneof![Just(1), Just(LONGEST_SIDE), 1..=LONGEST_SIDE];
    (side(), side()).prop_filter_map("in bounds", |(width, height)| Size::new(width, height))
}

fn buffers() -> impl Strategy<Value = Buffer> {
    (0..BUFFERS).prop_filter_map("in bounds", Buffer::new)
}

fn times() -> impl Strategy<Value = Offset> {
    any::<u64>().prop_map(Offset::from_nanos)
}

fn turns() -> impl Strategy<Value = Quarters> {
    (0..4_u8).prop_filter_map("in bounds", Quarters::new)
}

fn scales() -> impl Strategy<Value = Scales> {
    // From one end to the other, and on.
    (any::<bool>(), 0..6_u8, any::<bool>()).prop_map(|(is_even, far, is_in)| {
        let own = (0..far).fold(Scales::default(), |own, _| own.zoomed(is_in));
        if is_even { own.other() } else { own }
    })
}

fn wishes() -> impl Strategy<Value = Wish> {
    let which = prop_oneof![Just(Which::Exact), Just(Which::Near), Just(Which::Soon)];
    let shown = prop::option::of(times());
    (any::<u64>(), times(), which, buffers(), sizes(), turns(), scales(), shown).prop_map(
        |(number, at, which, buffer, size, turn, scales, shown)| Wish {
            number,
            at,
            which,
            buffer,
            size,
            turn,
            scales,
            shown,
        },
    )
}

fn glimpses() -> impl Strategy<Value = Glimpse> {
    let side = || prop_oneof![Just(LONGEST_GLIMPSE), 1..=LONGEST_GLIMPSE];
    (any::<u64>(), times(), side(), side(), turns())
        .prop_filter_map("in bounds", |(number, at, w, h, turn)| {
            Some(Glimpse::new(number, at, Size::new(w, h)?)?.with(turn))
        })
}

fn reasons() -> impl Strategy<Value = Reason> {
    prop_oneof![
        Just(Reason::Unreadable),
        Just(Reason::NoFilm),
        Just(Reason::Unsupported),
        Just(Reason::Damaged),
        Just(Reason::TooMuch),
    ]
}

fn rates() -> impl Strategy<Value = Rate> {
    (8_000..=192_000_u32).prop_filter_map("in bounds", Rate::new)
}

fn tracks() -> impl Strategy<Value = Track> {
    let counts = (1..=u8::MAX).prop_flat_map(|count| (0..count, Just(count)));
    let languages = prop::array::uniform3(b'a'..=b'z').prop_map(Language::new);
    let own = (rates(), counts, languages, any::<bool>());
    own.prop_map(|(rate, (number, count), language, is_alone)| Track {
        rate,
        number,
        count,
        language,
        is_alone,
    })
}

fn told() -> impl Strategy<Value = Told> {
    prop_oneof![
        tracks().prop_map(Told::Sound),
        reasons().prop_map(Told::Nothing),
        (any::<u64>(), any::<bool>())
            .prop_map(|(number, is_partial)| Told::Block { number, is_partial }),
        (0..=u32::try_from(LONGEST_ABOUT).unwrap()).prop_map(|bytes| Told::About { bytes }),
        (0..=u32::try_from(LONGEST_LIST).unwrap()).prop_map(|bytes| Told::List { bytes }),
    ]
}

fn answers() -> impl Strategy<Value = Answer> {
    let span = (0..u64::MAX).prop_flat_map(|from| (Just(from), from.saturating_add(1)..=u64::MAX));
    prop_oneof![
        (sizes(), times(), prop::option::of(rates()))
            .prop_map(|(size, length, drawn_of)| Answer::Film { size, length, drawn_of }),
        (any::<u64>(), buffers(), sizes(), span).prop_map(|(number, buffer, size, span)| {
            let (from, until) = (Offset::from_nanos(span.0), Offset::from_nanos(span.1));
            Answer::Shown { number, buffer, size, from, until }
        }),
        (any::<u64>(), reasons()).prop_map(|(number, reason)| Answer::Failed { number, reason }),
        any::<(u64, u32)>().prop_map(|(number, left)| Answer::Busy { number, left }),
        any::<u64>().prop_map(|number| Answer::Same { number }),
        Just(Answer::Alone),
        Just(Answer::Slow),
        Just(Answer::More),
        any::<(u64, bool)>().prop_map(|(number, is_there)| Answer::Glimpse { number, is_there }),
    ]
}

/// Mostly zeros and small numbers, so that a good part of them is nearly a message.
fn bytes() -> impl Strategy<Value = Message> {
    prop::array::uniform::<_, LENGTH>(prop_oneof![4 => Just(0), 2 => 0..10_u8, 1 => any::<u8>()])
}

proptest! {
    #[test]
    fn a_wish_is_read_as_it_was_written(wish in wishes()) {
        prop_assert_eq!(Ask::read(&wish.write()), Ok(Ask::Wish(wish)));
    }

    #[test]
    fn a_glimpse_is_read_as_it_was_written(own in glimpses()) {
        prop_assert_eq!(Ask::read(&own.write()), Ok(Ask::Glimpse(own)));
    }

    #[test]
    fn what_is_said_of_sound_is_read_as_it_was_written(
        told in told(),
        (number, from) in any::<(u64, u64)>(),
    ) {
        let listen = Listen { number, from };
        prop_assert_eq!(Told::read(&told.write()), Ok(told));
        prop_assert_eq!(Listen::read(&listen.write()), Ok(listen));
        // Neither is taken for anything that is said of pictures.
        prop_assert_eq!(Answer::read(&told.write()), Err(Malformed));
        prop_assert_eq!(Ask::read(&listen.write()), Err(Malformed));
    }

    #[test]
    fn an_answer_is_read_as_it_was_written(answer in answers()) {
        prop_assert_eq!(Answer::read(&answer.write()), Ok(answer));
    }

    #[test]
    fn whatever_is_read_was_written_so(bytes in bytes()) {
        match Ask::read(&bytes) {
            Ok(Ask::Wish(wish)) => prop_assert_eq!(wish.write(), bytes),
            Ok(Ask::Glimpse(own)) => prop_assert_eq!(own.write(), bytes),
            Err(Malformed) => {}
        }
        if let Ok(answer) = Answer::read(&bytes) {
            prop_assert_eq!(answer.write(), bytes);
        }
        if let Ok(told) = Told::read(&bytes) {
            prop_assert_eq!(told.write(), bytes);
        }
        if let Ok(own) = Listen::read(&bytes) {
            prop_assert_eq!(own.write(), bytes);
        }
    }

    #[test]
    fn one_byte_changed_is_another_message_or_none(
        answer in answers(), at in 0..LENGTH, change in 1..=u8::MAX,
    ) {
        let mut bytes = answer.write();
        bytes[at] ^= change;
        prop_assert_ne!(Answer::read(&bytes), Ok(answer));
    }
}

fn shown(from: u64, until: u64) -> Answer {
    let (from, until) = (Offset::from_nanos(from), Offset::from_nanos(until));
    let (buffer, size) = (Buffer::new(3).unwrap(), Size::new(1920, 1080).unwrap());
    Answer::Shown { number: 7, buffer, size, from, until }
}

/// By hand from the description, so that a change on both sides at once is seen.
#[test]
fn the_bytes_are_these() {
    let mut own = [0; LENGTH];
    own[..10].copy_from_slice(&[2, 7, 0, 0, 0, 0, 0, 0, 0, 3]);
    own[10..18].copy_from_slice(&[0x80, 7, 0, 0, 0x38, 4, 0, 0]);
    own[18] = 1;
    own[26] = 2;
    assert_eq!(shown(1, 2).write(), own);
}

#[test]
fn a_picture_is_shown_for_some_time() {
    assert_eq!(Answer::read(&shown(5, 5).write()), Err(Malformed));
    assert_eq!(Answer::read(&shown(5, 4).write()), Err(Malformed));
    assert_eq!(Answer::read(&shown(5, 6).write()), Ok(shown(5, 6)));
}

#[test]
fn what_is_out_of_bounds_is_refused() {
    assert_eq!([7_999, 192_001, u32::MAX].map(Rate::new), [None; 3]);
    let rate = Rate::new(8_000).unwrap();
    let track = Track { rate, number: 1, count: 2, language: None, is_alone: false };
    let own = Told::Sound(track).write();
    // A rate too low; a track that is not among those there are; no letters, and those for no language; neither yes nor no.
    for (at, value) in [(1, 0x3F), (5, 2), (6, 1), (7, b'A'), (9, b'a'), (10, 2)] {
        let mut own = own;
        own[at] = value;
        assert_eq!(Told::read(&own), Err(Malformed), "{at}");
    }
    assert_eq!([*b"und", *b"En\0", *b"EN ", [0; 3]].map(Language::new), [None; 4]);
    assert_eq!(Buffer::new(BUFFERS), None);
    for (width, height) in [(0, 1), (1, 0), (LONGEST_SIDE + 1, 1), (1, LONGEST_SIDE + 1)] {
        assert_eq!(Size::new(width, height), None);
    }
    // The same in a message: the buffer, the width, and a byte behind the end.
    for (at, value) in [(9, BUFFERS), (13, 1), (LENGTH - 1, 1), (0, 0), (0, 7)] {
        let mut bytes = shown(1, 2).write();
        bytes[at] = value;
        assert_eq!(Answer::read(&bytes), Err(Malformed), "byte {at}");
    }
    let glimpse = |side| Glimpse::new(1, Offset::default(), Size::new(1, side)?);
    assert_eq!(glimpse(LONGEST_GLIMPSE + 1), None);
    // The same in a message: the height is a little-endian number at 21.
    let mut bytes = glimpse(LONGEST_GLIMPSE).unwrap().write();
    bytes[21] = 1;
    assert_eq!(Ask::read(&bytes), Err(Malformed));
    let longest = u32::try_from(LONGEST_ABOUT).unwrap();
    assert_eq!(Told::read(&Told::About { bytes: longest + 1 }.write()), Err(Malformed));
    let longest = u32::try_from(LONGEST_LIST).unwrap();
    assert_eq!(Told::read(&Told::List { bytes: longest + 1 }.write()), Err(Malformed));
    // And how it is turned comes after that.
    let mut bytes = glimpse(1).unwrap().write();
    bytes[25] = 4;
    assert_eq!(Ask::read(&bytes), Err(Malformed));
    assert_eq!(Quarters::new(4), None);
    let own = Quarters::default();
    assert_eq!([own.turned(false).number(), own.turned(true).number()], [1, 3]);
    assert_eq!(own.turned(true).turned(false), own);
}
