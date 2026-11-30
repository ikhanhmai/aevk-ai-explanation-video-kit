# aevk

The command of the AI Explanation Video Kit.

**Status: pre-release; formats and flags will change.**

The kit is being built to make narrated explainer videos that are rendered by code. This first
version has the two commands that need no model, no agent, no account and no network:

- `aevk doctor` checks that this machine can render: it looks for ffmpeg and ffprobe, asks them
  for their versions and encoders, and loads the fonts and the demo scene that are built into the
  binary.
- `aevk demo` renders a bundled six-second scene to an MP4 file. It runs the steps a real video
  will go through, on bundled data: a word timeline is checked and cut into captions, the scene is
  loaded strictly and its layout checked, the frames are rendered on all processors and encoded
  by ffmpeg, and the finished file is linted before it gets its name.

**Everything else is not here yet**: collecting and checking claims, the script, the voice, and
the authoring of scenes by an agent. The demo has a silent audio track and no narration.

`aevk` is built on three sibling crates, which can be used on their own: `flatshade` renders the
frames, `wordstamp` holds the word timeline and makes the captions, and `vidlint` checks the
finished file.

## Requirements

- **ffmpeg and ffprobe**, with the `libx264` and `aac` encoders. They are looked for on `PATH`.
  To use others, name them with `--ffmpeg <PATH>` and `--ffprobe <PATH>`, or with the environment
  variables `AEVK_FFMPEG` and `AEVK_FFPROBE`; the option wins over the variable, and the variable
  over `PATH`.
- Nothing else at run time. The fonts, the scene and the word timeline are inside the binary, and
  nothing is downloaded.

Developed and used on Linux x86-64 with Rust 1.97 and ffmpeg 6.1.1. On other systems and with
other ffmpeg versions the only runs are those of the repository's CI tests.

## Install from source

From a clone of the repository:

```sh
cargo install --locked --path crates/aevk
```

or build without installing (the binary is then `target/release/aevk`):

```sh
cargo build --release -p aevk
```

## `aevk doctor`

```text
$ aevk doctor
aevk doctor 0.0.1

  CHECK            RESULT   DETAIL
  ffmpeg           ok       6.1.1-3ubuntu5 at /usr/bin/ffmpeg (from PATH)
  ffprobe          ok       6.1.1-3ubuntu5 at /usr/bin/ffprobe (from PATH)
  H.264 encoder    ok       libx264
  AAC encoder      ok       aac
  temporary files  ok       /tmp is writable
  fonts            ok       Poppins 600, Poppins 800 (built in, each draws text)
  demo scene       ok       valid: 1080x1920, 6 s, 30 fps, 180 frames, 11 objects, 12 caption words in 6 chunks

All 7 checks passed. Nothing was downloaded.
Next: aevk demo
It renders the bundled six-second example to demo.mp4, without a network or a model.
```

| Check | What it does |
|---|---|
| ffmpeg, ffprobe | Finds the program and runs it with `-version`. A program that does not answer the way ffmpeg does fails the check. |
| H.264 encoder, AAC encoder | Reads the output of `ffmpeg -encoders` for `libx264` and `aac`. |
| temporary files | Writes a four-byte file into the directory for temporary files, reads it back and removes it. |
| fonts | Draws a line of text with each built-in font and looks for its pixels. |
| demo scene | Does what `aevk demo` does up to the point where rendering would start: checks the word timeline, makes the captions, loads the scene strictly. |

A failed check comes with a line that says what to do. On a machine without ffmpeg (exit code 2):

```text
$ aevk doctor
aevk doctor 0.0.1

  CHECK            RESULT   DETAIL
  ffmpeg           FAIL     ffmpeg is not on PATH
                            fix: install ffmpeg: sudo apt install ffmpeg (Debian, Ubuntu; other systems: the ffmpeg package of your distribution); or name one with --ffmpeg <PATH> or the AEVK_FFMPEG variable
  ffprobe          FAIL     ffprobe is not on PATH
                            fix: install ffmpeg, which brings ffprobe with it: sudo apt install ffmpeg (Debian, Ubuntu; other systems: the ffmpeg package of your distribution); or name one with --ffprobe <PATH> or the AEVK_FFPROBE variable
  H.264 encoder    skipped  needs ffmpeg
  AAC encoder      skipped  needs ffmpeg
  temporary files  ok       /tmp is writable
  fonts            ok       Poppins 600, Poppins 800 (built in, each draws text)
  demo scene       ok       valid: 1080x1920, 6 s, 30 fps, 180 frames, 11 objects, 12 caption words in 6 chunks

2 of 7 checks failed, 2 skipped. Nothing was downloaded.
Fix what failed and run `aevk doctor` again. When every check passes: aevk demo
```

