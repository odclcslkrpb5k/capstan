# Plan

Status: draft 58, 2026-12-28. Films in MP4 can be dragged through and played, with sound: AV1 and AC-3, and
as build options H.264, HEVC and AAC. Numbers marked *target* are proposals until M0 has measured what is possible.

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
Times are integers in the file's own time base. Floating point never decides which frame. A time
shown is rounded up, so that typing it back gives the same frame, not the one before.

**What a seek costs is mostly set by the file.** A frame may need every frame since the last
keyframe, often 2 to 10 seconds of film. So "exact at once" cannot be promised while dragging, and
section 4 says what is shown meanwhile.

## 2. Decisions

- **Decoders and containers come from paranoid-codecs:** no `unsafe`, no panic sites of their own,
  their work metered (owner). A player usually takes FFmpeg, whose C parsers are where hostile
  files do their damage. This is Eliminate, for memory unsafety on that side. The price is speed,
  and time until each format exists: section 8.
- **All reading and decoding is in a helper process that can do nothing else** (section 3).
  Safe Rust leaves aborts, exhausted memory, endless loops and reads that never return; a process
  can be killed, a thread cannot.
- **`unsafe` is forbidden in our crates.** System calls go through `rustix`, X11 through `x11rb`,
  the system-call filter through `seccompiler`. Each gets a row in `docs/dependencies.md` with its
  `unsafe` counted.
- **The interface is paranoid-ui.** It lacks a surface for video, a shuttle and fullscreen, which
  are to be added there (section 6).
- **Hardware decoding is wanted, and made as safe as it can be** (owner, 2026-12-26). The driver is
  a large C++ library that talks to the kernel, so it gets a process of its own, which never sees
  the file: section 7.
- **Nothing a film names is opened:** no external tracks, segments or fonts (BD-11). A list of files (`.m3u`) is there to name others, so it is the one exception.
- **X11 only.** Nothing asked of paranoid-ui may need what Wayland lacks.

## 3. Processes

```text
capstan (player)                               capstan-helper (one for pictures, one for sound)
  window, shuttle, keys, clock                   opens the file, then locks itself in
  audio out, to the sound server      requests   container -> index
  restarts or replaces the helper  ------------> video decoder threads -> colours, scaling
  parses no media                  <------------   or: audio decoder -> two channels
                                      answers
      | hands out frame buffers                      | writes finished pixels
      v                                              v
  X server  <----------- frame buffers: sealed memory files ----------
```

- **The player never touches the file,** not even to open it: on a dead network disk `open` can
  hang. It passes the path, and the helper opens it, refuses what is no regular file, and only then
  locks itself in.
- **Locked in** (`crates/confine`): a system-call filter on all threads, a limit of address space,
  and death with the player. A forbidden call kills the whole process, by a signal that tells it
  from lack of memory. So do calls numbered for another architecture.
  - *What is left:* the one socket to the player, reading the one film, writing the frame buffers,
    memory from no file that is never run as a program, waiting, new threads, and exiting. The
    filter knows the descriptors by number, so one inherited by mistake is of no use either
    (Eliminate).
  - *All descriptors come before the lock.* So the socket carries bytes only, and nothing new can be
    handed in. The buffers are made empty at first and are sized once the film's size is known. The
    helper cannot make one longer than a limit: they are memory that its own limit does not count
    (Engineer).
  - *A DVD's subtitles in two files* (`.idx` and `.sub`, 2026-12-31) are the only two that one helper reads. The lock still leaves one: the times, at most 8 MB,
    are copied before it as they are, and what they say is looked at behind it (Engineer; to let the filter have a second file would open it for all).
  - The film is opened for reading only and without waiting, so that a pipe cannot hang it.
  - What glibc does unasked is done before, or prevented by the environment the player sets, without
    which the helper refuses to go on. It must be the only thread as it is locked in (Engineer).
  - The player looks in `/proc` whether every thread is locked in, before it uses anything the
    helper says.
  - `crates/confine-proof` tries each call. A case counts only if it ran up to the call and died of
    it.
- **Reads, not mappings:** a file cut short while mapped kills the process that reads it.
- **Frame buffers** are memory files that can never shrink, and the helper could not shorten one
  either, so it cannot pull the memory from under the X server. The helper writes pixels at their
  final size; the player passes only a buffer's number to the server. So a frame costs the interface
  almost nothing, whatever its size (Eliminate for goal 4). There are several, filled ahead of the
  time they are shown at, and one is used again only when the server says that it has read it.
- **Messages** (`crates/talk`) all have the same length, so none can lie about its own (Eliminate),
  and are parsed whole or refused (BD-1). The player
  believes nothing the helper says: buffer numbers, sizes, times and text are all checked.
- **The watchdog** (`crates/keeper`), on a thread of its own. The helper reports progress. If it
  dies, is silent for too long or talks nonsense, it is killed and a new one gets the same wish. If
  that breaks too, the wish is given up, and the player skips on. After four broken helpers with no
  picture in between it says that the film cannot be played. The last picture stays. A helper gone
  bad can spoil the picture in the surface, and nothing else. `crates/keeper-proof` is a stand-in
  that misbehaves in each of these ways.
- **The helper** (`crates/helper`) says what the film is, then answers one wish at a time. A thread
  listens for the next one, which stops the decoder within a frame. A panic over one picture is
  contained, and costs that picture only (Engineer).
- **There may be a second build of the helper,** `capstan-helper-v3`, for processors of x86-64-v3 ([trials](trials.md)): the same source, 14 to 25% faster. The player starts it
  where the processor can run it and it is installed, and the other one everywhere else. One program that chooses inside would need `unsafe` (Eliminate). `tools/newer`
  builds it and runs all tests of the helper with it. It never lies beside a player that was only built, but in a folder that `tools/install` takes it from, and one older than the
  other helper is left out: so two that do not fit are never a pair (Engineer). Panics are counted in the first build alone, as the source is the same.
