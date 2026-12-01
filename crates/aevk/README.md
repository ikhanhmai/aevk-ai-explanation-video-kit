# aevk

Part of the [AI Explanation Video Kit](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit).

The command of the kit.

**Status: pre-release; formats and flags will change.**

The kit is being built to make narrated explainer videos that are rendered by code. This first
version has the two commands that need no model, no agent, no account and no network:

- `aevk doctor` checks that this machine can render: it looks for ffmpeg and ffprobe, asks them
  for their versions and encoders, tries the directory the demo would write to, and loads the
  fonts and the demo scene that are built into the binary.
- `aevk demo` renders a bundled six-second scene to an MP4 file. It runs the steps a real video
  will go through, on bundled data: a word timeline is checked and cut into captions, the scene is
  loaded strictly and its layout checked, the frames are rendered on all processors and encoded
  by ffmpeg, and the finished file is linted before it gets its name.

**Everything else is not here yet**: collecting and checking claims, the script, the voice, and
the authoring of scenes by an agent. The demo has a silent audio track and no narration.

`aevk` is built on three sibling crates, which can be used on their own:
[`flatshade`](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/tree/main/crates/flatshade)
renders the frames,
[`wordstamp`](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/tree/main/crates/wordstamp)
holds the word timeline and makes the captions, and
[`vidlint`](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/tree/main/crates/vidlint)
checks the finished file and finds ffmpeg.

## Requirements

- **ffmpeg and ffprobe**, with the `libx264` and `aac` encoders. They are looked for on `PATH`.
  To use others, name them with `--ffmpeg <PATH>` and `--ffprobe <PATH>`, or with the environment
  variables `AEVK_FFMPEG` and `AEVK_FFPROBE`. Where one of these is not set, or is empty,
  `VIDLINT_FFMPEG` or `VIDLINT_FFPROBE` is read in its place: the variables of the `vidlint`
  command, so that a machine set up for one command works for the other. The option wins over
  the variables, `AEVK_` over `VIDLINT_`, and both over `PATH`. A choice that was made is final:
  an option or a variable that names something that is not a program is an error, and the later
  places are not tried.
- Nothing else at run time. The fonts, the scene and the word timeline are inside the binary, and
  nothing is downloaded.

Developed and used on Linux x86-64 with Rust 1.97 and ffmpeg 6.1.1. On other systems and with
other ffmpeg versions the only runs are those of the repository's CI tests.

## Install

From crates.io:

```sh
cargo install --locked aevk
```

Or from a clone of the repository:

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

  CHECK             RESULT   DETAIL
  ffmpeg            ok       6.1.1-3ubuntu5 at /usr/bin/ffmpeg (from PATH)
  ffprobe           ok       6.1.1-3ubuntu5 at /usr/bin/ffprobe (from PATH)
  H.264 encoder     ok       libx264
  AAC encoder       ok       aac
  output directory  ok       the current directory can be written to; aevk demo writes demo.mp4 there
  fonts             ok       Poppins 600, Poppins 800 (built in, each draws text)
  demo scene        ok       valid: 1080x1920, 6 s, 30 fps, 180 frames, 11 objects, 12 caption words in 6 chunks

