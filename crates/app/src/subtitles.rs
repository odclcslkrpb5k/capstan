//! Which subtitles are shown: those of the film, and of the files beside it that are called like it. A thread of its own looks for them and
//! waits for the helper; the player only says which picture is seen, and is told what goes with it.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use capstan_keeper::{Seen, Speller};
use capstan_talk::{Cue, Drawing, Listed, Place, Quarters};
use capstan_time::Offset;
use paranoid_ui::{Choice, Color, Size, Subtitle};

use crate::overlays::{Overlay, Span};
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

/// The same where only those are shown that everybody is to see, such as signs. It is offered where there may be any, and is what a film begins with then.
const FORCED: &str = "Forced only";

/// The word in the name of a file that has nothing else, as in `film.en.forced.srt`.
const MARK: &str = "forced";

/// How the name of a file ends that has pictures.
const DRAWN: &str = "sup";

/// The same of one that has the times of a DVD's subtitles, of several languages mostly. The pictures lie in another beside it, called `.sub`.
const PAIR: &str = "idx";

/// What files of subtitles are called. Those of a Blu-ray and of a DVD are pictures.
const ENDINGS: [&str; 6] = ["srt", "vtt", "ass", "ssa", DRAWN, PAIR];

/// So many pictures of subtitles are made ready before their time: when they fade there may be one for each picture of the film.
const AHEAD: usize = 4;

/// And so many are kept in all, for who goes back a little. One as large as a screen takes 8 MB.
const KEPT: usize = 8;

/// More files beside a film than anybody goes through with a key.
const MOST_FILES: usize = 32;

/// Which subtitles are shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Chosen {
    #[default]
    None,
    /// Those that are forced, whoever has them.
    Forced,
    /// These, by their place in the list.
    These(usize),
}

/// What the thread says. Subtitles go by their place in the list.
#[derive(Debug, Clone)]
pub(crate) enum News {
    /// What there is to choose from, by name, as is known before any is wanted. The forced ones can be chosen as well if there may be any, and then
    /// are shown.
    Found { names: Vec<String>, has_forced: bool },
    /// These are shown from now on.
    Chosen(Chosen),
    /// The ones that were chosen cannot be read, or not any more. None are shown.
    Unreadable,
    /// All that is to be read around the picture that is seen.
    Cues(Vec<Cue>),
    /// The same for those that are pictures, for some time: after those that are known, or instead of them.
    Drawn { own: Span, is_next: bool },
    /// It was said long enough which were chosen.
    Quiet,
}

enum Ask {
    /// The next ones, or none after the last.
    Next,
    Choose(Chosen),
    /// This is the time of the picture that is seen.
    At(Offset),
}

