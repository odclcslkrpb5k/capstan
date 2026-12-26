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

**Status: planning.** There is nothing to run yet. [The plan](docs/plan.md) has the design, the
milestones, and what is still open.

It follows the [Paranoid standard](https://github.com/odclcslkrpb5k/paranoid-typescript) and is
built on [paranoid-codecs](https://github.com/odclcslkrpb5k/paranoid-codecs) and
[paranoid-ui](https://github.com/odclcslkrpb5k/paranoid-ui).

## License

MIT.