All 7 checks passed. Nothing was downloaded.
Next: aevk demo
It renders the bundled six-second example to demo.mp4, without a network or a model.
```

| Check | What it does |
|---|---|
| ffmpeg, ffprobe | Finds the program and runs it with `-version`. A program that does not answer the way ffmpeg does fails the check. |
| H.264 encoder, AAC encoder | Reads the output of `ffmpeg -encoders` for `libx264` and `aac`. |
| output directory | Does what `aevk demo` does before anything else: creates the hidden temporary file for `demo.mp4` in the current directory and removes it again. It fails when no file can be created there, or when something that is not a file is in the place of `demo.mp4`. The directory for temporary files plays no part: the demo does not use it. |
| fonts | Draws a line of text with each built-in font and looks for its pixels. |
| demo scene | Does what `aevk demo` does up to the point where rendering would start: checks the word timeline, makes the captions, loads the scene strictly. |

A failed check comes with a line that says what to do. On a machine without ffmpeg (exit code 2):

```text
$ aevk doctor
aevk doctor 0.0.1

  CHECK             RESULT   DETAIL
  ffmpeg            FAIL     ffmpeg is not on PATH
                             fix: install ffmpeg: sudo apt install ffmpeg (Debian, Ubuntu; other systems: the ffmpeg package of your distribution); or name one with --ffmpeg <PATH> or the AEVK_FFMPEG variable
  ffprobe           FAIL     ffprobe is not on PATH
                             fix: install ffmpeg, which brings ffprobe with it: sudo apt install ffmpeg (Debian, Ubuntu; other systems: the ffmpeg package of your distribution); or name one with --ffprobe <PATH> or the AEVK_FFPROBE variable
  H.264 encoder     skipped  needs ffmpeg
  AAC encoder       skipped  needs ffmpeg
  output directory  ok       the current directory can be written to; aevk demo writes demo.mp4 there
  fonts             ok       Poppins 600, Poppins 800 (built in, each draws text)
  demo scene        ok       valid: 1080x1920, 6 s, 30 fps, 180 frames, 11 objects, 12 caption words in 6 chunks

2 of 7 checks failed, 2 skipped. Nothing was downloaded.
Fix what failed and run `aevk doctor` again. When every check passes: aevk demo
```

The doctor does not encode anything; the demo is that test. It writes the table to standard
output and nothing to standard error.

Options: `--ffmpeg <PATH>`, `--ffprobe <PATH>`, `--timeout <SECONDS>` (limit for each run of
ffmpeg or ffprobe, default 600; the questions the doctor asks get 20 seconds at most), `--json`.

## `aevk demo`

```text
$ aevk demo
tools     ffmpeg 6.1.1-3ubuntu5 (/usr/bin/ffmpeg, from PATH), ffprobe 6.1.1-3ubuntu5 (/usr/bin/ffprobe, from PATH)
captions  12 words in 6 chunks from the bundled word timeline
scene     valid: 1080x1920, 6 s, 30 fps, 180 frames, 11 objects
layout    0 errors, 1 warning in 60 samples
          warning FS0506 scenery-hidden  bore_back: 84% hidden (9268 of 56938 px visible) (2 s to 3.1 s, 12 samples)
render    180 frames on 4 threads, piped to ffmpeg as raw RGBA
encoded   180 frames in 5.44 s (33.1 frames/s) by ffmpeg 6.1.1-3ubuntu5
          video  libx264: H.264 High, yuv420p, BT.709, crf 18, preset medium
          audio  aac: silent stereo, 48 kHz. The demo has no narration yet.
          first frame sha256 e413e2c0ef1817772e987ffae95be28111d4df3ac765d3f815be31bba5be431a
          last frame  sha256 b214eb6b3e76b8980277e058a350c8126bac4f1d654a7965fece5840250abf73
