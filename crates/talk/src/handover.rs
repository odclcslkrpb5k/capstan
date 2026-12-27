//! How the helper gets the frame buffers: once, before it locks itself in.

use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};

/// [`crate::BUFFERS`], and the one for [`crate::Glimpse`]s after them.
const COUNT: usize = 5;

/// Room for the descriptors in one message, as the system lays it out.
const SPACE: usize = rustix::cmsg_space!(ScmRights(COUNT));

/// The one byte that the descriptors travel with, as none can go alone.
const MARK: u8 = 1;

/// Sends the frame buffers. The player does so before anything else.
///
/// # Errors
/// As the system says.
pub fn hand_over(talk: &UnixStream, buffers: [BorrowedFd<'_>; COUNT]) -> io::Result<()> {
    let mut space = [MaybeUninit::uninit(); SPACE];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !control.push(SendAncillaryMessage::ScmRights(&buffers)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let sent = sendmsg(talk, &[IoSlice::new(&[MARK])], &mut control, SendFlags::NOSIGNAL)?;
    if sent == 1 { Ok(()) } else { Err(io::ErrorKind::WriteZero.into()) }
}

/// Waits for the frame buffers, in the helper.
///
/// # Errors
/// As the system says, and where something else came.
pub fn take_over(talk: &UnixStream) -> io::Result<[OwnedFd; COUNT]> {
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
