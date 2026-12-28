//! The one program that has the driver of the graphics processor, and never a film: `docs/plan.md`, section 7. The helper starts nothing and
//! opens nothing for it: it gets a socket as standard input, and two pieces of memory over that. It starts the driver, locks itself in,
//! and then makes a picture of each job. At any error it ends.

mod driver;

use std::error::Error;
use std::fs;
use std::fs::File;
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::fd::{AsFd as _, RawFd};
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{self, ExitCode};

use capstan_coded::{Call, Job, Made, Start};
use capstan_confine::{Limits, Reach, lock_in};
use capstan_talk::take_over;

use driver::Driver;

/// The first graphics processor, as the system names it where nothing is shown by it, only computed.
const DEVICE: &str = "/dev/dri/renderD128";

/// Address space: for the driver, and for the pictures that it maps, of which 20 of 4096 by 4096 are 0.5 GB.
const MEMORY: u64 = 4 << 30;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        // Nobody can be told: the helper sees that it ended.
        Err(_) => ExitCode::FAILURE,
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let talk = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let [work, picture] = take_over(&talk)?.map(File::from);
    let mut first = [0; Start::LENGTH];
    (&talk).read_exact(&mut first)?;
    let driver = Driver::start(Path::new(DEVICE), Start::read(&first)?)?;
    let reach = Reach {
        talk: talk.as_fd(),
        film: work.as_fd(),
        buffers: &[picture.as_fd()],
        chip: None,
        device: Some(device()?),
    };
    lock_in(&reach, Limits { memory: MEMORY, buffer: driver.length() })?;
    // That it is there, and locked in.
    (&talk).write_all(&Made { number: 0 }.write()?)?;
    let mut bytes = [0; Call::LENGTH];
    let mut read = (Vec::new(), Vec::new());
    loop {
        match (&talk).read_exact(&mut bytes) {
            Ok(()) => {}
            // The helper wants no more. The driver is not taken down, as it would ask its device for more than the lock allows: the system
            // does that for whatever ends.
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => process::exit(0),
            Err(error) => return Err(error.into()),
        }
        let call = Call::read(&bytes)?;
        // Copied, so that nobody changes it after it was looked at.
        fill(&work, &mut read.0, 0, call.job)?;
        fill(&work, &mut read.1, call.job.into(), call.coded)?;
        let job = Job::read(&read.0, call.coded)?;
        driver.make(&job, &read.1, call.is_wanted.then_some(&picture))?;
        (&talk).write_all(&Made { number: call.number }.write()?)?;
    }
}

/// Reads so many bytes from a place on, instead of what was there.
fn fill(from: &File, to: &mut Vec<u8>, at: u64, length: u32) -> Result<(), Box<dyn Error>> {
    let length = usize::try_from(length)?;
    to.try_reserve(length.saturating_sub(to.len()))?;
    to.resize(length, 0);
    Ok(from.read_exact_at(to, at)?)
}

/// The number under which the driver opened the device. An error where that is not one, as only one is let through the lock.
fn device() -> Result<RawFd, Box<dyn Error>> {
    let mut all = Vec::new();
    for own in fs::read_dir("/proc/self/fd")? {
        let own = own?;
        // The one that lists them is closed by the time that it is looked at.
        if fs::read_link(own.path()).is_ok_and(|to| to == Path::new(DEVICE)) {
            all.push(own.file_name().to_string_lossy().parse()?);
        }
    }
    match all.as_slice() {
        [one] => Ok(*one),
        _ => Err("the device is not open once".into()),
    }
}
