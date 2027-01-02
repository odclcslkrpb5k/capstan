//! What a film says about itself, and what its index tells of it, as text for the user to read: rows of a name and a value with a tab
//! between them, and headings, which have none. What belongs to no heading is about the file.
//!
//! Its words may be anybody's. Here they are only kept to their rows and to a length. The player makes harmless what it shows.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;

use capstan_talk::{LONGEST_ABOUT, Reason};
use paranoid_film::{
    About, Chroma, Colour, Container, Film, Key, Kind, Layout, Note, Sound, SoundCoding, Track,
    Value,
};

use crate::codec::Codec;
use crate::index::{Index, Most};

/// A film that has no table is gone through up to this size, which takes a second or two. Of a larger one the beginning has to do: this is
/// asked for by someone who waits.
const READ_WHOLE: u64 = 512 << 20;

/// Kept free for the last row, which says how many there was no room for.
const LAST: usize = 100;

pub(crate) fn text(file: &File, length: u64) -> Result<String, Reason> {
    let most = Most { short: READ_WHOLE, ..Most::default() };
    let (index, problem) = Index::open(file, length, most)?;
    let known = index.film();
    if known.tracks().is_empty() {
        return Err(problem.unwrap_or(Reason::NoFilm));
    }
    let mut page = Page::default();
    of_file(&mut page, known, length);
    if index.is_long() {
        let part = "of its first part, as it is large and has no table of its samples";
        page.row("Numbers below", part);
    }
    if problem.is_some() {
        page.row("Damaged", "its index ends too early: this is what there is before that");
    }
    page.head("What it says about itself");
    of_notes(&mut page, known, |about| about == About::Film);
    for (number, track) in known.tracks().iter().enumerate() {
        of_track(&mut page, &index, number, track);
    }
    page.head("Chapters, attached files and others");
    of_notes(&mut page, known, |about| !matches!(about, About::Film | About::Track(_)));
    if known.notes_left_out() > 0 {
        page.row(
            "Left out",
            &format!("{} more, for which there was no room", known.notes_left_out()),
        );
    }
    Ok(page.end())
}

/// The text as it grows.
#[derive(Default)]
struct Page {
    text: String,
    /// A heading is only there with something under it.
    head: Option<&'static str>,
    left_out: usize,
}

impl Page {
    fn head(&mut self, name: &'static str) {
        self.head = Some(name);
    }

    /// A value of several lines takes as many rows, of which only the first has the name.
    fn row(&mut self, name: &str, value: &str) {
        let mut name = kept_to_a_row(name);
        for line in value.lines().filter(|own| !own.trim().is_empty()) {
            let mut own = self.head.map_or_else(String::new, |own| format!("{own}\n"));
            // (A text that is written to cannot fail.)
            writeln!(own, "{name}\t{}", kept_to_a_row(line)).unwrap_or_default();
            if self.text.len().saturating_add(own.len()) > LONGEST_ABOUT.saturating_sub(LAST) {
                self.left_out = self.left_out.saturating_add(1);
                continue;
            }
            self.text.push_str(&own);
            self.head = None;
            name.clear();
        }
    }

    fn end(mut self) -> String {
        if self.left_out > 0 {
            // (A text that is written to cannot fail.)
            writeln!(self.text, "Too long\t{} more rows are not shown", self.left_out)
                .unwrap_or_default();
        }
        self.text
    }
}

fn kept_to_a_row(own: &str) -> String {
    own.chars().map(|own| if matches!(own, '\t' | '\n' | '\r') { ' ' } else { own }).collect()
}

