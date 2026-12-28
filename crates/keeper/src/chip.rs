//! The program that has the driver of the graphics processor (`docs/plan.md`, section 7), as the player's side sees it: started here, as a helper
//! starts nothing, and spoken to only by that. It never gets the film.

use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;

use capstan_confine::ENVIRONMENT;
use capstan_talk::hand_over;
use rustix::fs::{MemfdFlags, memfd_create};

use crate::When;

/// The program, or what it is started with. Dropping it kills it.
#[derive(Debug)]
pub(crate) struct Chip {
    program: PathBuf,
    /// Its end of the socket, until it is started.
    talk: Option<UnixStream>,
    child: Option<Child>,
    when: When,
}

impl Chip {
    /// Prepares it, and gives what a helper needs for it: the other end, and the memory for work and for pictures.
    pub(crate) fn new(program: PathBuf, when: When) -> io::Result<(Self, [OwnedFd; 3])> {
        let (theirs, talk) = UnixStream::pair()?;
        let work = memfd_create("work", MemfdFlags::CLOEXEC)?;
        let picture = memfd_create("picture", MemfdFlags::CLOEXEC)?;
        hand_over(&theirs, &[work.as_fd(), picture.as_fd()])?;
        Ok((Self { program, talk: Some(talk), child: None, when }, [theirs.into(), work, picture]))
    }

    /// Whether it was started, or could not be.
    pub(crate) const fn is_started(&self) -> bool {
        self.talk.is_none()
    }

    /// Whether it waits for the helper to be too slow.
    pub(crate) fn waits(&self) -> bool {
        self.when == When::Slow && !self.is_started()
    }

    /// Starts it, once. If that fails its socket is closed, by which the helper knows, and decodes the film itself.
    pub(crate) fn start(&mut self) {
        let Some(talk) = self.talk.take() else { return };
        self.child = Command::new(&self.program)
            .env_clear()
            .env(ENVIRONMENT.0, ENVIRONMENT.1)
            .stdin(Stdio::from(OwnedFd::from(talk)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok();
    }
}

impl Drop for Chip {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else { return };
        // It may have ended already.
        drop(child.kill());
        // One that waits for its device ends only when that lets it, so nobody here waits.
        drop(thread::Builder::new().spawn(move || child.wait()));
    }
}
