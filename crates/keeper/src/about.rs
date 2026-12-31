//! What a helper of its own reads of a file, once, and then ends: what is known of a film, in words, and which files are in a list. Whatever it
//! breaks over, the player goes on.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::fd::AsFd as _;
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::fs::FileExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use capstan_talk::{ABOUT, LIST, Told};
use rustix::fs::MemfdFlags;

use crate::helper::Helper;
use crate::{Broken, Why};

/// Rows of a name and a value with a tab between them, and headings, which have none. Any of it may be anybody's words. Waits for it, on a
/// thread that may.
///
/// # Errors
/// Why there is none. It is tried once: nobody needs it to see the film.
pub fn about(program: &Path, film: &Path, patience: Duration) -> Result<String, Why> {
    let text = read(program, film, ABOUT, patience)?;
    String::from_utf8(text).map_err(|_error| Why::Broke(Broken::Nonsense))
}

/// The files that a list names (`.m3u`), as it names them: what is not whole is meant from the folder of the list. They may be anything, and
/// are only for a helper to open. Waits for it.
///
/// # Errors
/// Why there are none. It is tried once.
pub fn list(program: &Path, list: &Path, patience: Duration) -> Result<Vec<PathBuf>, Why> {
    let names = read(program, list, LIST, patience)?;
    let names = names.split(|own| *own == 0).filter(|own| !own.is_empty());
    Ok(names.map(|own| OsString::from_vec(own.to_vec()).into()).collect())
}

/// What the helper puts where both can see it, once told `what` it is to do.
fn read(program: &Path, file: &Path, what: &str, patience: Duration) -> Result<Vec<u8>, Why> {
    let shared = rustix::fs::memfd_create("about", MemfdFlags::CLOEXEC);
    let shared = File::from(shared.map_err(|_error| Why::NotStarted)?);
    let helper = Helper::start(program, &[file.as_os_str(), OsStr::new(what)], &[shared.as_fd()]);
    let helper = helper.map_err(|_error| Why::NotStarted)?;
    let message = helper.hear(patience).map_err(Why::Broke)?;
    if !helper.is_locked_in() {
        return Err(Why::Broke(Broken::NotLockedIn));
    }
    let nonsense = Why::Broke(Broken::Nonsense);
    let bytes = match Told::read(&message).map_err(|_malformed| nonsense)? {
        Told::About { bytes } if what == ABOUT => bytes,
        Told::List { bytes } if what == LIST => bytes,
        Told::Nothing(reason) => return Err(Why::Said(reason)),
        Told::Sound(_) | Told::Block { .. } | Told::About { .. } | Told::List { .. } => {
            return Err(nonsense);
        }
    };
    // As many as were read as a number that is not too large.
    let mut own = vec![0; usize::try_from(bytes).map_err(|_too_many| nonsense)?];
    shared.read_exact_at(&mut own, 0).map_err(|_error| nonsense)?;
    Ok(own)
}
