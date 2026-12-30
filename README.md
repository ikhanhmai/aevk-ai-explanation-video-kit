# AEVK: AI Explanation Video Kit

[![CI](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/actions/workflows/ci.yml/badge.svg)](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/actions/workflows/ci.yml)
[![aevk on crates.io](https://img.shields.io/crates/v/aevk.svg?label=aevk)](https://crates.io/crates/aevk)
[![flatshade on crates.io](https://img.shields.io/crates/v/flatshade.svg?label=flatshade)](https://crates.io/crates/flatshade)
[![wordstamp on crates.io](https://img.shields.io/crates/v/wordstamp.svg?label=wordstamp)](https://crates.io/crates/wordstamp)
[![vidlint on crates.io](https://img.shields.io/crates/v/vidlint.svg?label=vidlint)](https://crates.io/crates/vidlint)

Tools for making narrated "how it works" explainer videos that are rendered by code.

<p align="center">
  <a href="https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/releases/tag/demo-macroeconomics"><img src="docs/macroeconomics.gif" width="800" alt="Three moments of a pixel-art film. Money and goods move round a loop between houses and a shop. In Berlin in 1923, a kilo of rye bread costs 163 marks in January and 233 billion marks in November. A dial turns up, and loans cost more."></a>
</p>

Three moments of an 8-minute film that these tools drew. The whole film is in the [showcase](#showcase).

**New here? [Make your first film](docs/guide.md) goes from the install to a short film of your own.**

**Status: pre-release (0.1.0). Formats and flags will change.** What is here today is the
foundation: a renderer for the CPU, a second one for a Mac's GPU, a caption tool, a video lint, and a
command that runs them together on a bundled six-second example. The parts that turn a question or a
PDF into a script, a voice and a scene are not here yet. Four crates are on crates.io. There are no
prebuilt binaries yet.

## What is new in 0.1.0

`cargo install --locked aevk flatshade wordstamp vidlint` installs it, or updates an earlier version. The GPU renderer
runs from a clone. The [changelog](CHANGELOG.md) has every change.

- **A GPU renderer.** [`flatshade-gl`](packages/flatshade-gl) draws the same scene files in headless Chrome on a
  Mac. A look file adds light, glow, grain, a pixel grid with its own palette, and sprites.
- **Text over any picture.** `flatshade overlay` draws a scene's labels and captions over frames that another
  renderer made, and writes video frames for an encoder.
- **Faster films.** The GPU renderer hands over frames at the size it draws them, does not draw a frame again when
  nothing in it changed, and draws several parts of a chapter side by side (`render-parts`). In our film pipeline,
  rendering and checking the coho film below took about 36 minutes on 6 December. It takes 47 seconds now, and the
  file is the same, byte for byte.
- **Scene format 0.1.** Gradients, soft edges, objects that emit light, and groups that move as one. A 0.0 scene
  renders to the same bytes as before.
- **A guide and publishing scripts.** [Make your first film](docs/guide.md), with an example to change, and
  [two scripts](tools/publish) that upload to YouTube or post to Instagram with your own keys.

## Showcase

### What helps a child love learning? (in Vietnamese)

"Làm gì để con yêu thích việc học?" follows an article by a mother who is also a preschool teacher. It goes through
five things that the family did, and shows beside each one what studies found and where the findings stop.

- Watch it: [lam-gi-de-con-yeu-thich-viec-hoc.mp4](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/releases/tag/demo-yeu-viec-hoc)
  (1920x1080, 30 fps, 7 min 13 s). The release lists the 27 pages that the script rests on.
- The release also has the film at 1080x1920, 1080x1350 and 1080x1080, and a cut of 2 min 36 s for YouTube Shorts. In
  these, a window follows the action over the same art pixels, and the text is set again for each size.
- 13,004 frames in 36 shots. Our film pipeline renders and checks all five files in about two minutes on an M3 Ultra Mac.

<p align="center">
  <img src="docs/yeu-viec-hoc-frame-sizes.png" width="800" alt="One moment of the film in four frame sizes: 16:9, 9:16, 4:5 and 1:1. A mother, a father and their child stand under a star lantern in a yard at night. The narrower frames show less of the yard, and the label above the lantern and the caption have moved.">
</p>

### Could AI be the next 2008?

A film about financial crises. It takes the crash of 2008 apart, compares it with 1929, 1997 and 2000, and builds
today's AI boom from the same parts: a promise, debt, prices and chains.

- Watch it: [could-ai-be-the-next-2008.mp4](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/releases/tag/demo-next-2008)
  (1920x1080, 30 fps, 11 min 5 s). The release lists the 67 pages that the script rests on.
- 19,953 frames in 53 shots. Our film pipeline renders and checks all of it in about a minute on an M3 Ultra Mac.

<p align="center">
  <img src="docs/next-2008.png" width="800" alt="Four moments of the film. The towers of 1929, 1997, 2000 and 2008 stand side by side, and all but the tower of 2000 are chained to a house. After the fall, three towers leave a heap of borrowed money and a dark house; the one of 2000 does not. A fire engine sprays coins on a burning house. The tower of today stands beside the taller tower of 2008.">
</p>

### How an economy works

An introduction to macroeconomics in eight short chapters: GDP, growth, inflation, unemployment, booms and busts,
interest rates, and taxes and spending. The picture at the top of this page is from this film.

- Watch it: [how-an-economy-works.mp4](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/releases/tag/demo-macroeconomics)
  (1920x1080, 30 fps, 8 min 3 s).
- 14,493 frames in 39 shots. Our film pipeline renders and checks all of it in 34 seconds on an M3 Ultra Mac.

### The life of the coho salmon, in two styles

A narrated 8-minute film, drawn twice from the same script, voice and word timings: once in a flat vector style and
once in a pixel-art style.

- Watch the pixel version or the flat one:
  [coho-salmon-pixel.mp4 and coho-salmon-flat.mp4](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/releases/tag/demo-coho-pixel)
  (1920x1080, 30 fps, 8 min 16 s).

<p align="center">
  <img src="docs/coho-flat-vs-pixel.png" width="800" alt="Three moments of the coho film: flat vector style on the left, pixel style on the right, same labels and captions">
</p>

Left: flat vector (`flatshade`, CPU). Right: pixel art (`flatshade-gl`, GPU, a pixel look). Same labels, same
captions, same timing.

### How the films are made

- Every frame comes from code: a JSON scene with a timeline that is tied to the spoken words. No AI image or video
  model draws any frame.
- AI agents research the topic and write the script and the scenes. A speech model on the same machine reads the script.
- The pixel style renders on the local GPU (Apple Metal through headless Chrome, WebGL2), with no network access.
  `flatshade overlay` draws the labels and captions over it.
- Each frame is a pure function of its time. On one machine, two renders, or one render in several frame orders, give the
  same bytes ([how far that goes](#how-far-the-same-bytes-goes)).
- A chapter that is too big for the GPU player is drawn in parts and joined into one segment, frame-exact.
- Each chapter is a separate segment. The film is the segments joined with one audio mix, and the joined file is
  checked frame by frame against the segments.
- Checks with exit codes: caption zone, label timing against the words, lint of the finished file, golden frames.

The scenes of these films and the film pipeline are not in this repository yet. This repository has the renderers and
the checks they use.

### How far "the same bytes" goes

Rendering a film twice on one Mac gives the same file. The pixel version of the coho film was made on 6 December 2026.
Rendered again on 25 December, with a newer renderer, it has the same SHA-256. Measured on the M3 Ultra with that film:

| What changes | What happens to the bytes |
|---|---|
| Nothing, or the code of the renderer | The film file is the same. |
| The Chrome build (146, 148, 151 and 158) | All 14,877 frames are the same. |
| The browser engine: WebKit, Safari's engine, in place of Chrome | The film file is the same. So are three other films, 59,710 frames in all. |
| The GPU: SwiftShader, a GPU in software | 822 of 864 sampled frames are the same. In the others, at most 1.1% of the pixels differ. Without a pixel grid, every sampled frame differs. |
| The number of encoder threads (the example scene) | The frames are the same; x264 writes another file. |
| Another Apple chip | Not tested. |

The WebKit test used a small host program that is not in this repository. Chrome and WebKit both draw through ANGLE on
the same GPU, so it says nothing about another GPU.

So the promise stays narrow: one machine, and the pinned Chrome. `flatshade` on the CPU goes further: CI gets the same
frame hashes for the example scene on Linux (x86-64 and ARM), macOS and Windows.

Each release above has a `verify-order` report beside the video, with the Chrome, GPU, macOS and encoder versions and
the SHA-256 of the film. To run the same check on the example scene:

```sh
node packages/flatshade-gl/src/cli-driver.js verify-order crates/flatshade/scenes/hydraulic-press.json \
      --look packages/flatshade-gl/examples/neutral-pixel.look.json --sample 24
```

On the M3 Ultra, each order gives the digest `07a36065bf0ffb416b23dd51b5ee8c35a5170cb0b6d3b077db5f56968447734d`.

## Render a scene in either style

The same scene file renders in either style. These commands run from a clone, on the scene that `aevk demo` uses:

```sh
SCENE=crates/flatshade/scenes/hydraulic-press.json

# Flat vector style, on the CPU
flatshade render $SCENE --raw \
  | ffmpeg -f rawvideo -pix_fmt rgba -s 1080x1920 -r 30 -i - \
      -vf scale=out_color_matrix=bt709:out_range=tv,format=yuv420p \
      -colorspace bt709 -color_range tv flat.mp4

# Pixel style, on the GPU: a look file for the picture, then the captions over it
node packages/flatshade-gl/src/cli-driver.js render $SCENE \
      --look packages/flatshade-gl/examples/neutral-pixel.look.json --raw --art-size \
  | flatshade overlay $SCENE --picture 270x480 \
  | ffmpeg -f rawvideo -pix_fmt yuv420p -color_range tv -colorspace bt709 \
      -s 1080x1920 -r 30 -i - pixel.mp4
```

This needs `flatshade` 0.1.0 or newer. The GPU renderer needs a Mac, Node 22 and a short setup, which
[its README](packages/flatshade-gl#setup) describes.

The look file sets the pixel grid (here 270x480 art pixels shown at 4x), the palette with its ramps and dither, the
light (ambient bands, optional stepped light pools) and the outlines. The package's README has every look option and
the determinism rules.

## What works today

The repository is a Cargo workspace of five crates and one Node package. Each has its own README; those of the
commands have every option, real output, exit codes and a list of what they do not do yet.

| Part | What it does today |
|---|---|
| [`flatshade`](crates/flatshade) | Renders a JSON scene (prisms, cylinders, arrows, groups, labels, captions, a timeline of tweens and camera moves) to PNG files or raw RGBA frames on the CPU. Draws labels and captions over pictures from another renderer. Loads scenes strictly and reports every problem at once. Prints frame hashes. Has an experimental layout check. |
| [`wordstamp`](crates/wordstamp) | Defines a word-timeline file (when each word of a script is spoken), validates it strictly, resolves anchors into it, cuts it into one- or two-word caption chunks, and exports SRT, WebVTT and ASS. It does not listen to audio yet. |
| [`vidlint`](crates/vidlint) | Checks a finished video file through the `ffprobe` and `ffmpeg` you have installed: container and stream facts, black, frozen and still picture, loudness, true peak, silence and clipping. Exit codes and JSON output for CI and agents. |
| [`aevk`](crates/aevk) | `aevk doctor` checks that the machine can render. `aevk demo` runs the whole chain on bundled data: word timeline to captions, strict scene load, layout check, parallel render piped to ffmpeg, lint of the finished file. |
| [`flatshade-gl`](packages/flatshade-gl) | Renders the same scenes on a Mac's GPU, in headless Chrome, with the look that a look file asks for. Checks that no frame depends on the order the frames are drawn in. A Node package; not on npm. |
| [`flatshade-wasm`](crates/flatshade-wasm) | The scene loader and the geometry of `flatshade` for WebAssembly, which `flatshade-gl` uses. Not on crates.io. |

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

<p align="center">
  <img src="docs/demo.gif" width="270" alt="A cutaway of a hydraulic press: a small piston is pushed down a long stroke and a wide piston rises a short way, with one- and two-word captions">
</p>

That is the film `aevk demo` renders, shown here as a GIF at a third of its size and half its
frame rate. The film itself is 1080x1920 at 30 frames a second, with a silent audio track.

The other three commands install the same way (`cargo install --locked flatshade wordstamp
vidlint`), or build all four commands from a clone with `cargo build --release --locked`, which puts them in
`target/release/`. For example, from a clone:

```sh
target/release/flatshade validate crates/flatshade/scenes/hydraulic-press.json
target/release/flatshade still crates/flatshade/scenes/hydraulic-press.json --at 2.8 --out still.png
target/release/vidlint check demo.mp4 --profile shorts
```

The last command reports two errors, because the demo's audio track is silent and the `shorts`
profile expects sound; `aevk demo` switches those two rules off when it lints its own file.

## Where this is going

The aim is one command line that a coding agent can drive: you give it a question, a PDF or a
link; the agent writes the script and the scene as plain data files; the kit checks them, voices
the script, renders the frames and assembles the video, and every check has an exit code. The default
renderer stays on the CPU, with no GPU and no browser; the GPU renderer is a choice.

Only the rendering, caption, lint and assembly steps exist today.

## Not here yet

- Reading a PDF or a link, collecting claims and checking them against quoted sources.
- The instructions and file formats a coding agent needs to write a script and a scene.
- Narration: speech synthesis, and aligning words to audio.
- The film pipeline: joining chapters, sound, and the checks of a whole film.
- Scene features: named states, fluids and particles.
- A player for web pages.
- Prebuilt binaries. Today you install with Cargo.

## Where it has been run

Developed on Linux x86-64 with Rust 1.97 and ffmpeg 6.1.1, and since December 2026 also on a Mac
Studio (M3 Ultra, macOS 26, Rust 1.100, ffmpeg 9.1), where the films above were made. Rust 1.87 is the
oldest version the workspace is compiled with.

[CI](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/actions/workflows/ci.yml) runs
the tests on Linux (x86-64 and ARM), macOS and Windows, with the ffmpeg each of those systems
installs, and compares the frame hashes of the example scene across them; so far they have been
identical on all four. Nobody has used the tools on Windows or on Linux on ARM by hand yet, so treat
those as lightly tested at best, and look at the CI results before relying on them.

`flatshade-gl` has been used on the M3 Ultra only, and CI has no GPU for it. On one machine a frame is
always the same bytes; between machines the bytes can differ.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Tests that need ffmpeg print a note and skip when it is missing. Set `VIDLINT_REQUIRE_FFMPEG=1`
and `AEVK_REQUIRE_FFMPEG=1` to make a missing ffmpeg a failure instead, as CI does.

The GPU renderer has its own tests: `npm ci && npm run test:no-gpu` in `packages/flatshade-gl` runs anywhere, and
`npm test` needs a Mac and the setup in its README.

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