The doctor does not encode anything; the demo is that test. It writes the table to standard
output and nothing to standard error.

Options: `--ffmpeg <PATH>`, `--ffprobe <PATH>`, `--timeout <SECONDS>` (limit for each run of
ffmpeg or ffprobe, default 600), `--json`.

## `aevk demo`

```text
$ aevk demo
tools     ffmpeg 6.1.1-3ubuntu5 (/usr/bin/ffmpeg, from PATH), ffprobe 6.1.1-3ubuntu5 (/usr/bin/ffprobe, from PATH)
captions  12 words in 6 chunks from the bundled word timeline
scene     valid: 1080x1920, 30 fps, 6 s, 180 frames, 11 objects
layout    0 errors, 1 warning in 60 samples
          warning FS0506 scenery-hidden  bore_back: 84% hidden (9268 of 56938 px visible) (2 s to 3.1 s, 12 samples)
render    180 frames on 4 threads, piped to ffmpeg as raw RGBA
encoded   180 frames in 4.88 s (36.9 frames/s) by ffmpeg 6.1.1-3ubuntu5
          video  libx264: H.264 High, yuv420p, BT.709, crf 18, preset medium
          audio  aac: silent stereo, 48 kHz. The demo has no narration yet.
          first frame sha256 e413e2c0ef1817772e987ffae95be28111d4df3ac765d3f815be31bba5be431a
          last frame  sha256 2231adb3ec3ce2bb1ea6f5595e94ed8d2988a036cf55b71b0f284d215d5605fa
lint      passed: 0 errors, 0 warnings (vidlint, profile shorts; width=1080 height=1920 frame_rates=30/1 severity.VL0412=off severity.VL0415=off)
wrote     demo.mp4 (481780 bytes)
```

That run took 6.8 s from start to end on a virtual machine with four x86-64 processors that was
also doing other work (load average about 2). The time and the file size depend on the machine
and on the ffmpeg build.

Each line is printed when its step is done:

| Line | Step |
|---|---|
| `tools` | ffmpeg and ffprobe were found and ffmpeg has both encoders. |
| `captions` | The bundled word timeline was validated by `wordstamp` and cut into caption chunks of two words. |
| `scene` | The chunks were put into the scene's caption block and the scene was loaded strictly by `flatshade`. |
| `layout` | `flatshade`'s layout check ran at the size that will be rendered. Its findings are listed. An error stops the demo here, with exit code 1. |
| `render` | Rendering starts. The frames are rendered in parallel and written to ffmpeg's standard input in order. |
| `encoded` | ffmpeg finished the file. The time covers rendering and encoding together. The two hashes are the SHA-256 of the first and the last frame's RGBA bytes. |
| `lint` | `vidlint` checked the file. An error stops the demo here, with exit code 1, and the file is removed. |
| `wrote` | The file was renamed from its temporary name to the name you asked for. |

### What is in the demo

The scene is the example scene of the `flatshade` crate, a hydraulic press: a small piston is
pushed down a long way, and a wide piston rises a short way with a larger force. The word
timeline is three short sentences, "Small push, long stroke. Same pressure, wider piston. Bigger
force, short lift.", with a start and an end time for each word. **The times were written by
hand; they belong to no recording.** The captions are made from them: two words at a time, lower
case, without the punctuation, each word appearing at its start time.

The test suite checks that the bundled scene is byte for byte the example of the `flatshade`
crate, and that the captions made from the word timeline are exactly the ones that scene carries.
The demo therefore shows the same pixels as the renderer's own example: the two frame hashes
above are the lines for frames 000000 and 000179 of `flatshade hash scenes/hydraulic-press.json`.