/// What the player knows of them.
#[derive(Default)]
pub(crate) struct Subtitles {
    /// Once it is gone, so is the thread, and the helper with it.
    ask: Option<Sender<Ask>>,
    /// So often were the next ones asked for before it was there: it begins with the first picture, and a key can be faster.
    early: u8,
    at: Offset,
    /// What there is to choose from.
    names: Vec<String>,
    has_forced: bool,
    chosen: Chosen,
    cues: Vec<Cue>,
    /// Those that are pictures, one after the other, as they are and turned with the film.
    drawn: VecDeque<(Span, Span)>,
    turn: Quarters,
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
            for _ in 0..std::mem::take(&mut self.early) {
                self.next();
            }
        }
    }

    fn say(&self, own: Ask) {
        if let Some(ask) = &self.ask {
            ask.send(own).unwrap_or_default();
        }
    }

    pub(crate) fn next(&mut self) {
        if self.ask.is_none() {
            self.early = self.early.saturating_add(1);
        }
        self.say(Ask::Next);
    }

    /// `key` is as in [`Self::choices`].
    pub(crate) fn choose(&self, key: u64) {
        let own = usize::try_from(key).ok().and_then(|own| self.all().nth(own));
        self.say(Ask::Choose(own.unwrap_or_default()));
    }

    /// The picture of this time is seen.
    pub(crate) fn see(&mut self, at: Offset) {
        self.at = at;
        self.say(Ask::At(at));
    }

    pub(crate) fn hear(&mut self, news: News) {
        match news {
            News::Found { names, has_forced } => {
                (self.names, self.has_forced) = (names, has_forced);
                self.chosen = if has_forced { Chosen::Forced } else { Chosen::None };
            }
            News::Chosen(own) => {
                self.chosen = own;
                self.cues.clear();
                self.drawn.clear();
                self.hint = Some(match own {
                    Chosen::None if self.names.is_empty() => "There are no subtitles".to_owned(),
                    Chosen::None => OFF.to_owned(),
                    Chosen::Forced => "Subtitles: forced only".to_owned(),
                    Chosen::These(_) => format!("Subtitles: {}", self.name(own)),
                });
            }
            News::Unreadable => {
                self.chosen = Chosen::None;
                self.cues.clear();
                self.drawn.clear();
                self.hint = Some("These subtitles cannot be read".to_owned());
            }
            News::Cues(own) => self.cues = own,
            News::Drawn { own, is_next } => {
                if !is_next {
                    self.drawn.clear();
                }
                self.drawn.push_back((own.clone(), own.turned(self.turn)));
                if self.drawn.len() > KEPT {
                    self.drawn.pop_front();
                }
            }
            News::Quiet => self.hint = None,
        }
    }

    /// The film is seen turned so from now on.
    pub(crate) fn turn(&mut self, turn: Quarters) {
        self.turn = turn;
        for (own, turned) in &mut self.drawn {
            *turned = own.clone().turned(turn);
        }
    }

    /// The pictures that go with the picture that is seen, on a film of this size or shape.
    pub(crate) fn overlays(&self, film: Size) -> Vec<Overlay> {
        let now = self.drawn.iter().find(|own| own.0.has(self.at));
        now.map(|own| own.1.overlays(film)).unwrap_or_default()
    }

    /// All that can be chosen, in the order of the list.
    fn all(&self) -> impl Iterator<Item = Chosen> {
        let forced = self.has_forced.then_some(Chosen::Forced);
        let these = (0..self.names.len()).map(Chosen::These);
        std::iter::once(Chosen::None).chain(forced).chain(these)
    }

    fn name(&self, own: Chosen) -> &str {
        match own {
            Chosen::None => OFF,
            Chosen::Forced => FORCED,
            Chosen::These(own) => self.names.get(own).map_or("", String::as_str),
        }
    }

    /// What there is to choose from: none, the forced ones, and then all there are. Nothing if there are none.
    pub(crate) fn choices(&self) -> Vec<Choice> {
        if self.names.is_empty() {
            return Vec::new();
        }
        Choice::numbered(self.all().map(|own| self.name(own)))
    }

    /// The key of the one that is chosen among these.
    pub(crate) fn chosen_key(&self) -> u64 {
        let own = self.all().position(|own| own == self.chosen);
        own.and_then(|own| u64::try_from(own).ok()).unwrap_or(0)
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

/// Some in a file beside the film.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Beside {
    file: PathBuf,
    /// Which of those in the file, if it can have several.
    track: Option<u8>,
    its: Listed,
    name: String,
}

impl Beside {
    /// The only ones of a file. What they are is told by its name.
    fn new(path: PathBuf, film: &Path) -> Self {
        let name = after(&path, film);
        let small = name.to_lowercase();
        let is_forced = small.split('.').any(|own| own == MARK);
        let is_drawn = [DRAWN, PAIR].iter().any(|own| small.ends_with(own));
        let its = Listed { language: None, is_drawn, is_forced };
        Self { file: path, track: None, its, name }
    }

    fn is_pair(&self) -> bool {
        self.file.extension().is_some_and(|own| own.eq_ignore_ascii_case(PAIR))
    }

    /// Those of each language of a pair of files.
    fn split(&self, listed: &[Listed]) -> Vec<Self> {
        let names = words::subtitles(listed).into_iter();
        let one = |((track, its), name): ((u8, &Listed), String)| Self {
            file: self.file.clone(),
            track: Some(track),
            its: Listed { is_forced: its.is_forced || self.its.is_forced, ..*its },
            name: format!("{name} ({})", self.name),
        };
        // (Without an end, the number after the last could be one too many.)
        (0..=u8::MAX).zip(listed).zip(names).map(one).collect()
    }
}

/// All that there are, and those in use.
struct Shelf {
    helper: PathBuf,
    film: PathBuf,
    files: Vec<Beside>,
    /// Those that the film itself has. They come after those in files.
    own: Vec<Listed>,
    chosen: Chosen,
    /// What reads those.
    open: Option<Speller>,
    /// Of pictures only those are shown that are forced.
    is_sifted: bool,
    /// From when until when all is known: of pictures from one change to the next.
    known: VecDeque<(Offset, Offset)>,
    /// Those that are open are pictures.
    is_drawn: bool,
}

impl Shelf {
    fn new(helper: PathBuf, film: PathBuf) -> Self {
        Self {
            helper,
            files: beside(&film).into_iter().map(|own| Beside::new(own, &film)).collect(),
            film,
            own: Vec::new(),
            chosen: Chosen::None,
            open: None,
            is_sifted: false,
            known: VecDeque::new(),
            is_drawn: false,
        }
    }

