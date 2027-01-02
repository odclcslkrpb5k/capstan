# Capstan

A video player for Linux (X11), in Rust.

On a tape machine, the capstan is the spindle that draws the tape past the head at exactly the
right speed, and the tape is where you left it when it stops.

In priority order, it aims for:

1. **Bulletproof safety.** Nothing crashes it, and a malicious file is just a file that does not
   play.
2. **Seeking without jitter.** The picture follows the shuttle while it is dragged, and is exact
   when it stops.
3. **Starting fast.** The least time from launch to the first accurate frame on screen, at the
   beginning or at any offset.
4. **An interface that always answers,** whatever the file, the disk or the decoder is doing.

**Status: begun.** It plays films in MP4, Matroska (`.mkv`, `.webm`), AVI, Windows Media (`.wmv`), Flash (`.flv`), RealMedia (`.rm`, `.rmvb`), Ogg (`.ogv`), MXF, DV and MPEG's own files (`.mpg`, `.vob`, `.ts`): AV1, VP9, VP8, Theora, RealVideo 1 and 2, MPEG-1,
MPEG-2, MPEG-4 (DivX, Xvid), the films of Flash (Sorenson H.263 and VP6), Motion JPEG (of digital cameras), Sorenson Video 1 and 3 (of old QuickTime films), Indeo 3, 4 and 5 (of old films of Windows), the codecs of the first films on home computers (Cinepak, Microsoft Video 1 and RLE, QuickTime's Animation, Video and Graphics), Flash's Screen Video, HuffYUV and FFV1 (of captures and archives, nothing lost), ProRes, DNxHD, DNxHR, CineForm, APV and DV, and H.264, HEVC, RealVideo 3 and 4, VC-1 (Windows Media Video 9) and what came before it (Windows Media Video 7 and 8, MS-MPEG4, DivX 3) if built for it, with sound in AC-3, E-AC-3 (Dolby
Digital), MP2, MP3, Opus, Vorbis, FLAC, ALAC, WavPack, TTA, Monkey's Audio, Shorten, Musepack, DSD (of SACDs), ADPCM, GSM, Speex, Nellymoser, ATRAC, ATRAC3 and ATRAC3plus (of MiniDiscs and Walkmans), QDesign Music (of old QuickTime films), Intel Music Coder and Indeo Audio (of old films of Windows), Cook, 28.8, 14.4 and Sipro (of RealAudio) or not compressed at all, and AAC (with HE-AAC and xHE-AAC), DTS (with DTS-HD and DTS Express), Dolby TrueHD and Windows Media Audio (versions 1 and 2, Professional, Lossless and Voice) and AMR (of phones and voice memos) if built for it, and subtitles that are text (SRT, WebVTT, ASS and SSA) or pictures (those of Blu-rays, DVDs and broadcasts): `capstan [--at TIME] [--paused] FILE...`. A file of sound alone (WAV, AIFF, CAF, AU, FLAC, WavPack, TTA, Monkey's Audio of 2001 and later, Shorten, Musepack, DSF, DSDIFF, AEA, OMA, Speex, RealAudio, MP3, AC-3, and AAC, DTS and AMR if built for it) is shown as its
waveform and spectrogram, drawn as measurements, with the numbers of their scales: dB, seconds and Hz. A film plays as
it is opened, unless `--paused` is given. Several files are played one after the other, and so are those of a list (`.m3u`, `.m3u8`), music without a gap; `n` and `p`, or Page Down and Page Up, go to the next and the one before. The space bar plays and stops. Drag the shuttle, or use the keys: left and right for five seconds, `,` and
`.` for one picture, a wheel or two fingers over the picture (an inch is some 15 seconds, or a tenth of that with Shift; down or to the right is on), Home and End, up and down for louder and softer (or the slider; above 100% soft films get louder, and what is loud is not cut off), `m` to mute, `a` for another sound track, `v` for subtitles (at first only those that are forced, such as signs, if there may be any; the next ones, or none after the last: first those in files beside the film that are called like it, as `film.srt`, `film.en.vtt`, or `film.idx` with `film.sub`, which has the languages of a DVD, then those that the film has; the list in the controls has all of them by name), `f` for the whole screen, `r` and `R` to turn the film clockwise and back, `l` to draw a file of sound with each Hz as high as any other instead of each octave, `+` and `-` to see fewer or more seconds of it (2, 5, 10 or 30), `i` for all that is known of the film (its format, colours and bit rates, and what it says about itself, such as when, where and with what it was made: what is selected there can be copied, or all of it), and `q` to quit. To go to a time, type it, as in
`1:23:45.678`, and press Enter. [The plan](docs/plan.md) has the design, the milestones, and what is
still open.

It follows the [Paranoid standard](https://github.com/odclcslkrpb5k/paranoid-typescript) and is
built on [paranoid-codecs](https://github.com/odclcslkrpb5k/paranoid-codecs) and
[paranoid-ui](https://github.com/odclcslkrpb5k/paranoid-ui).

## Installing

On Ubuntu 26.04 or newer, or a system as new, on x86_64:

```sh
curl -fsSL https://raw.githubusercontent.com/odclcslkrpb5k/capstan/main/install.sh | bash
```

It puts the latest release into `~/.local`, without root, and brings an older one up to date. `... | bash -s -- --uninstall` takes it away again. A release plays all formats, those
under *Building* that are options too. For decoding by the graphics processor it needs `libva2` and `libva-drm2`, and the driver for it, as `intel-media-va-driver`; without them it goes without.

## Building

`cargo build --release` makes `capstan` and `capstan-helper`, which belong side by side. With `--features capstan-chip/va,capstan-helper/chip` it also makes `capstan-chip`, by which the graphics processor decodes H.264 and HEVC
where that is too slow without it. `--decode gpu` has it do so from the start, and `--decode cpu` never. That needs libva and libclang to build, and has been tried with Intel's driver only.

H.264, HEVC and AAC are build options, off by default, as they are covered by patents in many countries. So are DTS, TrueHD, RealVideo 3 and 4, VC-1 and Windows Media Audio, which may be. Whether you
need a licence depends on where you are and what you do with it:

```sh
cargo build --release --features capstan-helper/h264,capstan-helper/hevc,capstan-helper/aac,capstan-helper/dts,capstan-helper/truehd,capstan-helper/realvideo,capstan-helper/vc1,capstan-helper/wma,capstan-helper/amr
```

`tools/newer` with the same `--features capstan-helper/...` (without the `cargo build --release`) builds the helper once more, for processors from about 2015 on, where it is faster.

Then `tools/install` puts it all into `~/.local`, with an entry in the desktop's menu; `--prefix DIR` puts it elsewhere, and `--uninstall` removes it.
It takes the programs from `.cache/target/release`, where the gate below leaves them (built with all options), or from the folder that
`CAPSTAN_PREBUILT` names, as `CAPSTAN_PREBUILT=target/release`.

## Development

Only Docker is needed.

```sh
docker compose run --build --rm check          # the gate: every check
docker compose run --build --rm prove-checks   # plants a bug for each check
docker compose run --build --rm supply-chain   # known flaws in what we depend on
```

## License

MIT.