lint      passed: 0 errors, 0 warnings (vidlint, profile shorts; width=1080 height=1920 frame_rates=30/1 severity.VL0412=off severity.VL0415=off)
wrote     demo.mp4 (487048 bytes)
```

That run took 7.6 s from start to end on a virtual machine with four x86-64 processors that was
also doing other work (load average just under 1). The time and the file size depend on the
machine and on the ffmpeg build.

Before the first line, the target is tried: the hidden temporary file is created beside it and
removed again. A target that cannot be written ends the run there, in milliseconds (see "When
something goes wrong"). Then each line is printed when its step is done:

| Line | Step |
|---|---|
| `tools` | ffmpeg and ffprobe were found and ffmpeg has both encoders. |
| `captions` | The bundled word timeline was validated by `wordstamp` and cut into caption chunks of two words. |
| `scene` | The chunks, as `wordstamp` writes them, were put into the scene's caption block and the scene was loaded strictly by `flatshade`. The facts are in the order of `aevk doctor` and of `flatshade validate`. |
| `layout` | `flatshade`'s layout check ran at the size that will be rendered. Its findings are listed, each as the line `flatshade check` prints for it. An error stops the demo here, with exit code 1. |
| `render` | Rendering starts. The frames are rendered in parallel by `flatshade` and written to ffmpeg's standard input in order. |
| `encoded` | ffmpeg finished the file. The time covers rendering and encoding together. The two hashes are the SHA-256 of the first and the last frame's RGBA bytes. |
| `lint` | `vidlint` checked the file. An error stops the demo here, with exit code 1, and the file is removed. |
| `wrote` | The file was renamed from its temporary name to the name you asked for. |

### What is in the demo

The scene is the example scene of the `flatshade` crate, a hydraulic press: a small piston is
pushed down a long way, and a wide piston rises a short way with a larger force. The word
timeline is three short sentences, "Small push, long stroke. Wider piston, short lift. Same
pressure, bigger force.", with a start and an end time for each word. **The times were written
by hand; they belong to no recording.** The captions are made from them: two words at a time,
lower case, without the punctuation, each word appearing at its start time. The last caption
stays to the end of the scene, so the last frame has it.

The scene is not a copy: the demo renders the text the `flatshade` crate exports as its example
(`assets/hydraulic-press.json` in this crate is that text again, kept beside the word timeline
for reading, and a test compares the two). The test suite also checks that the captions made
from the word timeline are exactly the ones that scene carries. The demo therefore shows the
same pixels as the renderer's own example: the two frame hashes above are the lines for frames
000000 and 000179 of `flatshade hash scenes/hydraulic-press.json`.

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
| `--out <FILE>`, `-o <FILE>` | Where to write the video. Default `demo.mp4`. The name must end in `.mp4`. A file that is already there is replaced, and only when the new one is complete; the new file takes over its permissions. A symbolic link is followed: the file it names is replaced and the link stays. A directory, a device or a named pipe under that name is refused before anything is rendered. On Windows a name with a colon in it is refused too. |
| `--width <PIXELS>`, `--height <PIXELS>` | Frame size. Even numbers from 16 to 4096. Default 1080 and 1920. Each one defaults on its own: `--width 540` alone asks for 540x1920. |
| `--fps <RATE>` | Frames a second, from 1 to 240: a whole number, or a fraction such as `30000/1001`. Default 30. Decimals such as `29.97` are refused because they are not exact, and so is a fraction with a part above 1001000 in lowest terms, because ffmpeg would round it. The file has exactly the rate that was asked for. |
| `--threads <N>` | Render threads, 1 to 256. Default: one per processor. The frames do not depend on it. |
| `--ffmpeg <PATH>`, `--ffprobe <PATH>` | The programs to run. |
| `--timeout <SECONDS>` | Limit for each run of ffmpeg or ffprobe, 1 to 86400. Default 600. For the encode it covers the rendering too. A program that is only asked for its version or its encoders gets this limit, but 20 seconds at most. |
| `--json` | Print one JSON object on standard output instead of the lines above. |

An option that takes a value may be given only once: a second `--width`, or `-o` beside `--out`,
is a mistake on the command line. `--json` may be repeated.

The scene is laid out for a frame that is 9 wide and 16 high. Another shape is not stretched to
fit; the layout check decides. A frame half as wide is refused (exit code 1, nothing rendered):

```text
$ aevk demo --width 540 --out narrow.mp4
tools     ffmpeg 6.1.1-3ubuntu5 (/usr/bin/ffmpeg, from PATH), ffprobe 6.1.1-3ubuntu5 (/usr/bin/ffprobe, from PATH)
captions  12 words in 6 chunks from the bundled word timeline
scene     valid: 540x1920, 6 s, 30 fps, 180 frames, 11 objects
layout    7 errors, 1 warning in 60 samples
          error   FS0504 margin          captions: "small push" at /captions/chunks/0 reaches 0.5 px into the 11 px margin (0.2 s to 1.05 s, 9 samples)
          error   FS0504 margin          push: reaches 2.3 px into the 11 px margin (0.5 s to 2.1 s, 17 samples)
          error   FS0504 margin          captions: "long stroke" at /captions/chunks/1 reaches 3.7 px into the 11 px margin (1.15 s to 2.35 s, 12 samples)
          error   FS0503 off-frame       captions: "wider piston" at /captions/chunks/2 reaches 22 px beyond the frame edge (2.5 s to 3.5 s, 10 samples)
          error   FS0503 off-frame       captions: "same pressure" at /captions/chunks/4 reaches 81 px beyond the frame edge (4.4 s to 5.2 s, 8 samples)
          error   FS0503 off-frame       term: reaches 31 px beyond the frame edge (4.9 s to 5.9 s, 11 samples)
          error   FS0503 off-frame       captions: "bigger force" at /captions/chunks/5 reaches 16 px beyond the frame edge (5.25 s to 6 s, 7 samples)
          warning FS0506 scenery-hidden  bore_back: 84% hidden (9268 of 56938 px visible) (2 s to 3.1 s, 12 samples)