- **Sound has a helper of its own,** the same program, told so. A picture that takes seconds cannot
  keep sound waiting, and a decoder that breaks costs one of the two (Eliminate). The film is opened and
  its index read twice, which is paid after the first picture. It can have 512 MiB of address space.
  - The player asks for a block from some place on: always 4096 samples of two channels, which the helper
    puts where both can see it. So no message about sound has a length (Eliminate). The player copies the
    block, and only then looks at it: what is no number becomes silence, and nothing is louder than the
    loudest (Engineer).
  - More channels than two are mixed as the film says, made less loud by so much that they never sum up
    to more than the loudest. That is quieter than some players are.
  - Wherever it begins, a block is to the bit what it would be if all before had been decoded.
  - A helper that breaks over a block is replaced; the second time that block is silent. After four in
    a row there is no more sound, and the film goes on.
  - So far: AC-3 and E-AC-3 in MP4. MP2 comes with the files that have it.
- **Painting** (`crates/paint`): colours by the numbers of ITU-T H.273, 8 to 12 bits, at the size of
  the surface, in whole numbers and on threads. High dynamic range (PQ and
  HLG) is brought into the ordinary one: white paper (203 candela, BT.2408) is as bright as the screen can do,
  what is darker than two fifths of that stays as it is, and what is brighter comes together below the brightest by
  the curve of BT.2408's annex 5. Where a file says how light its lightest pixel is, or the
  screen that it was made on, that is the brightest (1,000, 2,000, 4,000 or 10,000 candela), and 1,000 otherwise. It is here as no other project of the family needs it so far; should one, it belongs in
  paranoid-codecs.
- **While a film plays, up to three pictures after the wanted one are begun with it** (HEVC and H.264, 2026-12-28), by threads that would have nothing to do. Not in a drag, nor for a place that is
  gone to: there all is for the picture that is waited for. A picture of either is painted from where it was decoded, and not copied first ([trials](trials.md)).
- **An exact picture that is waited for is made on up to eight threads, and all else on four** (H.264 and HEVC, 2027-01-01). On eight a drag was behind by more, and AV1 slower ([trials](trials.md)). Only the films of cameras and editors (ProRes, DNxHD, CineForm, APV), whose pictures stand alone and have parts, get all threads always: they play up to a fifth faster, and a drag is not behind (2027-01-02).
- **There is no decoding without the helper.** The player has no decoder to fall back on, so a
  helper that does not start is an error on the screen and in the gate, never a silent loss of
  confinement (Eliminate).
- **The player's main thread never blocks:** no file, no lock held elsewhere, no wait for the
  helper or for sound. Audio has a thread of its own, with a buffer long enough to cover a new
  helper.

## 4. Seeking

- **One place for the wanted time, not a queue.** A new target replaces the old. A backlog of
  seeks, the usual cause of a lagging shuttle, then cannot exist (Eliminate).
- **Each target has a number, a time and a size, and each answer carries the number.** Only another
  time or size starts the work over. Late answers are dropped by the player,
  and the decoder is told to stop within a frame.
- **A time is typed** in a field that the first digit opens, or `g`. What is no time stays there to be
  mended, with the reason. It is read as `--at` is, by the same code.
- **The thumb follows the pointer,** drawn by the player from the pointer alone.
- **While dragging:** the exact frame if it is held or quick; otherwise the last held frame before it,
  or the nearest keyframe before it. The helper never offers one after the wanted time, and the
  player does not show one that goes against the direction of the drag (Engineer). The picture before
  stays until the new one is whole.
- **What is shown is not made again.** A wish says which picture is on the screen in its size, and the
  helper may answer that it is the same. The player believes that only where it named one (Engineer).
- **A frame near by is never given up for the next one.** The pointer moves more often than frames
  come, so a fast drag would show nothing otherwise. An exact one is given up at once, as it may take
  seconds. These rules are in `crates/app/src/seek.rs`, which knows of no window (Engineer).
- **At rest:** the exact frame, always. The time shown is that of the picture on screen.
- **Decoding exactly what a frame needs** is paranoid-codecs' part: its films know from headers
  which frames each frame is made of, decode only those, keep what fits, and can be stopped.
  Stepping back, resuming and seeking are then one operation. It saves little on a long way from
  a keyframe: in the one film measured there, about 9 % of the decoding, as encoders name nearly
  every earlier frame. So a drag mostly shows keyframes and held frames.
- **What a frame would cost is asked before it is chosen,** from headers alone: how many frames and
  pixels are still to be decoded.
- **The film's data is read by stretches,** each from a place where decoding can begin. Up to 65 are
  held under one budget of 250 million pixels of frames (120 frames of 1080p, some 750 MB), and all
  samples under 512 MiB. The others have up to 125 million together and 75 each, those used last first;
  the one in use has all the rest. Within each, what is farthest from the pointer goes first. So a drag
  back over the same places finds them decoded.
- **Measured** ([trials](trials.md)): a picture near by takes 33 ms at 720p and 67 ms at 1080p,
  the exact one 0.8 and 2.4 s in films whose keyframes are far apart. So while dragging, and at an
  offset, something near has to come first.
- **Idle time goes to what comes next** (`Film::ahead`), some frames at a time: the picture wanted
  now, the first ones of the stretches that the drag comes to, the next three pictures, the cheapest of
  each 8 on the way, and then all on the way that a screen would show at the drag's speed. The film
  strip comes after these. It ends by itself after about a second of film.
- **Only a wish for something else stops that work.** A pointer speaks up to a thousand times a second,
  and a frame takes 10 to 30 ms: were each wish to stop it, none would ever be done. So the thread
  that listens answers by itself where the picture on the screen is still the right one, and a frame
  that is likely of use to a wish is finished first (Eliminate: such wishes no longer reach the
  decoder).
- **In a drag back, what is shown stays while it is nearer** to the pointer than what could replace it.
- [Measured](trials.md): at 720p a drag's pictures now mostly come within a refresh, some 20 to 40 ms
  of film from the pointer. At 1080p the slowest twentieth takes 16 to 50 ms. In a drag back
  through a long stretch it was 1 to 2 s off for a moment, as the decoder let go of what was used longest ago, which is what comes next. By
  now we say what is worth keeping: the frames that are nearest to the pointer.