fn of_file(page: &mut Page, film: &Film, length: u64) {
    let kind = film.container().map_or("not known", |own| match own {
        Container::Ivf => "IVF",
        Container::Mp4 => "MP4",
        Container::QuickTime => "QuickTime (MOV)",
        Container::Matroska => "Matroska (MKV)",
        Container::WebM => "WebM",
        Container::ProgramStream => "MPEG program stream, as on discs",
        Container::TransportStream => "MPEG transport stream, as it is broadcast",
        Container::Bare => "pictures alone, in no container",
        Container::Ogg => "Ogg",
        Container::Avi => "AVI",
        Container::Asf => "Windows Media (ASF)",
        Container::Flv => "Flash (FLV)",
        Container::Real => "RealMedia",
        Container::RealAudio => "RealAudio, alone",
        Container::Mxf => "MXF, of cameras and studios",
        Container::Dv => "DV, as it comes from a tape",
        Container::Wav => "WAV",
        Container::Aiff => "AIFF",
        Container::Caf => "Core Audio (CAF)",
        Container::Au => "AU",
        Container::Flac => "FLAC, sound alone",
        Container::Frames => "sound alone, in no container",
        Container::WavPack => "WavPack",
        Container::Tta => "TTA (True Audio)",
        Container::Ape => "Monkey's Audio",
        Container::Musepack => "Musepack",
        Container::Dsf => "DSF, as of SACDs",
        Container::Dsdiff => "DSDIFF, as of SACDs",
        Container::Aea => "AEA, as of a MiniDisc",
        Container::Oma => "OpenMG Audio (OMA), of Sony",
        Container::Shorten => "Shorten",
        Container::Pgs => "subtitles of a Blu-ray, alone",
        Container::VobSub => "subtitles of a DVD, alone",
        _ => "another",
    });
    page.row("Type", kind);
    let mut brands: Vec<_> = film.brands().iter().map(|own| letters(*own)).collect();
    // The first is the file's own, and is mostly among the others again.
    brands.dedup();
    page.row("Brands", &brands.join(", "));
    page.row("Size", &bytes(length));
    let layout = film.layout().map(|own| match own {
        Layout::IndexFirst => "at the beginning, so that it can be shown while it is still fetched",
        Layout::IndexLast => "at the end, as most cameras write it",
        Layout::Fragments => "in parts, each before some pictures and sounds",
    });
    if let Some(own) = layout {
        page.row("Index", own);
    }
    let longest = film.tracks().iter().enumerate().map(|(number, track)| {
        let seen = Seen::of(film, number, track);
        milliseconds(track.long.unwrap_or(0).max(seen.long()), track.second)
    });
    if let Some(long) = longest.max().filter(|own| *own > 0) {
        page.row("Length", &clock(long));
        if film.is_whole() {
            let bits = u128::from(length).saturating_mul(8000);
            page.row("Bit rate", &bit_rate(bits.checked_div(long).unwrap_or(0)));
        }
    }
}

fn of_track(page: &mut Page, index: &Index<'_>, number: usize, track: &Track) {
    let film = index.film();
    page.head(match track.kind {
        Kind::Picture => "Picture",
        Kind::Sound => "Sound",
        Kind::Text => "Subtitles",
        Kind::Other | _ => "Another track",
    });
    page.row("Format", &format!("{} ({})", codec(track.codec), letters(track.codec)));
    if let Some(own) = track.language.filter(|own| own != b"und") {
        page.row("Language", &letters(own));
    }
    if track.kind == Kind::Picture {
        of_pictures(page, track);
        // Some of it is only in the first picture. Without that there is less to say.
        let mut first = Vec::new();
        if index.load(number, 0, &mut first).is_err() {
            first.clear();
        }
        of_coding(page, track, &first);
        if Codec::of(track.codec) == Some(Codec::Dv) {
            of_tape(page, &first);
        }
    }
    if let Some(own) = track.sound {
        of_sound(page, own, is_exact(track.codec));
        let mut first = Vec::new();
        // (A file can be a single sample, of which this is enough. What lies in packets has to be put together, and is short.)
        let is_there = if film.is_packed() {
            index.load(number, 0, &mut first)
        } else {
            index.load_part((number, 0), (0, SOUND_HEAD), &mut first)
        };
        if is_there.is_err() {
            first.clear();
        }
        if let Some(own) = track.sound_coding(&first) {
            of_sound_coding(page, own);
        }
    }
    let seen = Seen::of(film, number, track);
    seen.rows(page, track);
    if !track.is_default {
        page.row("Shown or heard", "only if it is chosen");
    }
    if track.is_edited {
        page.row(
            "Edits",
            "it is cut into parts, of which only the beginning of the first is kept to",
        );
    }
    page.row("Number in the file", &track.id.to_string());
    of_notes(page, film, |about| about == About::Track(number));
}

fn of_pictures(page: &mut Page, track: &Track) {
    let (width, height) = track.size;
    page.row("Size", &format!("{width} × {height}"));
    if track.pixel != (1, 1) {
        page.row("Shape of a pixel", &format!("{}:{}", track.pixel.0, track.pixel.1));
    }
    if let Some(own) = track.crop {
        let part = format!("{} × {} from {}, {}", own.width, own.height, own.x, own.y);
        page.row("Part to be seen", &part);
    }
    let turn = match track.turn & 3 {
        0 => "none",
        1 => "90° clockwise",
        2 => "180°",
        _ => "90° counterclockwise",
    };
    let mirror = if track.is_mirrored { ", and mirrored" } else { "" };
    page.row("Turned to be upright", &format!("{turn}{mirror}"));
}