    fn count(&self) -> usize {
        self.files.len().saturating_add(self.own.len())
    }

    /// Which have the forced ones, by their number, and whether they have others too. Those that say so of all come first, and what is
    /// not in the film before what is.
    fn forced(&self) -> Option<(usize, bool)> {
        let all: Vec<_> =
            self.files.iter().map(|own| own.its).chain(self.own.iter().copied()).collect();
        let whole = all.iter().position(|own| own.is_forced).map(|own| (own, false));
        whole.or_else(|| all.iter().position(|own| own.is_drawn).map(|own| (own, true)))
    }

    /// Until the player has no more questions.
    fn serve(mut self, asked: &Receiver<Ask>, hear: impl Fn(News)) {
        // Its helper ends with this, and another is started once some are wanted.
        self.own = self
            .speller(&self.film, None)
            .and_then(|mut own| own.listed().ok())
            .unwrap_or_default();
        self.split();
        let has_forced = self.forced().is_some();
        hear(News::Found { names: self.names(), has_forced });
        if has_forced && !self.open(Chosen::Forced) {
            hear(News::Unreadable);
        }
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
                        let (before, next) = match self.chosen {
                            Chosen::None => (Some(Chosen::Forced), 0),
                            Chosen::Forced => (None, 0),
                            Chosen::These(own) => (None, own.saturating_add(1)),
                        };
                        let these = (next..self.count()).map(Chosen::These);
                        let mut all = before.into_iter().chain(these);
                        // After the last, or if none can be read, there are none.
                        all.any(|own| self.open(own));
                        said = Some(News::Chosen(self.chosen));
                    }
                    Ask::Choose(own) => {
                        let is_there = self.open(own);
                        said = Some(if is_there { News::Chosen(own) } else { News::Unreadable });
                    }
                    Ask::At(own) => at = own,
                }
            }
            if let Some(own) = said {
                hear(own);
                quiet_at = Instant::now().checked_add(HINT);
            }
            // Helpers broke over them, again and again.
            if self.look(at, &hear).is_err() {
                self.open(Chosen::None);
                hear(News::Unreadable);
                quiet_at = Instant::now().checked_add(HINT);
            }
        }
    }

    /// Has the languages of each pair of files, which only reading them tells. One that cannot be read has none.
    fn split(&mut self) {
        let each = |own: &Beside| {
            if !own.is_pair() {
                return vec![own.clone()];
            }
            let listed = self.speller(&own.file, None).and_then(|mut own| own.listed().ok());
            own.split(&listed.unwrap_or_default())
        };
        self.files = self.files.iter().flat_map(each).collect();
    }

    fn speller(&self, file: &Path, track: Option<u8>) -> Option<Speller> {
        Speller::new(self.helper.clone(), file.to_owned(), track, PATIENCE).ok()
    }

    /// Opens some instead of any that were open. False if they cannot be read, and then none are.
    fn open(&mut self, own: Chosen) -> bool {
        self.known.clear();
        (self.open, self.is_drawn, self.chosen) = (None, false, Chosen::None);
        let number = match own {
            Chosen::None => return true,
            Chosen::Forced => self.forced(),
            Chosen::These(own) => Some((own, false)),
        };
        let Some((number, is_sifted)) = number else { return false };
        let speller = if let Some(own) = self.files.get(number) {
            self.speller(&own.file, own.track)
        } else {
            let track = u8::try_from(number.saturating_sub(self.files.len())).ok();
            track.and_then(|own| self.speller(&self.film, Some(own)))
        };
        self.open = speller.and_then(|mut own| own.texts().is_ok().then_some(own));
        let is_there = self.open.is_some();
        if is_there {
            (self.chosen, self.is_sifted) = (own, is_sifted);
        }
        is_there
    }

    /// What they are called, those in files first.
    fn names(&self) -> Vec<String> {
        let files = self.files.iter().map(|own| own.name.clone());
        files.chain(words::subtitles(&self.own)).collect()
    }

    /// Has what is to be read or seen from a time on, if that is not known yet or soon not any more.
    fn look(&mut self, at: Offset, hear: &impl Fn(News)) -> Result<(), ()> {
        let Some(own) = &mut self.open else { return Ok(()) };
        let soon = at.nanos().saturating_add(EARLY);
        for _ in 0..=AHEAD {
            let first = self.known.front().is_some_and(|own| own.0 <= at);
            let end = self.known.back().map(|own| own.1).filter(|end| first && at < *end);
            // The one that is the last but so many begins later than now.
            let is_enough =
                self.known.iter().nth_back(AHEAD.saturating_sub(1)).is_some_and(|own| own.0 > at);
            if end.is_some_and(|end| is_enough || soon < end.nanos()) {
                return Ok(());
            }
            // Of texts all that there are at once are asked for. Pictures go on from the last.
            let is_next = end.is_some() && self.is_drawn;
            let from = end.filter(|_| is_next).unwrap_or(at);
            let (seen, until) = own.look(from).map_err(|_why| ())?.unwrap_or_else(|| {
                let until = Offset::from_nanos(from.nanos().saturating_add(LATER));
                (if self.is_drawn { Seen::Drawing(None) } else { Seen::Texts(Vec::new()) }, until)
            });
            if !is_next {
                self.known.clear();
            }
            self.known.push_back((from, until));
            if self.known.len() > KEPT {
                self.known.pop_front();
            }
            match seen {
                Seen::Texts(cues) => {
                    hear(News::Cues(cues));
                    return Ok(());
                }
                Seen::Drawing(mut own) => {
                    self.is_drawn = true;
                    if self.is_sifted {
                        own = own.map(only_forced);
                    }
                    hear(News::Drawn { own: Span::new(from, until, own.as_ref()), is_next });
                }
            }
        }
        Ok(())
    }
}