aevk: the layout check found 7 errors at 540x1920, so nothing was rendered; the bundled scene is laid out for 1080x1920: keep that shape, for example --width 540 --height 960
```

### When something goes wrong

A failure ends the run with a non-zero exit code and one message on standard error; the lines of
the steps that were finished have been printed by then. Mistakes on the command line are reported
together, and the last line says where the help is:

```text
$ aevk demo --width 271 --fps 29.97
aevk: 2 problems
  --width "271": expected an even number of pixels from 16 to 4096
  --fps "29.97": expected a whole number or a fraction such as 30000/1001 (no part above 1001000), from 1 to 240 frames a second
Try 'aevk demo --help'.
```

The demo takes no file. Someone who gives it one is told where to go:

```text
$ aevk demo my-scene.json
aevk: unexpected argument "my-scene.json": aevk demo renders only the bundled scene; to render a scene of your own, use the flatshade command
Try 'aevk demo --help'.
```

A target that cannot be written is not a mistake on the command line, so no such line follows
it. It is found before ffmpeg is looked for and before the scene is checked (exit code 2):

```text
$ aevk demo --out videos/demo.mp4
aevk: cannot write videos/demo.mp4: the directory videos does not exist
```

No partial file is left behind:

- ffmpeg writes to a hidden temporary file beside the target, `.demo.mp4.<process id>.tmp`. The
  file gets its name by a rename, after the lint has passed. When the target is a symbolic
  link, the temporary file is beside the file the link names.
- If ffmpeg stops early, runs past the time limit or reports success without writing anything,
  it is killed if it is still running, the temporary file is removed and the exit code is 2.
  When ffmpeg stopped early, the message carries the last lines it wrote to its error output.
- If the lint finds an error, the temporary file is removed and the exit code is 1.
- A file that was at the target before the run is untouched in all of these cases.

The report and the video are two things. If the report cannot be written to standard output, to
a full disk for example, the run goes on and the video is made; the exit code is then 2, with
`--json` and without, and the message says what became of the video:

```text
aevk: cannot write to standard output: No space left on device (os error 28); the video was written to demo.mp4
```

A pipe whose reader stops early, as in `aevk demo | head -3`, is not an error: aevk goes on,
writes the video and ends as it would have otherwise. The same holds for `aevk doctor`.

A file name, or any other value from outside, is printed on one line: a control character, a
line break or an invisible character in it is written as `\u{...}`, so a name such as `a`,
line break, `b.mp4` ends the report as `wrote     a\u{000a}b.mp4 (487048 bytes)`. The JSON
document has such a name exactly, under `output.path`.

## JSON output

With `--json` each command prints one JSON object on standard output and nothing else there.
It always has `command` (`"doctor"` or `"demo"`; `"help"` after a mistake on the command line of
`aevk help`; `null` when no command was recognised), `ok` (whether the exit code is 0) and
`exit_code`. Keys are in snake case, and measured times have at most six decimals. What else the
object has depends on how the command ended:

- **It did its work** (exit code 0): the result keys of the command, listed below.
- **A check of the demo found problems** (exit code 1): the result keys of the steps that ran.
  The failed check is among them: `layout` with `"ok": false`, or `lint` with
  `"passed": false`, each with its findings. There is no `output` and no `error`: a check that
  found problems did its work.
- **It could not do its work** (exit code 2 or 3): `error` and no result keys. `error` has a
  `kind` and the `message` that also went to standard error.

The kinds are the names the sibling commands use:

| `kind` | Exit code | Meaning |
|---|---|---|
| `usage` | 2 | The command line is wrong. |
| `output` | 2 | The video cannot be written, moved into place or read back, or the report cannot be printed. |
| `environment` | 2 | A program is missing or failed: ffmpeg or ffprobe was not found or is not usable, ffmpeg lacks an encoder or stopped early, or a run passed its time limit. |
| `internal` | 3 | A fault in aevk itself. |

Their fifth kind, `input`, is for a file the user named that cannot be read; neither command of
aevk reads one.

A doctor run with failed checks is not an error in this sense, although its exit code is 2 (or
3 when only a built-in piece failed): the doctor did its work. Its document has the result keys
and no `error`, and its `checks` say what failed, each under a stable `id`. The doctor's
document has an `error` only when the doctor did not run, after a mistake on the command line
for example.

| Command | Result keys |
|---|---|
| `doctor` | `checks` (for each: `id`, one of `ffmpeg`, `ffprobe`, `encoder-h264`, `encoder-aac`, `output-dir`, `fonts`, `demo-scene`; `title`; `status`, one of `ok`, `fail`, `skipped`; `detail`; `fix`; for a program that was found also `path`, `source`, `version`), `summary` (`passed`, `failed`, `skipped`), `downloads` (always 0), `next` |
| `demo` | `tools` (`ffmpeg` and `ffprobe`, each with `path`, `source`, `version`), `captions` (`words`, `chunks`, `warnings`: the diagnostics of `wordstamp`, each with `code`, `severity`, `pointer`, `found`, `expected`, `hint`), `scene` (`width`, `height`, `fps` as a fraction such as `"30/1"`, `frames`, `duration_s`, `objects`), `layout` (the report of `flatshade`'s check: `ok`, `errors`, `warnings`, `samples`, `step`, `margin`, `persist`, `size`, `findings`, `entities`), `encode`, `lint` (`passed`, `errors`, `warnings`, `profile`, `overrides`, `findings` as `vidlint` writes them, `suppressed`), `output` (`path`, `bytes`) |

From another run of the same command:

```text
$ aevk demo --json
...
  "command": "demo",
  "encode": {
    "audio_encoder": "aac",
    "audio_settings": "silent stereo, 48 kHz",
    "ffmpeg_version": "6.1.1-3ubuntu5",
    "first_frame_sha256": "e413e2c0ef1817772e987ffae95be28111d4df3ac765d3f815be31bba5be431a",
    "frames": 180,
    "last_frame_sha256": "b214eb6b3e76b8980277e058a350c8126bac4f1d654a7965fece5840250abf73",
    "narration": false,
    "seconds": 4.801,
    "video_encoder": "libx264",
    "video_settings": "H.264 High, yuv420p, BT.709, crf 18, preset medium"
  },
  "exit_code": 0,
