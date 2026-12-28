//! Which subtitles are shown: those of the film, and of the files beside it that are called like it. A thread of its own looks for them and
//! waits for the helper; the player only says which picture is seen, and is told what goes with it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use capstan_keeper::Speller;
use capstan_talk::{Cue, Language, Place};
use capstan_time::Offset;
use paranoid_ui::{Choice, Color, Subtitle};

use crate::words;

/// How long the helper for them may be silent: it may go through a second or two of a slow disk (`BACK` and `ON` there).
const PATIENCE: Duration = Duration::from_secs(10);

/// More is asked for so long before what is there is over, in nanoseconds: more than a slow disk takes.
const EARLY: u64 = 4_000_000_000;

/// Where helpers break over some time, it is asked again so much later.
const LATER: u64 = 10_000_000_000;

/// How long it is said which ones were chosen.
const HINT: Duration = Duration::from_secs(2);

/// What is said, and can be chosen, where none are shown.
const OFF: &str = "Subtitles off";

/// What files of subtitles are called.
const ENDINGS: [&str; 4] = ["srt", "vtt", "ass", "ssa"];

/// More files beside a film than anybody goes through with a key.
const MOST_FILES: usize = 32;

/// What the thread says. Subtitles go by their place in the list.
#[derive(Debug, Clone)]
pub(crate) enum News {
    /// What there is to choose from, by name, as is known before any is wanted.
    Found(Vec<String>),
    /// These are shown from now on, or none.
    Chosen(Option<usize>),
    /// The ones that were chosen cannot be read, or not any more. None are shown.
    Unreadable,
    /// All that is to be read around the picture that is seen.
    Cues(Vec<Cue>),
    /// It was said long enough which were chosen.
    Quiet,
}

enum Ask {
    /// The next ones, or none after the last.
    Next,
    /// These, or none.
    Choose(Option<usize>),
    /// This is the time of the picture that is seen.
    At(Offset),
}

/// What the player knows of them.
#[derive(Default)]
pub(crate) struct Subtitles {
    /// Once it is gone, so is the thread, and the helper with it.
    ask: Option<Sender<Ask>>,
    at: Offset,
    /// What there is to choose from.
    names: Vec<String>,
    chosen: Option<usize>,
    cues: Vec<Cue>,
    /// What is said over the picture for a moment.
    hint: Option<String>,
}

impl Subtitles {
    /// Looks for them, on a thread. Without one there are none.
    pub(crate) fn start(
        &mut self,
        helper: PathBuf,
        film: PathBuf,
        hear: impl Fn(News) + Send + 'static,
    ) {
        if self.ask.is_none() {
            let (ask, asked) = channel();
            let work = move || Shelf::new(helper, film).serve(&asked, hear);
            self.ask =
                thread::Builder::new().name("subtitles".into()).spawn(work).ok().map(|_| ask);
        }
    }

    fn say(&self, own: Ask) {
        if let Some(ask) = &self.ask {
            ask.send(own).unwrap_or_default();
        }
    }

    pub(crate) fn next(&self) {
        self.say(Ask::Next);
    }

    /// `key` is as in [`Self::choices`].
    pub(crate) fn choose(&self, key: u64) {
        self.say(Ask::Choose(key.checked_sub(1).and_then(|own| usize::try_from(own).ok())));
    }

    /// The picture of this time is seen.
    pub(crate) fn see(&mut self, at: Offset) {
        self.at = at;
        self.say(Ask::At(at));
    }

    pub(crate) fn hear(&mut self, news: News) {
        match news {
            News::Found(names) => self.names = names,
            News::Chosen(own) => {
                self.chosen = own;
                self.cues.clear();
                self.hint = Some(self.chosen_name().map_or_else(
                    || {
                        if self.names.is_empty() { "There are no subtitles" } else { OFF }
                            .to_owned()
                    },
                    |own| format!("Subtitles: {own}"),
                ));
            }
            News::Unreadable => {
                self.chosen = None;
                self.cues.clear();
                self.hint = Some("These subtitles cannot be read".to_owned());
            }
            News::Cues(own) => self.cues = own,
            News::Quiet => self.hint = None,
        }
    }

    fn chosen_name(&self) -> Option<&String> {
        self.names.get(self.chosen?)
    }

    /// What there is to choose from: none, and then all there are. Nothing if there are none.
    pub(crate) fn choices(&self) -> Vec<Choice> {
        if self.names.is_empty() {
            return Vec::new();
        }
        Choice::numbered(std::iter::once(OFF).chain(self.names.iter().map(String::as_str)))
    }

    /// The key of the one that is chosen among these.
    pub(crate) fn chosen_key(&self) -> u64 {
        let own = self.chosen.and_then(|own| u64::try_from(own).ok());
        own.map_or(0, |own| own.saturating_add(1))
    }

