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

Found while building it: a thread that was joined is still listed for some microseconds, and as it
ends it gets no filter. 39 of 300 checks by the player saw one. So the helper waits until it is alone.

musl needs none of this, but decoded at half the speed: 48 pictures of 720p on one thread took 721
ms (median of 7, worst 725) against 330 ms (worst 359), taken by turns on a busy machine (load 43
to 49). The filter itself cost nothing that could be seen: 514 ms with, 512 without, on 4 threads.

## AV1 speed (2026-12-26)

**Question:** how many frames a second does AV1 give at 720p, 1080p and 4K, on 1 to 8 threads?

**Answer: enough for 24 frames a second up to 1080p. 1080p at 60 is short by a factor of 1.4 to 2.4,
and 4K at 24 by 2.1 to 3.** A laptop with an i7-8650U (4 cores, 8 threads), on mains, load 1.0 at the
start, nothing else in use. paranoid-av1 at `2fbf873`, built with glibc. Films: Chimera and Sparks
(Netflix, open licence), in 4 tiles a frame, the 4K one in 8. Two runs of each; both are given.

Frames a second, for a stretch of middling size and for the largest in the part that was fetched:

| Film | Pictures | Stretch | 1 thread | 4 threads | 8 threads |
|---|---|---|---|---|---|
| 1280x720, 24 fps, 8 bits | 48 | middling | 39.0, 39.0 | 87.4, 89.6 | 81.1, 85.1 |
| | | largest | 21.3, 21.4 | 58.4, 57.8 | 59.0, 56.2 |
| 1920x1080, 24 fps, 8 bits | 48 | middling | 32.1, 32.4 | 60.2, 59.9 | 57.2, 56.3 |
| | | largest | 15.0, 14.9 | 37.1, 38.2 | 37.0, 37.2 |
| 1920x1080, 60 fps, 10 bits | 60 | middling | 17.7, 17.6 | 42.0, 42.7 | 42.3, 42.1 |
| | | largest | 13.7, 13.7 | 29.9, 25.5 | 29.9, 25.9 |
| 3840x2160, 24 fps, 10 bits | 16 | middling | 4.2, 4.2 | 10.2, 9.3 | 11.4, 9.8 |
| | | largest | 3.7, 3.7 | 9.7, 7.9 | 10.2, 8.0 |

Time for one picture on 4 threads, in ms: the first of a stretch, which is a keyframe, and the median,
p95 and worst of all in it. The first of the two runs:

| Film | Stretch | First | Median | p95 | Worst |
|---|---|---|---|---|---|
| 1280x720, 24 fps | middling | 13 | 5.8 | 46 | 56 |
| | largest | 16 | 14.4 | 68 | 70 |
| 1920x1080, 24 fps | middling | 38 | 9.5 | 71 | 91 |
| | largest | 44 | 16.0 | 117 | 142 |
| 1920x1080, 60 fps | middling | 32 | 14.6 | 119 | 131 |
| | largest | 30 | 26.6 | 168 | 173 |
| 3840x2160, 24 fps | middling | 119 | 76.7 | 467 | 467 |
| | largest | 149 | 75.2 | 537 | 537 |

- **Eight threads are no better than four,** on four cores and with these tiles.
- **Single pictures take far longer than the average,** as some bring several hidden frames with them.
  So pictures must be decoded well ahead: at 1080p a few of them, not one.
- **Heat counts.** The second run was up to a fifth slower on the heavy films. The processor reached
  92 degrees within 45 seconds. A long film may be slower still; not tried.

An earlier decoder, shortly before `2fbf873`, was up to twice as slow on a busy machine. Frames that
do not refer to each other could be decoded side by side, but these films have next to none
(counted by paranoid-codecs' session). What it plans instead: the symbols of a whole frame first,
then its pixels on all threads, with the next frame's symbols read meanwhile. The gain is not known.

## Sound (2026-12-26)

**Question:** how closely can we know what is being heard, and is the existing Rust client good enough?

**Answer: to a few milliseconds by the server's account, if many readings are joined, and yes.**
The same laptop, PipeWire 1.6.2 through its PulseAudio protocol, the crate pulseaudio 0.3.2, silence
played. 400 readings for each size of buffer, one every 17 ms, one run each. Milliseconds:

| Buffer asked for | Given | Device's delay | One reading, off the line: median / p95 / max | Round trip: median / max |
|---|---|---|---|---|
| 50 | 37.5 | 10.7 | 2.7 / 5.0 / 5.5 | 0.75 / 1.0 |
| 200 | 120 | 42.7 | 10.7 / 20.2 / 21.5 | 0.77 / 1.1 |
| 1000 | 829 | 42.7 | 10.7 / 20.2 / 21.4 | 0.78 / 1.6 |

- **The place moves in steps,** of about 10 ms with the small buffer and 40 with the others. One reading
  alone is not good enough. A line through many is: the clock follows such a line, and never a single
  reading.
- It never went backwards, and the sound card ran within 100 millionths of our clock.
- *Pausing* is answered in 1 ms and the place stands still. After resuming it went on within 6 to
  39 ms.
- *A seek* throws away what waits in under 1 ms. What the device already holds, 11 or 43 ms, is still
  heard.
- *A sound server that dies* ends in an error, not in a wait. Tried in a container.

**Not answered:** whether the device's delay is as the server says. It needs a microphone, or the
camera's.

## The helper (2026-12-26)

**Question:** how long does the real helper take, from being started to its first picture, and for a
seek?

**Answer: a first picture takes 32 ms at 720p and 59 ms at 1080p; so does one near by. An exact one
far from a keyframe takes seconds.** A desktop with an i7-6700T (4 cores, 8 threads), load 2.0 to 3.9
from other work, so these are upper bounds. paranoid-codecs at `25079f9`, 4 threads, painted at the
film's own size. Through the keeper, in its checks and all, but without a window. The files were in
the system's cache. Milliseconds, 8 times each, at places spread over the film: median, and most (with
8 there is no 95th percentile to tell from it).

| | 1280x720, 24 fps | 1920x1080, 24 fps |
|---|---|---|
| Start, at 0 | 32.3, 32.9 | 58.8, 59.8 |
| Start, at an offset | 764, 2269 | 2386, 4379 |
| Exact seek | 770, 2152 | 2363, 4344 |
| Seek to a picture near by | 32.6, 44.1 | 67.3, 92.5 |

`crates/helper/examples/measure.rs` measures it.

## A drag, with one stretch held and with several (2026-12-26)

**Question:** does holding several stretches, and offering held frames as near ones, bring the picture
closer to the pointer?

**Answer: yes, from some 430 ms of film away to 40 to 80 ms, with twice as many different pictures.
Each takes longer, and at 1080p too many take longer than a screen's refresh.** The same desktop, load 4.6
to 6.4 from other work, so times are upper bounds. A drag of 8 seconds, there and back every 4, each
picture asked for as the one before comes; without a window. The helper at `dae455d` (one stretch)
and at `8412456` (several), one run each. The films last three seconds, so the
second drag, over ten seconds in the middle, is the first again and shows how much runs differ.
Milliseconds: median, 95th percentile.

| | 720p, one | 720p, several | 1080p, one | 1080p, several |
|---|---|---|---|---|
| Picture to picture | 7.1, 19.8 | 11.6, 37.0 | 15.6, 41.2 | 19.9, 61.6 |
| Again | 7.0, 17.1 | 6.6, 19.3 | 16.1, 48.2 | 25.0, 68.7 |
| Film between picture and pointer | 445, 916 | 68, 578 | 429, 905 | 80, 596 |
| Again | 436, 914 | 40, 561 | 426, 902 | 67, 601 |
| Different pictures | 29 | 60 | 29 | 53 |

**Where the time went** (the same helper with clocks in it, load 7; median, 95th percentile): choosing
a picture takes none to speak of. Decoding one new frame takes 12 and 22 ms at 720p, 27 and 42 at
1080p. Painting takes 5.6 and up to 12 ms at 720p, 13 and up to 30 at 1080p, for held frames too. Of
2273 answers at 720p, 2155 needed no decoding: most painted a picture anew that was there already.

**Then painting at a film's own size was made twice as quick,** with the same result to the last bit:
samples that lie on pixels are not interpolated. A 1080p picture, median of 60, in three runs that
alternated with the old code, load 7 to 9: from 24 to 27 ms down to 13 to 24 on one thread, from 12 to
18 down to 6 to 11 on four. Other sizes take as long as before. `crates/paint/examples/speed.rs`
measures it.

**Then the picture that is shown was no longer made again.** That saves work, and hardly any time: a
drag at 720p had needed no decoding for 2155 of 2273 answers, nearly all of them repeats. Both helpers
twice in turn, two drags each, load 9 to 16; the range of the four medians, and of the four 95th
percentiles. The distance is taken for each millisecond here, not for each answer as above, so the two
tables do not compare.

