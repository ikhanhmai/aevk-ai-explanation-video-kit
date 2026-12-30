# Make your first film

This guide goes from nothing installed to a short vertical film of your own: a scene, a word timeline, captions, a
render and a check. It takes one text editor and a terminal. Nothing here needs an account, a key or a model.

You need Rust 1.87 or newer, `ffmpeg` and `ffprobe` with the `libx264` and `aac` encoders, and `jq`.

## 1. Install and check

```sh
cargo install --locked aevk flatshade wordstamp vidlint
aevk doctor
aevk demo
```

`aevk doctor` says what is missing and how to install it. `aevk demo` writes `demo.mp4`, a six-second film from data
inside the program. When that file plays, everything works. To update from an earlier version, run the first line again.

## 2. Take the example

Get [`lift.scene.json`](examples/lift.scene.json) and [`lift.words.json`](examples/lift.words.json) from
`docs/examples`, or clone the repository and go to that folder:

```sh
git clone https://github.com/ikhanhmai/aevk-ai-explanation-video-kit
cd aevk-ai-explanation-video-kit/docs/examples
```

The scene says what is in the picture and what moves when. It has four parts:

- `meta`: the size of the frame, the length in seconds and the frame rate.
- `camera`: where the eye stands and what it looks at.
- `objects`: the ground, the load, an arrow and a title. `z` is the depth; `fill` is the colour.
- `timeline`: what happens, each with a start (`at`) and a length (`dur`) in seconds.

The word timeline says when each word is spoken. wordstamp does not listen to audio, so these times come from your speech
synthesiser, from an aligner, or from your ear.

## 3. Put the words into the scene

```sh
flatshade validate lift.scene.json
wordstamp validate lift.words.json
wordstamp chunk lift.words.json --out captions.json
jq --slurpfile c captions.json '.captions.chunks = $c[0].chunks' lift.scene.json > film.json
```

Both `validate` commands list every mistake at once, with its place in the file and often a hint.

## 4. Look before you render

```sh
flatshade check film.json
flatshade still film.json --at 0.7,1.5,2.5 --out stills
```

`check` measures the layout: text that leaves the frame, labels that cover each other, objects that are never seen. `still`
writes a PNG for each time.

## 5. Render

```sh
flatshade render film.json --raw \
  | ffmpeg -f rawvideo -pix_fmt rgba -s 1080x1920 -r 30 -i - \
      -f lavfi -i anullsrc=r=48000:cl=stereo -shortest \
      -vf scale=out_color_matrix=bt709:out_range=tv,format=yuv420p \
      -colorspace bt709 -color_range tv -c:a aac -movflags +faststart film.mp4
```

The sound is silent here. With a narration of your own, put `-i voice.wav` in place of
`-f lavfi -i anullsrc=r=48000:cl=stereo`. The size and the frame rate must be those of the scene's `meta`.

## 6. Check the file

```sh
vidlint check film.mp4 --profile shorts
```

With the silent sound it reports two errors, VL0412 and VL0415, and nothing else. With a voice at a normal level they go away.
`vidlint explain VL0412` says what a code means.

## 7. Make it yours

Change one thing at a time, and run `validate` and `still` after each change:

- another colour in `fill`, another `text` in the label;
- `at` and `dur` of an event, so that it falls on its word: here the load rises at 0.85 s, when "lifts" is spoken;
- a new object from [the list of objects](../crates/flatshade/README.md#objects), moved by [the timeline](../crates/flatshade/README.md#timeline);
- gradients, soft edges and groups with [scene format 0.1](../crates/flatshade/README.md#the-scene-format-flatshade01).

A coding agent can do this with you: give it this page, the README of `flatshade` and your idea, and let it run the
commands. Every command has an exit code, and `--json` prints its result for a program.

## Pixel art, on a Mac

`flatshade-gl` draws the same scene as pixel art on a Mac's GPU. It is not on npm, so it runs from a clone:
[its setup](../packages/flatshade-gl/README.md#setup), then [the two commands](../README.md#render-a-scene-in-either-style).

## Publish it

You can upload the file by hand. For YouTube and Instagram there are [two scripts](../tools/publish/README.md) that do it from
the command line. They need keys of your own, and that page says how to keep them out of your files and commits.

## When something goes wrong

| What you see | What to do |
|---|---|
| `ffmpeg is not on PATH` | Install ffmpeg, or name it: `aevk doctor --ffmpeg /path/to/ffmpeg` |
| `unknown command "overlay"`, or `flatshade/0.1` is refused | An older version is installed: run the `cargo install` line of step 1 again |
| A picture with wrong colours or stripes | `-s` and `-r` of ffmpeg are not the size and frame rate of the scene |
| A caption that does not fit | `wordstamp chunk --max-words 1`, or a smaller `size` in the caption style |

For anything else, [open an issue](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit/issues) with the command and
its output. Look through the output first and take out keys, names and paths that you do not want to show.
