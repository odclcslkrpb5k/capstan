//! How a helper gets the memory that it shares with the player: once, before it locks itself in.

use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};

/// The most that are handed over: [`crate::BUFFERS`], and the one for [`crate::Glimpse`]s after them.
const MOST: usize = 5;

/// Room for the descriptors in one message, as the system lays it out.
const SPACE: usize = rustix::cmsg_space!(ScmRights(MOST));

/// The one byte that the descriptors travel with, as none can go alone.
const MARK: u8 = 1;

/// Sends the buffers. The player does so before anything else.
///
/// # Errors
/// As the system says, and where they are more than 5.
pub fn hand_over(talk: &UnixStream, buffers: &[BorrowedFd<'_>]) -> io::Result<()> {
    let mut space = [MaybeUninit::uninit(); SPACE];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !control.push(SendAncillaryMessage::ScmRights(buffers)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let sent = sendmsg(talk, &[IoSlice::new(&[MARK])], &mut control, SendFlags::NOSIGNAL)?;
    if sent == 1 { Ok(()) } else { Err(io::ErrorKind::WriteZero.into()) }
}

/// Waits for the buffers, in the helper.
///
/// # Errors
/// As the system says, and where something else came, or another number of them.
pub fn take_over<const COUNT: usize>(talk: &UnixStream) -> io::Result<[OwnedFd; COUNT]> {
    let mut space = [MaybeUninit::uninit(); SPACE];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut mark = [0];
    recvmsg(talk, &mut [IoSliceMut::new(&mut mark)], &mut control, RecvFlags::CMSG_CLOEXEC)?;
    let mut buffers = Vec::new();
    for message in control.drain() {
        if let RecvAncillaryMessage::ScmRights(own) = message {
            buffers.extend(own);
        }
    }
    let wrong = |_| io::Error::from(io::ErrorKind::InvalidData);
    if mark == [MARK] { buffers.try_into().map_err(wrong) } else { Err(wrong(buffers)) }
}
