# Plan

Status: draft 5, 2026-12-26. Nothing is built. Numbers marked *target* are proposals until M0 has
measured what is possible.

## 1. Goals and how each is judged

| | Goal | Measure | Target |
|---|---|---|---|
| 1 | Nothing crashes us | hostile files, killed helpers, lost audio server: the window lives on | every case in the gate |
| 2 | Seeking without jitter | from pointer movement to a new picture while dragging | 50 ms at p95 |
| | | pictures shown out of the drag's order, or after a newer one | 0 |
| | | from release to the exact frame | decoding time of what it needs, plus 20 ms |
| 3 | Starting fast | exec to the first accurate frame, 1080p, frame needs no other | 150 ms median |
| | | the same with `--at` | the same, plus decoding what that frame needs |
| 4 | Always answering | longest time the interface takes over one event | 8 ms at p99, never 16 |

Wall-clock times are reported, and compared side by side on an idle machine. Counts that do not
vary (pictures out of order, X round trips before the window, frames decoded for a target) are
gated.

**The accurate frame** for time *t* is the one being shown at *t*: the last whose presentation
time is not after *t*, decoded from everything it needs, in the right colours, shape and rotation.
Times are integers in the file's own time base. Floating point never decides which frame.

**What a seek costs is mostly set by the file.** A frame may need every frame since the last
keyframe, often 2 to 10 seconds of film. So "exact at once" cannot be promised while dragging, and
section 4 says what is shown meanwhile.

## 2. Decisions

- **Decoders and containers come from paranoid-codecs:** no `unsafe`, no panic sites of their own,
  their work metered (owner). A player usually takes FFmpeg, whose C parsers are where hostile
  files do their damage. This is Eliminate, for memory unsafety on that side. The price is speed,
  and time until each format exists: section 7.
- **All reading and decoding is in a helper process that can do nothing else** (section 3).
  Safe Rust leaves aborts, exhausted memory, endless loops and reads that never return; a process
  can be killed, a thread cannot.
- **`unsafe` is forbidden in our crates.** System calls go through `rustix`, X11 through `x11rb`,
  the system-call filter through `seccompiler`. Each gets a row in `docs/dependencies.md` with its
  `unsafe` counted.
- **The interface is paranoid-ui.** It lacks a surface for video, a shuttle and fullscreen, which
  are to be added there (section 6).
- **No hardware decoding.** VA-API means a large C++ driver and the GPU's kernel interface within
  reach of the file. To be looked at again only if section 7 fails, and then as a helper of its own.
- **Nothing a file names is opened:** no external tracks, segments, playlists or fonts (BD-11).
- **X11 only.** Nothing asked of paranoid-ui may need what Wayland lacks.

## 3. Processes

```text
capstan (player)                               capstan-helper (one per open file)
  window, shuttle, keys, clock                   opens the file, then locks itself in
  audio out, to the sound server      requests   container -> index
  restarts or replaces the helper  ------------> video decoder threads -> colours, scaling
  parses no media                  <------------ audio decoder -> samples
                                      answers
      | hands out frame buffers                      | writes finished pixels
      v                                              v
  X server  <----------- frame buffers: sealed memory files ----------
```

- **The player never touches the file,** not even to open it: on a dead network disk `open` can
  hang. It passes the path, and the helper opens it, refuses what is no regular file, and only then
  locks itself in.
- **Locked in:** a system-call filter on all threads. Allowed are reading the open file, writing
  frame buffers, the socket to the player, memory that is not executable, waiting, and exiting.
  Opening files, sockets, new processes and everything else kills it. Threads are made before.
  Also an address-space limit, and death with its parent. In particular (from Mainsheet's session,
  whose renderer is confined more strictly):
  - the file is opened for reading only and without waiting, so that a pipe cannot hang it; other
    inherited descriptors are closed first;
  - if memory can still be mapped at all, then only anonymous, and never executable;
  - a forbidden call kills the whole process, by a signal that tells it from lack of memory; so do
    calls numbered for another architecture;
  - the threads wait until the filter is on, and the player checks that it is, for each thread,
    before it hands over a frame buffer.
- **Reads, not mappings:** a file cut short while mapped kills the process that reads it.
- **Frame buffers** are memory files whose size is sealed before the helper gets them, so it cannot
  pull the memory from under the X server. The helper writes pixels at their final size; the player
  passes only a buffer's number to the server. So a frame costs the interface almost nothing,
  whatever its size (Eliminate for goal 4). There are several, filled ahead of the time they are
  shown at, and one is used again only when the server says that it has read it.
- **Messages** have a fixed largest size and are parsed whole or refused (BD-1). The player
  believes nothing the helper says: buffer numbers, sizes, times and text are all checked.
