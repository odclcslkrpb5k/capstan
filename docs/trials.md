# Trials of milestone M0

What was tried before building, and what came of it. The programs were thrown away.

## Confinement (2026-12-26)

**Question:** does a threaded decoder run under the system-call filter of the plan's section 3, and
does each forbidden call kill it?

**Answer: yes, with glibc, given the three measures below.** paranoid-av1 at `2fbf873`, seccompiler
0.5.0, glibc 2.41 and static musl, in a container. Each case is a process of its own, and
`strace` named the call that ended it.

- *Killed, at the forbidden call itself:* opening and creating a file, a socket of either kind,
  starting a program, a thread where threads are not allowed, a memory file, `prctl`, limits, a
  signal to another process, copying a descriptor, `stat`, changing a file's length. `abort` also
  ends as a forbidden call.
- *Lives:* decoding on 1 and 4 threads, also with 3 GiB of address space; a panic, on a thread too;
  a refused allocation; giving memory back; sleeping; reading the film. After the lock, new threads
  are possible, and new processes are not.
- *A backtrace dies,* as it reads files. The helper must not ask for one.

What glibc does unasked, and what we do about it:

| It does | When | Measure |
|---|---|---|
| Installs a signal handler | first thread | Start and end one thread before the lock (Engineer: a case without it must die) |
| Reads `/proc/sys/vm/overcommit_memory` | first time a thread gives memory back | The same thread allocates and frees enough before the lock |
| Reads `/sys/devices/system/cpu/online` | many threads allocating at once: 30 of 30 runs killed | The player starts the helper with `glibc.malloc.arena_max` set: 0 of 30 (Eliminate) |
| Asks which processors it may use | each thread | Allowed: it reads nothing but that |

musl needs none of this, but decoded at half the speed: 48 pictures of 720p on one thread took 721
ms (median of 7, worst 725) against 330 ms (worst 359), taken by turns on a busy machine (load 43
to 49). The filter itself cost nothing that could be seen: 514 ms with, 512 without, on 4 threads.

## AV1 speed (2026-12-26, to be repeated)

**Not a result yet.** The machine was in use: its load was 1.8 at the start and 18 at the end. One
run of each. paranoid-av1 as it was shortly before `2fbf873`, each frame's tiles on threads. Films:
Chimera and Sparks (Netflix, open licence). Frames a second, for a stretch of middling size and for
the largest in the part of the film that was fetched:

| Film | Pictures | 1 thread | 4 threads | 8 threads |
|---|---|---|---|---|
| 1280x720, 24 fps, 8 bits | 48 | 21.6 / 17.3 | 33.7 / 18.7 | 31.7 / 19.9 |
| 1920x1080, 24 fps, 8 bits | 48 | 16.9 / 7.3 | 27.3 / 13.7 | 27.0 / 13.9 |
| 1920x1080, 60 fps, 10 bits | 60 | 13.0 / 7.5 | 15.8 / 17.8 | 16.2 / 18.7 |
| 3840x2160, 24 fps, 10 bits | 16 | 3.7 / 2.2 | 7.4 / 4.1 | 9.1 / 4.2 |

The first picture of a stretch, a keyframe, took 31 to 51 ms at 720p, 58 to 126 ms at 1080p and 146
to 402 ms at 4K, on 4 or 8 threads.

What it suggests, even so: threads within a frame stop helping at four, so whole frames must be
decoded side by side. 720p is within reach; 1080p at 60 and 4K are not, by a factor of about 3 to 6.