- **The film strip** (owner, 2026-12-26): the shuttle is painted with stills of the film, some 4 to 30
  of them. The keyframe before does for each.
  - The player asks for one at a time, and says how large: at most 512 pixels a side. The helper puts it
    into a fifth buffer, and the keeper's thread copies as many bytes as were asked for. So nothing
    the helper says has a length (Eliminate).
  - It is made when nobody waits and nothing is left to decode ahead, and a wish stops it. It is decoded
    apart from all else, so it takes no room from what a drag needs.
  - A helper that breaks over a still is replaced, and that film gets no more stills. The film never
    ends over them (Engineer).
  - A film with few keyframes shows the same still several times.

**Where a picture can be decoded from** is not simply the last key picture before it in the file. In
"open" groups, which H.264 and MPEG-2 have, some pictures lie after a key picture but are shown
before it, and are made of pictures on both sides. From that key picture they would come out as
others, with nothing said. So a picture is only decoded from a key picture that is not shown after it, and
else from the one before that, which paranoid-film names (Engineer; `films_in_h264_are_as_exact`).

## 5. Starting

1. `main` starts the helper with the path and offset before anything else, then connects to X.
2. The helper reads the index and answers with the size, then decodes only the target.
3. The player opens the window as soon as the size of the film is known, while the first frame is decoded: empty at first, for some 60 ms. The window says how
   much room there is, so that the frame is made once, at that size. (Until 2026-12-30 the window came with the first frame. A film of 1080p has no room on a screen of 1080p,
   so its first frame was made twice.) From starting the player to its first picture on the screen: 65 ms at 720p, 82 ms at 1080p ([trials](trials.md)).
4. If the frame is not ready 250 ms after launch, the window appears without it, answers keys, and
   says what it waits for. A slow disk or a distant keyframe must not look like a failed launch.

What is not needed for the first frame waits until after it: sound and the rest of the index. Fonts
come before it, as the toolkit loads them first: 7.5 ms from exec to the first text on a virtual
display, some 20 ms more on the very first start. That is left alone unless it proves to matter.
The command is `capstan FILE --at 1:23:45.678`. An offset beyond the end gives the last frame.

## 6. Showing and hearing

- **Pace** (`crates/app/src/pace.rs`). Each frame is given to the window with the time at which it is
  due, and the X Present extension says when it reached the screen. One is on the screen, one waits in the
  window, one waits for that, and one is being made. A late frame is shown at once, and
  those that it made late are left out.
- **A film that this machine cannot decode in time** is seen as evenly as it can be. For two seconds after a late picture the player does not name the next
  one, but says what time it is, and the helper takes the first that will be there when it is due: it knows how many frames each still needs, and
  how long one took lately. What is left out so is what costs most, and pictures that others are made of are seen, as they are there anyway. On a
  laptop, 2160p with 10 bits then shows 1.2 to 1.8 times as many pictures, hardly late instead of 70 ms ([trials](trials.md)). A film that keeps up is never judged by that guess.
  Where even this is more than 100 ms late, the film waits. With sound that happens only half a second late, as the sound then begins anew too,
  and that is heard. Films in which each picture is made of the one before still have such gaps, as leaving out saves nothing there.
- **The clock** is the sound that has been heard: a line through the sound server's last readings,
  never a single one, as those move in steps of up to 43 ms. Without sound it is the monotonic
  clock.
- **A film with sound begins as its sound is heard,** and stands at its first picture until then. A
  device can take two seconds to begin, and pictures that ran ahead would have to stop again.
  If nothing is heard after three seconds, or there is no server, the film goes on without.
- **Sound** (`crates/sound`) goes to PipeWire or PulseAudio by the PulseAudio protocol over its socket, in
  Rust, with no C library.
  - What is wanted is a state: a place of the film, or silence. It is worked out from the film's pace after
    each event, so no path through the code can forget to stop it (Eliminate).
  - Each time that it begins, the server gets a new stream. Nothing of an earlier place can be heard
    or counted (Eliminate).
  - One file of sound goes on into the next of a list without a gap, not a sample of it (2026-12-31): once all of the first is on its way, the next is opened, and
    its samples follow in the same stream. So it is where both have nothing to see and as many samples a second. Else, and where a file in the middle of the list
    is shorter than the 4 seconds that are read ahead, it begins anew. The window follows when the next is heard, and whoever goes elsewhere just then stays with
    the first: a run says which film it is about, so none is taken for one of the other (Eliminate).
  - The server has two seconds for each answer (Engineer). If it goes away, the film goes on in silence, and
    after two seconds it is looked for again (Protect: it is another program).
  - Sound that comes to a film which went on without it leaves out what was missed, in the same stream. To begin
    anew would not do: the device may take as long again. **Open:** whether real ones take so long at each seek.
  - Volume is ours: each sample is multiplied as it goes to the server, over 10 ms, so that no change clicks. It
    is heard some 0.4 s late, as the server has that much in hand. To ask the server for it would be heard at
    once, and is not done (2026-12-29): the client cannot, so that it would take a connection of our own, and servers that tie the volume of a program to that of
    the device could then make all of the computer louder.
  - A thread of its own keeps four seconds of sound decoded, more than it takes to replace a helper that hangs.
  - [Measured](trials.md): what is heard and seen come within 25 ms of each other, on a virtual screen
    and device.
- **Colours** are converted by the file's own description: matrix, range, depth. HDR is mapped to
  the ordinary range, and the information window says so, whether the file names it or only the codec.
  Where both do, it is as it is painted: as the codec has it.

Wanted from paranoid-ui. Its session finds that all of it fits the toolkit (2026-12-26):

- **A surface** for frames the application did not draw, for M1 (agreed by the owner, 2026-12-26).
  The toolkit makes four sealed buffers, before the connection to X is there, so that the helper
  can already decode. We show one by number, not before a time; one at most waits, and a newer one
  replaces it. We hear when it was shown, and when it is free: not before another has replaced it,
  as the window is repaired from it. Times are those of the monotonic clock, in a type of the
  toolkit's own. Without memory shared with the server there is no surface, and we say so.
- **The shuttle,** film strip included, for M2. It tells pressing, dragging, releasing, stepping
  and cancelling apart. A cancelled drag goes back to where the film was. Setting its position
  never takes it out of the user's hand.
