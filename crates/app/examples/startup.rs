//! Times the player from being started until its picture can be seen: `startup CAPSTAN ROUNDS FILM
//! [ARGUMENTS]`, on the X server of `DISPLAY`. The middle of the picture must not be black, and there
//! must be no window manager. Milliseconds: least, median, 95th percentile, most.

#![expect(clippy::print_stdout, reason = "an example that prints")]

use std::error::Error;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, MapState};
use x11rb::rust_connection::RustConnection;

type Outcome<T> = Result<T, Box<dyn Error>>;

/// Far longer than a start may take.
const LONG: Duration = Duration::from_secs(20);

/// Ends with whoever holds it.
struct Player(Child);

impl Drop for Player {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

/// Where the middle of a window is that was not there before, once it can be seen.
fn middle(x: &RustConnection, root: u32, before: &[u32]) -> Outcome<Option<(i16, i16)>> {
    for own in x.query_tree(root)?.reply()?.children {
        // It may be gone by now.
        let Ok(state) = x.get_window_attributes(own)?.reply() else { continue };
        let Ok(place) = x.get_geometry(own)?.reply() else { continue };
        // A helper window of the toolkit's has no size to speak of.
        if !before.contains(&own) && state.map_state == MapState::VIEWABLE && place.width > 16 {
            let half = |own: u16| i16::try_from(own / 2).unwrap_or(0);
            let at = |from: i16, own| from.saturating_add(half(own));
            return Ok(Some((at(place.x, place.width), at(place.y, place.height))));
        }
    }
    Ok(None)
}

/// Waits until there are only these windows. The server may need a moment to notice that a player has ended, and the next one may then get a window of
/// the same number: it would not be told from the last.
fn wait_until_gone(x: &RustConnection, root: u32, before: &[u32]) -> Outcome<()> {
    let began = Instant::now();
    while x.query_tree(root)?.reply()?.children.iter().any(|own| !before.contains(own)) {
        if began.elapsed() > LONG {
            return Err("the last window stays".into());
        }
    }
    Ok(())
}

/// How long until there is a window that was not there before, and until there is a picture in it.
fn start(
    x: &RustConnection,
    root: u32,
    before: &[u32],
    words: &[String],
) -> Outcome<(Duration, Duration)> {
    let [program, more @ ..] = words else { return Err("no program".into()) };
    wait_until_gone(x, root, before)?;
    let began = Instant::now();
    let _player = Player(Command::new(program).args(more).spawn()?);
    let mut window = None;
    while began.elapsed() < LONG {
        let Some((column, line)) = middle(x, root, before)? else { continue };
        let window = *window.get_or_insert_with(|| began.elapsed());
        let image = x.get_image(ImageFormat::Z_PIXMAP, root, column, line, 1, 1, !0)?.reply()?;
        if image.data.iter().take(3).any(|own| *own > 24) {
            return Ok((window, began.elapsed()));
        }
    }
    Err("no picture came".into())
}

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let at = |percent: usize| {
        let place = times.len().saturating_sub(1).saturating_mul(percent).div_ceil(100);
        times.get(place).map_or(0.0, |own| own.as_secs_f64() * 1e3)
    };
    let count = times.len();
    println!(
        "{what}: {count} times, {:.1} least, {:.1} median, {:.1} p95, {:.1} most",
        at(0),
        at(50),
        at(95),
        at(100)
    );
}

fn main() -> Outcome<()> {
    let mut words: Vec<String> = std::env::args().skip(1).collect();
    if words.len() < 3 {
        return Err("startup CAPSTAN ROUNDS FILM [ARGUMENTS]".into());
    }
    let rounds: usize = words.remove(1).parse()?;
    let (x, screen) = RustConnection::connect(None)?;
    let root = x.setup().roots.get(screen).ok_or("no screen")?.root;
    // The first one warms the caches, of the font too.
    let before = x.query_tree(root)?.reply()?.children;
    start(&x, root, &before, &words)?;
    let (mut windows, mut pictures) = (Vec::new(), Vec::new());
    for _ in 0..rounds {
        let (window, picture) = start(&x, root, &before, &words)?;
        windows.push(window);
        pictures.push(picture);
    }
    report("window", windows);
    report("picture", pictures);
    Ok(())
}