/// What the codec's own headers say.
fn of_coding(page: &mut Page, track: &Track, first: &[u8]) {
    if let Some(own) = track.coding(first) {
        let number = format!("number {}", own.number);
        page.row("Profile", own.profile.unwrap_or(&number));
        if let Some(level) = own.level {
            let tier = if own.is_high_tier { ", high tier" } else { "" };
            page.row("Level", &format!("{level}{tier}"));
        }
        page.row("Bits of a sample", &own.depth.to_string());
        let chroma = match own.chroma {
            Chroma::None => "none, it is grey",
            Chroma::Quarter => "4:2:0, one for each four pixels",
            Chroma::Half => "4:2:2, one for each two pixels side by side",
            Chroma::Full => "4:4:4, one for each pixel",
            Chroma::Rows => "4:4:0, one for each two pixels, one above the other",
        };
        page.row("Samples of colour", chroma);
        if let Some(own) = own.is_interlaced {
            let rows = if own {
                "may be taken at two times by turns (interlaced)"
            } else {
                "all taken at once (progressive)"
            };
            page.row("Rows of a picture", rows);
        }
        if let Some(own) = own.references {
            page.row("Pictures kept to make others", &format!("{own} at the most"));
        }
    }
    let of_codec = track.coding(first).and_then(|own| own.colour);
    if let Some(own) = either(of_codec, track.colour) {
        of_colour(page, own);
    }
    if let Some(own) = track.light(first) {
        let light = |own: u32| format!("{} cd/m²", grouped(own.into()));
        if let Some(most) = own.most {
            page.row("Lightest pixel (MaxCLL)", &light(most));
        }
        if let Some(mean) = own.mean {
            page.row("Lightest picture (MaxFALL)", &light(mean));
        }
        if let Some(own) = own.screen {
            let part = |own: u32| format!("{}.{:04}", own / 10_000, own % 10_000);
            let range = format!("{} to {} cd/m²", part(own.least), part(own.most));
            page.row("Made on a screen of", &range);
            for (name, (x, y)) in [
                ("Its red", own.red),
                ("Its green", own.green),
                ("Its blue", own.blue),
                ("Its white", own.white),
            ] {
                // In parts of 50,000.
                let [x, y] = [x, y].map(|own| part(u32::from(own) / 5));
                page.row(name, &format!("x {x}, y {y}"));
            }
        }
    }
    if let Ok(Some(own)) = track.encoder(first) {
        page.row("Encoder's settings", &own);
    }
}

/// What the first picture of DV says of itself.
fn of_tape(page: &mut Page, first: &[u8]) {
    let Ok(own) = paranoid_dv::info(first) else { return };
    let chroma = match own.sampling {
        paranoid_dv::Sampling::Four11 => "4:1:1, one for each four pixels side by side",
        paranoid_dv::Sampling::Four20 => "4:2:0, one for each four pixels",
        paranoid_dv::Sampling::Four22 => "4:2:2, one for each two pixels side by side",
    };
    page.row("Samples of colour", chroma);
    page.row("Shape of the picture", if own.is_wide { "16:9" } else { "4:3" });
    if let Some(own) = own.recorded {
        let time = own.time.map_or_else(String::new, |(hours, minutes, seconds)| {
            format!(" {hours:02}:{minutes:02}:{seconds:02}")
        });
        let day = format!("{:04}-{:02}-{:02}", own.year, own.month, own.day);
        page.row("Recorded", &format!("{day}{time}, by the camera's clock"));
    }
    if let Some(own) = own.time_code {
        let mark = if own.is_drop { ';' } else { ':' };
        let time = format!("{:02}:{:02}:{:02}", own.hours, own.minutes, own.seconds);
        page.row("Time code at the beginning", &format!("{time}{mark}{:02}", own.frames));
    }
}

/// The number that stands for nothing in all three lists of ITU-T H.273.
const NOT_SAID: u16 = 2;

/// The colours as they are painted: as the codec names them, and where that says nothing, as the file does.
fn either(of_codec: Option<Colour>, of_file: Option<Colour>) -> Option<Colour> {
    let (Some(mut own), Some(file)) = (of_codec, of_file) else { return of_codec.or(of_file) };
    for (own, file) in [
        (&mut own.primaries, file.primaries),
        (&mut own.transfer, file.transfer),
        (&mut own.matrix, file.matrix),
    ] {
        if *own == NOT_SAID {
            *own = file;
        }
    }
    own.is_full = own.is_full.or(file.is_full);
    Some(own)
}