| | 720p, `68e3041` | 720p, no repeats | 1080p, `68e3041` | 1080p, no repeats |
|---|---|---|---|---|
| A new picture | 7 to 10, 32 to 41 | 5 to 11, 18 to 42 | 24 to 51, 68 to 81 | 17 to 49, 73 to 77 |
| Film between screen and pointer | 77 to 85, 590 to 592 | 59 to 81, 570 to 592 | 103 to 109, 593 to 613 | 85 to 109, 615 to 617 |

**Still open then:** the time to decode, which decides the slow ones. Frames have to be decoded before
they are wanted: the next section.

`crates/helper/examples/measure.rs` measures it.

## A drag, with frames decoded ahead (2026-12-26)

**Question:** does decoding in idle time what the drag comes to next make its pictures come in time?

**Answer: at 720p yes: they mostly come within a refresh of 16.7 ms. At 1080p more often than before, but
not yet always. In long stretches the worst moments of a drag back got worse.** The same desktop, load
1.7 to 4 (once more at the second 1080p run of the short film). The helper at `8d12708` and the one
that decodes ahead, twice in turn. The short films last 3 s, with a keyframe each second; the
long ones 2 minutes, with one every 5 s and a little moving grain. All are test patterns, encoded by SVT-AV1.
A drag of 8 s, there and back every 4: over the whole short film (1.5 times its speed), and over 10 s of
the long one (5 times). Milliseconds: median, 95th percentile; ranges are over the runs.

| | Short, 720p | Short, 1080p | Long, 720p | Long, 1080p |
|---|---|---|---|---|
| A new picture, before | 4, 19 to 24 | 8 to 18, 34 to 61 | 8 to 9, 41 | 18, 61 |
| A new picture, ahead | 4, 4 to 6 | 8 to 17, 16 to 49 | 3, 20 to 21 | 14 to 17, 45 to 50 |
| Film between screen and pointer, before | 59 to 64, 580 | 78 to 96, 586 to 604 | 315, 672 | 335, 672 |
| Film between screen and pointer, ahead | 21, 43 | 23 to 42, 83 to 180 | 43, 255 | 128 to 169, 672 |
| The most of that, before | 668 | 668 | 677 | 676 |
| The most of that, ahead | 94 to 163 | 173 to 351 | 996 to 1022 | 1553 to 1820 |
| New pictures in 8 s, before | 152 | 131 to 142 | 130 to 133 | 95 |
| New pictures in 8 s, ahead | 280 to 283 | 205 to 268 | 676 to 687 | 200 to 233 |

Over all of a long film (60 times its speed) a 720p drag shows 243 to 249 new pictures instead of 137
to 158; at 1080p nothing changed. The distance there is that between keyframes.

**What it took,** each found by a trace of the wishes and their answers:

- A wish that is answered with the picture on the screen must not stop the work, and samples have to be
  read before their frames can be judged. Without either, no frame was ever finished in a fast drag.
- Frames as far apart as the drag goes in a refresh, not one after another.
- Going back, the one before the pointer that is decoded may be seconds away. The picture on the screen stays
  while it is nearer. This took the worst from 3.8 s to 1.0 at 720p and from 3.8 to 1.8 at 1080p.

Those worst moments are the subject of the next section.

## A drag, by a clock that is only counted (2026-12-26)

**Question:** where do the worst moments of a drag come from?

**Answer: from two faults of ours, and at 1080p from the speed of decoding.** A replay
(`drag::measure` in the helper) takes the real film, choices and frames, but counts 9 ms for a
frame and 4 for painting at 720p, 17 and 8 at 1080p. It gives the same numbers each time, and its worst
distance for the fast drag at 720p (965 ms) was what the real clock had said (943 to 1007).

- **Starved at the beginning.** A wish more than 64 pictures past the one on the screen ended the work
  ahead, each time. A slow drag that began 84 pictures past a key picture showed nothing new for 999 ms;
  now for 115.
- **Too little room for the stretch just passed.** Decoding ahead made another one the last used, and it kept
  27 frames at 720p. Now all stretches share one budget.
- **What is nearest to the pointer stays,** instead of what was used last. In a slow drag over a
  key picture the worst distance is 50 ms instead of 133. In the drags of the long films it made no
  difference to speak of.

By the real clock, ten seconds of the long films there and back, before and after in turn, two runs each of 8 s,
load 3. Milliseconds:

| | A new picture, p95 | Away from the pointer, median | p95 | Most |
|---|---|---|---|---|
| 720p before | 21, 21 | 43, 44 | 253, 259 | 941, 941 |
| 720p after | 14, 16 | 36, 42 | 217, 229 | 308, 330 |
| 1080p before | 44, 46 | 140, 127 | 671, 669 | 1294, 672 |
| 1080p after | 33, 37 | 126, 127 | 670, 668 | 1105, 891 |

At 1080p that drag comes past 60 pictures a second, which is about all that can be decoded.

## H.264 beside AV1 (2026-12-27)

**Question:** do seeking and dragging hold up with H.264?

**Answer: exact seeks take less than half the time of AV1. Drags stay farther from the pointer: a little at 720p
while the machine has time, clearly at 1080p.** The same desktop on four threads, load 3 to 5 from other work, the same two minutes of
moving test pattern with grain and a key picture every 5 s, by x264 (`medium`, 2.9 and 6.3 Mbit/s) and by SVT-AV1.
The helper alone; 6 seeks and one drag of 8 s a run, two runs. Milliseconds:

| | 720p H.264 | 720p AV1 | 1080p H.264 | 1080p AV1 |
|---|---|---|---|---|
| Start to first picture, at 0, median | 19, 20 | 30, 64 | 40, 44 | 50, 51 |
| Exact seek, median | 108, 144 | 365, 441 | 303, 329 | 682, 678 |
| Drag over 10 s, away from the pointer, median | 47, 144 | 30, 33 | 226, 198 | 88, 146 |
| The same, p95 | 316, 2440 | 241, 222 | 840, 849 | 667, 671 |

The second drag at 720p fell behind. Of five more, three were as the first (p95 353 to 413) and two were not (1984 and
2767), as other work took the processors. The counted clock says the same without that: with 5 or 9 ms for a frame
the fast drag's median is 56 and 78 ms and its p95 333 and 408; with 20 ms the p95 is 1281.

**Why a drag is harder:** by its headers, a frame may be made of any that is held, so about half of a group has to
be decoded for its last pictures. A drag that begins late in a group takes that long to catch up.

**A fault of ours that this found:** work ahead stops after a few frames, and we counted frames by how often the
decoder asked for data. This one asks several times for each, and for some early, so the work was ended before
a frame was made: 720p was 1000 ms from the pointer at the median. The jitter test now runs on H.264 too.

Since paranoid-codecs `fb362fc` the decoder says itself when it begins a frame. In the small film of the jitter test
the worst distance on four threads went from 1173 to 655 ms, the same as on one. In the long films no difference could be
measured: three runs each in turn, load 6 to 7, vary more among themselves (medians 44 to 57 ms against 47 to 89 at 720p).

## Playing in silence (2026-12-27)

**Question:** does each picture come to the screen when it is due?

**Answer: yes, at 24 pictures a second up to 1080p, half a refresh after it is due, and none is left out.** The
same desktop, load 1.1 to 1.7, a virtual screen of 60 refreshes a second without a window manager; the long
films, 13 s of each from 30 s on, one run each. Milliseconds: 5th percentile, median, 95th.

| | 1280x720 | 1920x1080 |
|---|---|---|
| On the screen after it was due | 7.3, 8.2, 16.4 | 7.3, 8.3, 16.3 |
| Ready before it was due | 59, 64, 72 | 51, 57, 65 |
| The player's own processor time | 1 % | 1 % |

A picture lasts two refreshes or three in turn, as 24 do not go into 60. The numbers for 1080p are one
picture (41.7 ms) less than the log's, in which the first picture was missing.

## Startup, at rest (2026-12-26)

**Question:** how long does the player take from being started until its picture is on the screen?

**Answer: 65 ms at 720p and 112 ms at 1080p; 131 and 231 ms at an offset, 23 frames after a
keyframe.** The same desktop, load 0.7 to 1.6. The player as released at `8d12708`, a virtual screen
without a window manager, the short films above, in the system's cache. 30 times each. Milliseconds: median,
95th percentile, most.

| | 720p | 1080p |
|---|---|---|
| Window, at 0 | 42, 52, 52 | 67, 79, 82 |
| Picture, at 0 | 65, 65, 81 | 112, 129, 129 |
| Picture, at the last frame | 131, 149, 164 | 231, 264, 297 |