    /// What goes with the picture that is seen: above, and below.
    pub(crate) fn shown(&self) -> [Vec<Subtitle>; 2] {
        let now = self.cues.iter().filter(|own| own.from <= self.at && self.at < own.until);
        let [mut above, below] = [Place::Top, Place::Bottom]
            .map(|place| now.clone().filter(|own| own.place == place).map(subtitle).collect());
        if let Some(hint) = &self.hint {
            above = vec![Subtitle::new(hint)];
        }
        [above, below]
    }
}

fn subtitle(own: &Cue) -> Subtitle {
    let shown = Subtitle::new(&own.text);
    let shown = if own.is_italic { shown.italic() } else { shown };
    own.colour.map_or(shown.clone(), |[red, green, blue]| shown.color(Color::rgb(red, green, blue)))
}

/// All that there are, and those in use.
struct Shelf {
    helper: PathBuf,
    film: PathBuf,
    files: Vec<PathBuf>,
    /// The languages of those that the film itself has. They come after those in files.
    own: Vec<Option<Language>>,
    /// Those that are shown, by their number.
    open: Option<(usize, Speller)>,
    /// From when until when all is known.
    known: Option<(Offset, Offset)>,
}

impl Shelf {
    fn new(helper: PathBuf, film: PathBuf) -> Self {
        Self { helper, files: beside(&film), film, own: Vec::new(), open: None, known: None }
    }

    fn count(&self) -> usize {
        self.files.len().saturating_add(self.own.len())
    }

    /// Until the player has no more questions.
    fn serve(mut self, asked: &Receiver<Ask>, hear: impl Fn(News)) {
        // Its helper ends with this, and another is started once some are wanted.
        self.own = self
            .speller(&self.film, None)
            .and_then(|mut own| own.languages().ok())
            .unwrap_or_default();
        hear(News::Found(self.names()));
        let mut at = Offset::default();
        let mut quiet_at: Option<Instant> = None;
        loop {
            let first = match quiet_at {
                Some(then) => asked.recv_timeout(then.saturating_duration_since(Instant::now())),
                None => asked.recv().map_err(RecvTimeoutError::from),
            };
            let first = match first {
                Ok(own) => own,
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    quiet_at = None;
                    hear(News::Quiet);
                    continue;
                }
            };
            let mut said = None;
            // Of the times only the last one counts, and each press of the key goes one further.
            for own in std::iter::once(first).chain(asked.try_iter()) {
                match own {
                    Ask::Next => {
                        let next = self.open.take().map_or(0, |own| own.0.saturating_add(1));
                        let found = (next..self.count()).any(|number| self.open(number));
                        let number = self.open.as_ref().filter(|_| found).map(|own| own.0);
                        said = Some(News::Chosen(number));
                    }
                    Ask::Choose(None) => {
                        self.open = None;
                        said = Some(News::Chosen(None));
                    }
                    Ask::Choose(Some(number)) => {
                        let is_there = self.open(number);
                        said = Some(if is_there {
                            News::Chosen(Some(number))
                        } else {
                            News::Unreadable
                        });
                    }
                    Ask::At(own) => at = own,
                }
            }
            if let Some(own) = said {
                hear(own);
                quiet_at = Instant::now().checked_add(HINT);
            }
            match self.look(at) {
                Ok(None) => {}
                Ok(Some(cues)) => hear(News::Cues(cues)),
                // Helpers broke over them, again and again.
                Err(()) => {
                    self.open = None;
                    hear(News::Unreadable);
                    quiet_at = Instant::now().checked_add(HINT);
                }
            }
        }
    }

    fn speller(&self, file: &Path, track: Option<u8>) -> Option<Speller> {
        Speller::new(self.helper.clone(), file.to_owned(), track, PATIENCE).ok()
    }

    /// Opens some instead of any that were open. False if they cannot be read, and then none are.
    fn open(&mut self, number: usize) -> bool {
        (self.known, self.open) = (None, None);
        let own = if let Some(file) = self.files.get(number) {
            self.speller(file, None)
        } else {
            let track = u8::try_from(number.saturating_sub(self.files.len())).ok();
            track.and_then(|own| self.speller(&self.film, Some(own)))
        };
        self.open = own.and_then(|mut own| own.texts().is_ok().then_some((number, own)));
        self.open.is_some()
    }

    /// What they are called, those in files first.
    fn names(&self) -> Vec<String> {
        let files = self.files.iter().map(|own| after(own, &self.film));
        files.chain(words::subtitles(&self.own)).collect()
    }

    /// What is to be read from a time on, if that is not known yet or soon not any more.
    fn look(&mut self, at: Offset) -> Result<Option<Vec<Cue>>, ()> {
        let Some((_, own)) = &mut self.open else { return Ok(None) };
        let soon = at.nanos().saturating_add(EARLY);
        if self.known.is_some_and(|(from, until)| from <= at && soon < until.nanos()) {
            return Ok(None);
        }
        let (cues, until) = own.cues(at).map_err(|_why| ())?.unwrap_or_else(|| {
            let until = at.nanos().saturating_add(LATER);
            (Vec::new(), Offset::from_nanos(until))
        });
        self.known = Some((at, until));
        Ok(Some(cues))
    }
}

