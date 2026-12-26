# Capstan

A video player for Linux (X11), in Rust. The design, its reasons and the milestones are in
[`docs/plan.md`](docs/plan.md): update it in the same commit as what changes it.

Read `claude-notes/INDEX.md` at the start of every session. Durable context goes in
`claude-notes/` (gitignored), one topic per file, indexed there. What is useful to others goes in
`docs/`, which is public: no names of machines or people, and no private paths.

## Goals, in order

1. Bulletproof safety: nothing crashes us, and malicious files are harmless.
2. Seeking: dragging the shuttle is free of jitter.
3. Startup: least time from exec to the first accurate frame, at an offset too.
4. The interface never stops answering.

## Rules

- `unsafe` is forbidden in every crate of ours. Find the design without it.
- The player process never reads, parses or waits for a media file. Only the helper does. The GPU
  driver gets a process of its own, and never the file (plan, section 7).
- Containers and codecs belong in
  [paranoid-codecs](https://github.com/odclcslkrpb5k/paranoid-codecs), widgets and X11 in
  [paranoid-ui](https://github.com/odclcslkrpb5k/paranoid-ui). What is missing is asked of their
  sessions and built there, never worked around here.
- Every fix, control and action item names its rung on the Hierarchy of Defect Controls
  (Eliminate, Substitute, Engineer, Administer, Protect). For Administer and Protect, say why
  nothing higher was chosen.
- A speed claim comes with its measurement: the machine, its load, the count, median and p95.

## House standard

[Paranoid TypeScript](https://github.com/odclcslkrpb5k/paranoid-typescript), core plus its
[Rust appendix](https://github.com/odclcslkrpb5k/paranoid-typescript/blob/37dffb2185dd66b67f17e0aec38fd5aa92b14ed9/appendices/rust.md),
last read at `37dffb2185dd66b67f17e0aec38fd5aa92b14ed9`. It is maintained elsewhere: send it
proposals, never edit it.

Deviations (RP-6):

- **RP-3:** the notes are a gitignored folder, `claude-notes/`, not one file (owner, 2026-12-26).
- **RP-7:** a Cargo workspace under `crates/`, not `src/`, as in the other Rust projects.
- **TC-5, not met yet:** there is no gate, as there is no code. It is the first item of M0.
