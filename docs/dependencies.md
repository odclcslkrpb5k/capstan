# Dependencies

Every dependency from outside is a review finding until it is justified here (TC-7). Each one that
`Cargo.toml` names has a row, or the gate fails (`tools/structure`). *Unsafe* counts the places in its source that begin
an `unsafe` block, function or implementation, tests included and used by us or not. (Counted 2026-12-27.)

Projects of the same family, paranoid-codecs and paranoid-ui, have no `unsafe` of their own and are not
listed. What paranoid-ui brings with it is justified there.

| Crate | Version | Unsafe | Used by | Why | What else there was |
|---|---|---|---|---|---|
| `rustix` | 1.1.6 | 1610 | the player, the helper | System calls as safe functions, without which we would write the `unsafe` ourselves. It is what the Rust world uses for that, and paranoid-ui has it already. | `nix`: the same through the C library |
| `libc` | 0.2.192 | 796 | `capstan-confine` | Numbers of system calls and their flags, for the filter. Nothing of it is called. | writing the numbers down again |
| `seccompiler` | 0.5.0 | 4 | `capstan-confine` | Builds the filter of system calls and turns it on. It is small, and written for a virtual machine monitor that relies on it. | `libseccomp`: a C library |
| `pulseaudio` | 0.3.2 | 2 | `capstan-sound` | Speaks to the sound server over its socket, in Rust. It never sees a film's bytes, only samples of sound that are checked by then. What it lacks is made up for in `crates/sound`: a limit to how long an answer may take, and a cookie of the length that the server wants. With it come 18 more crates, below. | `libpulse-binding`, `cpal`: C libraries. Our own client: some 400 lines, without the 18; to be thought of again if this one gives trouble |
| `cros-libva` | 0.0.13 | 57 | `capstan-chip`, if asked for (feature `va`) | Speaks to the driver of the graphics processor. Only one program has it, which never sees a film, only numbers that were read and checked by then, and which locks itself in before the first picture (plan, section 7). ChromeOS plays its films by it. | Vulkan's decoding, which this driver lacks for older chips; writing the `unsafe` ourselves |
| `x11rb` | 0.14.0 | 66 | tests of the player | Looks at windows and presses keys. The version that paranoid-ui has. | |
| `proptest` | 1.12.0 | 5 | tests | Properties of every parser (TS-16). | |

With `cros-libva` come `bindgen` and what that needs (14 more), which only run while it is built: they read the headers of libva and write down its
functions. The driver itself, and libva, are C++ and C of the system's: that is the reason for the lock.

With `pulseaudio` come `mio` (158, waits for the socket), `futures` and its parts (237 in all), `memchr` (333),
`byteorder` (36), `pin-project-lite` (12), `slab` (9), `log` (6), `num-traits` (1), and some that only run while it is built. They
are in the player's process, which has the user's rights: that is the price. What reaches them is what
the user's own sound server says.

## In the image that builds and checks

`Dockerfile` pins each: the base by its digest, Debian's packages by the day of the snapshot, what is
downloaded by its SHA-256. `xvfb` and `pulseaudio` are the servers that tests of windows and of sound run against. `libva-dev`, `libclang-dev` and `clang` are
what the binding to the driver is built with.