- **By M5:** fullscreen, which the window manager may refuse or undo; opaque controls laid over the
  surface; a hidden pointer; the screen kept awake. X11's own way for the last may not reach the
  desktop's locker, which may want D-Bus: to be tried.

Requests to the X server leave from the interface's thread, so a server that stalls stalls us.
Nothing here can prevent that.

## 7. Hardware decoding

A player usually hands the driver what it found in the file. Here the parts are kept apart:

```text
helper                              GPU helper (only while hardware is in use)
  container, headers, all checks      the VA-API driver, one open GPU device
  safe Rust, no GPU          ------>  no file, no sockets, no other device
                       checked        puts pictures into the frame buffers
                       numbers and
                       coded blocks
```

- **The driver parses nothing** (Substitute). VA-API takes a picture's parameters as numbers, and
  its coded blocks as bytes for the hardware. The numbers come from paranoid-codecs, which has
  parsed and checked them; the GPU helper checks them again against what the hardware says it can
  do. What is left for a hostile file to reach is the hardware's reading of the coded blocks.
- **What is said to it** (`crates/coded`, done 2026-12-27 for H.264) has each field and its bounds in one place, for writing and for reading
  (Eliminate): the two cannot differ, and what the format does not allow, or this hardware does not take, cannot be sent.
- **Confined like the first helper** (Protect), as the driver's memory errors cannot be prevented
  from here. It needs `ioctl`, which the filter limits to the numbers the driver was seen to use.
  This is looser than the first helper's confinement, and the reason that they are two.
- **"Checked" means allowed by the format:** in range, and naming pictures that exist. It does not
  mean that a driver is safe with it, which is why the driver is confined as well.
- **Its answers are compared** (Engineer). These formats define every sample exactly, so hardware
  and our own decoder must agree to the bit, before film grain, which is ours to add: in tests over
  the conformance streams, and for the first keyframe of each film before its hardware pictures are
  shown. If they differ, the film is decoded in software.
- **Software takes over** at any error, and hardware is not tried again for that film. A frame is
  only its data and the frames it names, so our decoder can go on from the last keyframe.
- **Three modes, by an option on the command line** (owner, 2026-12-26): `--decode auto`, the
  default, `gpu` and `cpu`. `cpu` never starts the GPU helper. `gpu` always tries it, and says so on
  the screen where it cannot be used, or was given up after an error. `auto` starts in software,
  as what the hardware does not touch it cannot break, and turns to the GPU only where software
  would drop frames (done 2026-12-28). The helper judges it while the film plays: twice in a row, 12 pictures
  were waited for longer than 7/8 of the time that they are shown. Only then is the program with
  the driver started (Engineer), and what follows the next key picture is decoded by it: up to there
  the film goes on as it was, so nothing is decoded twice. Nothing is foretold from size and
  frame rate, or remembered of the machine: both would start a driver that may not be needed.
  It is started for one more reason: an exact picture for which 64 million pixels or more have to be decoded first, as at the start at an
  offset, or after a far jump. The driver has that sooner, though it has yet to start. So in `auto` it runs more often than it did, behind the same
  walls. With `gpu`, such a first picture is asked of it too; a nearer one our decoder makes, as before.
- **No `unsafe` of ours here either,** if an existing binding will do. `cros-libva` 0.0.13 has a
  safe interface over some 57 uses of `unsafe`, needs libclang to build, and had its last release
  in 2024-12. If it will not do, the choice goes back to the owner.

**What cannot be contained:** a stream that hangs the GPU. The kernel then resets it, which can
disturb other programs, on some drivers the whole desktop. Checking the parameters makes that less
likely, not impossible. It is the reason for the last two rules above.

What a machine can decode is asked of its driver, and measured, not assumed. Older GPUs do H.264
and HEVC but not AV1, so this waited for H.264 in paranoid-codecs, which is there since 2026-12-27.

## 8. Risks

| Risk | What we do |
|---|---|
| **Safe decoders are too slow** for 1080p at 60, or 4K. The largest risk | Measured again and again ([trials](trials.md)). On an i7-8650U with 4 threads, 1080p at 60 is in reach with HEVC and H.264 (70 and 80 pictures a second in the first run, 60 and 59 in the second), and 2160p shows 21 to 34, with the helper for newer processors. AV1 is slower: 40 at 1080p, and 18 at 2160p. For what is still too slow there is the graphics processor (section 7), and where that cannot do it either, pictures are left out as evenly as can be, and the sound goes on (section 6) |
| **Formats take long to build.** Most people's files are H.264 with AAC | Both are there since 2026-12-27, in MP4. The order in section 9 is agreed |
| **Presenting through a compositor** may give no exact times | It does on the one desktop tried, by its own account ([trials](trials.md)). A camera must confirm it |
| **Patents** on H.264, HEVC and AAC, and perhaps still on DTS-HD, TrueHD, RealVideo 3 and 4, VC-1, WMA and AMR | Build options, off by default, as in Cartouche: `h264`, `hevc`, `aac`, `dts`, `truehd`, `realvideo`, `vc1`, `wma` and `amr` of `capstan-helper`. The gate checks both builds, and that the plain one has none of them in it (Engineer). What is distributed is the owner's decision |

## 9. Milestones

Each ends with its hostile cases, planted bugs and measurements in place.

- **M0, foundations.** The gate, from the standard's Rust starter (done 2026-12-26). Four trials,
  each answering one question, then thrown away:
  1. *Display:* done 2026-12-26 but for the camera ([trials](trials.md)). Present keeps exact time
     under Xfce's compositor: no refresh missed in 1500 frames. Asking for a frame costs under 0.2
     ms. A pixmap can lie directly on a shared buffer, and a child window does as well as the main
     one. Still to be checked with a camera: whether the compositor adds a refresh, which sound must
     allow for.
  2. *Confinement:* done 2026-12-26 ([trials](trials.md)). Every forbidden call kills, and a
     threaded decoder lives, with glibc. Static musl is simpler to confine and half as fast.
  3. *Speed:* done 2026-12-26 ([trials](trials.md)). AV1 at 24 frames a second is in reach up to
     1080p. More is not yet, and more than four threads do not help.
  4. *Sound:* done 2026-12-26 but for the camera ([trials](trials.md)). The existing Rust client
     will do. The clock follows a line through many readings, as single ones are up to 22 ms off.