Of that the helper takes 22 to 25 and 43 to 47 ms, measured alone. A film whose keyframes are farther apart
takes longer at an offset: one with 5 s between them 360 ms at 720p and 740 at 1080p (median of 6, for
the helper alone).

`crates/app/examples/startup.rs` measures it.

## Sound and picture (2026-12-27)

**Question:** does what is heard go with what is seen?

**Answer: within 9 to 25 ms, as far as that can be told without a real screen and loudspeaker.** The player
as a whole, on a virtual X server and with PulseAudio 17 and a device that nobody hears. A film has a tone from
1.0 s on, and its 24th picture 1 ms after that. The screen was asked every 5 ms, and the device was recorded with
20 ms of delay. Seven runs: 9, 14, 14, 18, 21, 25 ms and one not written down; the sound was first each time.
`what_is_heard_goes_with_what_is_seen` keeps it below 120 ms.

What is said to be heard at a time, and what the device was given then, are 0 to 8 ms apart
(`the_time_that_is_said_is_the_time_it_is_heard`, which allows 25). That does not show that the device's own delay is
counted: the recorder gets the sound before it, and makes it short. A bug planted there went unnoticed. The sum has a
test of its own now, but only a real device can show that what it says of itself is true.

- The first version let the pictures begin at once and guessed that sound takes 100 ms. The device took almost
  two seconds, and the pictures were as far ahead. So now they wait for it.
- That device takes 1.8 to 1.9 s each time that sound begins, also 0.1 s after the last (10 starts). If real ones do
  the same, a seek while the film plays is as slow, and a stream of silence has to keep them awake.
- PulseAudio hangs up on a client whose cookie has not 256 bytes; PipeWire does not mind.

**Not answered:** how soon a real device begins, a real device's delay, a real screen, PipeWire with this version, and Bluetooth.

## AAC after a jump (2026-12-27)

**Question:** how many frames have to be decoded before the first that is heard?

**Answer: one for plain AAC, and for HE-AAC as many as it takes until the stream repeats its settings.** Two films of
2.5 s with a tone at 0.25, made by `fdkaac` 1.0.6, entered at six places and compared with all of the sound decoded from
the beginning. The most that a sample was off:

| Frames before | HE-AAC | HE-AAC v2 |
|---|---|---|
| 1 or 2 | 0.00005 | 0.073 |
| 4 | 0.00005 | 0.073 |
| 8 | 0.00002 | 0.00005 |
| 16 | 0.00002 | 0.00005 |

We take 12, which is half a second. Plain AAC and AC-3 are the same to the bit. **Not answered:** films by other
encoders, which may repeat their settings less often.

**Opus** (two films by `libopus` as in Debian 13, two channels and six; entered at 26 places) names 80 ms in its standard. The most
that a sample was off, of a tone at 0.25 and 0.18:

| Before | Two channels | Six |
|---|---|---|
| 80 ms | 0.019 | 0.026 |
| 160 ms | 0.0013 | 0.012 |
| 240 ms | 0.00008 | 0.0057 |
| 500 ms | 0.00000003 | 0.000000007 |

We take 500 ms. MP2 and MP3 are the same to the bit, with 12 frames before.

## Sound on a busy machine (2026-12-27)

**Question:** what does it take for sound not to break off while other programs want the processor?

**Answer: 400 ms in the server's hand, all of it ours.** PulseAudio 17 in a container, so without the priority that a
desktop gives it; 12 loops that do nothing else on 8 processors; a device that takes 10 ms at once, as a recorder wants it so. 4 s of
sound, three runs each:

| In the server's hand | `adjust_latency` | Silence in 4 s | Breaks |
|---|---|---|---|
| 200 ms, of which 120 were left for us | yes | 990 to 1150 ms | 19 to 22 |
| 400 ms | yes | 350 to 590 ms | 7 to 11 |
| 800 ms | yes | 120 to 450 ms | 2 to 6 |
| 200 ms | no | 450 to 780 ms | 9 to 15 |
| **400 ms** | **no** | 40 to 100 ms | 1 to 2 |
| 800 ms | no | 0 to 660 ms | 0 to 2 |

- What is missing is missing for two recorders alike, so it was lost before the device. The server wakes late, takes at
  once what it missed, and what it does not have by then is silence.
- With a device that takes 200 ms at once nothing was lost at the same load, whatever we did.
- With 20 loops the server's answers took up to 449 ms, and then none came. A film then stood still for up to 3 s while its sound
  was heard, until it was given up to wait. That is left so: it needs a device of 10 ms and a server without its priority.

**Not answered:** a real desktop under load.

## The driver of the graphics processor (2026-12-27)

**Question:** can a driver decode H.264 from numbers that we read, does it make the same pictures, and does it work under a filter?

**Answer: yes, all three.** The integrated graphics of an Intel(R) Core(TM) i7-6700T, Intel's driver iHD 25.2.3 for VA-API 1.22 in a container,
`cros-libva` 0.0.13, paranoid-codecs `e37181e`; a program for the trial only, with no `unsafe` of its own. It hands the driver what `Run::coded` says of each
picture, and compares each sample of brightness and colour with our own decoder's.

| Film | Pictures | That differ |
|---|---|---|
| 1920x1080, 26 Mbit a second, 131 slices with weights and 18 made of two lists | 150 | 0 |
| 720x576, interlaced (each pair of macroblocks chooses its lines), 48 slices made of two lists | 75 | 0 |

At 1080p, with a load of 5 (n 150):

| | Median | p95 |
|---|---|---|
| Reading headers | 0.02 ms | 1.96 ms |
| Handing it over | 0.30 ms | 0.50 ms |
| Waiting for the picture | 1.05 ms | 6.24 ms |
| Copying it into memory of ours | 1.94 ms | 2.21 ms |
| Our decoder instead, on one thread | 23.4 ms | 126.8 ms |

All 150 took 385 ms without the copy, 2.6 ms each. Starting the driver took 5 to 19 ms.

- **A picture can be copied back.** At 2 ms there is no need to share the graphics processor's memory with the player: pictures go
  the way that those of the first helper go. What is given up is the 2 ms, and at 4K about four times that.
- **The filter** was turned on once the driver had started, and before the first picture. From there on it made only 10 kinds of `ioctl`, all
  on the one open device: `GEM_CREATE`, `GEM_CLOSE`, `GEM_BUSY`, `GEM_WAIT`, `GEM_MADVISE`, `GEM_MMAP_OFFSET`, `GEM_SET_DOMAIN`,
  `GEM_SET_TILING`, `GEM_EXECBUFFER2` and `GET_RESET_STATS`. `mmap` of that device was the only other thing beyond what the first helper may do. It
  opened no file and made no thread. Tidying up at its end needs `GEM_CONTEXT_DESTROY`, and the filter killed it there: a helper just ends.
- **What this driver decodes:** MPEG-2, H.264, HEVC with 8 bits, VP8 and JPEG, and neither VP9, AV1 nor HEVC with 10 bits.

**Not answered:** HEVC; fields that are pictures of their own; drivers of other makers, whose `ioctl`s are others; damaged films; what a second program that
uses the graphics processor does to these times; 4K.

## Painting a picture that is larger than its window

**Question:** a picture of 2160p took longer to paint into a window of 1080p than one of 1080p. Why?

**Answer: averaging the samples that fall on one pixel was done on one thread, with a division for each.** It is done on all threads now, and by a
multiplication, whose results are the same for each sum that there can be (`a_quick_average_is_exact`). A desktop with an i7-6700T
(4 cores, 8 threads), other programs at work, load 5.9 before and 7.0 after; `speed 60`, so n 60 each; ms:

| Window | Threads | Before: least, median, p95 | After: least, median, p95 |
|---|---|---|---|
| 1920x1080 | 1 | 46.2, 84.8, 94.8 | 18.6, 18.8, 20.9 |
| 1920x1080 | 4 | 39.0, 71.0, 86.1 | 9.6, 9.8, 15.7 |
| 1280x720 | 4 | 24.1, 24.7, 34.5 | 11.8, 18.2, 33.8 |
| 2560x1440 | 4 | 27.5, 34.5, 61.5 | 21.4, 24.1, 55.0 |

In the last window no two whole samples fall on a pixel, so nothing is averaged there and the difference is the load's.

## Films by the graphics processor (2026-12-27)

**Question:** what does `capstan-chip` gain in the whole way from a wish to a painted picture?

**Answer: twice the pictures a second, and near seeks in a third to four fifths of the time.** The same desktop with an i7-6700T, its Intel graphics, 4 of its 8
threads, load 2 to 4; H.264 of 60 pictures a second, painted at 1920x1080; `measure`, median and p95 in ms:

