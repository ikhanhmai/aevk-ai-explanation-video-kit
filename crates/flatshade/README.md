# flatshade

Part of the [AI Explanation Video Kit](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit).

Declarative scenes to deterministic flat-shaded cutaway animation on the CPU, with layout checks.

**Status: pre-release; formats and flags will change.**

flatshade is a small CPU renderer for one look: flat unlit colour, thin dark outlines and crisp
text. A scene is a JSON file: objects, a timeline of events, and captions. The scene is parsed and
validated once; after that every frame is a pure function of the scene and a time. There is no GPU,
no browser and no state carried from one frame to the next.

It is a library and a command, `flatshade`. It writes PNG files or raw RGBA frames. It does not
encode video.

## Install

From crates.io:

```sh
cargo install --locked flatshade
```

Or from a clone of the repository:

```sh
cargo install --locked --path crates/flatshade
```

or build without installing (the binary is then `target/release/flatshade`):

```sh
cargo build --release -p flatshade
```

Developed and tested with Rust 1.97 on Linux x86-64. The examples below are run from
`crates/flatshade`.

## Commands

```text
flatshade <command> <scene.json> [options]
```

Every command takes `--json` (print one JSON document instead of text, see
[Exit codes and JSON documents](#exit-codes-and-json-documents)), `--font <file>` (also load that
font file; repeatable) and `--help` (print help and do nothing else). `-o` is short for `--out`,
as `-o <path>` or `-o=<path>`. Apart from `--font`, an option that takes a value may be given
once; giving it twice is an error. A bare `--` ends the options: what follows is the scene file
even if its name starts with a dash. File names and options must be valid Unicode.

`flatshade --version` prints the version, and `flatshade --licences` prints the licence of the two
fonts that are built into the program.

### validate

Loads the scene strictly and prints every problem it finds, not only the first. Renders nothing.
A byte order mark at the start of the file is ignored.

```text
$ flatshade validate scenes/hydraulic-press.json
valid: scenes/hydraulic-press.json: 1080x1920, 6 s, 30 fps, 180 frames, 11 objects
```

A scene with several mistakes (exit code 1):

```text
$ flatshade validate tests/fixtures/invalid/seven-problems-at-once.json
FS0103 /meta/fps: found 0; expected a frame rate greater than 0 and at most 240
FS0003 /camera/fieldOfView: found the unknown key "fieldOfView"; expected one of: far, fov, near, position, target
FS0102 /objects/1/fill: found "steel"; expected a colour written #rgb, #rrggbb or #rrggbbaa (hint: start with # and give hex digits, for example #4aa3df)
FS0301 /objects/3/font: found Poppins 900; expected a loaded font: Poppins 600, Poppins 800 (hint: Poppins is loaded at weight 600 and 800)
FS0201 /timeline/0/target: found "nothing"; expected the id of an object in this scene
FS0203 /timeline/4/ease: found "bounce"; expected one of: linear, inQuad, outQuad, inOutQuad, inCubic, outCubic, inOutCubic, outBack
FS0302 /captions/chunks/0/words/1/text: found "pυsh" with U+03C5 'υ'; expected only characters that Poppins 600 has a glyph for (hint: change the text or load a font that covers it; nothing is substituted)
invalid scene: 7 problems
```

Each line is a diagnostic: a stable code, a JSON pointer into the file, what was found, what was
expected and, where there is an obvious one, a hint. A key or a value of the file is printed so
that it cannot break the line: a control character, a line break or an invisible character is
written as `\u{...}` with its number, for example `\u{000a}`. With `--json`:

```text
$ flatshade validate tests/fixtures/invalid/colour-five-digits.json --json
{
  "command": "validate",
  "diagnostics": [
    {
      "code": "FS0102",
      "expected": "a colour written #rgb, #rrggbb or #rrggbbaa",
      "found": "\"#c9ced\"",
      "hint": "this has 5 hex digits; use 3, 6 or 8",
      "pointer": "/objects/1/fill",
      "severity": "error"
    }
  ],
  "exit_code": 1,
  "ok": false
}
```

Every problem found while loading is an error, so `severity` is always `"error"` here; `hint` is
`null` when there is none.

### still

Writes one PNG per time. `--out` is a directory, or a `.png` file when one time is given. In a
directory the files are named after the time with three decimals, so two times closer than 0.001 s
are refused rather than written over each other. A directory is created when it is missing. The
directory of a `.png` file is not: `--out out/still.png` without a directory `out` is refused,
before anything is rendered, with `cannot write out/still.png: the directory out does not exist`.

```text
$ flatshade still scenes/hydraulic-press.json --at 0.5,3.3,5.8 --out stills
stills/still_0.500.png  t=0.5  1080x1920  sha256 79e89ffa6ccfc3fb36e5964c303a259d59fc4cc0e9da052db5535e0d00d72853
stills/still_3.300.png  t=3.3  1080x1920  sha256 c42b0a42c537cbc88d2d5ec436ecb565700e8c425295af59fb50c38b636e1bd3
stills/still_5.800.png  t=5.8  1080x1920  sha256 ff0d258d0be7e9068b5888d8cfbcc09d1505dc903daf1e7588d956e2c78ef751
```

The hash is the SHA-256 of the frame's RGBA bytes, not of the PNG file.

`--ids <file.png>` also writes the frame's entity-id buffer, which is what `check` reads and what a
GPU renderer's id pass is compared with. It needs exactly one time. Value 0 is the background and
value `n` is the n-th entity of the table written beside the PNG (the same name with `.json`:
`encoding`, `width`, `height`, `t` and `entities`, each with `value`, `id`, `kind` and `drawn`).
With up to 255 entities the PNG is indexed with 8 bits and a palette of distinct colours, so it can
be looked at as it is; with more it is 16-bit grayscale.

### render

Renders every frame of the scene, in parallel, and writes them in order: PNG files into a
directory, or raw RGBA on standard output. Here at a quarter of the scene's size; without
`--scale` the frames are 1080x1920.

```text
$ flatshade render scenes/hydraulic-press.json --out frames --scale 0.25
180 frames of 270x480 at 30 fps written to frames (frame_000000.png to frame_000179.png)
```

With `--raw` each frame is `width * height * 4` bytes, rows top to bottom, and the summary goes to
standard error. Encoding is left to another program; for example, with ffmpeg installed:

```text
$ flatshade render scenes/hydraulic-press.json --raw | \
    ffmpeg -hide_banner -loglevel error -f rawvideo -pix_fmt rgba -s 1080x1920 -r 30 -i - \
           -vf scale=out_color_matrix=bt709:out_range=tv,format=yuv420p -c:v libx264 \
           -color_primaries bt709 -color_trc bt709 -colorspace bt709 -color_range tv \
           -movflags +faststart -y press.mp4
180 frames of 1080x1920 RGBA at 30 fps written to standard output
```

The `scale` filter and the four colour options belong together: ffmpeg 6.1 converts RGB to YUV
with the BT.601 matrix unless it is told which one to use, while players take a file of this size
for BT.709 and then show shifted colours. With them, the file is converted and tagged as BT.709,
and `+faststart` puts its index in front of the picture data. The result has no audio track, so a
lint that expects one has to be told: `vidlint check press.mp4 --no-audio`.

Options: `--fps <n|n/d>` (default: the scene's own; for example `29.97` or `30000/1001`; above 0
and at most 240, written with numbers of at most 1e15), `--threads <n>` (default: one per CPU).
Frame `i` shows the time `i / fps`; the number of frames is `duration * fps`, rounded.

`render --out` creates the directory when it is missing, and refuses one that already holds frames
with a higher number than it would write, so that frames of two renders are never mixed.

### overlay

Draws the labels and captions of a scene over picture frames that another program rendered, and
writes the frames to standard output as raw YUV 4:2:0 (`yuv420p`, BT.709, limited range), ready for
an encoder. The scene's solid objects are not drawn. The picture must have one frame for each frame
of the scene; it may be smaller than the scene by a whole factor, and every picture pixel then
becomes a block.

```sh
some-renderer | flatshade overlay text.json --picture 480x270 --fade out:66.2:0.8:#222222 | \
  ffmpeg -f rawvideo -pix_fmt yuv420p -color_range tv -colorspace bt709 -s 1920x1080 -r 30 -i - film.mp4
```

| Option | Meaning |
|---|---|
| `--picture <WxH>` | Read raw RGBA frames of this size from standard input. |
| `--packed <file>` | Read the frames `flatshade-gl render --packed` writes. Repeatable: the files, or named pipes, follow each other in time and are read at the same time. A frame that was damaged on the way is refused. |
| `--fade <in\|out>:<start>:<seconds>[:<#rrggbb>]` | Fade the finished frames, text included, from a colour or to one (default black). Repeatable. |
| `--fps <n\|n/d>` | Frame rate. Default: the scene's own. |

The bytes are those of ffmpeg blending the text over the picture in planar RGB, fading with its
`fade` filter and converting with `scale=out_color_matrix=bt709:out_range=tv`, so a pipeline can
change over without a changed frame. That is measured with ffmpeg 9.1 on Apple silicon; its scaler has
other code for other processors, which may round a value differently.

### Options that still, render and hash share

| Option | Meaning |
|---|---|
| `--aa full` | Supersample the whole frame. The default. |
| `--aa adaptive` | Experimental. Supersample only where a mesh edge can be. Faster, but outlines can break where solids pass through each other. |
| `--samples <1..4>` | Samples per pixel along each axis. Default 4, which is 16 samples per pixel. |
| `--size <WxH>` | Render at this size instead of the scene's own. Lengths the scene gives in pixels are scaled by the change in height. |
| `--scale <factor>` | Render at the scene's size times this factor. |

Outlines are drawn in whole samples. With the default 4 samples the width is exact to a quarter of
a pixel between 0.5 and 8.5 pixels, which covers every width a scene can ask for at its own size. A
wider line, which only a larger `--size` or `--scale` can ask for, is drawn 8.5 pixels wide (14, 17
and 18 pixels with 3, 2 and 1 samples), and no line is thinner than `2 / samples` pixels.

### check

Experimental. Sweeps the whole timeline at a fixed step and reads, for each sampled time, which
entity owns which pixels. Captions are not left to the sweep: every caption chunk is measured
once, at full size, and one that does not fit the frame or its margin is reported however briefly
it is shown. Exit code 1 when the check reports an error.

```text
$ flatshade check scenes/hydraulic-press.json
warning FS0506 scenery-hidden  bore_back: 84% hidden (9268 of 56938 px visible) (2 s to 3.1 s, 12 samples)
check: 0 errors, 1 warning in 60 samples (1080x1920, step 0.1 s, margin 22 px, persist 2)
```

A scene with planted faults:

```text
$ flatshade check tests/fixtures/faults.json
error   FS0501 never-visible   lost: drawn in 20 of 20 samples but always hidden, outside the frame, less than half opaque or too small to own a pixel (0 s to 1.9 s, 20 samples)
error   FS0501 never-visible   never_drawn: never drawn: its opacity, grow or scale stays at 0, or it has no extent (0 s to 1.9 s, 20 samples)
error   FS0501 never-visible   unpopped: never drawn: its opacity, grow or scale stays at 0, or it has no extent (0 s to 1.9 s, 20 samples)
error   FS0502 hidden          buried: 73% hidden (259 of 969 px visible) (0 s to 1.9 s, 20 samples)
error   FS0503 off-frame       stray: reaches 27 px beyond the frame edge (0 s to 1.9 s, 20 samples)
error   FS0504 margin          at_the_edge: reaches 2.0 px into the 4 px margin (0 s to 1.9 s, 20 samples)
error   FS0505 overlap         on_captions x caption area: overlaps by 46 x 13 px (0 s to 1.9 s, 20 samples)
error   FS0505 overlap         twin_a x twin_b: overlaps by 22 x 10 px (0 s to 1.9 s, 20 samples)
warning FS0506 scenery-hidden  lost: 100% hidden (0 of 911 px visible) (0 s to 1.9 s, 20 samples)
warning FS0507 text-over-arrow tag x good: the text box covers 160 px of the arrow (0 s to 1.9 s, 20 samples)
check: 8 errors, 2 warnings in 20 samples (200x300, step 0.1 s, margin 4 px, persist 2)
```

Options: `--step <seconds>` (default 0.1), `--margin <pixels>` (default 2% of the shorter frame
side), `--persist <n>` (how many consecutive samples a fault must last to be reported, default 2),
`--min-visible <0..1>` (share of an arrow that must be visible, default 0.5), `--size`, `--scale`.

What the check reports:

| Code | Rule | Severity | Meaning |
|---|---|---|---|
| FS0501 | never-visible | error | An object, a label or the captions own no pixel at any sampled time. |
| FS0502 | hidden | error | Less than half of an arrow is visible behind other objects. |
| FS0503 | off-frame | error | A label, an arrow or the captions reach beyond the frame. |
| FS0504 | margin | error | A label, an arrow or the captions reach into the frame margin. |
| FS0505 | overlap | error | A label overlaps another label, or the area where captions appear. |
| FS0506 | scenery-hidden | warning | Less than a fifth of a prism, polygon or cylinder is visible. |
| FS0507 | text-over-arrow | warning | The box of a label or of the captions covers part of an arrow. |

A caption chunk that is too wide is reported for itself, with a pointer to it in the scene file,
the time it is on screen and the number of samples that fall into that time, which can be 0:

```text
error   FS0503 off-frame       captions: "pneumonoultramicroscopic" at /captions/chunks/1 reaches 39 px beyond the frame edge (1.01 s to 1.09 s, 0 samples)
```

With `--json` the document has one key, `check`: an object with `ok`, `errors`, `warnings`,
`samples`, `step`, `margin`, `persist`, `size`, `findings` and `entities`. A finding has `code`,
`rule`, `severity` (`"error"` or `"warning"`), `entity`, `other` (the second party of an overlap,
or `null`), `pointer` (to a caption chunk, or `null`), `from`, `to`, `samples` and `detail`. An
entity has `id`, `kind`, `samples_drawn`, `samples_visible` and `max_pixels`.

What it does not catch:

- Anything shorter than `step * persist` seconds, and anything between two samples. The width of
  a caption chunk is the exception.
- Whether the picture means what you intended: it does not know which object is the subject of a
  shot, so a label or a wall in front of the subject is not reported.
- Contrast and legibility: white text on a white object, text too small to read.
- Arrows overlapping arrows, and scenery leaving the frame (scenery is allowed to bleed).
- Objects that are less than half opaque: they never own pixels, so they are neither "hidden" nor
  "visible" while faded.
- Slivers thinner than a pixel: the check renders with one sample per pixel.
- Captions against the audio they belong to: the check never sees the audio.

`--threads <n>` sets the worker threads (default: one per CPU); the report does not depend on it.

### ids

Writes which entity owns each pixel at each of the given times, as `still --ids` does with
`--samples 1`, to standard output in one go, for a program to read. First one line of JSON: `width`,
`height`, `rows` (the first and the one after the last), `times`, and `entities`, each with its `id`,
`kind` and the `value` it has in the buffers (0 is the background). Then for each time one byte per
entity, 1 when something of it was drawn, and the rows of the buffer as 16-bit little-endian values.

```sh
flatshade ids scene.json --at 0,0.5,1 --rows 800:1037 | my-check
```

Options: `--at <t[,t...]>` (required), `--rows <a:b>` (only these pixel rows), `--size`, `--scale`
and `--threads`, as for `check`.

### hash

Prints one line per frame, `<frame index> <SHA-256 of the frame's RGBA bytes>`, and a final
`digest` line over all frame hashes. Equal output means equal pixels, so the output of two machines
can be compared with `diff`.

```text
$ flatshade hash scenes/hydraulic-press.json --scale 0.125 | tail -3
000178 788d53d29f16bb7435adfc8c2d6ca5163409c9eabba74174e326443810752b28
000179 4603187b1c47aa8f5967f4c31c9b9f6cf1af7b0dda29e3e773c751c0b78b0539
digest 4055af0733398d300b2f1d2d6de75c911e46bc6607193a221ec7c0c05e99ba25
```

`tests/golden/hydraulic-press-135x240.txt` holds the full output of that command and is checked by
the test suite.

### Exit codes and JSON documents

| Code | Meaning |
|---|---|
| 0 | Success. |
| 1 | The scene is invalid (any command), or `check` reported an error. |
| 2 | Usage or environment problem: bad flag or value, missing or unreadable file, output that cannot be written. |
| 3 | Internal error. This is a bug. |

When a command cannot do its work (exit code 2 or 3) it prints one line on standard error,
`flatshade: ` and the reason. After a mistake in the arguments, and only then, a second line says
where the help is: `Try 'flatshade still --help'.`, or `Try 'flatshade --help'.` when no command
was recognised. A missing file or a directory that cannot be written is not followed by it.

A report that cannot be written to standard output (a full disk, a closed pipe) is exit code 2
as well, whatever the report says. Files are written under a temporary name and renamed into
place.

With `--json` every command prints one JSON document, an object. It always has

- `command`: the command, or `null` when none was recognised,
- `ok`: `true` when the exit code is 0,
- `exit_code`: the exit code.

Beside these it has the result: `scene` and `diagnostics` for `validate`, `stills` for `still`,
`render` and `output` for `render`, `width`, `height`, `fps`, `frames` and `digest` for `hash`,
`check` for `check`. An invalid scene (exit code 1) gives `diagnostics` and no result. A command
that could not do its work (exit code 2 or 3) gives no result but an `error`:

```text
$ flatshade still scenes/hydraulic-press.json --at 2.8 --out out/still.png --json
{
  "command": "still",
  "error": {
    "kind": "output",
    "message": "cannot write out/still.png: the directory out does not exist"
  },
  "exit_code": 2,
  "ok": false
}
```

`kind` is `usage` (bad or missing arguments), `input` (the scene or a font cannot be read, or the
font file is not a font), `output` (a result cannot be written) or `internal` (exit code 3). The
line on standard error is printed in this case too.

Keys are in snake_case. Times and other measured numbers are rounded to six decimals. The document
goes to standard output, except for `render --raw`, where standard output carries the frames: its
document goes to standard error, and is then the only thing printed there.

## The scene format: flatshade/0.0

A scene is one JSON object. Unknown keys and duplicate keys are errors everywhere.
`scenes/hydraulic-press.json` is a complete example; this is a small one:

```json
{
  "format": "flatshade/0.0",
  "meta": { "width": 1080, "height": 1920, "duration": 2.0, "fps": 30 },
  "style": { "background": "#eaf2f8", "outline": { "color": "#111111", "px": 2.5 } },
  "camera": { "fov": 28, "position": [30, 20, 60], "target": [0, 4, 0], "near": 1, "far": 500 },
  "objects": [
    { "id": "block", "type": "prism", "z": [0, -6], "fill": "#c9ced6", "sideFill": "#aab2bd",
      "profile": [[-5, 0], [5, 0], [5, 8], [-5, 8]] },
    { "id": "push", "type": "arrow", "z": 0.4, "from": [0, 16], "to": [0, 9],
      "width": 1.2, "headWidth": 3.2, "headLength": 2.6, "fill": "#5b21b6" }
  ],
  "timeline": [
    { "do": "grow-arrow", "target": "push", "at": 0.2, "dur": 0.5 },
    { "do": "morph-profile", "target": "block", "at": 0.7, "dur": 0.8,
      "to": [[-5, 0], [5, 0], [5, 5], [-5, 5]] },
    { "do": "tween", "target": "push", "prop": "to", "to": [0, 6], "at": 0.7, "dur": 0.8 }
  ]
}
```

| Key | Required | Value |
|---|---|---|
| `format` | yes | The string `"flatshade/0.0"`. |
| `meta` | yes | `width` and `height` in pixels (whole numbers, 1 to 4096; any size works, not only multiples of 8), `duration` in seconds (above 0, at most 3600), `fps` (above 0, at most 240). |
| `style` | yes | `background` colour, and `outline` with `color` and `px` (line width, 0.5 to 8). |
| `camera` | yes | `fov` (vertical, degrees, 1 to 170), `position` and `target` as `[x, y, z]`, optional `near` (default 1) and `far` (default 5000). Up is +y. |
| `objects` | yes | Array of objects, drawn as described below. |
| `timeline` | no | Array of events. |
| `captions` | no | A caption style and a list of chunks. |

World coordinates: x to the right, y up, z toward the viewer. Colours are `#rgb`, `#rrggbb` or
`#rrggbbaa`; only a shadow colour may be less than fully opaque.

### Objects

Every object has an `id` (1 to 64 characters from `A-Z a-z 0-9 _ . -`, unique, not `camera` or
`captions`) and a `type`.

| Type | Keys |
|---|---|
| `prism` | `profile`: 3 to 256 `[x, y]` points, in order around an outline that does not cross itself (see below); `z`: `[front, back]`; `fill`; optional `sideFill` (sides and back), `layer`, `outline`, `opacity`. The profile is extruded along z. |
| `polygon` | `profile`; `z`: one number; `fill`; optional `layer`, `outline`, `opacity`. A flat shape, visible from both sides. |
| `cylinder` | `base`: `[x, y, z]`, the centre of the bottom; `radiusTop` (0 gives a cone); `radiusBottom`; `height`; `fill`; optional `segments` (3 to 256, default 32), `outline`. |
| `arrow` | `from` and `to`: `[x, y]`; `width`, `headWidth`, `headLength`; `fill`; optional `z` (default 0), `grow` (0 to 1, default 1), `layer`, `outline`, `opacity`. A flat arrow in the plane z. |
| `label` | `text` (may contain `\n`); `pos`: `[x, y]` as fractions of the frame, the centre of the text; `font`: `family`, `weight`, `size` in pixels; `fill`; `stroke`; `strokePx`; optional `letterSpacing`, `scale` (default 1), `shadow`: `color`, `blur`, `dy`. |

A profile may list its points clockwise or counter-clockwise. Its outline must not cross itself,
and must not touch itself in a way that leaves it unfillable: passing through one of its own
points, going round twice, or pinching two parts together at one point (FS0109). Repeating a point
directly after itself is fine, and so is a profile squashed flat, which is how a morph makes a part
appear or vanish. A hole therefore needs a slit of some width from the outline to the hole, or
separate objects around it.

`layer` (a whole number from -16 to 16, default 0) pulls an object slightly toward the camera so
that a shape lying on a face of another object is drawn over it. `outline` (default true) can be
switched off for such decals. `opacity` (0 to 1, default 1) makes an object translucent. Objects
with `outline: false` or an opacity below 1 are painted over the opaque scene; where several of
them cover the same spot only the last in file order is kept.

Text is drawn in screen space, on top of everything. A font is found by exact family and weight
among the loaded fonts (Poppins 600 and 800 are built in; `--font` adds more). There is no fallback
font, and a character without a glyph is an error (FS0302), not a box.

The built-in Poppins covers Latin text with the accented letters of most European languages. It has
no glyph for:

- Greek letters, except π. The micro sign µ (U+00B5), the ohm sign Ω (U+2126) and the
  increment sign ∆ (U+2206) are there; the Greek letters they look like, μ (U+03BC),
  Ω (U+03A9) and Δ (U+0394), are not;
- arrows such as →;
- subscript digits such as ₂, and superscripts other than ¹ ² ³;
- several Vietnamese letters, among them ư, ơ, ả and ệ;
- Cyrillic, Chinese, Japanese and Korean;
- emoji.

Text is not composed either: an accented letter written as a letter followed by a combining mark
(decomposed text) is rejected even though the font has the letter. Write the precomposed letter.
For any of the above, load a font that covers it with `--font`.

### Timeline

Every event has `do`, `at` (start, seconds, before the end of the scene), `dur` (length, seconds,
may be 0) and an optional `ease`: `linear`, `inQuad`, `outQuad`, `inOutQuad`, `inCubic`, `outCubic`, `inOutCubic`, `outBack`.

| `do` | Other keys | Effect |
|---|---|---|
| `tween` | `target`, `prop`, `to`, optional `from` | Animates one property of one object. |
| `morph-profile` | `target`, `to` | Moves every vertex of a prism's or polygon's profile to a new profile with the same number of vertices. |
| `grow-arrow` | `target` | Grows an arrow from its tail: `grow` from 0 to 1. |
| `pop-label` | `target` | Pops a label in: `scale` from 0 to 1, overshooting slightly by default. |
| `camera-move` | `to` with any of `position`, `target`, `fov` | Moves the camera. |

Properties a `tween` can animate: `profile`, `opacity`, `fill` on a prism or polygon; `base`,
`height`, `radiusTop`, `radiusBottom`, `fill` on a cylinder; `grow`, `opacity`, `from`, `to`, `fill`
on an arrow; `scale`, `pos` on a label.

Two events may not animate the same property of the same object at overlapping times; one may
start exactly when the other ends. Before its first event a property has that event's `from` when
one is given (so an arrow with a `grow-arrow` event is invisible until then), otherwise the
object's own value. A later event without `from` starts from where the one before it ended.

There are no loops, variables or macros: something repeated five times is written five times.

### Captions

```json
{
  "style": {
    "font": { "family": "Poppins", "weight": 600, "size": 92 },
    "fill": "#ffffff", "stroke": "#161616", "strokePx": 5, "y": 0.87,
    "shadow": { "color": "#00000073", "blur": 10, "dy": 4 },
    "pop": { "from": 0.7, "dur": 0.05 }
  },
  "chunks": [
    { "words": [{ "text": "small", "start": 0.20 }, { "text": "push", "start": 0.55 }], "end": 1.05 }
  ]
}
```

A chunk is one line, centred at the height `y` (a fraction of the frame). It is shown from the
start of its first word until `end`; each word appears at its own `start`, and the line does not
shift when a word appears. Words must be in time order and chunks must not overlap. `shadow` and
`pop` (the scale a word starts at and how long it takes to reach full size) are optional.

A word starts between 0 and 3600 seconds, the longest a scene can be; a later start is rejected
(FS0103) with the hint that a scene lasts at most 3600 s. A chunk must start before the scene's
last frame, which shows the time `(frames - 1) / fps`: a chunk that starts at or after that time
would be seen for one frame or not at all, and is rejected (FS0304). In a scene of a single frame
a chunk starts at 0. The `end` of a chunk may lie after the end of the scene, by any amount; the
chunk is then shown until the scene ends.

## The scene format: flatshade/0.1

`"flatshade/0.1"` is `flatshade/0.0` plus optional keys for a look that needs a GPU: gradient fills,
`emit`, `soft`, an outline written per object, and the object type `group` with the `parent` key
(rigid transforms, below). Every other rule is the same, and the loader is as strict as before. A
0.0 scene renders to the same bytes as ever, and the 0.1 keys in a scene that says `flatshade/0.0`
are rejected (FS0003 for `emit`, `soft` and `parent`, FS0005 for an outline object, FS0102 for a
gradient, FS0107 for the type `group`): an old file cannot drift into new meaning.

| Key | On | Value |
|---|---|---|
| `fill` as a paint | `prism`, `polygon`, `arrow` | An object instead of a colour: either `linear` with `from` and `to` (`[x, y]` in the object's plane, which is world x and y) or `radial` with `center` (`[x, y]`) and `radius` (above 0), and `stops`: 2 to 6 pairs `[offset, colour]`, offsets from 0 to 1 that never decrease, colours opaque (FS0111 otherwise). Before the first stop and after the last the ramp keeps that stop's colour. A prism's gradient paints its front face; its sides and back keep `sideFill`, or the paint's mean when there is none. A `cylinder` has no plane to measure a gradient in and keeps a plain colour. |
| `emit` | `prism`, `polygon`, `cylinder`, `arrow` | 0 to 1, default 0: how much the object feeds a glow or bloom pass. |
| `soft` | the same | 0 to 64, default 0: edge feather in pixels, at the scene's own size. |
| `outline` as an object | the same | `{"color": "#rrggbb", "px": 0.5 to 8}` instead of `true` or `false`: this object's own outline colour and width. |

A `tween` of `fill` may animate between two paints of the same shape (`linear` or `radial`) and the
same number of stops: the points, the radius, and every offset and colour are interpolated. Any other
pairing (a colour and a paint, two shapes, two stop counts) is FS0202. `emit`, `soft` and `outline`
are not animated.

### Groups

A `group` moves, turns and scales other objects as one rigid part. It has no geometry, draws
nothing and is not an entity (it has no id in the id buffer and no line in `check`); its members
are. Its id shares the namespace of the objects, so a timeline event can aim at it.

| Key | Value |
|---|---|
| `id`, `type: "group"` | As for any object. |
| `pivot` | `[x, y, z]`, required: the point in the group's own space that scaling and rotation keep fixed. |
| `translate` | `[x, y, z]`, default `[0, 0, 0]`. |
| `rotate` | Degrees about the z axis through the pivot, default 0, from -36000 to 36000. Positive turns counter-clockwise as seen from the camera side (+z). |
| `scale` | Uniform, 0 to 100, default 1. A scale of 0 collapses the members to nothing, so they are not drawn (and `check` reports a member that is never drawn). |
| `parent` | On any object except a label, and on a group: the id of the group it follows. |

A point of a member goes through its group's transform in this order: scale about the pivot, rotate
about the pivot, translate. A group with a `parent` is itself moved by its parent, so a chain applies
innermost first: the member's own group, then that group's parent, and so on. Chains are at most 4
groups deep and have no cycle; a `parent` that is not the id of a group, a cycle and a chain that
is too deep are FS0113. A label cannot have a `parent`, because text is placed in screen space and
no group moves it (FS0114). Only rotation about z exists: the look is 2.5D, and the pivot's z
matters only for `scale`, which is uniform in all three axes.

`tween` animates `translate`, `rotate` and `scale` of a group. A rotation interpolates its angle, so
a quarter turn in a second passes through 45 degrees at half a second with its corners on a circle
around the pivot, not on the chord. A `scale` of 0 is allowed, so that a part can vanish and
reappear.

The transform is applied to the vertices before projection, in the one code path the CPU renderer
and the geometry export share, so both draw it and `check` sees it. A gradient stays attached to
its object: `u` and `v` of the export are the object's own plane, not the moved one. A member's
`outline` width is not scaled.

### How flatshade draws a 0.1 scene

flatshade has no gradients, glow or feathering. It draws a 0.1 scene so that everything still
renders, validates, checks and gives an id buffer, and the pixels do not pretend to be more than
they are:

- A gradient is drawn as one colour: the mean of its ramp over offsets 0 to 1, weighted by the
  spacing of the stops (a ramp flat before the first stop and after the last), rounded to a whole
  sRGB level.
- `emit` and `soft` are accepted and ignored.
- An outline written on one object is drawn with the scene's outline, as `true`.

So a 0.1 scene with a gradient renders exactly like the 0.0 scene in which the gradient is written
as its mean colour and the other keys are left out. A renderer that can draw the keys, such as a
GPU backend, reads them from the geometry export below.

`packages/flatshade-gl` is such a renderer: it loads the same scene through the WebAssembly build of this crate, so the triangles
are flatshade's own, and draws the gradients, `emit` and `soft` in headless Chrome on a Mac GPU. Its output is its own, not
flatshade's bytes; `flatshade` stays the default, runs everywhere and keeps the frame hashes the CI compares across systems.

### Geometry export

`frame_geometry(&scene, t, &GeometryOptions)` returns the projected, clipped, depth-biased
triangles of one frame without rasterising them, and `GeometryExporter` does the same into reused
buffers. It runs the code `render_frame` draws from, so both agree on what is in a frame: the
loader and its diagnostics, the timeline at time `t`, the meshes, the clipping at the near plane and
the layer depth bias. The result, a `FrameGeometry`:

- `vertices`: `f32`, six per vertex and three vertices per triangle: `x`, `y` in pixels (y down),
  `z` NDC depth with the layer bias applied (smaller is nearer), `w` distance along the view
  direction (for perspective-correct interpolation), and `u`, `v` the world x and y of the vertex,
  which is where a gradient is measured;
- `triangle_faces` and `faces`: the face of each triangle, and per face its entity, colour, alpha,
  whether it is on the overlay plane and its paint. Opaque triangles come first, then the overlay
  triangles in file order; `face_words()` packs the table into `u32` words;
- `entities`: per object (and the captions) its `id`, kind, whether it is in the frame, `outline`,
  its own outline style, `emit` and `soft`. Entity `n` is value `n + 1` of the id buffer. Labels and
  captions have no triangles: text is not part of the geometry and is drawn by the CPU renderer;
- `paints`: the gradients of the frame, as evaluated at `t`;
- the background and scene outline, with `soft` and outline widths already scaled to the frame
  size, as `render_frame` scales them.

Where flatshade keeps only one translucent layer per sample, the triangles of every translucent
object are in the export in file order, and a renderer may blend all of them.

The export has no history: a time asked for after another gives the same result as asked for first.
`tables_json()` gives everything but the triangles and the face table as JSON.

### WebAssembly

The crate `flatshade-wasm` wraps the export for a page: `load(json)` returns a handle or throws the
diagnostics as a JSON array, and `handle.geometry(t, width, height)` fills buffers that
`vertices()`, `triangle_faces()`, `face_words()` and `tables_json()` return. Build it with the
`wasm-bindgen` command line tool of exactly the version of the `wasm-bindgen` crate in
`crates/flatshade-wasm/Cargo.toml`:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo build -p flatshade-wasm --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir pkg target/wasm32-unknown-unknown/release/flatshade_wasm.wasm
node crates/flatshade-wasm/tests/smoke.mjs   # wasm geometry equals the native digests
```

## Diagnostics

Codes are stable. `FS00xx` is about JSON and structure, `FS01xx` about values, `FS02xx` about the
timeline, `FS03xx` about text, `FS04xx` about limits, `FS05xx` are findings of `check`. Every
problem is reported; the "did you mean" hints stop after a while in a very large file with very
many mistakes.

In a printed line, a control character, a line break or an invisible character from the file is
written as `\u{...}`; the JSON document carries the values as they are.

| Code | Meaning |
|---|---|
| FS0001 | Not valid JSON. |
| FS0002 | The same key appears twice in one object. |
| FS0003 | A key the format does not define. |
| FS0004 | A required key is missing. |
| FS0005 | A value has the wrong JSON type or shape. |
| FS0101 | `format` is neither `"flatshade/0.0"` nor `"flatshade/0.1"`. |
| FS0102 | A colour is not `#rgb`, `#rrggbb` or `#rrggbbaa`. |
| FS0103 | A number is outside its allowed range. |
| FS0104 | Frame width or height is not a whole number from 1 to 4096. |
| FS0105 | Two objects share an id. |
| FS0106 | An id is empty, reserved or uses other characters than `A-Z a-z 0-9 _ . -`. |
| FS0107 | An object type the format does not define. |
| FS0108 | A profile has fewer than 3 or more than 256 vertices. |
| FS0109 | A profile crosses itself, or touches itself so that it cannot be filled. |
| FS0110 | The camera position equals its target, or `far` is not beyond `near`. |
| FS0111 | A colour carries transparency where only opaque colours are supported. |
| FS0112 | An arrow, cylinder or prism has no extent. |
| FS0113 | A `parent` that names no group, a cycle of groups, or groups nested deeper than 4. |
| FS0114 | A label with a `parent`. |
| FS0201 | A timeline event names an object that does not exist. |
| FS0202 | A property that cannot be animated on that kind of object. |
| FS0203 | An easing name the format does not define. |
| FS0204 | A morph target whose vertex count differs from the object's profile. |
| FS0205 | Two events animate the same property of the same object at overlapping times. |
| FS0206 | A timeline verb the format does not define, or one used on the wrong kind of object. |
| FS0207 | An event starts after the scene has ended. |
| FS0301 | A font family and weight that is not loaded. |
| FS0302 | A character with no glyph in the chosen font. |
| FS0303 | The scene contains text but the library was built without text support. |
| FS0304 | Caption words or chunks are empty, out of order or overlapping, or a chunk starts too late. |
| FS0401 | More than 65535 faces in one scene. |

## Library

```rust
use flatshade::{check, render_frame, CheckOptions, FontSet, RenderOptions, Scene};

let text = std::fs::read_to_string("scenes/hydraulic-press.json").unwrap();

// Parse and validate once. An invalid scene gives every problem found, as diagnostics.
let scene = match Scene::from_json(&text, &FontSet::bundled()) {
    Ok(scene) => scene,
    Err(diagnostics) => {
        for d in &diagnostics {
            eprintln!("{d}");
        }
        return;
    }
};

// A frame is a pure function of (scene, time, options).
let options = RenderOptions { size: Some((270, 480)), ..RenderOptions::default() };
let frame = render_frame(&scene, 1.9, &options);
assert_eq!(frame.rgba.len(), 270 * 480 * 4);

// Besides the pixels, a frame says which entity is on top of each pixel.
assert!(frame.pixels_of("fluid").unwrap() > 0);

// The layout check sweeps the whole timeline.
let report = check(&scene, &CheckOptions { size: Some((270, 480)), ..CheckOptions::default() });
assert_eq!(report.errors(), 0);
```

To render many frames, keep one `Renderer` per thread and call `Renderer::render`; it reuses its
buffers and gives the same bytes as `render_frame`. `render_in_order` does that for a whole scene:
it renders every frame on a number of threads and hands the frames on in frame order, and
`FrameRate` says which time a frame shows (`index * den / num`, the arithmetic of the `render` and
`hash` commands). Nothing else in the library starts a thread, and the library reads no clock and
no file.

`frame_geometry` and `GeometryExporter` give the triangles of a frame without drawing them (see
"Geometry export").

Also in the library: `Overlay` and `Fade`, the text of a scene over frames drawn elsewhere;
`Renderer::render_ids` and `ids_in_order`, entity ids without the pictures; `EXAMPLE_SCENE`, the text of `scenes/hydraulic-press.json`;
`BUNDLED_FONT_LICENCE`, the licence text of the built-in fonts; and `Display` for a `Finding`,
which gives the line `flatshade check` prints for it.

The loader does not work when the `arbitrary_precision` feature of `serde_json` is switched on
anywhere in the same build: every number of a scene is then reported as FS0005. Cargo builds one
`serde_json` for a whole program, so the feature can come from another dependency.

Cargo features, all on by default: `text` (labels and captions; without it a scene that contains
text is rejected at load), `bundled-fonts` (`FontSet::bundled()` and `BUNDLED_FONT_LICENCE`), `cli`
(the `flatshade` command).
The library without `cli` builds for WebAssembly:

```sh
cargo build -p flatshade --lib --no-default-features --features text,bundled-fonts --target wasm32-unknown-unknown
```

On a target without threads, ask `render_in_order` for one thread: it then renders on the calling
thread and starts none.

## Determinism

The same scene, time and options give the same bytes. Coverage and blending are integer
arithmetic, trigonometry comes from the `libm` crate rather than the platform's maths library, and
nothing is remembered between frames. The test suite checks, on the machine it runs on, that frame
hashes are identical for 1, 2, 3 and 4 threads, across runs, whatever was rendered before, and
equal to hashes committed in the repository.

Identical frames across operating systems and processor families are the intent. The repository's
CI compares the `hash` output of the example scene on Linux (x86-64 and ARM), macOS and Windows;
nothing beyond that scene has been compared. Encoded video is outside this crate.

## What it does not do yet

- No video encoding and no audio. `render --raw` is meant to be piped into an encoder.
- No named states, particles or fluids. Objects can follow a group (format 0.1), which moves and
  rotates about z and scales them rigidly, but there is no 3D rotation, shear or follow-a-path.
- No textures, lighting or shadows on objects. Gradients, glow and feathering are format 0.1 keys
  that this renderer draws in a degraded way (see above); outlines have one width and one colour
  per scene.
- One translucent layer per sample: where two translucent objects overlap, only one is blended.
- Two faces that overlap in the same plane and layer flicker in a blocky pattern. Give one of them
  a higher `layer`.
- Text is one font per label, with explicit line breaks only. No fallback fonts and no colour
  emoji. Only left-to-right Latin text has been tried.
- A morph is only checked at its ends: a profile that crosses itself halfway through is drawn as
  far as it can be triangulated.
- Sizes are absolute. A profile with an area under 0.000001 square units counts as squashed flat
  and is not drawn, and the near plane cannot be closer than 0.001 units: choose units in which
  parts measure at least a hundredth of a unit.
- Outlines wider than 8.5 pixels (see the options above).
- A triangle that crosses the near plane is clipped, but nothing is clipped at the far plane.
- The adaptive antialiasing mode is experimental and can break outlines.
- The layout check is experimental; its blind spots are listed above.
- Meshes are rebuilt for every frame. Scenes with thousands of objects render slowly.
- Text shaping uses `rustybuzz` and `ttf-parser`, which their maintainers have declared
  unmaintained (RUSTSEC-2026-0206, RUSTSEC-2026-0192). A move to a maintained shaper is planned;
  it will change text pixels and so the frame hashes.

## Fonts and licences

The code is licensed under MIT or Apache-2.0, at your option. The crate also ships and embeds
Poppins SemiBold and ExtraBold, which are distributed under the SIL Open Font License 1.1; the
licence text is in `fonts/OFL.txt`. The crate's licence expression is therefore
`(MIT OR Apache-2.0) AND OFL-1.1`.

A built `flatshade` binary contains the two fonts and their licence text: `flatshade --licences`
prints it. A program that uses the library with the `bundled-fonts` feature contains the fonts as
well; the text is the constant `BUNDLED_FONT_LICENCE`.
