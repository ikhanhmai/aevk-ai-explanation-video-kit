# AEVK: AI Explanation Video Kit

[![CI](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/actions/workflows/ci.yml/badge.svg)](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/actions/workflows/ci.yml)
[![aevk on crates.io](https://img.shields.io/crates/v/aevk.svg?label=aevk)](https://crates.io/crates/aevk)
[![flatshade on crates.io](https://img.shields.io/crates/v/flatshade.svg?label=flatshade)](https://crates.io/crates/flatshade)
[![wordstamp on crates.io](https://img.shields.io/crates/v/wordstamp.svg?label=wordstamp)](https://crates.io/crates/wordstamp)
[![vidlint on crates.io](https://img.shields.io/crates/v/vidlint.svg?label=vidlint)](https://crates.io/crates/vidlint)

Tools for making narrated "how it works" explainer videos that are rendered by code.

**Status: pre-release (0.0.1). Formats and flags will change.** What is here today is the
foundation: a renderer, a caption tool, a video lint, and a command that runs them together on a
bundled six-second example. The parts that turn a question or a PDF into a script, a voice and a
scene are not here yet. The four crates are on crates.io at 0.0.1; there are no prebuilt binaries yet.

<p align="center">
  <img src="docs/demo.gif" width="270" alt="A cutaway of a hydraulic press: a small piston is pushed down a long stroke and a wide piston rises a short way, with one- and two-word captions">
</p>

That is the film `aevk demo` renders, shown here as a GIF at a third of its size and half its
frame rate. The film itself is 1080x1920 at 30 frames a second, with a silent audio track.

## Where this is going

The aim is one command line that a coding agent can drive: you give it a question, a PDF or a
link; the agent writes the script and the scene as plain data files; the kit checks them, voices
the script, renders the frames on the CPU and assembles the video. No GPU, no browser, and every
check has an exit code.

Only the rendering, caption, lint and assembly steps exist today.

## What works today

The repository is a Cargo workspace of four crates. Each has its own README with every command,
real output, exit codes and a list of what it does not do yet.

| Crate | What it does today |
|---|---|
| [`flatshade`](crates/flatshade) | Renders a JSON scene (prisms, cylinders, arrows, labels, captions, a timeline of tweens and camera moves) to PNG files or raw RGBA frames on the CPU. Loads scenes strictly and reports every problem at once. Prints frame hashes. Has an experimental layout check. |
| [`wordstamp`](crates/wordstamp) | Defines a word-timeline file (when each word of a script is spoken), validates it strictly, resolves anchors into it, cuts it into one- or two-word caption chunks, and exports SRT, WebVTT and ASS. It does not listen to audio yet. |
| [`vidlint`](crates/vidlint) | Checks a finished video file through the `ffprobe` and `ffmpeg` you have installed: container and stream facts, black, frozen and still picture, loudness, true peak, silence and clipping. Exit codes and JSON output for CI and agents. |
| [`aevk`](crates/aevk) | `aevk doctor` checks that the machine can render. `aevk demo` runs the whole chain on bundled data: word timeline to captions, strict scene load, layout check, parallel render piped to ffmpeg, lint of the finished file. |

## Try it

You need:

- Rust 1.87 or newer, with Cargo;
- `ffmpeg` and `ffprobe` on `PATH`, with the `libx264` and `aac` encoders.

```sh
cargo install --locked aevk
aevk doctor
aevk demo
```

`aevk doctor` prints a table of seven checks and says what to do about any that fail.
`aevk demo` writes `demo.mp4` into the current directory. Neither uses the network, a model or an
account; the fonts, the scene and the word timeline are inside the binary.

The other three commands install the same way (`cargo install --locked flatshade wordstamp
vidlint`), or build all four from a clone with `cargo build --release --locked`, which puts them in
`target/release/`. For example, from a clone:

```sh
target/release/flatshade validate crates/flatshade/scenes/hydraulic-press.json
target/release/flatshade still crates/flatshade/scenes/hydraulic-press.json --at 2.8 --out still.png
target/release/vidlint check demo.mp4 --profile shorts
```

The last command reports two errors, because the demo's audio track is silent and the `shorts`
profile expects sound; `aevk demo` switches those two rules off when it lints its own file.

## Not here yet

- Reading a PDF or a link, collecting claims and checking them against quoted sources.
- The instructions and file formats a coding agent needs to write a script and a scene.
- Narration: speech synthesis, and aligning words to audio.
- Scene features a real film needs: object hierarchy, named states, attaching one object to
  another, fluids and particles.
- A player for the browser.
- Prebuilt binaries. Today you install with Cargo.

## Where it has been run

Developed and used on Linux x86-64 with Rust 1.97 and ffmpeg 6.1.1. Rust 1.87 is the oldest
version the workspace is compiled with.

[CI](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/actions/workflows/ci.yml) runs
the tests on Linux (x86-64 and ARM), macOS and Windows, with the ffmpeg each of those systems
installs, and compares the frame hashes of the example scene across them; so far they have been
identical on all four. Nobody has used the tools on those systems by hand yet, so treat everything
outside Linux x86-64 with ffmpeg 6.1 as lightly tested at best, and look at the CI results before
relying on it.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Tests that need ffmpeg print a note and skip when it is missing. Set `VIDLINT_REQUIRE_FFMPEG=1`
and `AEVK_REQUIRE_FFMPEG=1` to make a missing ffmpeg a failure instead, as CI does.

Bug reports are welcome, with the command you ran and its output. The formats are still moving, so
for anything larger than a fix please open an issue before writing code.

## Licence

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)), or
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

`flatshade`, and so the `aevk` binary, embeds the Poppins typeface, which is under the SIL Open
Font License 1.1; see [crates/flatshade/fonts/OFL.txt](crates/flatshade/fonts/OFL.txt).
`flatshade --licences` and `aevk --licences` print that licence.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
this work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without
any additional terms or conditions.