/// By the numbers of ITU-T H.273, of which films have few.
fn of_colour(page: &mut Page, own: Colour) {
    let or_number = |known: Option<&str>, own: u16| match known {
        Some(known) => format!("{known} ({own})"),
        None => format!("number {own}"),
    };
    let primaries = match own.primaries {
        1 => Some("BT.709"),
        5 | 6 => Some("BT.601"),
        9 => Some("BT.2020, a wide range"),
        11 | 12 => Some("P3, a wide range"),
        _ => None,
    };
    let transfer = match own.transfer {
        1 | 6 | 14 | 15 => Some("BT.709 and the like"),
        8 => Some("linear"),
        13 => Some("sRGB"),
        16 => Some("PQ, as HDR10 and Dolby Vision have it: HDR, shown here in the ordinary range"),
        18 => Some("HLG: HDR, shown here in the ordinary range"),
        _ => None,
    };
    let matrix = match own.matrix {
        0 => Some("none, it is RGB"),
        1 => Some("BT.709"),
        5 | 6 => Some("BT.601"),
        9 | 10 => Some("BT.2020"),
        _ => None,
    };
    for (name, known, own) in [
        ("Colours", primaries, own.primaries),
        ("Brightness curve", transfer, own.transfer),
        ("Colour matrix", matrix, own.matrix),
    ] {
        if own != NOT_SAID {
            page.row(name, &or_number(known, own));
        }
    }
    if let Some(is_full) = own.is_full {
        page.row("Range", if is_full { "full" } else { "limited, as films mostly have" });
    }
}

/// `is_exact` is whether samples have a fixed number of bits at all.
fn of_sound(page: &mut Page, own: Sound, is_exact: bool) {
    let channels = match own.channels {
        1 => "1, mono".to_owned(),
        2 => "2, stereo".to_owned(),
        own => own.to_string(),
    };
    page.row("Channels", &channels);
    // (Of one bit, eight count as one sample, so that a rate is of bytes.)
    let each = if own.bits == 1 { 8 } else { 1 };
    page.row("Sample rate", &format!("{} Hz", grouped(u64::from(own.rate).saturating_mul(each))));
    if own.bits > 0 && is_exact {
        page.row("Bits of a sample", &own.bits.to_string());
    }
}

/// Loudspeakers as WAV files number them, by one bit each from the lowest on.
const SPEAKERS: [&str; 18] = [
    "front left",
    "front right",
    "middle",
    "low sounds",
    "back left",
    "back right",
    "left of the middle",
    "right of the middle",
    "back middle",
    "left side",
    "right side",
    "above",
    "above front left",
    "above front middle",
    "above front right",
    "above back left",
    "above back middle",
    "above back right",
];

/// So many bytes of a track's first sound are enough for what its codec says: more than the longest frame of any that says something there (DTS, 16 KB).
const SOUND_HEAD: u64 = 1 << 16;

/// What the codec's own headers say.
fn of_sound_coding(page: &mut Page, own: SoundCoding) {
    if let Some(own) = own.profile {
        page.row("Profile", own);
    }
    let names = SPEAKERS.iter().zip(0..u32::BITS);
    let names = names.filter(|(_, bit)| own.speakers.unbounded_shr(*bit) & 1 == 1);
    let names: Vec<_> = names.map(|(name, _)| *name).collect();
    if !names.is_empty() {
        page.row("Loudspeakers", &names.join(", "));
    }
    if let Some(own) = own.speed {
        page.row("Bit rate, as it is said", &bit_rate(own.into()));
    }
}

/// What the samples of a track tell together. Times are in its units.
#[derive(Default)]
struct Seen {
    count: u64,
    bytes: u64,
    from: Option<i64>,
    until: i64,
    /// How long the shortest and the longest are shown.
    each: Option<(i64, i64)>,
    /// Of each second, by its number.
    seconds: BTreeMap<i64, u64>,
    /// When those are shown that decoding can begin with, if the file says.
    begins: Vec<i64>,
}

impl Seen {
    fn of(film: &Film, number: usize, track: &Track) -> Self {
        let mut own = Self::default();
        let second = i64::from(track.second.0.checked_div(track.second.1).unwrap_or(1).max(1));
        for sample in (0..film.count(number)).filter_map(|own| film.sample(number, own)) {
            own.count = own.count.saturating_add(1);
            own.bytes = own.bytes.saturating_add(sample.size.into());
            own.from = Some(own.from.map_or(sample.shown, |from| from.min(sample.shown)));
            own.until = own.until.max(sample.until.unwrap_or(sample.shown));
            if let Some(until) = sample.until {
                let long = until.saturating_sub(sample.shown);
                let (least, most) = own.each.unwrap_or((long, long));
                own.each = Some((least.min(long), most.max(long)));
            }
            let of_second = own.seconds.entry(sample.shown.div_euclid(second)).or_default();
            *of_second = of_second.saturating_add(sample.size.into());
            if sample.begins == Some(true) {
                own.begins.push(sample.shown);
            }
        }
        own.begins.sort_unstable();
        own
    }

    fn long(&self) -> i64 {
        self.until.saturating_sub(self.from.unwrap_or(0))
    }