- **M1, one frame.** `capstan FILE --at TIME` shows the exact frame of an AV1 film in MP4, through
  the helper. Done 2026-12-26. Turned pictures, pixels that are not square and films that were cut
  are shown as they are meant, and of pictures whose file names a part to be seen (`clap` in MP4, the crop of Matroska) only that part, since 2026-12-28.
  What is held in memory is reckoned by what is decoded, so that a file cannot have more of it held by naming a small part (Eliminate). The window fits the screen,
  and the picture follows its size. Still to come: the
  startup benchmark, with Cartouche's probe, which can time any program that shows a still picture.
  The helper can be killed at any moment: stand-ins that abort, hang, answer nonsense and die in the
  middle of a frame are among its first tests.
- **M2, the shuttle.** Dragging, stepping, typing a time, the film strip. The jitter test
  (`a_drag_is_smooth`): a drag is replayed through the helper's own choosing, decoding and keeping of
  frames, by a clock that is only counted, and what a user would see of it is judged. So it says the
  same on any machine, however busy (Engineer). It does not cover painting and X11. Done 2026-12-26: dragging,
  stepping, jumping by keys, several stretches held, frames decoded ahead, typing a time, the film strip, the jitter test.
  The small pictures of the strip have a thread and a reader of their own since 2026-12-27 (Eliminate): made in between, they never came while a film
  played whose key pictures take longer than one lasts. A drag still stops them.
- **M3, playing.** Pace, sound, pause, volume, and playing on after a seek. Done 2026-12-27: playing, with the
  space bar or a button; AC-3, AAC, MP2, MP3 and Opus sound in MP4; a wheel or two fingers over the picture go through the film, ten times slower with Shift; volume by keys, a slider or the wheel over it, up to 150% with a limiter
  that looks ahead, so that nothing is cut off (Engineer), and muting; saying why there is no
  sound. A film plays as it is opened (`--paused`: not).