/// What everybody is to see of a picture.
fn only_forced(mut own: Drawing) -> Drawing {
    own.parts.retain(|own| own.is_forced);
    own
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
    use std::sync::Arc;

    use capstan_talk::{Language, Part};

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

    #[test]
    fn forced_ones_are_looked_for_where_they_are_alone() {
        let forced = |files: &[&str], own: &[(bool, bool)]| {
            let mut shelf = Shelf::new("/nowhere".into(), "/nowhere/a.mkv".into());
            let file = |own: &&str| Beside::new(Path::new("/nowhere").join(own), &shelf.film);
            shelf.files = files.iter().map(file).collect();
            let own = own.iter().map(|own| (own.0, own.1, None));
            let own =
                own.map(|(is_drawn, is_forced, language)| Listed { language, is_drawn, is_forced });
            shelf.own = own.collect();
            shelf.forced()
        };
        assert_eq!(forced(&[], &[]), None);
        // Texts say nothing of it.
        assert_eq!(forced(&["a.en.srt", "a.unforced.srt"], &[(false, false)]), None);
        assert_eq!(forced(&["a.en.srt", "a.en.Forced.srt"], &[(true, true)]), Some((1, false)));
        assert_eq!(forced(&["a.en.srt"], &[(true, false), (false, true)]), Some((2, false)));
        // Pictures may, and each is looked at.
        assert_eq!(forced(&["a.en.srt"], &[(false, false), (true, false)]), Some((2, true)));
        assert_eq!(forced(&["a.srt", "a.en.sup"], &[(true, false)]), Some((1, true)));
        assert_eq!(forced(&["a.srt", "a.idx"], &[(true, false)]), Some((1, true)));
    }

    #[test]
    fn a_pair_of_files_has_its_languages_by_name() {
        let language = |own| Language::new(own);
        let drawn = |language, is_forced| Listed { language, is_drawn: true, is_forced };
        let own = Beside::new("/nowhere/a.forced.IDX".into(), Path::new("/nowhere/a.mkv"));
        assert!(own.is_pair());
        let own = own.split(&[drawn(language(*b"eng"), false), drawn(None, false)]);
        let own: Vec<_> = own.iter().map(|own| (own.name.as_str(), own.track, own.its)).collect();
        let wanted = [
            ("English (forced.IDX)", Some(0), drawn(language(*b"eng"), true)),
            ("Unnamed 1 (forced.IDX)", Some(1), drawn(None, true)),
        ];
        assert_eq!(own, wanted);
        // As many as a helper can say at the most.
        let own = Beside::new("/nowhere/a.idx".into(), Path::new("/nowhere/a.mkv"));
        assert_eq!(own.split(&[drawn(None, false); 255]).len(), 255);
    }

    /// On the screen that is only seen for certain where there is something: right after a jump there is nothing for a moment in any case.
    #[test]
    fn of_a_picture_only_what_is_forced_is_kept() {
        let part = |at, is_forced| Part {
            at: (at, 0),
            size: (1, 1),
            is_forced,
            colours: vec![[9; 4]],
            dots: vec![0],
        };
        let parts = vec![part(1, false), part(2, true), part(3, false)];
        let own = only_forced(Drawing { frame: (9, 9), parts });
        assert_eq!(own.parts, [part(2, true)]);
        assert_eq!(only_forced(Drawing { parts: vec![part(1, false)], ..own }).parts, []);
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

    /// The window is there a moment before its first picture, with which they are looked for.
    #[test]
    fn a_key_that_comes_before_they_are_looked_for_is_not_lost() {
        let mut own = Subtitles::default();
        own.next();
        let (say, heard) = channel();
        let nowhere = PathBuf::from("/nowhere/at/all");
        own.start(nowhere.clone(), nowhere, move |news| say.send(news).unwrap_or_default());
        let news = [(); 2].map(|()| heard.recv_timeout(Duration::from_secs(10)).unwrap());
        assert!(
            matches!(&news, [News::Found { names, has_forced: false }, News::Chosen(Chosen::None)] if names.is_empty()),
            "{news:?}"
        );
    }

    /// As the thread tells of them: from one change to the next, and anew after a jump.
    #[test]
    fn a_picture_is_seen_from_its_beginning_until_the_next() {
        let drawing = |wide: u16| Drawing {
            frame: (160, 90),
            parts: vec![Part {
                at: (1, 2),
                size: (wide, 1),
                is_forced: false,
                colours: vec![[9; 4]],
                dots: vec![0; wide.into()],
            }],
        };
        let mut own = Subtitles::default();
        let hear = |own: &mut Subtitles, from, until, wide: Option<u16>, is_next| {
            let [from, until] = [from, until].map(Offset::from_nanos);
            let span = Span::new(from, until, wide.map(drawing).as_ref());
            own.hear(News::Drawn { own: span, is_next });
        };
        let film = Size::new(320, 180);
        let seen = |own: &mut Subtitles, at| {
            own.see(Offset::from_nanos(at));
            own.overlays(film).first().map(|own| own.image.size().w())
        };
        hear(&mut own, 10, 20, Some(3), false);
        hear(&mut own, 20, 30, None, true);
        hear(&mut own, 30, 40, Some(4), true);
        assert_eq!(
            [9, 10, 19, 20, 30, 39, 40].map(|at| seen(&mut own, at)),
            [None, Some(3), Some(3), None, Some(4), Some(4), None]
        );
        // The same one is the same for the toolkit, or it would be made ready again for each picture of the film.
        own.see(Offset::from_nanos(35));
        assert!(Arc::ptr_eq(&own.overlays(film)[0].image, &own.overlays(film)[0].image));
        own.turn(Quarters::new(1).unwrap());
        assert_eq!(own.overlays(Size::new(180, 320))[0].image.size(), Size::new(1, 4));
        // The ones before these are gone, and new ones are turned as well.
        hear(&mut own, 100, 200, Some(5), false);
        assert_eq!(seen(&mut own, 35), None);
        assert_eq!(seen(&mut own, 150), Some(1));
        own.hear(News::Chosen(Chosen::None));
        assert_eq!(seen(&mut own, 150), None);
    }

    #[test]
    fn it_is_said_which_were_chosen_and_those_before_are_gone() {
        let mut own = Subtitles::default();
        assert_eq!(own.choices(), []);
        let names = vec!["en.srt".into(), "German".into()];
        own.hear(News::Found { names: names.clone(), has_forced: false });
        assert_eq!(own.choices(), Choice::numbered(["Subtitles off", "en.srt", "German"]));
        assert_eq!(own.chosen_key(), 0);
        own.hear(News::Cues(vec![cue(0, 9, Place::Bottom)]));
        own.hear(News::Chosen(Chosen::These(1)));
        assert_eq!(own.chosen_key(), 2);
        assert_eq!(own.shown(), [vec![Subtitle::new("Subtitles: German")], Vec::new()]);
        own.hear(News::Quiet);
        assert_eq!(own.shown(), [Vec::new(), Vec::new()]);
        own.hear(News::Unreadable);
        assert_eq!(own.chosen_key(), 0);
        assert_eq!(own.shown()[0], [Subtitle::new("These subtitles cannot be read")]);
        // Where some may be forced, the film begins with those, and nothing is said of it.
        let mut own = Subtitles::default();
        own.hear(News::Found { names, has_forced: true });
        let all = ["Subtitles off", "Forced only", "en.srt", "German"];
        assert_eq!((own.choices(), own.chosen_key()), (Choice::numbered(all), 1));
        assert_eq!(own.shown()[0], []);
        own.hear(News::Chosen(Chosen::These(1)));
        assert_eq!(own.chosen_key(), 3);
    }
}