...
  "ok": true,
  "output": {
    "bytes": 487048,
    "path": "demo.mp4"
  },
  "scene": {
    "duration_s": 6.0,
    "fps": "30/1",
    "frames": 180,
    "height": 1920,
    "objects": 11,
    "width": 1080
  },
...
```

`seconds` is wall-clock time and changes from run to run.

And a run that could not do its work (exit code 2):

```text
$ aevk demo --json --out videos/demo.mp4
{
  "command": "demo",
  "error": {
    "kind": "output",
    "message": "cannot write videos/demo.mp4: the directory videos does not exist"
  },
  "exit_code": 2,
  "ok": false
}
```

The message is printed on standard error as well, in this mode too. In a message, as in the
text report, a value from outside is on one line with `\u{...}` for what could break it; the
`path` values of a document are exact.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success: every check of the doctor passed, or the demo was written. |
| 1 | A check ran and found problems: the layout check of the scene, or the lint of the encoded file. |
| 2 | Usage or environment problem: a bad option, ffmpeg or an encoder missing, ffmpeg failing, an output that cannot be written, a report that cannot be printed, a time limit passed. |
| 3 | Internal error. For the doctor: one of the built-in pieces (fonts, demo scene) does not load. This is a bug. |

`--help` prints the help and does nothing else, whatever else is on the command line; `aevk help`
prints the same text. `--version` prints the version, and `--licences` the licence of the
built-in fonts. All of these print plain text, with `--json` too.

## How it runs ffmpeg

- ffmpeg and ffprobe are found, asked for their version and run for a question by the `tools`
  module of `vidlint`, the code the lint itself uses; aevk has no copy of it. The one run aevk
  starts itself is the encode, because it feeds the frames.
- ffmpeg and ffprobe are started directly with an argument vector. No shell is involved.
- The output is passed as `file:<path>`, so a name that starts with `-` or contains `:` is a
  file and never an option or a protocol.
- The frames go to ffmpeg's standard input as raw RGBA; the silent track comes from a filter
  inside the same ffmpeg process. No other input is opened.
- The encode has a time limit (`--timeout`), and nothing waits for ffmpeg without it: frames
  are written to the pipe by a thread of their own, and the main thread waits for each write
  only until the limit. When the limit passes, ffmpeg is killed. If the program that was started
  is a wrapper script, the process it started in turn is not stopped, but aevk does not wait for
  it. The same holds on Windows when `ffmpeg.exe` is a launcher that starts the real program.
- ffmpeg is killed and waited for before its temporary file is removed.

## Library

The crate is also a library with a small module per concern, so that later stages can reuse
them: `aevk::env` finds the programs, `aevk::encode` feeds ffmpeg and guards the output file,
and `aevk::doctor` and `aevk::demo` are the two commands. What a sibling crate does is not done
here a second time: the frames are rendered in order on several threads by
`flatshade::render_in_order`, the example scene is `flatshade::EXAMPLE_SCENE`, the caption
chunks go into the scene as `wordstamp` writes them, and the programs are found and asked by
`vidlint::tools`. Nothing keeps global state; the process environment is read once into
`env::EnvVars` and passed down.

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
all. The examples of this page are run by the tests too, apart from the full-size demo: its
lines are built from the same parts, and its two frames are rendered.

## What it does not do yet

- **No pipeline.** Claims, the script, the voice and the authoring of scenes by an agent are not
  here. The two commands are the ground those stages will stand on.
- **No narration.** The demo's audio track is silent, and its word timeline belongs to no audio.
- **One scene.** `aevk demo` renders the bundled scene and nothing else. To render a scene of
  your own, validate a timeline or lint a file, use the `flatshade`, `wordstamp` and `vidlint`
  commands directly. The `wordstamp` README shows, under `chunk`, how to put the captions of a
  timeline into a scene by hand.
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
that crate's `fonts/OFL.txt`. `aevk --licences` prints that text, so the licence travels with a
binary that is passed on. ffmpeg is a separate program that aevk starts; it is not linked or
shipped.