- **M4, the files people have.** Each format as paranoid-codecs brings it, in the order agreed
  there: VP9 and VP8 (done 2026-12-27); Theora, in Ogg and Matroska, done 2026-12-29 and always built in, as those who had patents on it gave them free; MPEG-1 and MPEG-2 with MP2 and AC-3 sound (in packets, `.mpg` and `.ts`, done 2026-12-27:
  they have no index. Of a film of up to 32 MB one is made by reading it all; of a longer one, only of what is around the place
  that is wanted, found by the times in its packets, and it grows as the film goes on. A recording of 25 minutes and 3.9 GB, in 1920x1080 at 20 Mbit/s,
  in the release build and from memory, on a desktop of 8 threads (Intel(R) Core(TM) i7-6700T CPU @ 2.80GHz) with a load of 5 to 9: it is open after 33 ms (median of 5; the longest 42), where an
  index of all of it took some 6 s, more than the player waits; the first picture is there after 53 ms (p95 58), an exact one anywhere after 36 ms (n 40, p95 66),
  the next one after 16 ms (n 480, p95 35), a still for the strip after 118 ms (n 40, p95 179), and sound elsewhere after 19 ms (n 40, p95 22). From a disk it was not measured. Pictures of two fields (interlaced) are shown as two, each for half as long, since 2026-12-28: 50 or 60 a second.
  A row of the other field that sticks out from both beside it, and is like the next ones of its own time, is moved towards those beside it
  (`crates/paint`, done 2026-12-27; 1080p at its own size takes 13.7 ms on one thread, where other pictures take 10.8: medians of 60, load 3 to 6, the same
  desktop). The second one costs only its painting. Where the film is behind there is one of each, a step goes from half to half, and the film strip has the earlier one); H.264 with AAC (done 2026-12-27); HEVC
  (done 2026-12-27); Matroska and WebM with what is there already (done 2026-12-27: begun as long films in packets are, by the film's cues or by trying places;
  25 minutes and 3.8 GB, under the same conditions as the recording above and with a load of 6 to 9, are open after 5 ms with cues and 4 without (medians of 5),
  and an exact picture anywhere is there after 38 and 24 ms (n 40, p95 58 and 53), sound elsewhere after 2 and 4 ms (p95 3 and 6). What an encoder put after the end of the sound is still heard, some hundredths of a second); VP9 and
  VP8; MPEG-4 part 2 and AVI. MP3 and Opus (in MP4 done 2026-12-27) come after AAC; Vorbis, FLAC, ALAC and plain samples of every kind done 2026-12-27, and so are DTS with DTS-HD, and TrueHD with MLP; DTS Express, sound of few bytes, since 2026-12-29. WavPack, TTA and Monkey's Audio since 2026-12-29: a frame of the last can be 27 seconds long, so that it is decoded in pieces of 4096 samples, each when it is wanted. To go into the middle of one, all before it in the frame is decoded: some 15 ms of stereo at the levels that people use, but up to a second at the highest, "insane". Speex, voices of old calls and of Flash, since the same day. xHE-AAC and Sony's ATRAC, ATRAC3 and ATRAC3plus (`.aea`, `.oma`, WAV) since 2026-12-31, and since then QDesign Music and compressed indexes, both of old QuickTime films, VP6 (of Flash and AVI; what is transparent in it is not) and Shorten. **A Shorten has no index,** and nothing in it says where a block begins: so a jump is to decode from a place before it. 128 of those at the most are kept, which are 40 s apart in 80 minutes, and what the wave's reader learns serves the pictures too. The first jump may go over an hour of sound, at some thousand times the speed that it plays (9 s of a concert in 9.0 ms, i7-6700T, load 3 to 4, median of 5). No question is worked on for more than six minutes of sound (Engineer: a helper always answers in time); until the place is reached the sound is silent, and a picture waits for it. A film that does not say how large it is, as some of Flash, is opened by its first picture. **Motion JPEG** (2026-12-31), as digital cameras wrote it in AVI and MOV, with one JPEG for a picture or two of half the lines, which are seen as two times. Each stands alone, so while a film plays the next three are made beside the wanted one, by a thread each: a film of 3840x2160 at 30 a second, 104 Mbit/s, was late by 0.57 s in the median of its 2 s, and by 1.19 s without that (i7-6700T with 3 of its processors, load 2, one run each of 60 pictures); one of 1920x1080 at 117 Mbit/s keeps up either way. **The codecs of the first films on home computers** (2026-12-31): Cinepak, Microsoft Video 1 and RLE, and QuickTime's Animation, Video and Graphics. Their files say of most pictures that decoding can begin there, which is mostly not so: each is read to find out, and that is remembered. The palette of a film may change along it, so whoever begins in the middle looks for it from there back, only as far as until each colour was said. 48 real films, up to 100 pictures of each: the same as FFmpeg's, but where it is known to be wrong or the film is damaged or cut off, and the same from the end back as forth. In a film of 27,000 pictures of 640x480 that can be entered only at its beginning, the last one takes 6.2 s, and 6.5 s where the file calls all of them beginnings (i7-6700T with 3 of its processors, one run each). **Video that loses nothing** (2026-12-31, `crates/helper/src/lossless.rs`): HuffYUV, each picture alone and some made beside the wanted one, and FFV1. Samples of up to 16 bits are painted with 12, and a colour for four pixels in a row or column becomes one for two; how opaque they are is not shown. The file says whether all of the range is used; where it does not, it is so for grey and for red, green and blue. No file says that HuffYUV has two fields, so it is shown as whole pictures. Of 135 films of 20 pictures by FFmpeg (4 of them of screens, see below), in 320x240 and 61x47, those with all colours differ from FFmpeg's by 1 of 255 at the most, and are the same from the end back. In 1920x1080 at 30 a second, with noise, HuffYUV of 606 Mbit/s keeps up (late by 12 ms in the median, p95 117, n 120); FFV1 does not: 60 pictures at 378 Mbit/s took some 3.3 s, FFmpeg 1.4 s, and at 594 Mbit/s 6.4 and 5.1 s (i7-6700T with 3 of its processors, load 4 to 6, one run each; ours painted them too). **Flash's Screen Video**, both versions: its samples say how large it is, and Flash's file which pictures others are made of. 818,000 damaged films of all these: no panic (2,353,000 pictures). A film that is too heavy could choose the last picture that the index knew so far, which was then taken for the last of all and stood until the film's end: now its end is looked for first (Engineer, 2026-12-31: a planted bug; that no such time can be told would need another type for times that are not known, in all that asks for them). A film whose reader asks for the same bytes 16 times in a row is damaged (Engineer, in paranoid-codecs, for every kind of file); before, only the watchdog ended that, after 20 seconds. Of xHE-AAC decoding can only begin with some packets, one in 50 in its makers' files, and with a free encoder only with the first: the packet says it, and we go back to one, 4096 packets at the most, which are three minutes and take some 1.1 s on a desktop of 2015 (i7-6700T, load 2 to 5: 64 packets in 12 to 17 ms, median of 5). Further on in such a file a jump is silent (Protect: only waiting for longer would help). Flash's own files (`.flv`) too: Sorenson's H.263, and H.264 and AAC if built for them, with MP3, its ADPCM, Nellymoser and Speex. VP6 and Screen Video, which it also had, are not decoded; the information says which it is. Musepack, versions 7 and 8, is decoded in pieces as Monkey's Audio is: a packet can have 7 minutes, and to go into the middle of one all before it is decoded, 0.7 s at the most on a desktop of 2015 (i7-6700T, seven jumps into noise at 128 kbit/s), and some ms in files as they are made mostly. DSD, sound of one bit as on SACDs (`.dsf`, `.dff`, packed or not, and in WavPack), since the same day: it has 352,800 samples a second and more, once eight bits are one. A player is given 192,000 at the most, so that all faster sound is made slower by halves (`halves.rs`), WAV and FLAC of studios too, which were refused before. Tones up to 74 kHz stay as they were, at their place, and what has no room is made 74 dB softer at least, so that the picture of the sound shows no tones that are not there. RealMedia (`.rm`, `.ra`) since the same day: Cook, 28.8, 14.4 and Sipro (all but 14.4 also woven in Matroska, since 2026-12-30), and AAC (if built for it) and AC-3 in it. Of its pictures RealVideo 1 and 2, and 3 and 4 (`.rmvb` mostly) by the option `realvideo`. A picture there is seen when its own head says, as what the packets say of those between two others is wrong. ATRAC 3 and the lossless kind of its sound are not there. A film cut out of a longer one is counted from its first packet. MPEG-4 part 2 and AVI, with ADPCM and GSM sound, done 2026-12-28: AVI tells no times, and which picture is seen when is asked of the codec
  (`crates/helper/src/order.rs`). H.264 and HEVC in AVI go the same way since the same day: up to 16 pictures may be stored before one that is seen earlier. ProRes and DV, which cameras record, are there too (2026-12-28, `crates/helper/src/alone.rs`): each picture stands alone. So it is with DNxHD and DNxHR, which Avid's programs and other editors work with (2027-01-01), from MOV, Matroska and AVI. Of 4:4:4 by FFmpeg, strong colours are a 45th stronger than they were, as it stores them on another scale than the standard has for that. Films that it stores as red, green and blue say in their heads that they are none; MOV tells them by the range of their numbers (Engineer: a test and a planted bug). CineForm is there the same way since that day, but for what a camera's sensor saw, which is no picture yet; older films of it have the pictures of two samples in the first. So is APV, which phones record for editing, since the same day; what it has beside its picture, as another view or how opaque it is, is not shown. Sorenson Video 1 and 3 are there too, of which old films of QuickTime are; where the samples of their colours lie is a guess, as no description tells. Some of those films begin with a still of another codec, which is passed over. Others have stills of a title in tracks of their own: the film is shown, and the stills are not. Indeo 3, 4 and 5 are there too, of films of Windows from 1992 on, with the same guess; that their films keep black at 16 and white at 235 was measured on 22 of them. Indeo 4 with pictures made of two others is refused. Their sound, Intel Music Coder and Indeo Audio, is heard since 2027-01-02. Most of its packets only tell how the levels differ from those before, so a jump begins at one that has its own: at most 52 packets back in 26 of 27 real files, and 346 in the other, of 512 that are looked through. And so is MXF, which cameras and studios put their films in, but for uncompressed pictures, JPEG 2000, and films that lie in several files. DV has its sound within its pictures, and says in them whether it is wide. Where a tape says that its high tones were made louder (50/15 µs), that is undone (2026-12-28, `crates/helper/src/emphasis.rs`), within 0.12 dB. DV at 100 Mbit/s (DVCPRO HD) is not there. VC-1, which is Windows Media Video 9 and what early Blu-rays have, is there as a build option (2026-12-28), in AVI, Matroska and Windows' own files (`.wmv`), whose times are those of decoding, so the codec is asked for the order there too. Their sound, WMA of versions 1 and 2, is a build option too: a packet's time there wanders by up to 28 ms from its samples and is wrong for the first, so sound follows its samples, and the first packet ends where the second begins (Engineer). WMA Professional, Lossless and Voice are there by the same option: of these the decoder says how much of a packet's sound was begun before it, and which packets it can begin with. What of version 10 nobody has published is left out, and the controls say so (Protect: nothing higher can be done without knowing how it is stored). Voice stores music in such a way too. AMR, narrow and wide, which older phones record with their films and as memos, is there by the option `amr` (2026-12-28). **What Microsoft had before VC-1** is there by the same option (2026-12-31): MS-MPEG4, whose third version is DivX 3 too, and Windows Media Video 7 and 8. Of none the format is published in full; paranoid-codecs measured it. Version 8 has a second kind of pictures made of nothing else, which are not known there. In the place of such a one, and of any whose header makes no sense in whatever codec, the last picture before it stays, where it ended the film before (Engineer: a test and two planted bugs). VC-1 and MPEG-4 are also read from packets (`.ts`, `.m2ts`) since 2026-12-31, where their headers are among the pictures, and VC-1 from MP4. A film in packets may have its headers only once, at its beginning: they are kept, and so it can be entered anywhere (MPEG-1, 2 and 4, and VC-1; 2026-12-31). MPEG-4 part 2 is no build option: the last patent known of
  ended in July 2026 (Via LA's list; nobody promises that there are no others). So M3 is built with
  uncompressed sound, or with the first of these to exist.
- **M5, daily use.** Fullscreen (done), choosing tracks of sound (done 2026-12-27: a key, or a button where there are several, goes to the
  next one that can be played. The helper for sound is told its number and begins anew, and the film waits as after a jump), subtitles
  (those that are text, done 2026-12-27: it begins with none, or with only those that are forced, such as signs, where the film may have any (owner, 2026-12-31): a file with `forced` in its name, a track that the film marks so, or the pictures of a disc that are marked one by one; a list in the controls has all of them by name, those in files beside the film first, and the key `v` goes through them.
  The helper names the languages of all at once, so that nothing has to be opened for the list.
  A helper of its own reads them, some ten seconds ahead, and what breaks over them breaks neither picture nor sound (Eliminate). The player sees that what it says
  is UTF-8, of a limited length, and of a time after the one asked for (Engineer), and shows a text from the first picture in its time to the last. After a jump in a long film a text that
  began more than ten seconds before is missed if another began after it. Those that are pictures, as Blu-rays and DVDs have them, since 2026-12-29, and since 2026-12-31 as `.idx` with `.sub` beside the film, with an entry for each language:
  those of broadcasts (DVB) since the same day, in packets and in Matroska: up to 16 parts at once, each with its own colours, of which those of one language are there, as the file has it first. The same helper decodes them all and hands over dots of 256 colours at the most for each part, of one change at a time and until when it holds, and the player refuses what does not
  fit its frame, its colours or a disc's limits (Engineer). The window's toolkit blends them onto the film. A frame of 16 by 9 lies in the middle of a film of
  another shape, as copies have the black cut off; a DVD's is as large as the film), installing (from a checkout done 2026-12-27, `tools/install`: the player and its helper are put in place as a pair, and
  the pair before stays for players that still run), releases (2026-12-31: `tools/publish` makes one of the gate's build, named by its commit, and `install.sh` fetches the latest). A release has all formats, those that may be
  under patents too (owner, 2026-12-31). `tools/publish` refuses programs that are not, byte for byte, those that the gate tried (Engineer), and installs them first on an Ubuntu that has nothing else
  (Engineer). A download that did not come whole changes nothing. **What the sums do not help against** is somebody who has the account that releases are made with (Administer: they are from the same place,
  and signatures would need a key that every user gets from elsewhere). The licences of all that is linked go with it, and the gate sees that they are current.
  What is known of a film (done 2026-12-27: `i`; any of it, or all, can be copied, by keys, buttons or the menu of a row): its format, profile, level, sizes, colours, light, rates and times, and its own notes, with the place where it was made. A third
  helper reads that when it is asked for, and ends with the answer (Eliminate: opening a film takes no longer for it, and whatever it breaks over, the film goes on).
  It is text, of 256 KiB at the most, and it may be anybody's: the player checks that it is UTF-8 and shows signs that are invisible, turn the direction of writing or
  command a terminal as their numbers (Engineer). What is left of the risk is that the toolkit lays out words that a stranger chose, as it does with the names of files. The place is
  shown and copied, and sent nowhere.
- **Stretch goals:** playlists and network streams. **Several files on the command line are played one after the other (2026-12-29),**
  with keys and buttons for the next and the one before; the menu entry takes several too. There is no format of a list to read, and so none that could be hostile
  (Eliminate). The window stays, with its size, the volume and the scales; all else begins anew, as what the player knows of a film is made anew and only what
  stays is named (`Player::open`, Eliminate). The next film has the same buffers, so its keeper first waits for the thread of the one before, which
  kills its helper: no two ever write to them (Eliminate). A file that cannot be played says why for three seconds and is passed over, if the list plays
  (Protect: it is somebody's file, and one of many should not end the music). Files that hold lists (`.m3u`, `.m3u8`) are read since 2026-12-31, before there is a window, by a helper
  that does only this and is locked in as the others (Eliminate: the player gets no more than names, 1 MiB at the most). Their files take the place of the list, and may lie
  anywhere (owner, 2026-12-31): each is only ever opened by a helper that has nothing but that file, no network, and nobody to tell but the player, so a hostile list can
  have a film shown and no more. A list in a list is not followed, so none is without end (Eliminate), and one that cannot be read within a second is opened as a film
  is, so that a window says why it is not played. Addresses in the network are not played. A stream brings its own hostile input, so it
  will need a process of its own that talks to the network and to nothing else. And files of sound
  alone, as paranoid-codecs brings them, with pictures of the sound if they are wanted: its waveform and
  its spectrum, drawn as measurements that can be read, with scales, as an editor of sound has them, and
  not as decoration. **The second is begun (2026-12-28):** such a file is a film whose pictures the first helper draws, so that it plays, is dragged and is
  stepped through by the same player, with the same limits, and no process or right was added for it (Eliminate). Above is the wave of the whole, the
  left and the right side apart, from the least to the most and in it the loudness (the root of the mean square); below, the tones of the ten seconds
  around the time, and beside these the tones at the time. Each octave is as high, 0 dB is a wave as high as there can be, and what has a colour is above
  -120 dB. `crates/graph` has the numbers, proven against their definitions, and says where everything is.
  - What is not known is left empty and never guessed: the wave of a long file while it is gone through, and what a drag has no time for. A picture with
    gaps passes for the one before, so the player asks again once the pointer rests (Engineer).
  - The helper says that there is more to see; the keeper passes that on once for each picture, and only of files that are drawn (Engineer).
  - The numbers at the scales are the player's, as the helper has no fonts: `crates/app/src/scales.rs` asks `crates/graph` where each belongs, so what is drawn
    and what is written follow one rule (Eliminate). What would lie over another is left out by the toolkit, the ends last.
  - The scales can be chosen: each Hz as high as any other, for harmonics and for where a codec cut them off, and 2, 5, 10 or 30 seconds at once. A wish
    says which, as it says the size, so a picture by other scales is another picture and never taken for this one (Eliminate).
- **M6, hardware.** Section 7, beginning with a trial: does the driver work under a filter at all,
  and which calls does it need? It can begin as soon as H.264 exists, before M5 is done. **The trial is done
  (2026-12-27, `docs/trials.md`), and the answer is yes:** all 225 pictures of H.264 are ours to the bit, the driver needs 10 kinds of `ioctl` once it has started,
  and 1080p takes 2.6 ms a picture. Pictures are copied back, 2 ms at 1080p, so that no memory of the graphics processor is shared. **The program is there
  (`capstan-chip`, 2026-12-27) for H.264 on Intel's driver, with `--decode gpu`.** The player starts it once the film is known, as a helper starts nothing. The first
  helper reads the film, sends numbers and coded blocks, and gets pictures back over memory that both see. The first picture is always our decoder's,
  so the start waits for no driver. The first of the driver's is compared with ours to the bit, and at any difference, error or end of the program the film goes on without it
  (Engineer); a helper that breaks while it has it is replaced by one without. Tests with a stand-in for the program show that no picture is lost or wrong by
  it. That it does nothing is said beside the controls. How much it gains is in `docs/trials.md`. `auto` is there since 2026-12-28. HEVC goes the same way since 2026-12-28,
  with 8 and 10 bits, and only what a wanted picture is made of is decoded for it, so that a drag does not wait for the rest. All pictures that the driver may need
  later are told to it with each one: it forgets what it knows of any other, and then makes a wrong picture, which only comparing found. Sides over 4096, two depths in
  one picture and films whose size changes stay with our decoder. While a film plays, the next picture is decoded as this one is painted (2026-12-28), which at 2160p gives up to half as many pictures again. H.264 has the same choice of pictures since the same day, and what was made of a picture that is made again is made again too, as a driver knows vectors by places in memory (Eliminate). Films whose frames have their two fields in two samples stay with our decoder.

M0 to M2 need only AV1 and MP4 from paranoid-codecs. M0 needs no container at all.

## 10. What can go wrong

| Hazard | Control | Rung |
|---|---|---|
| Memory corruption by a file | no `unsafe` in decoders or in ours | Eliminate |
| A file makes us open, fetch or run something | nothing named is opened; the filter kills the attempt | Eliminate, Engineer |
| Decoder panics, aborts, runs out of memory or never ends | lints, metered work, fuzzing, panics contained; then the helper is replaced | Engineer, Protect |
| Hostile sizes, counts or times | limits checked before allocating; checked arithmetic; integer times | Engineer |
| File cut short, still growing, or on a disk that went away | reads instead of mappings; no file access in the player | Eliminate |
| Interface waits for anything | the player has no such call; a test with a helper that never answers | Eliminate, Engineer |
| Old picture after a newer one | one target, numbered answers | Eliminate, Engineer |
| Memory error in the GPU driver | it parses nothing, and is confined without the file | Substitute, Protect |
| Hardware decodes wrongly | compared with our decoder to the bit; then software | Engineer |
| GPU hangs | checked parameters; hardware only where needed; software afterwards | Engineer, Protect |
| Titles that disguise themselves or flood the window | length limit, invisible and direction signs shown as signs | Engineer |
| Sound server or X server lost | silence and retry; without X, a clean exit | Protect |

Protect is chosen for the driver, the GPU and the last row, and for replacing the helper because
neither can be prevented from here: servers and drivers are other people's programs, and no
analysis shows that a decoder always ends.

## 11. The owner's decisions

2026-12-26:

1. paranoid-ui builds the video surface.
2. Hardware decoding is wanted, and the work is in making it safe (section 7).
3. A blank window, where the first frame is late, is acceptable for a reasonable start (section 5).
4. Subtitles are wanted, and not critical.

5. Three ways to decode, chosen on the command line: automatic, GPU always, CPU always.
6. Playlists and network streams are stretch goals, and so are files of sound alone, with accurate
   waveforms and spectra (2026-12-27). Of up to 2^18 samples (5 s) the wave is drawn sample by sample, as
   a line that nothing interrupts; of longer ones the least, the most and the loudness of up to 256
   together, 5 ms, so that an hour takes 32 MB for each channel (2026-12-28).
