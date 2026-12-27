//! What is known of a film, in words. A helper of its own reads that, once somebody asks: whatever it breaks over, the film goes on.

use std::ffi::OsStr;
use std::fs::File;
use std::os::fd::AsFd as _;
use std::os::unix::fs::FileExt as _;
use std::path::Path;
use std::time::Duration;

use capstan_talk::{ABOUT, Told};
use rustix::fs::MemfdFlags;

use crate::helper::Helper;
use crate::{Broken, Why};

/// Rows of a name and a value with a tab between them, and headings, which have none. Any of it may be anybody's words. Waits for it, on a
/// thread that may.
///
/// # Errors
/// Why there is none. It is tried once: nobody needs it to see the film.
pub fn about(program: &Path, film: &Path, patience: Duration) -> Result<String, Why> {
    let shared = rustix::fs::memfd_create("about", MemfdFlags::CLOEXEC);
    let shared = File::from(shared.map_err(|_error| Why::NotStarted)?);
    let told = [film.as_os_str(), OsStr::new(ABOUT)];
    let helper = Helper::start(program, &told, &[shared.as_fd()]);
    let helper = helper.map_err(|_error| Why::NotStarted)?;
    let message = helper.hear(patience).map_err(Why::Broke)?;
    if !helper.is_locked_in() {
        return Err(Why::Broke(Broken::NotLockedIn));
    }
    let nonsense = Why::Broke(Broken::Nonsense);
    match Told::read(&message).map_err(|_malformed| nonsense)? {
        Told::About { bytes } => {
            // As many as were read as a number that is not too large.
            let mut text = vec![0; usize::try_from(bytes).map_err(|_too_many| nonsense)?];
            shared.read_exact_at(&mut text, 0).map_err(|_error| nonsense)?;
            String::from_utf8(text).map_err(|_error| nonsense)
        }
        Told::Nothing(reason) => Err(Why::Said(reason)),
        Told::Sound(_) | Told::Block { .. } => Err(nonsense),
    }
}