    fn rows(&self, page: &mut Page, track: &Track) {
        let long = milliseconds(self.long(), track.second);
        if self.count == 0 || long == 0 {
            return;
        }
        page.row("Length", &clock(long));
        let is_picture = track.kind == Kind::Picture;
        page.row(if is_picture { "Pictures" } else { "Packets" }, &grouped(self.count));
        if is_picture {
            self.of_pace(page, track, long);
        }
        let average = u128::from(self.bytes).saturating_mul(8000).checked_div(long).unwrap_or(0);
        page.row("Bit rate", &bit_rate(average));
        // In a film of a second or two none may be whole, and then this would be less than what it is on average.
        let most = self.seconds.values().max().map(|own| u128::from(*own).saturating_mul(8));
        if let Some(most) = most.filter(|own| *own > average) {
            page.row("Highest in a second", &bit_rate(most));
        }
        page.row("Bytes", &bytes(self.bytes));
    }

    fn of_pace(&self, page: &mut Page, track: &Track, long: u128) {
        let a_second = |count: u64, long: u128| {
            thousandths(u128::from(count).saturating_mul(1_000_000).checked_div(long).unwrap_or(0))
        };
        // By the units themselves, where all are as long, as thousandths of a second are too few for that.
        let exact = |units: i64| {
            let over = u128::from(track.second.0).saturating_mul(1000);
            let under = u128::try_from(units).unwrap_or(0).saturating_mul(track.second.1.into());
            thousandths(over.saturating_add(under / 2).checked_div(under).unwrap_or(0))
        };
        // Files that count in thousandths of a second have to round: one unit is no difference.
        let own = match self.each {
            Some((least, most)) if least == most && least > 0 => {
                format!("{} a second, all as long", exact(least))
            }
            Some((least, most)) if most.saturating_sub(least) <= 1 => {
                format!("{} a second, all as long", a_second(self.count, long))
            }
            Some((least, most)) => {
                let (slow, fast) = (exact(most), exact(least.max(1)));
                let own = a_second(self.count, long);
                format!("{own} a second on average, varying from {slow} to {fast}")
            }
            None => return,
        };
        page.row("Rate", &own);
        let gaps = self.begins.windows(2).filter_map(|own| own.last()?.checked_sub(*own.first()?));
        if let Some(most) = gaps.max() {
            let most = thousandths(milliseconds(most, track.second));
            let count = grouped(u64::try_from(self.begins.len()).unwrap_or(u64::MAX));
            page.row("Key pictures", &format!("{count}, at the most {most} s apart"));
        }
    }
}

fn of_notes(page: &mut Page, film: &Film, is_wanted: impl Fn(About) -> bool) {
    // Two programs that wrote a file are often one and the same.
    let mut before = None;
    for own in film.notes().iter().filter(|own| is_wanted(own.about)) {
        let row = (name(own), value(own));
        if before.as_ref() != Some(&row) {
            page.row(&row.0, &row.1);
            // In a row of its own, as a map takes the rest as it is.
            if let Value::Place { altitude: Some(high), .. } = own.value {
                page.row("Altitude", &altitude(high));
            }
        }
        before = Some(row);
    }
}

/// What a note is, in our words, or in those of the film if we have none.
fn name(note: &Note) -> String {
    let known = match note.key {
        Key::Title => "Title",
        Key::Subtitle => "Subtitle",
        Key::Show => "Show",
        Key::Season => "Season",
        Key::Episode => "Episode",
        Key::Artist => "Artist",
        Key::AlbumArtist => "Album artist",
        Key::Album => "Album",
        Key::Composer => "Composer",
        Key::Director => "Director",
        Key::Producer => "Producer",
        Key::Writer => "Writer",
        Key::Actor => "Actor",
        Key::Publisher => "Publisher",
        Key::Genre => "Genre",
        Key::Date => "Date",
        Key::Created => "Created",
        Key::Modified => "Modified",
        Key::Make => "Camera made by",
        Key::Model => "Camera",
        Key::Software => "Written by",
        Key::Encoder => "Encoded by",
        Key::Comment => "Comment",
        Key::Description => "Description",
        Key::Synopsis => "Synopsis",
        Key::Keywords => "Keywords",
        Key::Copyright => "Copyright",
        Key::Lyrics => "Lyrics",
        Key::Rating => "Rating",
        Key::Location => "Location",
        Key::Place => "Name of the place",
        Key::Accuracy => "Accuracy of the place, in metres",
        Key::Number => "Number",
        Key::Disc => "Disc",
        Key::Cover => "Cover picture",
        Key::Handler => "Handler",
        Key::Attachment | Key::Other | _ => note.name.as_str(),
    };
    let level = match note.level {
        Some(70) => ", of the collection",
        Some(60) => ", of the season",
        _ => "",
    };
    let language = note.language.filter(|own| own != b"und");
    let language = language.map_or_else(String::new, |own| format!(" ({})", letters(own)));
    format!("{known}{level}{language}")
}