| | 1080p, ours | 1080p, processor | 2160p, ours | 2160p, processor |
|---|---|---|---|---|
| Pictures a second, on | 30.2 | 65.5 | 14.0 | 30.0 |
| The next picture (n 149 and 299) | 27.5, 84.8 | 12.4, 24.4 | 68.7, 145.7 | 30.1, 59.1 |
| Near seek (n 40 and 8) | 11.4, 56.1 | 9.0, 28.3 | 104.2, 112.9 | 39.4, 152.6 |
| Exact seek (n 40 and 8) | 229, 510 | 233, 456 | 937, 1471 | 911, 1009 |

An exact seek here is the first picture of a new helper, which is our decoder's in both. A film of 2160p with 60 pictures a second is still not played whole: decoding (4 ms), reading
back (9 ms) and painting (10 ms) come one after another, and could overlap.

**On a slower machine too** (a laptop with an i7-8650U and Intel UHD 620, no window, load below 1.5, the film of 1080p, n 149 and 5): 45.0 pictures a second
by our decoder and 68.1 by the processor; the next picture 17.5 and 11.5 ms, a near seek 31.9 and 12.0 ms in the median.

**`--decode auto` takes over at the next key picture** (2026-12-28, the desktop, load 3 to 5, one run each, as fast as pictures come). Of 2160p 15.6 pictures a second came before, and
35 to 37 after; the picture at which it took over was not later than others (49 ms at the most). Of 1080p, which that load made too slow at first, 38 and then 62 to 69: there it cost one
picture of 117 ms.

## HEVC by the graphics processor (2026-12-28)

**Question:** does it make the same pictures as our decoder, and what does it gain?

**Answer: the same to the bit in every stream that it takes, and playing gets faster.** Of the 142 streams of the official
conformance suite (HEVC_v1), 135 come out the same on an Intel UHD 620, with 8 and 10 bits, each gone through in order and then in 100 jumps to and fro. The other 7 are refused and
left to our decoder: four with sides over 4096, one with two depths, two whose size or settings change on the way. An i7-6700T's graphics do 8 bits only, and say so.

Films of 60 pictures a second, painted at 1920x1080; `measure`, 5 seeks and two drags of 8 s a run. A laptop with an i7-8650U and that UHD 620, no window, load 0.9 to 2.2,
both ways in turn, three runs of each; the range of the three, in ms unless said:

| | 1080p 10 bit, ours | processor | 2160p 8 bit, ours | processor | 2160p 10 bit, ours | processor |
|---|---|---|---|---|---|---|
| Pictures a second, on | 38 to 43 | 57 to 59 | 22 to 27 | 34 to 37 | 20 to 21 | 24 |
| Near seek, median | 45 to 48 | 19 | 69 to 86 | 33 to 34 | 75 to 90 | 60 to 62 |
| Near seek, slowest | 52 to 56 | 67 to 91 | 89 to 100 | 129 to 136 | 102 to 122 | 177 to 180 |
| Exact seek, median | 174 to 179 | 138 to 147 | 235 to 286 | 213 to 230 | 359 to 367 | 337 to 355 |
| Drag over all, from the pointer, median | 127 to 134 | 105 to 133 | 324 to 384 | 186 to 234 | 377 to 416 | 261 to 295 |
| The same, p95 | 669 to 861 | 603 to 1078 | 800 to 889 | 599 to 739 | 902 to 1228 | 816 to 1023 |
| Different pictures in it | 200 to 202 | 177 to 186 | 47 to 69 | 89 to 95 | 50 to 57 | 59 to 61 |

So it is worse in two things: the slowest of five near seeks, and a drag at 1080p shows a tenth fewer pictures, about as near to the pointer. `auto` asks for it only where our decoder is too slow to play.

**Making every picture on the way was wrong.** At first the processor went through all samples in order from the key picture, as it does with H.264. A drag then fell 4 to 5.4 s behind the pointer
(p95) instead of 0.8, and an exact seek took 540 ms instead of 248 at 2160p. Making only what a picture is made of brought that to the values above.

**A driver forgets what it is not told of.** Pictures made out of turn were wrong at first in 51 of the streams: a picture that is held for later has to be named with
each one in between, or what the driver knows of its motion is lost.

## ProRes (2026-12-28)

**Question:** is it fast enough to play, and to drag through?

**Answer: to drag through, yes; to play, 1080p with up to 25 pictures a second, and not 2160p.** A desktop with an i7-6700T, 4 of its 8 threads, other programs at work, load 4.4 to 4.9.
Films of 6 s made for this, ProRes 422 HQ with much noise: 454 Mbit/s at 1080p with 60 pictures a second, and 919 at 2160p with 30. Painted at 1920x1080; `measure`, one run each, median and p95 in ms:

| | 1080p | 2160p |
|---|---|---|
| Pictures a second, on | 27.1 | 9.8 |
| The next picture (n 299 and 149) | 36.4, 40.4 | 98.7, 129.8 |
| Exact seek (n 5) | 39.7, 44.7 | 144.9, 162.0 |
| A new picture in a drag over all (n 146 and 70) | 56.1, 81.1 | 119.9, 141.4 |

Each picture stands alone, so an exact seek takes no longer than the next picture at 1080p. Playing would gain from decoding the next one while this one is painted, which is not done yet.

## Decoding while painting (2026-12-28)

**Question:** does a film play faster if the next picture is decoded while this one is painted?

**Answer: yes where the graphics processor decodes, and no where we do.** So it is done only there, and only while a film plays on: in a drag, after a jump and for the
first picture all threads are for the one that is waited for. `measure`, painted at 1920x1080, before and after in turn, three runs each; pictures a second as fast as they come, and the
95th percentile of the time for the next one in ms:

| | Before | After | p95 before | p95 after |
|---|---|---|---|---|
| Desktop, processor, H.264 2160p (n 299) | 23, 30, 30 | 26, 44, 44 | 66, 51, 59 | 49, 38, 39 |
| Desktop, processor, HEVC 2160p 8 bit (n 299) | 21, 30, 33 | 29, 40, 45 | 90, 73, 64 | 48, 36, 31 |
| Desktop, processor, H.264 1080p (n 149) | 39, 54, 34 | 48, 61, 33 | 36, 28, 39 | 22, 15, 33 |

The desktop has an i7-6700T, of which 4 threads were given; load 7 at the beginning and 18 at the end, part of it from other work, so the runs differ much. Drags and seeks were the same within that.
A laptop with an i7-8650U, load 0.5 at the beginning, two runs each: HEVC 2160p with 8 bits 34 to 38 before and 49 to 51 after, and with 10 bits 24 and 31.

**With our decoder it was slower** on that laptop: 1080p with 10 bits went from 43 pictures a second to between 34 and 39, and 2160p from between 22 and 23 to between 19 and 20. Decoding has all threads already, and painting
only took them away.

## Drawing sound (2026-12-28)

**Question:** can what is heard be drawn as fast as a film is shown?

**Answer: yes.** `measure`, painted at 1920x1080 on a desktop with an i7-6700T, of which 4 threads were given, load 2 to 5, one run; ms:

| | WAV, 20 s | MP3, 20 s | MP3, an hour |
|---|---|---|---|
| The first picture (n 3), median | 213 | 103 | 270 |
| The next picture (n 299), median / p95 | 7 / 13 | 4 / 7 | 11 / 20 |
| Pictures a second | 128 | 236 | 89 |
| Exact jump (n 3), median | 242 | 89 | 363 |
| Drag over all, a new picture, median / p95 | 7 / 17 (n 916) | 5 / 8 (n 1448) | 22 / 29 (n 360) |

Other work ran at times, so the files cannot be compared with each other. The first version made 48 pictures a second, and a drag through an hour showed 11 in 8 seconds. What
helped: one transform for both sides, one logarithm for each row and not for each tone, columns on all threads, a wave that is only drawn anew when more of it is known, what was decoded
kept on both sides of what is seen, and in a drag no more than 8 ms for new columns.

## H.264 by the graphics processor, only what is needed (2026-12-28)

**Question:** can it make H.264 pictures out of turn, each from only those that it is made of, as it does with HEVC?

**Answer: yes, with one more rule.** The first version was right in order and wrong after jumps, in 3 of 8 films made for this. With temporal direct prediction a picture takes its vectors from
another one, and the driver knows what those point to by a place in memory. If that picture is given up and made again, it has another place. So whatever was made of an earlier one of it is
made again too (Eliminate: nothing that is stale is held). After that all 8 were the same, and each of the 138 official streams did as before.

**The same streams showed an older fault,** in what was on main before: 5 of them were not the same, all with frames whose two fields are in two samples. Such films are now left to our
decoder (Engineer). So of 138 streams 99 are the same to the bit, also with 100 jumps between two places, 36 are refused, and 3 were not tried: this trial cannot cut two of them, and one is no
stream. It is run by hand, as the gate has no graphics processor; the rule itself has a test and a planted bug there.