### The file

- MP4 with the index at the front (`+faststart`).
- Video: H.264, High profile, yuv420p, encoded by libx264 with `-crf 18 -preset medium`. The
  colours are converted from RGB with the BT.709 matrix to limited range, and the stream is
  tagged BT.709. (ffmpeg 6.1 converts RGB with the BT.601 matrix unless told otherwise, whatever
  the tags say; the test suite decodes a frame and checks the stored values.)
- Audio: a silent stereo AAC track at 48 kHz, cut to the length of the video. It is there so
  that players and platforms treat the file like any other video.
- The lint profile is `vidlint`'s built-in `shorts` profile at the size and frame rate that were
  rendered, with the rules VL0412 (too quiet, or silent) and VL0415 (silence) switched off. All
  other rules apply: frame size, frame rate, frame count, codec, pixel format, index position,
  black, frozen and low-activity picture, audio present, audio and video length.

Two runs with the same ffmpeg write the same bytes. This was checked on one machine: with one to
four render threads, and with the process confined to one, two and four processors. The video
encoder is given a fixed number of threads and no lookahead thread for this reason: with x264's
lookahead on a thread of its own, the same frames gave a slightly different file in some runs,
depending on how fast they arrived. Another ffmpeg or x264 version may write different bytes; the
frame hashes do not depend on ffmpeg at all.

### Options

| Option | Meaning |
|---|---|
| `--out <FILE>` | Where to write the video. Default `demo.mp4`. The name must end in `.mp4`. A file that is already there is replaced, and only when the new one is complete. |
| `--width <PIXELS>`, `--height <PIXELS>` | Frame size. Even numbers from 16 to 4096. Default 1080 and 1920. Each one defaults on its own: `--width 540` alone asks for 540x1920. |
| `--fps <RATE>` | Frames a second, from 1 to 240: a whole number, or a fraction such as `30000/1001`. Default 30. Decimals such as `29.97` are refused because they are not exact, and so is a fraction with a part above 1001000 in lowest terms, because ffmpeg would round it. The file has exactly the rate that was asked for. |
| `--threads <N>` | Render threads, 1 to 256. Default: one per processor. The frames do not depend on it. |
| `--ffmpeg <PATH>`, `--ffprobe <PATH>` | The programs to run. |
| `--timeout <SECONDS>` | Limit for each run of ffmpeg or ffprobe, 1 to 86400. Default 600. For the encode it covers the rendering too. |
| `--json` | Print one JSON document on standard output instead of the lines above. |

The scene is laid out for a frame that is 9 wide and 16 high. Another shape is not stretched to
fit; the layout check decides. A frame half as wide is refused (exit code 1, nothing rendered):

```text
$ aevk demo --width 540 --out narrow.mp4
tools     ffmpeg 6.1.1-3ubuntu5 (/usr/bin/ffmpeg, from PATH), ffprobe 6.1.1-3ubuntu5 (/usr/bin/ffprobe, from PATH)
captions  12 words in 6 chunks from the bundled word timeline
scene     valid: 540x1920, 30 fps, 6 s, 180 frames, 11 objects
layout    7 errors, 1 warning in 60 samples
          error   FS0504 margin          captions: reaches 0.5 px into the 11 px margin (0.3 s to 1 s, 8 samples)
          error   FS0504 margin          push: reaches 2.3 px into the 11 px margin (0.5 s to 2.1 s, 17 samples)
          error   FS0504 margin          captions: reaches 3.7 px into the 11 px margin (1.2 s to 2.3 s, 12 samples)
          error   FS0503 off-frame       captions: reaches 81 px beyond the frame edge (2.5 s to 3.4 s, 10 samples)
          error   FS0503 off-frame       captions: reaches 22 px beyond the frame edge (3.7 s to 4.2 s, 6 samples)
          error   FS0503 off-frame       captions: reaches 16 px beyond the frame edge (4.5 s to 5.1 s, 7 samples)
          error   FS0503 off-frame       term: reaches 31 px beyond the frame edge (4.9 s to 5.9 s, 11 samples)
          warning FS0506 scenery-hidden  bore_back: 84% hidden (9268 of 56938 px visible) (2 s to 3.1 s, 12 samples)
aevk: the layout check found 7 errors at 540x1920, so nothing was rendered; the bundled scene is laid out for 1080x1920: keep that shape, for example --width 540 --height 960
```