fn value(note: &Note) -> String {
    let own = match &note.value {
        Value::Text(own) => own.clone(),
        Value::Whole(own) => own.to_string(),
        // Such a number may be written with 300 digits.
        Value::Real(own) if own.abs() < 1e15 => own.to_string(),
        Value::Real(own) => format!("{own:e}"),
        Value::Part { number, of: 0 } => number.to_string(),
        Value::Part { number, of } => format!("{number} of {of}"),
        Value::Time { seconds, .. } => moment(*seconds),
        Value::Place { latitude, longitude, .. } => place(*latitude, *longitude),
        Value::File { kind, size, .. } if kind.is_empty() => bytes(*size),
        Value::File { kind, size, .. } => format!("{kind}, {}", bytes(*size)),
        Value::Data { size, .. } => format!("{} of a kind that is not known here", bytes(*size)),
        _ => "of a kind that is not known here".to_owned(),
    };
    let cut = if note.is_cut { " … (it goes on)" } else { "" };
    let damaged = if note.is_damaged { " (damaged)" } else { "" };
    format!("{}{cut}{damaged}", own.trim_end())
}

fn place(latitude: f64, longitude: f64) -> String {
    let north = if latitude < 0.0 { "S" } else { "N" };
    let east = if longitude < 0.0 { "W" } else { "E" };
    format!("{:.5}° {north}, {:.5}° {east}", latitude.abs(), longitude.abs())
}

fn altitude(own: f64) -> String {
    let side = if own < 0.0 { "below" } else { "above" };
    format!("{:.1} m {side} the sea", own.abs())
}

/// Seconds of a day.
const DAY: i64 = 86_400;

/// Days of 400 years, after which the calendar repeats itself.
const ERA: i64 = 146_097;

/// Days from the first of March in the year 0 to the beginning of 1970.
const TO_1970: i64 = 719_468;

