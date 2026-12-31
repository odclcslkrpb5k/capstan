//! How loud a film is, and what its buttons say. All of it follows from what is so, and nothing is set by hand.

use capstan_keeper::Why;
use capstan_talk::{Reason, Track};

use crate::words;

/// So many hundredths are one press of a key: twenty from silence to all.
const STEP: u8 = 5;

/// As loud as the film has it.
const ALL: u8 = 100;

/// The most, for films that are too soft: 3.4 times the film's own, or 10.6 dB more. What would be cut off by that is made
/// softer where it is loudest (`Limit` in the crate for sound). With twice as much, little but that would be left.
pub(crate) const MOST: u8 = 150;

/// How loud the user wants it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Volume {
    hundredths: u8,
    is_muted: bool,
}

impl Default for Volume {
    fn default() -> Self {
        Self { hundredths: ALL, is_muted: false }
    }
}

impl Volume {
    /// One step. Whoever makes it louder wants to hear it.
    pub(crate) fn step(&mut self, is_louder: bool) {
        self.hundredths = if is_louder {
            self.is_muted = false;
            self.hundredths.saturating_add(STEP).min(MOST)
        } else {
            self.hundredths.saturating_sub(STEP)
        };
    }

    /// As the slider has it. Whoever moves that wants to hear it as well.
    pub(crate) fn set(&mut self, hundredths: i64) {
        self.is_muted = false;
        self.hundredths = u8::try_from(hundredths.max(0)).unwrap_or(MOST).min(MOST);
    }

    pub(crate) fn mute(&mut self) {
        self.is_muted = !self.is_muted;
    }

    /// What each sample is multiplied by. An ear hears steps of the cube root as alike, and sound servers count so too.
    pub(crate) fn share(self) -> f32 {
        let own = if self.is_muted { 0.0 } else { f32::from(self.hundredths) / f32::from(ALL) };
        own * own * own
    }
}

/// What is known of a film's sound.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Hearing {
    /// It is still looked for.
    #[default]
    Unknown,
    /// It has some.
    Sound,
    /// It has some, but no server plays it for now.
    Unheard,
    /// There is none, or no more.
    None(Why),
}

/// That some of the sound is missing, which nobody could tell from a film that is quiet there.
const PARTIAL: &str =
    "Some of the sound is stored in a way that nobody has published, and is not heard";

/// What the controls say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Said {
    /// What the buttons do and tell, for whom their pictures are not enough.
    pub(crate) play: &'static str,
    pub(crate) sound: &'static str,
    pub(crate) is_on: bool,
    /// Nothing is heard: it is muted, or there is nothing to hear.
    pub(crate) is_silent: bool,
    /// Where the slider is. None if there is nothing to make louder.
    pub(crate) level: Option<i64>,
    /// The same in words. It is always as wide, so that nothing beside it moves.
    pub(crate) value: String,
    /// Which sound is heard, if there are others.
    pub(crate) track: Option<String>,
    /// Why nothing is heard, or that the graphics processor does nothing, if there is something to say.
    pub(crate) note: Option<String>,
}

