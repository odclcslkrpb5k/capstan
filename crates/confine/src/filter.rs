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

/// What Intel's driver asks of its device once it has started, by the numbers in the system's `i915_drm.h`, and
/// `drm.h` for the first. Seen in a trial: `docs/trials.md`.
const DRIVER: [u64; 10] = [
    0x09, // GEM_CLOSE
    0x57, // GEM_BUSY
    0x5B, // GEM_CREATE
    0x5F, // GEM_SET_DOMAIN
    0x61, // GEM_SET_TILING
    0x64, // GEM_MMAP_OFFSET
    0x66, // GEM_MADVISE
    0x69, // GEM_EXECBUFFER2
    0x6C, // GEM_WAIT
    0x72, // GET_RESET_STATS
];

/// Where a request says whose it is, and its number there. The rest is a size, which the system takes from its own table.
const REQUEST: u64 = 0xFFFF;

/// Requests to a graphics processor: `DRM_IOCTL_BASE`, the letter d, where a request says whose it is.
const GRAPHICS: u64 = 0x6400;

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
    let chip = reach.chip.as_ref();
    let one = |own: BorrowedFd<'_>| {
        Rule::new(vec![is(0, Is::Eq, bits(own.as_raw_fd()))?, nowhere.clone()])
    };
    let talk = [Some(reach.talk), chip.map(|own| own.talk)].into_iter().flatten();
    let talk: Vec<_> = talk.map(one).collect::<Result<_, _>>()?;
    list.insert(libc::SYS_recvfrom, talk.clone());
    list.insert(libc::SYS_sendto, talk);
    let read = [Some(reach.film), chip.map(|own| own.picture)];
    list.insert(libc::SYS_pread64, on(&read.into_iter().flatten().collect::<Vec<_>>())?);
    let written: Vec<_> = reach.buffers.iter().copied().chain(chip.map(|own| own.work)).collect();
    if !written.is_empty() {
        list.insert(libc::SYS_pwrite64, on(&written)?);
    }
    // A debug build asks whether a descriptor is still open before it closes it.
    list.insert(libc::SYS_fcntl, vec![Rule::new(vec![is(1, Is::Eq, bits(libc::F_GETFD))?])?]);
    // Memory from no file, that is never run as a program. Not only private: random numbers are kept
    // in a kind that the system may drop.
    let anonymous = has(3, libc::MAP_ANONYMOUS)?;
    let mut mapped = vec![Rule::new(vec![lacks(2, libc::PROT_EXEC)?, anonymous])?];
    if let Some(device) = reach.device {
        let device = bits(device);
        mapped.push(Rule::new(vec![lacks(2, libc::PROT_EXEC)?, is(4, Is::Eq, device)?])?);
        let one = |number| {
            let request = is(1, Is::MaskedEq(REQUEST), GRAPHICS | number)?;
            Rule::new(vec![is(0, Is::Eq, device)?, request])
        };
        list.insert(libc::SYS_ioctl, DRIVER.into_iter().map(one).collect::<Result<_, _>>()?);
    }
    list.insert(libc::SYS_mmap, mapped);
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

fn program(
    list: BTreeMap<i64, Vec<Rule>>,
    otherwise: Action,
    listed: Action,
) -> Result<BpfProgram, BackendError> {
    SeccompFilter::new(list, otherwise, listed, TargetArch::x86_64)?.try_into()
}

/// The filter that ends the process at what is not on the list.
fn only_listed(reach: &Reach<'_>) -> Result<BpfProgram, BackendError> {
    allowed(reach).and_then(|list| program(list, Action::KillProcess, Action::Allow))
}