- **The watchdog.** The helper reports progress. If it dies, stops reporting or talks nonsense, it
  is killed and a new one starts at the same place. If it fails there again, the player skips on,
  and after a few failures it says that the file cannot be played. The last picture stays. A helper
  gone bad can spoil the picture in the surface, and nothing else.
- **There is no decoding without the helper.** The player has no decoder to fall back on, so a
  helper that does not start is an error on the screen and in the gate, never a silent loss of
  confinement (Eliminate).
- **The player's main thread never blocks:** no file, no lock held elsewhere, no wait for the
  helper or for sound. Audio has a thread of its own, with a buffer long enough to cover a new
  helper.

## 4. Seeking

- **One place for the wanted time, not a queue.** A new target replaces the old. A backlog of
  seeks, the usual cause of a lagging shuttle, then cannot exist (Eliminate).
- **Each target has a number, and each answer carries it.** Late answers are dropped by the
  player, and the decoder is told to stop within a frame.
- **The thumb follows the pointer,** drawn by the player from the pointer alone.
- **While dragging:** the exact frame if it is held or quick; otherwise the nearest keyframe or
  held frame, and never one that goes against the direction of the drag. The picture before stays
  until the new one is whole.
- **At rest:** the exact frame, always. The time shown is that of the picture on screen.
- **Decoding exactly what a frame needs** is paranoid-codecs' part: its films know from headers
  which frames each frame is made of, decode only those, keep what fits, and can be stopped.
  Stepping back, resuming and seeking are then one operation. It saves little on a long way from
  a keyframe: in the one film measured there, about 9 % of the decoding, as encoders name nearly
  every earlier frame. So a drag mostly shows keyframes and held frames.
- **What a frame would cost is asked before it is chosen,** from headers alone: held or not, and
  how many frames and pixels are still to be decoded. This is to be added to paranoid-codecs.
- **The index and the film's data are read by stretches,** each from a place where decoding can
  begin. Stretches share one memory budget, and one is dropped as the position moves on. A 1080p
  frame held takes about 6 MB.
- **Idle time goes to what comes next:** frames around the position, then keyframes near it.

## 5. Starting

1. `main` starts the helper with the path and offset before anything else, then connects to X.
2. The helper reads the index and answers with the size, then decodes only the target.
3. The player makes the window at its final size and shows it with its first frame.
4. If the frame is not ready 250 ms after launch, the window appears without it, answers keys, and
   says what it waits for. A slow disk or a distant keyframe must not look like a failed launch.

What is not needed for the first frame waits until after it: sound and the rest of the index. Fonts
come before it, as the toolkit loads them first: 7.5 ms from exec to the first text on a virtual
display, some 20 ms more on the very first start. That is left alone unless it proves to matter.
The command is `capstan FILE --at 1:23:45.678`. An offset beyond the end gives the last frame.

## 6. Showing and hearing

- **Pace.** The X Present extension says when a frame reached the screen. Frames are chosen for
  the refresh they will meet, and a late one is dropped, not shown late.
- **The clock** is the sound that has been heard. Without sound it is the monotonic clock.
- **Sound** goes to PipeWire or PulseAudio by the PulseAudio protocol over its socket, in Rust,
  with no C library. If the server goes away, the film goes on in silence and tries again.
- **Colours** are converted by the file's own description: matrix, range, depth. HDR is mapped to
  the ordinary range, and labelled so.

Wanted from paranoid-ui. Its session finds that all of it fits the toolkit (2026-12-26), and builds
nothing before the owner agrees:

- **A surface** for frames the application did not draw, for M1. The toolkit makes four sealed
  buffers, before the connection to X is there, so that the helper can already decode. We show one
  by number, not before a time; one at most waits, and a newer one replaces it. We hear when it was
  shown, and when it is free: not before another has replaced it, as the window is repaired from
  it. Times are those of the monotonic clock, in a type still to be agreed. Without memory shared
  with the server there is no surface, and we say so.
- **The shuttle** can be written today as a view of our own, and may become the toolkit's slider.
  A drag can also be cancelled, without a release: that too settles on the exact frame.
- **By M5:** fullscreen, which the window manager may refuse or undo; opaque controls laid over the
  surface; a hidden pointer; the screen kept awake. X11's own way for the last may not reach the
  desktop's locker, which may want D-Bus: to be tried.

Requests to the X server leave from the interface's thread, so a server that stalls stalls us.
Nothing here can prevent that.

## 7. Risks

