//! The list of system calls that a process which reads a film may still make.

use std::collections::BTreeMap;
use std::os::fd::{AsRawFd as _, BorrowedFd};

use seccompiler::{
    BackendError, BpfProgram, Error, SeccompAction as Action, SeccompCmpArgLen as Length,
    SeccompCmpOp as Is, SeccompCondition as Condition, SeccompFilter, SeccompRule as Rule,
    TargetArch,
};

use crate::Reach;

/// Allowed whatever the arguments. None of them reaches anything that is not the process's own.
const FREE: [i64; 21] = [
    // Memory it has, and waiting for another thread.
    libc::SYS_brk,
    libc::SYS_madvise,
    libc::SYS_mremap,
    libc::SYS_munmap,
    libc::SYS_futex,
    // A thread that begins or ends.
    libc::SYS_exit,
    libc::SYS_exit_group,
    libc::SYS_getpid,
    libc::SYS_gettid,
    libc::SYS_rseq,
    libc::SYS_rt_sigprocmask,
    libc::SYS_rt_sigreturn,
    libc::SYS_sched_getaffinity,
    libc::SYS_set_robust_list,
    libc::SYS_sigaltstack,
    // The time, waiting, and the numbers that hash maps begin from.
    libc::SYS_clock_gettime,
    libc::SYS_clock_nanosleep,
    libc::SYS_getrandom,
    libc::SYS_restart_syscall,
    libc::SYS_sched_yield,
    libc::SYS_close,
];

/// What makes a new thread, and not a new process.
const THREAD: i32 =
    libc::CLONE_VM | libc::CLONE_FS | libc::CLONE_FILES | libc::CLONE_SIGHAND | libc::CLONE_THREAD;

/// A flag of the system's as the filter compares it: 32 bits, whatever the sign.
fn bits(flag: i32) -> u64 {
    u64::from(flag.cast_unsigned())
}

fn is(argument: u8, operator: Is, value: u64) -> Result<Condition, BackendError> {
    Condition::new(argument, Length::Dword, operator, value)
}

/// That all these bits are set.
fn has(argument: u8, flags: i32) -> Result<Condition, BackendError> {
    is(argument, Is::MaskedEq(bits(flags)), bits(flags))
}

/// That none of these bits is set.
fn lacks(argument: u8, flags: i32) -> Result<Condition, BackendError> {
    is(argument, Is::MaskedEq(bits(flags)), 0)
}

/// That the first argument is one of these descriptors: one rule for each.
fn on(descriptors: &[BorrowedFd<'_>]) -> Result<Vec<Rule>, BackendError> {
    let one = |own: &BorrowedFd<'_>| Rule::new(vec![is(0, Is::Eq, bits(own.as_raw_fd()))?]);
    descriptors.iter().map(one).collect()
}

fn allowed(reach: &Reach<'_>) -> Result<BTreeMap<i64, Vec<Rule>>, BackendError> {
    let mut list: BTreeMap<i64, Vec<Rule>> = FREE.map(|call| (call, Vec::new())).into();
    // How the standard library reads and writes a socket. An address would send it elsewhere.
    let nowhere = Condition::new(4, Length::Qword, Is::Eq, 0)?;
    let talk = Rule::new(vec![is(0, Is::Eq, bits(reach.talk.as_raw_fd()))?, nowhere])?;
    list.insert(libc::SYS_recvfrom, vec![talk.clone()]);
    list.insert(libc::SYS_sendto, vec![talk]);
    list.insert(libc::SYS_pread64, on(&[reach.film])?);
    if !reach.buffers.is_empty() {
        list.insert(libc::SYS_pwrite64, on(reach.buffers)?);
    }
    // A debug build asks whether a descriptor is still open before it closes it.
    list.insert(libc::SYS_fcntl, vec![Rule::new(vec![is(1, Is::Eq, bits(libc::F_GETFD))?])?]);
    // Memory from no file, that is never run as a program. Not only private: random numbers are kept
    // in a kind that the system may drop.
    let anonymous = has(3, libc::MAP_ANONYMOUS)?;
    list.insert(libc::SYS_mmap, vec![Rule::new(vec![lacks(2, libc::PROT_EXEC)?, anonymous])?]);
    list.insert(libc::SYS_mprotect, vec![Rule::new(vec![lacks(2, libc::PROT_EXEC)?])?]);
    list.insert(libc::SYS_clone, vec![Rule::new(vec![has(0, THREAD)?])?]);
    // `absent` answers it.
    list.insert(libc::SYS_clone3, Vec::new());
    // Ending itself for want of memory, which must look different from a forbidden call.
    let own = is(0, Is::Eq, u64::from(std::process::id()))?;
    let abort = is(2, Is::Eq, bits(libc::SIGABRT))?;
    list.insert(libc::SYS_tgkill, vec![Rule::new(vec![own, abort])?]);
    Ok(list)
}

/// Turns the filters on for all threads.
pub(crate) fn turn_on(reach: &Reach<'_>) -> Result<(), Error> {
    let program = |list, otherwise, listed| -> Result<BpfProgram, BackendError> {
        SeccompFilter::new(list, otherwise, listed, TargetArch::x86_64)?.try_into()
    };
    // `clone3` hides in memory what it is to make, where no filter sees it. If the system seems to
    // lack it, glibc takes `clone`.
    let lacking = Action::Errno(libc::ENOSYS.cast_unsigned());
    let absent = program([(libc::SYS_clone3, Vec::new())].into(), Action::Allow, lacking);
    let listed = allowed(reach)
        .and_then(|list| program(list, Action::KillProcess, Action::Allow))
        .map_err(Error::Backend)?;
    seccompiler::apply_filter_all_threads(&absent.map_err(Error::Backend)?)?;
    seccompiler::apply_filter_all_threads(&listed)
}