/// Turns the filters on for all threads.
pub(crate) fn turn_on(reach: &Reach<'_>) -> Result<(), Error> {
    // `clone3` hides in memory what it is to make, where no filter sees it. If the system seems to
    // lack it, glibc takes `clone`.
    let lacking = Action::Errno(libc::ENOSYS.cast_unsigned());
    let absent = program([(libc::SYS_clone3, Vec::new())].into(), Action::Allow, lacking);
    let listed = only_listed(reach).map_err(Error::Backend)?;
    seccompiler::apply_filter_all_threads(&absent.map_err(Error::Backend)?)?;
    seccompiler::apply_filter_all_threads(&listed)
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::os::fd::AsFd as _;

    use super::*;

    /// What the system does with a call, by the filter itself: it is a program for a machine with one number in hand
    /// (`linux/filter.h`). So calls can be tried that only a driver makes.
    fn is_allowed(program: &BpfProgram, call: i64, arguments: [u64; 6]) -> bool {
        // As the filter sees a call (`seccomp_data`): its number, the kind of machine, its place, and what it is given.
        let call = u32::try_from(call).unwrap();
        let mut seen = vec![call, 0xC000_003E, 0, 0];
        for own in arguments {
            let halves = [own & 0xFFFF_FFFF, own >> 32];
            seen.extend(halves.map(|half| u32::try_from(half).unwrap()));
        }
        let (mut at, mut hand) = (0, 0_u32);
        loop {
            let step = &program[at];
            let jump = |holds: bool| usize::from(if holds { step.jt } else { step.jf });
            at = at.saturating_add(1);
            match step.code {
                0x20 => hand = seen[usize::try_from(step.k).unwrap() / 4],
                0x54 => hand &= step.k,
                0x05 => at = at.saturating_add(usize::try_from(step.k).unwrap()),
                0x15 => at = at.saturating_add(jump(hand == step.k)),
                0x25 => at = at.saturating_add(jump(hand > step.k)),
                0x35 => at = at.saturating_add(jump(hand >= step.k)),
                0x06 => return step.k == libc::SECCOMP_RET_ALLOW,
                other => panic!("a step that is not known: {other:#x}"),
            }
        }
    }

    /// The numbers of a device and of another file, and what each may do with and without a device.
    fn with_device(look: impl Fn([u64; 2], &BpfProgram, &BpfProgram)) {
        let files = [(); 4].map(|()| File::open("/dev/null").unwrap());
        let [talk, film, buffer, device] = files.each_ref().map(|own| own.as_fd());
        let buffers = [buffer];
        let without = Reach { talk, film, buffers: &buffers, chip: None, device: None };
        let with = Reach { device: Some(device.as_raw_fd()), ..without };
        let numbers = [device, film].map(|own| bits(own.as_raw_fd()));
        look(numbers, &only_listed(&with).unwrap(), &only_listed(&without).unwrap());
    }

    #[test]
    fn a_driver_asks_its_device_for_what_was_seen_and_nothing_else() {
        with_device(|[device, film], with, without| {
            let mut allowed = Vec::new();
            for request in 0..=REQUEST {
                // Both ways, and sixteen bytes long, as many of them are.
                let ask = |on| [on, 0xC010_0000 | request, 0, 0, 0, 0];
                if is_allowed(with, libc::SYS_ioctl, ask(device)) {
                    allowed.push(request);
                }
                assert!(!is_allowed(with, libc::SYS_ioctl, ask(film)), "{request:#x}");
                assert!(!is_allowed(without, libc::SYS_ioctl, ask(device)), "{request:#x}");
            }
            assert_eq!(allowed, DRIVER.map(|own| 0x6400 | own));
        });
    }

    #[test]
    fn what_is_shared_with_a_driver_goes_one_way() {
        let files = [(); 6].map(|()| File::open("/dev/null").unwrap());
        let [talk, film, buffer, other, work, picture] = files.each_ref().map(|own| own.as_fd());
        let buffers = [buffer];
        let chip = Some(crate::Chip { talk: other, work, picture });
        let own = Reach { talk, film, buffers: &buffers, chip, device: None };
        let all = [talk, film, buffer, other, work, picture];
        let of = |own: Reach<'_>, call| {
            let own = only_listed(&own).unwrap();
            all.map(|file| is_allowed(&own, call, [bits(file.as_raw_fd()), 0, 0, 0, 0, 0]))
        };
        for call in [libc::SYS_recvfrom, libc::SYS_sendto] {
            assert_eq!(of(own, call), [true, false, false, true, false, false]);
            assert_eq!(
                of(Reach { chip: None, ..own }, call),
                [true, false, false, false, false, false]
            );
        }
        assert_eq!(of(own, libc::SYS_pread64), [false, true, false, false, false, true]);
        assert_eq!(of(own, libc::SYS_pwrite64), [false, false, true, false, true, false]);
    }

    #[test]
    fn only_a_device_is_mapped_and_never_run() {
        with_device(|[device, film], with, without| {
            let map = |program, protection, flags, file| {
                let asked = [0, 4096, bits(protection), bits(flags), file, 0];
                is_allowed(program, libc::SYS_mmap, asked)
            };
            let (read, run) = (libc::PROT_READ | libc::PROT_WRITE, libc::PROT_EXEC);
            assert!(map(with, read, libc::MAP_SHARED, device));
            assert!(!map(with, read | run, libc::MAP_SHARED, device));
            assert!(!map(with, read, libc::MAP_SHARED, film));
            assert!(!map(without, read, libc::MAP_SHARED, device));
            let none = u64::from(u32::MAX);
            for program in [with, without] {
                let own = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS;
                assert!(map(program, read, own, none) && !map(program, run, own, none));
            }
        });
    }
}