**What it brings,** the desktop with an i7-6700T (Intel HD Graphics 530, four threads, load 2 to 5), H.264 painted at 1920x1080, before and after by turns, two runs each:

| | 1080p before | after | 2160p before | after |
|---|---|---|---|---|
| exact jump, median of 5, ms | 315, 333 | 124, 138 | 587, 911 | 469, 463 |
| different pictures in a drag over all | 171, 171 | 216, 230 | 43, 44 | 88, 84 |
| the same over ten seconds | 199, 180 | 225, 223 | 42, 48 | 80, 86 |
| how far a drag's picture is from the pointer, median, ms of film | 481, 484 | 264, 218 | 427, 414 | 246, 256 |
| played, pictures a second | 52, 53 | 71, 85 | 43, 45 | 43, 44 |

Nothing changed for near jumps. The start at an offset looked slower at 2160p with 5 each, so it was tried again, 24 each by turns: medians of 8 were 1130, 1203 and 1300 ms before, and 1582, 1270
and 1135 after, so no difference is seen. (The first picture is our decoder's, as before.)

## A start far from a key picture (2026-12-28)

**Question:** is a film that is opened at an offset seen sooner if the graphics processor makes its first picture, though its program has yet to start?

**Answer: yes, where much has to be decoded first.** If it makes every first picture, a start at the beginning is slower: 100 to 119 ms at 1080p, and 296 to 355 and 402 at
2160p (medians of 8). So it is asked from 64 million pixels on. `measure`, painted at 1920x1080 on a desktop with an i7-6700T and its HD Graphics 530, of which 4 threads were
given, load 3 to 4, 12 starts each, before and after by turns; ms, median / p95:

| | 1080p, before | after | 2160p, before | after |
|---|---|---|---|---|
| At the beginning, `gpu` | 99 / 105 | 98 / 99 | 296 / 364 | 293 / 310 |
| At the beginning, `auto` | 99 / 102 | 98 / 103 | 294 / 320 | 293 / 306 |
| At an offset, `gpu` | 216 / 469 | 214 / 360 | 812 / 1542 | 682 / 1265 |
| At an offset, `auto` | 213 / 472 | 209 / 363 | 814 / 1541 | 678 / 1369 |

This is the second of two rounds. In the first, with more load, a median at 1080p was 230 after and 217 before, and all others at an offset were better too. With 12 starts the p95 is
the slowest one.

## Windows Media Audio after a jump (2026-12-28)

**Question:** is the sound of real files in its place after a jump?

**Answer: yes, as far as such a file says.** Six files of others (versions 1 and 2, 16,000 to 44,100 samples a second), in each nine jumps compared with the same place as it is heard from
the start. In the three without the format's own noise each was the same to five decimals, and 962 samples off at the most (22 ms); most were less than 50 off. That is the files' doing: the time
of a packet wanders by up to 28 ms from the samples before it, and after a jump there is nothing else to go by. In the other three the noise is another after a jump, as nothing says where
it was, so the place could not be told exactly.

**Professional and Lossless,** with eight public files of 22,050 to 96,000 samples a second and two to eight channels, eight jumps within the sound of each. One has nothing that can be decoded.
In the others 49 jumps came where something is heard: each was at its place to 0.9 ms, and the sound the same to five decimals. Here the decoder says how much of what a packet hands on was begun
by those before it, so its time can be believed. The three with two channels, one of them Lossless, were also compared with what ffmpeg makes of them, up to their first 1.2 million samples of each
channel: none was off by 0.0001.

**Voice,** with two public files of 8,000 samples a second, eight and seven jumps within their speech: each was at its place to 4 ms, and at least 99.5% the same (a voice is made from its own past, so
that it is never the same to the bit). In one of the two, all music is stored in a way that nobody has published: it is silent, and the controls say so. Its packets' times are right to the sample
within speech, so they are followed from 5 ms on; those of Professional are 8 to 20 ms off now and then in 10 of 28 public files, and are followed only where a frame is missing.

## A helper for newer processors (2026-12-28)

**Question:** Rust builds for every x86-64 processor since 2003. What is gained by a second helper built for x86-64-v3, which has twice as wide registers and is met in most
processors from 2013 (Intel) and 2015 (AMD) on?

**Answer: painting takes a quarter to a half of the time, and films play 14 to 25% faster.** The same source; nothing was written for it.

Painting alone, `speed 15`, 1920x1080 on 4 threads, a desktop with an i7-6700T, median / p95 in ms, two runs each by turns; other work began during the second:

| | any processor | x86-64-v3 |
|---|---|---|
| from 1080p, 8 bits | 6.2 / 6.2, 9.8 / 11.6 | 1.4 / 1.5, 4.0 / 5.0 |
| from 1080p, 16 bits | 5.9 / 6.0, 9.7 / 12.9 | 4.0 / 5.0, 3.6 / 7.4 |
| from 2160p, 8 bits | 9.7 / 10.9, 21.7 / 32.3 | 3.5 / 4.8, 13.0 / 17.6 |

Playing HEVC of 60 pictures a second, as fast as they come: `measure`, painted at 1920x1080, a laptop with an i7-8650U, 4 threads, load 0.3 to 2.7, no window, two runs each by turns. Both
with an HEVC decoder that was still being worked on, and begins three pictures ahead. Pictures a second, and ms to the next picture, median / p95:

| | any processor | | x86-64-v3 | |
|---|---|---|---|---|
| 1080p, 10 bits | 58, 46 | 11.5 / 48, 15.2 / 61 | 66, 57 | 9.5 / 50, 11.1 / 55 |
| 2160p, 8 bits | 28, 27 | 20.6 / 102, 21.3 / 105 | 34, 32 | 16.3 / 88, 16.3 / 95 |
| 2160p, 10 bits | 25, 24 | 25.3 / 108, 25.6 / 113 | 28, 28 | 21.1 / 100, 20.9 / 100 |

A program picks between ways to do a thing by itself only with `unsafe`, which is forbidden here. So it is a second program, and the player picks (plan, section 3).

## HEVC while a film plays: faster, begun ahead, and not copied (2026-12-28)

**Question:** what do the faster decoder (paranoid-codecs `858beb5`), up to three pictures that are begun with the wanted one, and painting from where a picture was decoded bring?

**Answer: with the helper for newer processors, 1080p with 10 bits plays at 60 to 70 pictures a second,** up from 36 to 41; and 2160p at about 1.5 times the speed, which is still
half of what a film of 60 a second needs. `measure`, films of 60 pictures a second, painted at 1920x1080, a laptop with an i7-8650U and its UHD Graphics 620, 4 threads, load 0.4 to 3.3, no
window, two runs each by turns. Pictures a second as fast as they come, and in brackets the ms to the next, median / p95:

| | before | now | now, x86-64-v3 | now, `--decode gpu` | that, x86-64-v3 |
|---|---|---|---|---|---|
| 1080p, 10 bits | 41, 36 (22 / 63, 23 / 76) | 58, 46 (12 / 51, 15 / 62) | 70, 60 (10 / 45, 11 / 57) | not tried | not tried |
| 2160p, 8 bits | 24, 22 (37 / 105, 39 / 117) | 29, 27 (21 / 98, 22 / 103) | 34, 33 (17 / 92, 18 / 95) | 50, 49 (19 / 27, 19 / 28) | 51, 53 (17 / 35, 17 / 27) |
| 2160p, 10 bits | 19, 19 (42 / 143, 44 / 147) | 25, 24 (25 / 113, 27 / 121) | 30, 29 (21 / 102, 22 / 103) | 29, 29 (31 / 53, 31 / 52) | 29, 29 (31 / 55, 31 / 50) |

Most of it comes from what is begun ahead: in an earlier trial with a decoder that was not finished, one run each, 1080p came from 43 to 47 by the decoder alone, and to 60 with that. The p95 is high
as pictures are stored in another order than they are shown: one waits for several, and the next few are there. Where the film does not simply play on, nothing is begun ahead.

## Pictures from the graphics processor, read in pieces (2026-12-28)

**Question:** 2160p with 10 bits played no faster by the graphics processor than by our decoder. Is it because such a picture went through memory three times, 25 MB each time: read whole,
made into numbers, and its colours taken apart?

**Answer: in part.** Now 64 KiB are read at a time and taken apart while they are in the processor's own memory, the brightness on one thread and the colours on another. `measure` with
`--decode gpu`'s program, films of HEVC with 60 pictures a second, painted at 1920x1080, a laptop with an i7-8650U and its UHD Graphics 620, helper for x86-64-v3, load 0.6 to 2.1, no window, two
runs each by turns. Pictures a second as fast as they come, and in brackets the ms to the next, median / p95:

| | before | in pieces |
|---|---|---|
| 1080p, 10 bits | 79, 79 (12 / 17, 12 / 17) | 82, 86 (11 / 18, 11 / 16) |
| 2160p, 8 bits | 54, 52 (17 / 28, 17 / 31) | 57, 58 (16 / 26, 16 / 26) |
| 2160p, 10 bits | 29, 29 (31 / 53, 31 / 53) | 36, 36 (25 / 40, 25 / 39) |

**What is left,** by timers in a build made for this, 99 pictures of 2160p with 10 bits on that laptop, medians in ms: telling the driver 0.2, decoding 3.7, the copy by the driver's program 11.7, our
reading of it 4.2. Of the copy 5 are the copying itself; over four threads, each with a file of its own, it was 2.5. The other 6 to 7 pass while the driver shows the picture, which lies in tiles, as
lines. So four files would save some 2.5 of 20 ms, and reading one picture while the next is made at most 4. Neither was done.

## Large pages of memory (2026-12-28)

**Question:** paranoid-codecs decoded 2160p 5 to 9% faster where glibc asks for pages of 2 MB (`glibc.malloc.hugetlb=1`). Does a film play faster by it?

**Answer: no.** The same films, laptop and `measure` as in the trial before, load 0.6 to 2, by turns; one run each, and a second of those with two numbers. Pictures a second:

| | small pages | large pages |
|---|---|---|
| 2160p, 8 bits, our decoder | 44, 36 | 45, 35 |
| 2160p, 10 bits, our decoder | 31, 31 | 30 |
| 1080p, 10 bits, our decoder | 59 | 59 |
| 2160p, 8 bits, graphics processor | 57, 59 | 53, 52 |
| 2160p, 10 bits, graphics processor | 36 | 35 |
| 1080p, 10 bits, graphics processor | 87 | 90 |

With the graphics processor the p95 of 2160p rose from 22 to 39 ms to 52 to 70. So it stays as it was.

## High dynamic range in the ordinary one (2026-12-28)

**Question:** what does it cost to bring PQ and HLG into what an ordinary screen can do?

**Answer: about 6 ms more for a picture of 1080p on four threads, with the helper for newer processors.** An i7-6700T, load 2.7, 12 pictures each of
samples that differ from each to the next, 1920x1080 painted at its own size from 16 bits. Milliseconds, median / p95:

| Helper | Threads | Ordinary | PQ | HLG |
|---|---|---|---|---|
| for any processor | 1 | 6.9 / 7.0 | 27.6 / 27.9 | 30.6 / 34.4 |
| for any processor | 4 | 3.2 / 3.3 | 12.3 / 12.5 | 13.6 / 13.7 |
| for x86-64-v3 | 1 | 3.1 / 3.4 | 16.4 / 16.7 | 17.9 / 22.4 |
| for x86-64-v3 | 4 | 1.4 / 1.5 | 7.5 / 7.6 | 8.4 / 8.6 |

- The first way was in whole numbers, a pixel at a time: 25.3 ms for PQ on four threads with the last helper. The bits of a floating-point number
  are its place in a table by themselves, without a branch: 11.0. In steps of 64 pixels, of which processors do several at once: 7.5.
- What is darker than two fifths of white paper is within two steps of 255 of what zimg makes of it, in PQ. In HLG zimg takes each colour to the power
  of 1.2 and not the light of the pixel, which BT.2100 calls an approximation; there the numbers are held against the standard's.
- Not tried: people's opinion of the curve.

## Faster H.264 and ProRes (2026-12-28)

**Question:** what do the faster decoders of paranoid-codecs `115ae65` bring, with H.264 pictures painted from where they were decoded and up to three begun
ahead, as with HEVC, and each picture of ProRes made in the memory of the last that was let go of?

**Answer: 1.2 to 1.6 times as many pictures of H.264, and 1.5 to 1.9 times as many of ProRes, where the helper for newer processors runs.** An i7-8650U with
4 threads, no window, load 0.6 at the start and 4.5 at the end, painted 1920x1080, two runs each. Pictures a second; then median / p95 of one in
milliseconds, in the first run:

| Film | before | now | before | now |
|---|---|---|---|---|
| H.264 1080p, 149 pictures | 50, 44 | 80, 59 | 16.1 / 61.2 | 8.9 / 38.9 |
| H.264 2160p, 299 | 17, 14 | 25, 21 | 49.7 / 117.4 | 31.2 / 85.4 |
| ProRes 422 HQ 1080p, 99 | 49, 43 | 74, 71 | 20.5 / 25.8 | 13.5 / 19.8 |
| ProRes 422 HQ 2160p, 59 | 14, 13 | 26, 24 | 63.4 / 104.9 | 38.0 / 60.0 |

The helper for any processor, now: 71, 49; 22, 19; 63, 54; 20, 18. The second run was slower in most cases, before and now alike: the machine gets warm.

## A film that is too heavy (2026-12-28)

**Question:** which picture should come next where decoding is slower than the film?

**Answer: the first that will be there when it is due, chosen by the helper.** Two rounds in turn on an i7-8650U with 4 threads, load 1.3 at the start and 2.1
at the end, painted 1920x1080, with no window, by the player's rules (`crates/helper/examples/pace.rs`). Before is what the player did until now: it asked for
the picture that was due as it asked. All films have 60 pictures a second but the last. Times in milliseconds:

| Film | pictures seen, before | now | late, median / p95, before | now | most between two, before | now |
|---|---|---|---|---|---|---|
| HEVC 2160p, 10 bits, 6 s | 113, 90 | 139, 106 | 71 / 109, 74 / 157 | 0 / 18, 24 / 71 | 124, 171 | 73, 109 |
| the same by the graphics processor | 86, 83 | 152, 148 | 83 / 142, 81 / 151 | 15 / 39, 18 / 43 | 169, 158 | 64, 80 |
| HEVC 2160p, 8 bits, 6 s | 119, 103 | 117, 118 | 64 / 113, 69 / 128 | 0 / 65, 9 / 67 | 124, 140 | 106, 101 |
| H.264 2160p, each made of the one before, 4 s | 34, 40 | 106, 224 | 123 / 338, 81 / 381 | 225 / 382, 249 / 471 | 518, 758 | 410, 282 |
| HEVC 1080p, 10 bits, 30 a second, which keeps up | 300, 300 | 300, 300 | 0 / 0 | 0 / 0 | 33, 33 | 33, 33 |

- The film whose pictures are each made of the one before is still half a second late again and again: one stop and four before, one and seven now.
  All that is decoded is seen now, though. The last film was measured with the helper that is described in the third point below.
- H.264 2160p by the graphics processor nearly keeps up. There it shows fewer pictures, 325 to 348 of 480 in five runs that never named one, against 304 to 428,
  and those less late: a p95 of 28 to 30 instead of 33 to 67. The time for one frame is taken for longer than it is, as several are made at once.
- What was tried and gave nothing: asking for the picture that is due once it will be there (on time, but fewer were seen: 77 and 80 instead of
  98 and 84 by the graphics processor), counting less than a refresh as not late, and taking the first that is hardly later than the best where none is in time.
- Choosing all the time, not only after a late picture, made a film that keeps up miss its time now and then: 57 ms between two instead of 33.
- Not tried: people's opinion, and whether a screen shows it as evenly as it is measured here.

## Faster AV1 (2026-12-28)

**Question:** what does the AV1 decoder of paranoid-codecs `217ebb1` bring, which reads and draws on the threads that HEVC and H.264 use, with pictures begun
ahead while a film plays?

**Answer: 1.5 times as many pictures at 1080p, and 1.7 to 1.8 times as many at 2160p.** That is enough for 1080p at 30 a second, and not for 2160p. An i7-8650U
with 4 threads, the helper for newer processors, no window, load 2.8 at the start and 3.1 at the end, painted 1920x1080, two rounds in turn. Pictures a second; then median / p95 / longest of one in
milliseconds:

| Film | before | now | before | now |
|---|---|---|---|---|
| AV1 1080p, 149 pictures | 26.9, 26.9 | 40.7, 39.4 | 20 / 200 / 237, 21 / 206 / 246 | 7 / 117 / 157, 8 / 116 / 155 |
| AV1 2160p, 239 | 9.9, 9.9 | 17.2, 18.0 | 64 / 538 / 660, 64 / 531 / 664 | 14 / 310 / 402, 13 / 296 / 422 |
| HEVC 1080p, 10 bits, 149 | 54.8, 53.1 | 55.7, 56.8 | 12 / 54 / 77, 12 / 63 / 89 | 11 / 55 / 76, 11 / 57 / 80 |
| HEVC 2160p, 8 bits, 299 | 32.7, 33.1 | 32.6, 32.4 | 18 / 97 / 131, 18 / 92 / 131 | 17 / 96 / 132, 19 / 95 / 141 |

Five pictures begun ahead instead of three were no better, so it is three as for the others.

With `46bcb78`, which is faster at reading and drawing a picture, there are 4 to 8% more at 1080p and 3 to 4% more at 2160p: the same laptop and way, load 2.0
at the start and 4.1 at the end, so that the figures of the second round are lower for both.

| Film | `217ebb1` | `46bcb78` | `217ebb1` | `46bcb78` |
|---|---|---|---|---|
| AV1 1080p, 149 pictures | 47.4, 38.4 | 49.5, 41.6 | 7 / 100 / 147, 7 / 132 / 183 | 7 / 93 / 135, 7 / 123 / 154 |
| AV1 2160p, 239 | 19.4, 16.8 | 20.0, 17.4 | 13 / 251 / 341, 13 / 315 / 430 | 12 / 263 / 357, 12 / 315 / 404 |

## Fields, each at its own time (2026-12-28)

**Question:** can a film of two fields a picture be shown at 50 fields a second, by painting each decoded picture twice?

**Answer: yes, at 1080i.** 7.2 s of 1080i at 25 pictures a second, made of a film with a picture for each field, played by the player's rules
(`crates/helper/examples/pace.rs`) on an i7-8650U with 4 threads, the helper for newer processors, no window, load 1.8 at the start and 2.2 at the end, painted
1920x1080, two rounds in turn. Milliseconds, median / p95 / longest:

| Film | seen, before | now | between two, before | now | made in, before | now |
|---|---|---|---|---|---|---|
| H.264, 18 Mbit/s | 180, 180 | 360, 360 | 40 / 40 / 40 | 20 / 20 / 20, 20 / 20 / 30 | 5 / 14 / 17, 5 / 14 / 17 | 7 / 19 / 40, 7 / 21 / 41 |
| MPEG-2, 25 Mbit/s | 180, 180 | 360, 360 | 40 / 40 / 40 | 20 / 20 / 20 | 12 / 15 / 22, 12 / 15 / 25 | 7 / 15 / 24, 10 / 15 / 31 |
| H.264 by the graphics processor | 180, 180 | 360, 302 | 40 / 40 / 40 | 20 / 20 / 20, 20 / 40 / 80 | 11 / 15 / 25, 8 / 18 / 41 | 8 / 21 / 35, 11 / 26 / 146 |

- In the second run by the graphics processor one picture took 146 ms, and for two seconds after it whole pictures were shown, as the rule for films that
  are behind has it.
- **Does what stands still flicker?** The two paintings of one picture with all its rows of one time, in 256 steps of grey: a fractal at 1080p differs by more than 8 in 0.46% of its pixels, another in 0.26%, and at 720x576 in
  0.22%; the mean difference is 0.1 to 0.4. Pictures of cameras have less detail from row to row. Not tried: people's opinion, and films of cameras.

## Frames that were made twice (2026-12-29)

**Question:** with room for 30 decoded pictures at 2160p, is everything made once while a film plays?

**Answer: not AV1, until paranoid-codecs `556f002`.** Counted, not timed: how many frames are made when a film is played forwards from its beginning.

| Film | pictures | room for | `46bcb78` | `556f002` |
|---|---|---|---|---|
| AV1 2160p | 240 | 30, as it is | 319 | 240 |
| AV1 2160p | 240 | 16 | not counted | 240 |
| AV1 1080p | 180 | 30 | 234 | 180 |
| AV1 1080p | 180 | 14 | 352 | 188 |
| AV1 1080p | 180 | 10 | 424 | 424 |
| VP9 2160p | 240 | 16 and 30 | 259 | 259 |
| HEVC 2160p, 10 bits | 240 | 30 | 241 | 241 |

- What is let go is what is farthest from the pointer. A frame may be far from it, shown long ago, and still be what the next ones are made of. Now the decoder keeps
  what the next frame may be made of (Engineer), as only it knows that.
- To put all that is to come before all that was shown makes a difference only with room for 14 or less (180 and 267 in the two last rows of 1080p), so for films larger than 2160p. It was
  not done.

What it brings in time, on an i7-6700T with 4 processors for it, the helper for newer processors, load 3 to 9 from other work, painted 1920x1080, in turn. Pictures a second:

| Film | rounds | before | now |
|---|---|---|---|
| AV1 2160p | 2 | 19.8, 18.5 | 22.6, 22.4 |
| AV1 1080p | 2 | 49.3, 37.4 | 56.1, 43.9 |
| VP9 2160p | 9 | median 23.8, best 31.1 | median 32.0, best 37.5 |

VP9 reads and draws on threads since the same version, with pictures begun ahead. Nothing had said that it was not asked for them: now each decoder is named where that is asked (Engineer).
Without those ahead it seemed slower here than before, in two rounds beside other work. That was the other work: on the same computer with nothing else,
paranoid-codecs' own measurement has it 16 to 27% faster without them.

On a laptop (i7-8650U, 15 W, two rounds in turn while a browser was open, load 1 to 4.5) no difference is to be told from the others: every film was 3 to 19% slower in the second round,
with both versions. Pictures a second, before and now, in each round: AV1 2160p 22.9 and 19.7, 19.3 and 19.2; AV1 1080p 51.9 and 56.3, 47.0 and 45.7; VP9 2160p 29.9 and 30.7, 25.5 and
25.3. H.264 2160p, which was not changed, had 23.0 and 24.6, 20.4 and 21.5. So AV1 at 2160p with 24 pictures a second is still a little too much for its processor.

## The pause between two files of a list (2026-12-29)

Eleven WAV files of two seconds, played as one list by the release build, with PulseAudio and a device that nobody hears, on a desktop (i7-6700T, three of its
processors, load 1.5 to 2). Each sample said its own place, and the device was recorded. No file lost its end, and none had a hole. The silence between two was
83 ms (median of 10; the shortest 49, the longest 116). What the recorder had written down as silence before a file began, up to 37 ms, is taken off. A real device may
take longer to begin.

Since 2026-12-31 there is none between files of sound alone with as many samples a second: a test in a real window records two of them and finds every sample of the second right after
the first. What is above holds for the others.

## RealVideo 3 and 4, and the times of RealVideo 2 (2026-12-29)

31 real films of versions 3 and 4 from FFmpeg's collection, each at 2, 8 and 15 seconds, were compared with what FFmpeg shows at that time, both as RGB of the film's size. Of 89
pictures 83 are 40 dB from it or closer, and the other six 31 to 39 dB; four more could not be compared, as those films were cut from longer ones, and begin at 4.4 and 3951 seconds.
In four films of version 2 with pictures between others, one picture each 0.1 s for three seconds was looked for among all of FFmpeg's. Each is there, and they follow each other. (FFmpeg's own times
overlap in these films.)