### When something goes wrong

A failure ends the run with a non-zero exit code and one message on standard error; the lines of
the steps that were finished have been printed by then. Mistakes on the command line are reported
together:

```text
$ aevk demo --width 271 --fps 29.97
aevk: 2 problems
  --width "271": expected an even number of pixels from 16 to 4096
  --fps "29.97": expected a whole number or a fraction such as 30000/1001 (no part above 1001000), from 1 to 240 frames a second
Try 'aevk --help'.
```

No partial file is left behind:

- ffmpeg writes to a hidden temporary file beside the target, `.demo.mp4.<process id>.tmp`. The
  file gets its name by a rename, after the lint has passed.
- If ffmpeg stops early, runs past the time limit or reports success without writing anything,
  it is killed if it is still running, the temporary file is removed and the exit code is 2.
  When ffmpeg stopped early, the message carries the last lines it wrote to its error output.
- If the lint finds an error, the temporary file is removed and the exit code is 1.
- A file that was at the target before the run is untouched in all of these cases.

## JSON output

With `--json` each command prints one JSON document on standard output and nothing else there.
It always has `command`, `ok` and `exit_code`. When a command stopped with an error it has
`error`, with a `kind` and the `message` that also went to standard error, next to whatever the
command had found before it stopped. The kinds are stable names:

| `kind` | Exit code | Meaning |
|---|---|---|
| `usage` | 2 | The command line is wrong. |
| `tools-missing` | 2 | A program is missing: ffmpeg or ffprobe was not found or is not usable, or ffmpeg lacks an encoder. |
| `output` | 2 | A file cannot be written, moved into place or read back. |
| `encoder` | 2 | The encode failed: ffmpeg could not be started, stopped early, or wrote nothing. |
| `timeout` | 2 | A run of ffmpeg or ffprobe passed its time limit and was stopped. |
| `layout` | 1 | The layout check of the scene found errors; nothing was rendered. |
| `lint` | 1 | The lint of the encoded file found errors; the file was not written. |
| `internal` | 3 | A fault in aevk itself. |

A doctor run with failed checks is not an error in this sense: it has no `error`, and its
`checks` say what failed, each under a stable `id`.