/// A time in seconds since the beginning of 1970, by the calendar. Years begin with March here, so that the day that some have more is
/// their last (<https://howardhinnant.github.io/date_algorithms.html>, `civil_from_days`).
fn moment(seconds: i64) -> String {
    let (days, rest) = (seconds.div_euclid(DAY), seconds.rem_euclid(DAY));
    let days = days.saturating_add(TO_1970);
    let (era, day) = (days.div_euclid(ERA), days.rem_euclid(ERA));
    let leap = (day / 1460).saturating_sub(day / 36_524).saturating_add(day / 146_096);
    let year = day.saturating_sub(leap) / 365;
    let before = year.saturating_mul(365).saturating_add(year / 4).saturating_sub(year / 100);
    let day = day.saturating_sub(before);
    let month = day.saturating_mul(5).saturating_add(2) / 153;
    let first = month.saturating_mul(153).saturating_add(2) / 5;
    let day = day.saturating_sub(first).saturating_add(1);
    let (month, more) =
        if month < 10 { (month.saturating_add(3), 0) } else { (month.saturating_sub(9), 1) };
    let year = era.saturating_mul(400).saturating_add(year).saturating_add(more);
    let (hour, minute, second) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

/// Units of a track as thousandths of a second.
fn milliseconds(units: i64, second: (u32, u32)) -> u128 {
    let own = u128::try_from(units).unwrap_or(0);
    let own = own.saturating_mul(1000).saturating_mul(second.1.into());
    own.checked_div(second.0.into()).unwrap_or(0)
}

fn clock(milliseconds: u128) -> String {
    let (seconds, rest) = (milliseconds / 1000, milliseconds % 1000);
    format!("{}:{:02}:{:02}.{rest:03}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

fn thousandths(own: u128) -> String {
    format!("{}.{:03}", own / 1000, own % 1000)
}

fn bit_rate(own: u128) -> String {
    if own < 1_000_000 {
        format!("{} kbit/s", thousandths(own))
    } else {
        format!("{} Mbit/s", thousandths(own / 1000))
    }
}

/// With a comma after each three digits from the right.
fn grouped(own: u64) -> String {
    let digits = own.to_string();
    let mut all = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && digits.len().saturating_sub(at) % 3 == 0 {
            all.push(',');
        }
        all.push(digit);
    }
    all
}

fn bytes(own: u64) -> String {
    let exact = format!("{} bytes", grouped(own));
    match own {
        0..1_000 => exact,
        1_000..1_000_000 => format!("{} kB ({exact})", own / 1_000),
        1_000_000..1_000_000_000 => format!("{} MB ({exact})", own / 1_000_000),
        _ => format!("{} GB ({exact})", thousandths(u128::from(own / 1_000_000))),
    }
}

/// Letters of a file, such as the name of a codec.
fn letters<const COUNT: usize>(own: [u8; COUNT]) -> String {
    let shown = |own: u8| if own.is_ascii_graphic() { char::from(own) } else { ' ' };
    own.map(shown).iter().collect::<String>().trim_end().to_owned()
}

/// Whether sound in this codec comes out as it went in, or is not compressed.
fn is_exact(own: [u8; 4]) -> bool {
    let name = codec(own);
    name.starts_with("plain")
        || matches!(
            &own,
            b"fLaC" | b"alac" | b"mlpa" | b"wvpk" | b"TTA1" | b"MAC " | b"DSD " | b"DST "
        )
}

/// The names that people have for codecs.
fn codec(own: [u8; 4]) -> &'static str {
    match &own.map(|own| own.to_ascii_lowercase()) {
        b"av01" => "AV1",
        b"vp09" | b"vp90" => "VP9",
        b"vp08" | b"vp80" => "VP8",
        b"iv31" => "Indeo 3.1",
        b"iv32" => "Indeo 3.2",
        b"iv41" => "Indeo 4",
        b"iv50" => "Indeo 5",
        b"svq1" => "Sorenson Video 1",
        b"svq3" => "Sorenson Video 3",
        b"avc1" | b"avc3" => "H.264, AVC",
        b"hvc1" | b"hev1" => "H.265, HEVC",
        b"dvh1" | b"dvhe" => "Dolby Vision on HEVC",
        b"vvc1" | b"vvi1" => "H.266, VVC",
        b"mpg1" => "MPEG-1",
        b"mpg2" => "MPEG-2",
        b"mpgv" => "MPEG-1 or MPEG-2",
        b"mp4v" => "MPEG-4 Part 2",
        b"s263" | b"h263" => "H.263",
        b"flv1" => "Sorenson H.263, of Flash",
        b"vp60" | b"vp61" | b"vp62" => "VP6",
        b"vp6f" => "VP6, of Flash",
        b"vp6a" => "VP6 with transparency, of Flash",
        b"fsv1" | b"fsv2" => "Screen Video, of Flash",
        b"jpeg" | b"mjpg" | b"mjpa" | b"mjpb" | b"avdj" => "Motion JPEG",
        b"cvid" => "Cinepak",
        b"cram" | b"msvc" => "Microsoft Video 1",
        b"mrle" => "Microsoft RLE",
        b"rle " => "QuickTime Animation",
        b"rpza" => "QuickTime Video",
        b"smc " => "QuickTime Graphics",
        b"dvc " | b"dvcp" | b"dvpp" | b"dv5n" | b"dv5p" | b"dv50" => "DV",
        b"apch" | b"apcn" | b"apcs" | b"apco" | b"ap4h" | b"ap4x" => "Apple ProRes",
        b"avdn" | b"avdh" => "DNxHD or DNxHR, of Avid",
        b"cfhd" => "CineForm, of GoPro",
        b"apv1" => "APV, of phones and cameras",
        b"ffv1" => "FFV1, lossless",
        b"hfyu" => "HuffYUV, lossless",
        b"ffvh" => "HuffYUV of FFmpeg, lossless",
        b"theo" => "Theora",
        b"mpg4" | b"mp41" | b"div1" => "MS-MPEG4, version 1",
        b"mp42" | b"div2" => "MS-MPEG4, version 2",
        b"mp43" | b"div3" | b"div4" | b"div5" | b"div6" | b"ap41" | b"col0" | b"col1" | b"mpg3"
        | b"dvx3" => "MS-MPEG4, version 3, or DivX 3",
        b"wmv1" => "Windows Media Video 7",
        b"wmv2" => "Windows Media Video 8",
        b"wmv3" => "Windows Media Video 9, VC-1",
        b"wvc1" | b"vc-1" => "VC-1",
        b"ac-3" => "AC-3, Dolby Digital",
        b"ec-3" => "E-AC-3, Dolby Digital Plus",
        b"mlpa" => "Dolby TrueHD",
        b"dtsc" | b"dtse" | b"dtsl" | b"dtsh" | b"dtsx" => "DTS",
        b"mp4a" | b"adts" | b"latm" => "AAC",
        b"mpga" => "MP2 or MP3",
        // The numbers that Windows has for them.
        b"ms\x01\x60" | b"ms\x01\x61" => "Windows Media Audio",
        b"ms\x00\x0A" => "Windows Media Audio Voice",
        b"ms\x04\x01" => "Intel Music Coder",
        b"ms\x04\x02" => "Indeo Audio",
        b"samr" => "AMR, narrow",
        b"sawb" => "AMR, wide",
        b"ms\x01\x62" => "Windows Media Audio Professional",
        b"ms\x01\x63" => "Windows Media Audio, lossless",
        b"opus" => "Opus",
        b"spex" => "Speex",
        b"rv10" => "RealVideo 1",
        b"rv20" => "RealVideo G2",
        b"rv30" => "RealVideo 8",
        b"rv40" => "RealVideo 9 or 10",
        b"cook" => "Cook, of RealAudio",
        b"28_8" => "RealAudio 2, 28.8",
        b"14_4" => "RealAudio 1, 14.4",
        b"sipr" => "Sipro, of RealAudio",
        b"atrc" => "ATRAC 3",
        b"ralf" => "RealAudio, lossless",
        b"dsd " => "DSD, not compressed",
        b"dst " => "DST, which is DSD, lossless",
        b"mpc7" => "Musepack, version 7",
        b"mpc8" => "Musepack, version 8",
        b"nell" => "Nellymoser Asao",
        b"swfa" | b"ima4" | b"ms\x00\x02" | b"ms\x00\x11" => "ADPCM",
        b"agsm" | b"ms\x00\x31" => "GSM 06.10, a telephone's",
        b"vorb" => "Vorbis",
        b"flac" => "FLAC, lossless",
        b"alac" => "Apple Lossless",
        b"wvpk" => "WavPack",
        b"mac " => "Monkey's Audio, lossless",
        b"tta1" => "TTA (True Audio), lossless",
        b"ipcm" | b"fpcm" | b"sowt" | b"twos" | b"lpcm" | b"dvdp" | b"blup" | b"in24" | b"in32"
        | b"fl32" | b"fl64" | b"raw " => "plain samples, not compressed",
        b"alaw" | b"ulaw" => "G.711, a telephone's",
        b"utf8" | b"tx3g" | b"text" => "text",
        b"ass " | b"ssa " => "styled text, SSA or ASS",
        b"wvtt" | b"webv" => "text, WebVTT",
        b"mp4s" => "pictures of text, as DVDs have them",
        b"pgs " => "pictures of text, as Blu-rays have them",
        b"dvbs" => "pictures of text, as broadcasts have them",
        // ISO/IEC 14496-12, 8.12, and the names that films from iTunes have: whatever it is, it needs a key.
        b"enca" | b"encv" | b"drms" | b"drmi" => "encrypted, and cannot be played",
        _ => "not known here",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_told_by_the_calendar() {
        for (seconds, wanted) in [
            (0, "1970-01-01 00:00:00 UTC"),
            (951_782_399, "2000-02-28 23:59:59 UTC"),
            (951_782_400, "2000-02-29 00:00:00 UTC"),
            (951_868_800, "2000-03-01 00:00:00 UTC"),
            (1_782_864_000, "2026-07-01 00:00:00 UTC"),
            (4_107_542_400, "2100-03-01 00:00:00 UTC"),
            (-2_082_844_800, "1904-01-01 00:00:00 UTC"),
        ] {
            assert_eq!(moment(seconds), wanted);
        }
        // Whatever a file says, it is said and nothing overflows.
        assert!(moment(i64::MAX).ends_with("UTC") && moment(i64::MIN).ends_with("UTC"));
    }

    #[test]
    fn a_place_says_which_way() {
        assert_eq!(place(-33.8568, 151.2153), "33.85680° S, 151.21530° E");
        assert_eq!(place(36.5, -116.93), "36.50000° N, 116.93000° W");
        assert_eq!(place(0.0, 0.0), "0.00000° N, 0.00000° E");
        assert_eq!([4.25, -86.0].map(altitude), ["4.2 m above the sea", "86.0 m below the sea"]);
    }

    #[test]
    fn numbers_are_easy_to_read() {
        assert_eq!([999, 1000, 1_234_567].map(grouped), ["999", "1,000", "1,234,567"]);
        assert_eq!(bytes(113_550_445), "113 MB (113,550,445 bytes)");
        assert_eq!(bit_rate(23_976_500), "23.976 Mbit/s");
        assert_eq!(clock(5_025_678), "1:23:45.678");
    }

    /// A film cannot make rows or headings of its own, nor more than there is room for.
    #[test]
    fn a_text_stays_in_its_row_and_within_its_room() {
        let mut page = Page::default();
        page.head("Nothing in it");
        page.head("Head");
        page.row("a\tb\nc", "one\ttwo\r\n\nthree");
        assert_eq!(page.text, "Head\na b c\tone two\n\tthree\n");
        for _ in 0..10 {
            page.row("long", &"x".repeat(LONGEST_ABOUT / 5));
        }
        let own = page.end();
        assert!(own.len() <= LONGEST_ABOUT, "{}", own.len());
        assert_eq!(own.lines().last(), Some("Too long\t6 more rows are not shown"));
    }
}
