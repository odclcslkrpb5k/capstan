# Trials of milestone M0

What was tried before building, and what came of it. The programs were thrown away.

## Display (2026-12-26)

**Question:** what does a frame cost from sealed buffer to screen, and what does the Present
extension say under Xfce's compositor?

**Answer: almost nothing for us, and no refresh was missed** in 1500 frames. A laptop with an
i7-8650U, X.Org 21.1.22, xfwm4 compositing, load 1.2, two screens of 1920x1080 of which one was used.
Five cases of 300 frames, one run each. The program waited for each frame to be reported as shown,
then wrote the next into one of four sealed memory files and asked for it at the next refresh.
Milliseconds, median / p95 / worst:

| Case | Write pixels | Ask to show | Asked to shown | Asked to buffer free |
|---|---|---|---|---|
| 1280x720, shared pixmap | 1.96 / 2.29 / 2.52 | 0.04 / 0.05 / 0.12 | 12.5 / 15.4 / 15.7 | 14.0 / 15.8 / 16.7 |
| the same in a child window | 2.02 / 2.24 / 4.17 | 0.04 / 0.05 / 0.08 | 12.4 / 15.2 / 15.7 | 13.8 / 15.6 / 17.5 |
| 1280x720, copied by the server first | 1.95 / 2.21 / 4.19 | 0.05 / 0.07 / 0.11 | 13.8 / 16.0 / 17.9 | 14.0 / 15.8 / 18.1 |
| fullscreen, shared pixmap | 4.33 / 4.92 / 5.47 | 0.04 / 0.06 / 0.09 | 8.5 / 14.0 / 16.0 | 10.6 / 14.6 / 22.1 |
| fullscreen, copied by the server first | 3.98 / 4.94 / 5.21 | 0.05 / 0.06 / 0.16 | 11.0 / 14.3 / 27.4 | 11.1 / 14.2 / 27.1 |

- Reported times of successive frames were 16.64 to 16.67 ms apart in every case.
- A pixmap can lie directly on a shared buffer (`shared_pixmaps` is true).
- A child window and the main one do equally well. So does the extra copy, on this server.
- Every frame was copied, never flipped, fullscreen too. The screens can do asynchronous flips
  (capabilities 0x1).
- The interface's own share is the asking: 0.16 ms at worst. The pixels are the helper's to write.

**Not answered:** whether the picture reaches the glass at the time reported, or a refresh later,
as the compositor stands between. It needs a camera. Also open: in rare cases a frame was reported
shown over 20 ms after it was asked for, though none was late against the one before, so the report
of that one before must have come ahead of its time. A 2560x1440 screen was not tried.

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

**Not a result yet.** The machine (i7-6700T, 4 cores, 8 threads) was in use, at a load of 14 falling
to 9. One run of each. paranoid-av1 at `2fbf873`. Films: Chimera and Sparks (Netflix, open licence),
in 4 tiles a frame, the 4K one in 8. Frames a second, for a stretch of middling size and for the
largest in the part of the film that was fetched:

| Film | Pictures | 1 thread | 4 threads | First picture, 4 threads |
|---|---|---|---|---|
| 1280x720, 24 fps, 8 bits | 48 | 34.6 / 12.7 | 69.1 / 22.8 | 18 / 46 ms |
| 1920x1080, 24 fps, 8 bits | 48 | 27.6 / 13.7 | 50.2 / 24.0 | 48 / 68 ms |
| 1920x1080, 60 fps, 10 bits | 60 | 12.5 / 12.3 | 30.7 / 24.8 | 54 / 43 ms |
| 3840x2160, 24 fps, 10 bits | 16 | 3.9 / 3.3 | 8.4 / 7.6 | 165 / 218 ms |

An earlier run, of the decoder as it was shortly before `2fbf873`, gave 33.7 / 18.7, 27.3 / 13.7,
15.8 / 17.8 and 7.4 / 4.1 on 4 threads, and hardly more on 8.

What it suggests, even so: films at 24 frames a second are within reach up to 1080p, with little to
spare in the hardest stretches. 1080p at 60 is short by a factor of about 2 to 2.5, and 4K at 24 by
about 3. What is planned in paranoid-codecs: faster 10-bit prediction, then whole frames side by side.