| Command | Keys |
|---|---|
| `doctor` | `checks` (for each: `id`, one of `ffmpeg`, `ffprobe`, `encoder-h264`, `encoder-aac`, `temp-dir`, `fonts`, `demo-scene`; `title`; `status`, one of `ok`, `fail`, `skipped`; `detail`; `fix`; for a program that was found also `path`, `source`, `version`), `summary` (`passed`, `failed`, `skipped`), `downloads` (always 0), `next` |
| `demo` | `tools`, `captions`, `scene`, `layout` (the report of `flatshade`'s check), `encode`, `lint`, `output` |

From another run of the same command:

```text
$ aevk demo --json
...
  "encode": {
    "audio_encoder": "aac",
    "audio_settings": "silent stereo, 48 kHz",
    "ffmpeg_version": "6.1.1-3ubuntu5",
    "first_frame_sha256": "e413e2c0ef1817772e987ffae95be28111d4df3ac765d3f815be31bba5be431a",
    "frames": 180,
    "last_frame_sha256": "2231adb3ec3ce2bb1ea6f5595e94ed8d2988a036cf55b71b0f284d215d5605fa",
    "narration": false,
    "seconds": 5.418,
    "video_encoder": "libx264",
    "video_settings": "H.264 High, yuv420p, BT.709, crf 18, preset medium"
  },
  "exit_code": 0,
...
  "ok": true,
  "output": {
    "bytes": 481780,
    "path": "demo.mp4"
  },
...
```

`seconds` is wall-clock time and changes from run to run.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success: every check of the doctor passed, or the demo was written. |
| 1 | A check ran and found problems: the layout check of the scene, or the lint of the encoded file. |
| 2 | Usage or environment problem: a bad option, ffmpeg or an encoder missing, ffmpeg failing, an output that cannot be written, a time limit passed. |
| 3 | Internal error. For the doctor: one of the built-in pieces (fonts, demo scene) does not load. This is a bug. |

`--help` prints the help and does nothing else, whatever else is on the command line.
`--version` prints the version.

## How it runs ffmpeg

- ffmpeg and ffprobe are started directly with an argument vector. No shell is involved.
- The output is passed as `file:<path>`, so a name that starts with `-` or contains `:` is a
  file and never an option or a protocol.
- The frames go to ffmpeg's standard input as raw RGBA; the silent track comes from a filter
  inside the same ffmpeg process. No other input is opened.
- The encode has a time limit (`--timeout`), and nothing waits for ffmpeg without it: frames
  are written to the pipe by a thread of their own, and the main thread waits for each write
  only until the limit. When the limit passes, ffmpeg is killed. If the program that was started
  is a wrapper script, the process it started in turn is not stopped, but aevk does not wait for
  it.
- ffmpeg is killed and waited for before its temporary file is removed.

## Library

The crate is also a library with a small module per concern, so that later stages can reuse
them: `aevk::env` finds the programs, `aevk::render` renders the frames of a scene in order on
several threads, `aevk::encode` feeds ffmpeg and guards the output file, and `aevk::doctor` and
`aevk::demo` are the two commands. Nothing keeps global state; the process environment is read
once into `env::EnvVars` and passed down.

```rust,no_run
use aevk::{demo, env::EnvVars};

let options = demo::Options::default(); // writes demo.mp4
let result = demo::run(&options, &EnvVars::from_process(), &mut |event| {
    print!("{}", event.text());
});
if let Err(error) = result {
    eprintln!("aevk: {error}");
    std::process::exit(i32::from(error.exit_code()));
}
```

The library is as unsettled as the command: expect its items to change.

## Tests

```sh
cargo test -p aevk
```

The tests that run the whole demo use small frames (180x320, at fifteen frames a second or
fewer) and need ffmpeg with the two encoders. Without it they print a note and are skipped; with
`AEVK_REQUIRE_FFMPEG=1` in the environment they fail instead, which is what a CI job wants. The
failure paths (an encoder that exits early, stalls, has to be killed, writes nothing or writes
something that is not a video) are tested with stand-in shell scripts in place of ffmpeg, on
Unix only. The last of these needs a real ffprobe for the lint; the others need no ffmpeg at
all.

## What it does not do yet

- **No pipeline.** Claims, the script, the voice and the authoring of scenes by an agent are not
  here. The two commands are the ground those stages will stand on.
- **No narration.** The demo's audio track is silent, and its word timeline belongs to no audio.
- **One scene.** `aevk demo` renders the bundled scene and nothing else. To render a scene of
  your own, validate a timeline or lint a file, use the `flatshade`, `wordstamp` and `vidlint`
  commands directly.
- **An interrupt leaves the temporary file.** Ctrl-C, or any signal that ends aevk, stops aevk
  at once, and nothing removes the hidden `.demo.mp4.<process id>.tmp` beside the target. ffmpeg
  is not killed then: it sees the end of its input, encodes the frames it has and exits, about
  two seconds later in a full-size run on the machine described above. What stays under the
  temporary name is a shortened video. It can be deleted. The target itself is never half
  written.
- **No progress display** while the frames are rendered.
- **File names that are not valid Unicode** are written correctly, but printed with a
  replacement character, in the text and in the JSON document.
- **No minimum ffmpeg version is checked.** The doctor reports the version; only 6.1.1 has been
  tried.
- **Used on Linux x86-64 only.** On Linux ARM, macOS and Windows the only runs are those of the
  repository's CI tests.
- **Reproducible bytes were checked on one machine** with one ffmpeg build.

## Fonts and licences

MIT or Apache-2.0, at your option. The binary contains Poppins SemiBold and ExtraBold through the
`flatshade` crate; they are distributed under the SIL Open Font License 1.1, whose text is in
that crate's `fonts/OFL.txt`. If you pass a built binary on, pass that file on with it. ffmpeg is
a separate program that aevk starts; it is not linked or shipped.