## Startup, once more (2026-12-30)

**Question:** is the player still as fast to start as it was four days and many features ago?

**Answer: at 1080p it was not, and is faster than ever now: 82 ms, not 131.** The same desktop, films and method as [before](#startup-at-rest-2026-12-26), load 4 to 5. The build before the change and that
after it in turn, 28 starts each. Milliseconds until the picture is on the screen, in four rounds of 7: the median of their medians, and that of their slowest starts.

| | 720p, at 0 | 1080p, at 0 | 720p, at the last frame | 1080p, at the last frame |
|---|---|---|---|---|
| Before | 73, 82 | 131, 149 | 107, 115 | 164, 181 |
| After | 65, 84 | 82, 98 | 99, 116 | 164, 181 |

A film of 1080p on a screen of 1920x1200 opens in a window with 1904x1071 pixels for it. That was only known once the window was open, which waited for the first picture: so that was made as large as the film, thrown away, and
made again, for which the helper had to end a frame that it was decoding ahead. This took 31 to 45 ms. Now the window opens when the size of the film is known, after 20 ms, and the first picture is made once (Eliminate).

`startup.rs` itself had a mistake. In some rounds it saw no picture for 20 seconds, though there was one: the window had the same number as that of the player before, which the X server had not yet
forgotten. It waits until that is gone now.

## Slices of H.264 and rows of HEVC, read at once (2027-01-01)

**Question:** what does it bring that paranoid-codecs `c073c99` reads the slices of an H.264 picture at once, and the rows of a key picture of HEVC where the film has an entry for each
(`entropy_coding_sync`)?

**Answer: the first picture of an H.264 film of four slices comes in about half the time. A jump into the middle of a film gains little**, as most of its time goes into the pictures
between the key picture and the wanted one. `measure`, painted at 1920x1080 on a desktop with an i7-6700T, of which 4 threads were given, load 3 to 4, the helper for any processor, one
run each, before and then after. Films of 8 s at 1080p with noise in them, a key picture every 50, H.264 at 20 Mbit a second and HEVC at 12. Of 12 each; ms, median / p95:

| Film | First picture at the beginning, before | after | Exact seek, before | after |
|---|---|---|---|---|
| H.264, four slices | 183 / 236 | 97 / 99 | 390 / 904 | 374 / 786 |
| H.264, one slice | 178 / 185 | 169 / 176 | 410 / 1013 | 385 / 953 |
| HEVC, with entries for rows | 157 / 178 | 161 / 174 | 203 / 450 | 173 / 387 |
| HEVC, without | 152 / 172 | 158 / 183 | 123 / 305 | 124 / 271 |

The films of one slice and without entries can gain nothing from this, so what differs in their lines is chance: about as much as in the seeks of the others. With 12 of each the p95 is the
slowest one.

## Eight threads instead of four (2027-01-01)

**Question:** the helper decodes on four threads at the most, since the first trials of AV1. Does it gain from eight, on four cores that run two each?

**Answer: an exact seek and a start at an offset do, mostly in H.264. A drag does not, and some are worse, so it stays at four.** A drag without jitter comes before both (plan, goals).
`measure`, painted at 1920x1080 on a desktop with an i7-6700T, load 2 to 3, the helper for any processor, four rounds by turns, 12 seeks and 12 starts in each. Films of 8 s at 1080p with
noise in them, a key picture every 50. The median of the four rounds, in ms, four threads / eight:

| | H.264, one slice | HEVC | HEVC, with entries for rows | AV1 |
|---|---|---|---|---|
| Exact seek, median | 283 / 239 | 128 / 114 | 125 / 115 | 156 / 154 |
| Exact seek, p95 | 726 / 636 | 282 / 279 | 312 / 287 | 374 / 394 |
| Start at an offset, median | 378 / 303 | 259 / 246 | 257 / 256 | 345 / 355 |
| Playing, pictures a second | 53 / 56 | 56 / 58 | 54 / 56 | 35 / 36 |
| Playing, p95 of one picture | 33 / 28 | 60 / 73 | 60 / 68 | 146 / 145 |
| Drag over all, away from the pointer, median | 165 / 199 | 78 / 83 | 88 / 67 | 98 / 105 |
| Drag over ten seconds, the same, median | 199 / 198 | 95 / 81 | 78 / 73 | 98 / 99 |
| Drag over ten seconds, the same, p95 | 1015 / 991 | 550 / 505 | 442 / 532 | 522 / 607 |

- In the drag over all of the H.264 film, each of the four rounds was worse with eight: 196 to 200, and 164 to 173 with four. Other differences in drags are within what the rounds differ.

**Then both (the same day),** as paranoid-codecs `a1967c3` lets the number of threads be changed between two pictures: eight for an exact picture that is waited for, and four for the
nearest one in a drag, for what is made ahead and for what is played. The same machine, films and count, by turns with four for everything, both of that version; median of four rounds, ms:

| | H.264, one slice | HEVC | HEVC, with entries for rows | AV1 |
|---|---|---|---|---|
| Exact seek, median | 267 / 251 | 124 / 116 | 128 / 114 | 136 / 157 |
| Exact seek, p95 | 724 / 628 | 276 / 264 | 294 / 280 | 342 / 394 |
| Start at an offset, median | 351 / 299 | 261 / 239 | 244 / 248 | 341 / 361 |
| Drag over all, away from the pointer, median | 186 / 169 | 85 / 97 | 88 / 90 | 100 / 96 |
| Drag over ten seconds, the same, median | 200 / 173 | 95 / 91 | 94 / 108 | 102 / 92 |

- **So H.264 and HEVC have it, and AV1 does not:** its seeks and starts at an offset were slower in each round. VP9 was not tried, and stays at four.
- What is asked for in a drag is made on four threads either way, so the differences in the last two rows are chance. They show how much of it there is.
- **Not tried:** sound beside it on a busy machine. Only what is waited for has more threads, which is when nothing plays.

DNxHD beside it, on that machine: 1080p of 10 bits at 175 Mbit/s opens after 25 ms, and an exact seek takes 16 (median; 19 at p95); 2160p at 480 Mbit/s 62 and 49 (87). 2160p plays at 30 pictures a second,
so 60 is not in reach there.

CineForm, later that day, with eight threads free and a load of 4 to 6: 1080p of 10 bits at 130 Mbit/s opens after 34 ms, an exact seek takes 27 (median; 28 at p95), and it plays at 47 pictures a second.
With much noise, at 650 Mbit/s, it is 44, 39 (50) and 31.
On a quiet machine 2160p of 10 bits at 500 Mbit/s opens after 93 to 110 ms, an exact seek takes 86 (100), and it plays at 14 pictures a second: too few. With much noise, at 2.6 Gbit/s, it is 129 to 141, 149 (246) and 8.

**Question:** decoding such a picture of 2160p takes 17 ms alone. Why does the player need 55 to 65?

**Answer:** each picture stands alone, and was a stretch of its own with a decoder of its own, which began without any memory: to ask the system for all of it again took longer than decoding. Painting
takes 4 to 5 ms. Now the stretches of a film leave their memory to each other (Eliminate). `measure`, painted at 1920x1080, eight threads, before and after by turns, two rounds, load 3 to 6, with paranoid-codecs at `bb40a0f`, whose
CineForm is twice as fast as in the lines above; median and p95 in ms:

| | before | after |
|---|---|---|
| 2160p, 500 Mbit/s: pictures a second | 15 and 17 | 28 and 28 |
| an exact seek | 103 (131) and 81 (84) | 53 (64) and 54 (64) |
| 1080p, 130 Mbit/s: pictures a second | 54 and 62 | 70 and 80 |
| an exact seek | 29 (31) and 23 (23) | 17 (19) and 17 (20) |

Films of DNxHR gained nothing that could be told from the noise of a machine that had other work, in five rounds.

APV, the same day, paranoid-codecs at `7168eac`, eight threads, a machine with a load of 5 to 6 from other work: 2160p of 10 bits, in PQ, 8 MB a picture (1.6 Gbit/s at 25), painted at 1920x1080. It opens after 87 to 106 ms, an exact
seek takes 94 to 152, and it plays at 12 to 17 pictures a second in four runs: too few for a film of 24. No film of a phone was at hand.

And on 2027-01-02, by turns with paranoid-codecs at `322af5f` and at `207bff7`, whose APV takes fewer instructions, on the same machine with a load of about 4 from other work, the same film, 124 pictures each time: 13.9 and 13.6 pictures
a second before, and 16.9, 21.1 and 15.8 after. (A third run before, with 5.0, was disturbed and is not counted.) The median picture took 71 ms before and 45 to 61 after, and p95 was 92 to 102 and 65 to 83. Still too few for a film of 24.

Later that day, with nothing else at work on the machine (load 2.5 to 5.6, most of it the trial's own), the same film, by turns, 124 pictures each time, paranoid-codecs at `6f7f988` if nothing else is said; pictures a second:

| | round 1 | round 2 | round 3 |
|---|---|---|---|
| `322af5f` | 18.3 | 18.5 | |
| `207bff7` | 21.4 | 21.5 | |
| `6f7f988` | 21.6 | 22.2 | |
| the same, the helper for newer processors (x86-64-v3) | 25.0 | 24.7 | 25.2 |
| that one, and eight threads instead of four | 29.8 | 29.2 | 29.1 |

So 2160p at 24 is in reach of this desktop (i7-6700T) if it has nothing else to do. Painting such a picture (`speed 30`, 2160p in PQ to 1920x1080, four threads) takes 9.0 ms (p95 9.3), after the decoding and not beside it. On eight threads a drag over all of the film
shows 257 to 258 new pictures instead of 211 to 216, and is 76 to 77 ms from the pointer and not 88 to 94 (median; p95 153 to 158 and 173 to 176).

Is that so for others whose pictures stand alone and have parts? By turns on four threads and on eight, the helper for newer processors, pictures a second; the first round of the DNx and CineForm films read them from the disk, and is left out:

| | four | eight |
|---|---|---|
| ProRes 422 HQ, 2160p (three rounds) | 36.5, 37.0, 35.8 | 42.5, 42.8, 43.5 |
| ProRes 422 HQ, 1080p (three rounds) | 70.1, 85.0, 85.6 | 95.2, 94.5, 94.4 |
| DNxHR, 2160p (two films, a round each) | 35.0, 35.9 | 42.5, 42.3 |
| DNxHD, 1080p (one round) | 77.2 | 89.7 |
| CineForm, 2160p (two films) | 35.4, 13.6 | 36.5, 14.2 |
| CineForm, 1080p (two films) | 87.3, 43.8 | 87.4, 44.9 |

**Answer: yes, or it costs nothing.** In a drag none was clearly behind: the median distance from the pointer was up to 8 ms more with DNxHR at 2160p (22 and 29), with a p95 of 7 to 9 ms less. So these four formats get all threads, always.