| Risk | What we do |
|---|---|
| **Safe decoders are too slow** for 1080p at 60, or 4K. The largest risk, and not measured yet for films | Measure in M0. A first rough figure from paranoid-codecs, on a busy machine: 30 pictures of 720p AV1 in 0.55 s of one thread. Threads across frames. A second build of the helper for newer processors gained 2 to 7 % there, not worth having now; to be measured again once more of the decoder suits vectors. If too slow still: drop frames evenly, keep the sound, and say so |
| **Formats take long to build.** Most people's files are H.264 with AAC, which do not exist yet | The player is built on AV1, which does. The order in section 8 is agreed |
| **Presenting through a compositor** may give no exact times | Measured in M0 on the real desktop before pacing is designed |
| **Patents** on H.264, HEVC and AAC | Build options, off by default, as in Cartouche. What is distributed is the owner's decision |

## 8. Milestones

Each ends with its hostile cases, planted bugs and measurements in place.

- **M0, foundations.** The gate, from the standard's Rust starter. Four trials, each answering one
  question, then thrown away:
  1. *Display:* what does a 1440p frame cost from sealed buffer to screen, and what does Present
     say under the compositor? Nobody in the family has tried Present yet. Xfce's compositor gives
     no frame times of its own, and may add a refresh, which sound must allow for: checked against
     the screen itself, with a camera. Also: can a pixmap lie directly on a shared buffer there, and
     is a child window or a clip in the main one better?
  2. *Confinement:* does a threaded decoder run under the filter, and does each forbidden call
     kill it? Must live: a panic, a refused allocation, and each thread's first allocation, panic
     and end. Tried with glibc and with static musl: glibc's allocator may open a file as it gives
     memory back, which would kill the helper. Best would be all memory reserved beforehand and no
     mapping afterwards, if that can be had without `unsafe` of ours and is fast enough.
  3. *Speed:* how many frames a second does AV1 give at 720p, 1080p and 4K, on 1 to 8 threads?
  4. *Sound:* how closely can we know what is being heard, and is the existing Rust client good
     enough?
- **M1, one frame.** `capstan FILE --at TIME` shows the exact frame of an AV1 film in MP4, through
  the helper. The startup benchmark, with Cartouche's probe, which can time any program that shows
  a still picture. The helper can be killed at any moment: stand-ins that abort, hang, answer
  nonsense and die in the middle of a frame are among its first tests.
- **M2, the shuttle.** Dragging, stepping, typing a time. The jitter test: a recorded drag is
  replayed, and what reached the screen is judged.
- **M3, playing.** Pace, sound, pause, volume, and playing on after a seek.
- **M4, the files people have.** Each format as paranoid-codecs brings it, in the order agreed
  there: MPEG-1 and MPEG-2 with MP2 and AC-3 sound; H.264 with AAC; HEVC; Matroska and WebM with
  VP9 and VP8; MPEG-4 part 2 and AVI. MP3 and Opus come after AAC. So M3 is built with
  uncompressed sound, or with the first of these to exist.
- **M5, daily use.** Fullscreen, choosing tracks, subtitles, installing, releases.

M0 to M2 need only AV1 and MP4 from paranoid-codecs. M0 needs no container at all.

## 9. What can go wrong

| Hazard | Control | Rung |
|---|---|---|
| Memory corruption by a file | no `unsafe` in decoders or in ours | Eliminate |
| A file makes us open, fetch or run something | nothing named is opened; the filter kills the attempt | Eliminate, Engineer |
| Decoder panics, aborts, runs out of memory or never ends | lints, metered work, fuzzing; then the helper is replaced | Engineer, Protect |
| Hostile sizes, counts or times | limits checked before allocating; checked arithmetic; integer times | Engineer |
| File cut short, still growing, or on a disk that went away | reads instead of mappings; no file access in the player | Eliminate |
| Interface waits for anything | the player has no such call; a test with a helper that never answers | Eliminate, Engineer |
| Old picture after a newer one | one target, numbered answers | Eliminate, Engineer |
| Titles that disguise themselves or flood the window | length limit, invisible and direction signs shown as signs | Engineer |
| Sound server or X server lost | silence and retry; without X, a clean exit | Protect |

Protect is chosen for the last row and for replacing the helper because neither can be prevented
from here: servers are other programs, and no analysis shows that a decoder always ends.

## 10. Open questions for the owner

1. **Hardware decoding stays out,** even if 4K then does not play smoothly on older machines?
   Assumed: yes, safety is goal 1.
2. **The window appears after 250 ms without a picture** if there is none yet (section 5)?
   Assumed: yes, as goal 4 outweighs an empty window. Cartouche never shows one.
3. **Subtitles** in M5, or sooner? **Playlists and network streams:** assumed never.
4. **paranoid-ui builds the video surface** once M0 has measured the display, and the rest of
   section 6 by M5? Its session waits for your word.