impl Said {
    pub(crate) fn new(
        is_on: bool,
        volume: Volume,
        hearing: Hearing,
        track: Option<Track>,
        is_alone: bool,
        is_partial: bool,
    ) -> Self {
        let sound = match hearing {
            Hearing::None(_) => "No sound",
            Hearing::Unknown | Hearing::Sound | Hearing::Unheard if volume.is_muted => "Muted",
            Hearing::Unknown | Hearing::Sound | Hearing::Unheard => "Sound",
        };
        let level = match hearing {
            Hearing::None(_) => None,
            Hearing::Unknown | Hearing::Sound | Hearing::Unheard => Some(volume.hundredths.into()),
        };
        let note = match hearing {
            Hearing::Unknown | Hearing::Sound | Hearing::None(Why::Said(Reason::NoFilm)) => None,
            Hearing::Unheard => Some("No sound server plays it".to_owned()),
            Hearing::None(why) => Some(format!("Sound: {}", words::why(why))),
        };
        let alone = is_alone.then(|| "Decoded without the graphics processor".to_owned());
        let partial = is_partial.then(|| PARTIAL.to_owned());
        let notes: Vec<_> = note.into_iter().chain(partial).chain(alone).collect();
        let note = (!notes.is_empty()).then(|| notes.join(". "));
        let track = track.filter(|own| own.count > 1).map(words::track);
        let is_silent = level.is_none() || volume.is_muted || volume.hundredths == 0;
        Self {
            play: if is_on { "Pause" } else { "Play" },
            sound,
            is_on,
            is_silent,
            level,
            value: level.map(|own| format!("{own:\u{2007}>3}%")).unwrap_or_default(),
            track,
            note,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_goes_in_steps_from_silence_to_more_than_all() {
        let mut own = Volume::default();
        assert_eq!(own.share().to_bits(), 1.0_f32.to_bits());
        for _ in 0..20 {
            own.step(true);
        }
        assert!((own.share() - 3.375).abs() < 1e-6);
        for _ in 0..20 {
            own.step(false);
        }
        assert!((own.share() - 0.125).abs() < 1e-6);
        for _ in 0..30 {
            own.step(false);
        }
        assert_eq!(own.share().to_bits(), 0);
    }

    #[test]
    fn what_was_muted_comes_back_as_loud_as_it_was() {
        let mut own = Volume::default();
        own.step(false);
        let before = own;
        own.mute();
        assert_eq!(own.share().to_bits(), 0);
        own.mute();
        assert_eq!(own, before);
        // Louder is to be heard, and softer need not be.
        own.mute();
        own.step(false);
        assert_eq!(own.share().to_bits(), 0);
        own.step(true);
        assert_eq!(own, before);
    }

    #[test]
    fn the_slider_sets_it_and_is_heard() {
        let mut own = Volume::default();
        own.mute();
        own.set(50);
        assert!((own.share() - 0.125).abs() < 1e-6);
        assert_eq!(Said::new(false, own, Hearing::Sound, None, false, false).level, Some(50));
        for (to, wanted) in [(-1, 0), (0, 0), (100, 100), (150, 150), (151, 150), (i64::MAX, 150)] {
            own.set(to);
            assert_eq!(
                Said::new(false, own, Hearing::Sound, None, false, false).level,
                Some(wanted),
                "{to}"
            );
        }
    }

    #[test]
    fn the_slider_has_its_value_beside_it() {
        let value = |to| {
            let mut own = Volume::default();
            own.set(to);
            Said::new(false, own, Hearing::Sound, None, false, false).value
        };
        assert_eq!([value(5), value(150)], ["\u{2007}\u{2007}5%", "150%"]);
        let none = Hearing::None(Why::Said(Reason::NoFilm));
        assert_eq!(Said::new(false, Volume::default(), none, None, false, false).value, "");
    }

    #[test]
    fn why_nothing_is_heard_is_said() {
        let said = |hearing| Said::new(false, Volume::default(), hearing, None, false, false);
        for hearing in [Hearing::Unknown, Hearing::Sound] {
            let own = said(hearing);
            assert_eq!((own.sound, own.level, own.note), ("Sound", Some(100), None));
        }
        assert!(said(Hearing::Unheard).note.unwrap().contains("No sound server"));
        // A film without sound is as it should be.
        let own = said(Hearing::None(Why::Said(Reason::NoFilm)));
        assert_eq!((own.sound, own.level, own.note), ("No sound", None, None));
        let own = said(Hearing::None(Why::Said(Reason::Unsupported)));
        assert_eq!(own.sound, "No sound");
        assert!(own.note.unwrap().contains(words::why(Why::Said(Reason::Unsupported))));
    }

    #[test]
    fn the_button_says_what_it_does() {
        let said = |is_on| {
            let own = Said::new(is_on, Volume::default(), Hearing::Sound, None, false, false);
            (own.play, own.is_on)
        };
        assert_eq!((said(false), said(true)), (("Play", false), ("Pause", true)));
    }

    #[test]
    fn that_some_of_the_sound_is_missing_is_said() {
        let own = Said::new(true, Volume::default(), Hearing::Sound, None, false, true);
        assert!(own.note.unwrap().contains("is not heard"));
        assert_eq!(own.sound, "Sound");
    }

    #[test]
    fn that_the_graphics_processor_does_nothing_is_said() {
        let said =
            |hearing, own| Said::new(true, Volume::default(), hearing, None, own, false).note;
        assert_eq!(said(Hearing::Sound, false), None);
        let alone = "Decoded without the graphics processor";
        assert_eq!(said(Hearing::Sound, true).as_deref(), Some(alone));
        let both = format!("No sound server plays it. {alone}");
        assert_eq!(said(Hearing::Unheard, true), Some(both));
    }

    #[test]
    fn a_track_is_only_named_where_there_are_others() {
        let rate = capstan_talk::Rate::new(48_000).unwrap();
        let said = |count| {
            let track = Track { rate, number: 0, count, language: None, is_alone: false };
            Said::new(true, Volume::default(), Hearing::Sound, Some(track), false, false).track
        };
        assert_eq!([said(1), said(2)], [None, Some("1/2".to_owned())]);
    }

    #[test]
    fn the_loudspeaker_is_crossed_out_where_nothing_is_heard() {
        let is_silent =
            |volume, hearing| Said::new(true, volume, hearing, None, false, false).is_silent;
        let mut own = Volume::default();
        assert!(!is_silent(own, Hearing::Sound));
        assert!(is_silent(own, Hearing::None(Why::Said(Reason::NoFilm))));
        own.mute();
        assert!(is_silent(own, Hearing::Sound));
        own.set(0);
        assert!(is_silent(own, Hearing::Sound));
        own.set(1);
        assert!(!is_silent(own, Hearing::Sound));
    }
}