/// The files of subtitles that lie beside a film and begin with its name, in the order of their names.
fn beside(film: &Path) -> Vec<PathBuf> {
    let folder = film.parent().filter(|own| !own.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let Ok(all) = fs::read_dir(folder) else { return Vec::new() };
    let Some(stem) = film.file_stem() else { return Vec::new() };
    let is_one = |own: &PathBuf| {
        let ending = own.extension().map(|own| own.to_string_lossy().to_lowercase());
        let name = own.file_name().unwrap_or_default().as_encoded_bytes();
        let rest = name.strip_prefix(stem.as_encoded_bytes());
        // As in `film.srt` and `film.en.srt`, and not in `film2.srt`.
        ending.is_some_and(|own| ENDINGS.contains(&own.as_str()))
            && rest.is_some_and(|own| own.first() == Some(&b'.'))
    };
    let mut all: Vec<_> = all.filter_map(|own| Some(own.ok()?.path())).filter(is_one).collect();
    all.sort();
    all.truncate(MOST_FILES);
    all
}

/// What a file's name has after that of the film: `en.srt`.
fn after(own: &Path, film: &Path) -> String {
    let [name, stem] = [own.file_name(), film.file_stem()]
        .map(|own| own.unwrap_or_default().to_string_lossy().into_owned());
    let rest = name.strip_prefix(&stem).unwrap_or(&name);
    words::name(Path::new(rest.trim_start_matches('.')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_are_called_like_the_film_are_its_subtitles() {
        let folder = std::env::temp_dir().join(format!("capstan-beside-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        for name in
            ["a.b.mkv", "a.b.srt", "a.b.en.VTT", "a.b2.srt", "a.srt", "a.b.txt", "a.b.de.ass"]
        {
            fs::write(folder.join(name), "").unwrap();
        }
        let film = folder.join("a.b.mkv");
        let own = beside(&film);
        let names: Vec<_> = own.iter().map(|own| after(own, &film)).collect();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(names, ["de.ass", "en.VTT", "srt"]);
        assert_eq!(beside(Path::new("/nowhere/at/all.mkv")), Vec::<PathBuf>::new());
    }

    fn cue(from: u64, until: u64, place: Place) -> Cue {
        let (from, until) = (Offset::from_nanos(from), Offset::from_nanos(until));
        Cue { from, until, place, is_italic: false, colour: None, text: format!("{from:?}") }
    }

    #[test]
    fn a_text_is_seen_from_its_first_picture_until_it_ends() {
        let mut own = Subtitles::default();
        let (top, bottom) = (Place::Top, Place::Bottom);
        own.hear(News::Cues(vec![cue(10, 20, bottom), cue(15, 30, bottom), cue(20, 21, top)]));
        let counts = [9, 10, 15, 20, 29, 30].map(|at| {
            own.see(Offset::from_nanos(at));
            own.shown().map(|own| own.len())
        });
        assert_eq!(counts, [[0, 0], [0, 1], [0, 2], [1, 1], [0, 1], [0, 0]]);
    }

    #[test]
    fn it_is_said_which_were_chosen_and_those_before_are_gone() {
        let mut own = Subtitles::default();
        assert_eq!(own.choices(), []);
        own.hear(News::Found(vec!["en.srt".into(), "German".into()]));
        assert_eq!(own.choices(), Choice::numbered(["Subtitles off", "en.srt", "German"]));
        assert_eq!(own.chosen_key(), 0);
        own.hear(News::Cues(vec![cue(0, 9, Place::Bottom)]));
        own.hear(News::Chosen(Some(1)));
        assert_eq!(own.chosen_key(), 2);
        assert_eq!(own.shown(), [vec![Subtitle::new("Subtitles: German")], Vec::new()]);
        own.hear(News::Quiet);
        assert_eq!(own.shown(), [Vec::new(), Vec::new()]);
        own.hear(News::Unreadable);
        assert_eq!(own.chosen_key(), 0);
        assert_eq!(own.shown()[0], [Subtitle::new("These subtitles cannot be read")]);
    }
}
