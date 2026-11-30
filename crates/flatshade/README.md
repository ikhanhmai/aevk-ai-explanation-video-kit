# flatshade

Declarative scenes to deterministic flat-shaded cutaway animation on the CPU, with layout checks.

**Status: pre-release; formats and flags will change.**

flatshade is a small CPU renderer for one look: flat unlit colour, thin dark outlines and crisp
text. A scene is a JSON file: objects, a timeline of events, and captions. The scene is parsed and
validated once; after that every frame is a pure function of the scene and a time. There is no GPU,
no browser and no state carried from one frame to the next.

It is a library and a command, `flatshade`. It writes PNG files or raw RGBA frames. It does not
encode video.

## Install from source

From a clone of the repository:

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

Every command takes `--json` (print one JSON document instead of text), `--font <file>` (also load
that font file; repeatable) and `--help` (print help and do nothing else). A bare `--` ends the
options: what follows is the scene file even if its name starts with a dash. File names and options
must be valid Unicode.

### validate

Loads the scene strictly and prints every problem it finds, not only the first. Renders nothing.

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
expected and, where there is an obvious one, a hint. With `--json`:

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
      "pointer": "/objects/1/fill"
    }
  ],
  "ok": false
}
```

### still

Writes one PNG per time. `--out` is a directory, or a `.png` file when one time is given. In a
directory the files are named after the time with three decimals, so two times closer than 0.001 s
are refused rather than written over each other.

```text
$ flatshade still scenes/hydraulic-press.json --at 0.5,3.3,5.8 --out stills
stills/still_0.500.png  t=0.5  1080x1920  sha256 79e89ffa6ccfc3fb36e5964c303a259d59fc4cc0e9da052db5535e0d00d72853
stills/still_3.300.png  t=3.3  1080x1920  sha256 c0da5b036269c91884291ce9215467254620720d825160c01031bd436b9e870a
stills/still_5.800.png  t=5.8  1080x1920  sha256 aa24105974982c79ddad9696eed7096c10a26c0d9e21d42777e4fc44b06a7731
```

The hash is the SHA-256 of the frame's RGBA bytes, not of the PNG file.

### render

Renders every frame of the scene, in parallel, and writes them in order: PNG files into a
directory, or raw RGBA on standard output.

```text
$ flatshade render scenes/hydraulic-press.json --out frames
180 frames of 1080x1920 at 30 fps written to frames (frame_000000.png to frame_000179.png)
```

With `--raw` each frame is `width * height * 4` bytes, rows top to bottom, and the summary goes to
standard error. Encoding is left to another program; for example, with ffmpeg installed:

```text
$ flatshade render scenes/hydraulic-press.json --raw | \
    ffmpeg -hide_banner -loglevel error -f rawvideo -pix_fmt rgba -s 1080x1920 -r 30 -i - \
           -c:v libx264 -pix_fmt yuv420p -y press.mp4
180 frames of 1080x1920 RGBA at 30 fps written to standard output
```

Options: `--fps <n|n/d>` (default: the scene's own; for example `29.97` or `30000/1001`),
`--threads <n>` (default: one per CPU). Frame `i` shows the time `i / fps`; the number of frames is
`duration * fps`, rounded.

`render --out` refuses a directory that already holds frames with a higher number than it would
write, so that frames of two renders are never mixed.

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
entity owns which pixels. Exit code 1 when it reports an error.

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

What it does not catch:

- Anything shorter than `step * persist` seconds, and anything between two samples.
- Whether the picture means what you intended: it does not know which object is the subject of a
  shot, so a label or a wall in front of the subject is not reported.
- Contrast and legibility: white text on a white object, text too small to read.
- Arrows overlapping arrows, and scenery leaving the frame (scenery is allowed to bleed).
- Objects that are less than half opaque: they never own pixels, so they are neither "hidden" nor
  "visible" while faded.
- Slivers thinner than a pixel: the check renders with one sample per pixel.
- A caption line too wide for the frame is only seen while that caption is on screen at a sampled
  time.
- Captions against the audio they belong to: the check never sees the audio.

### hash

Prints one line per frame, `<frame index> <SHA-256 of the frame's RGBA bytes>`, and a final
`digest` line over all frame hashes. Equal output means equal pixels, so the output of two machines
can be compared with `diff`.

```text
$ flatshade hash scenes/hydraulic-press.json --scale 0.125 | tail -3
000178 d04d7038595166f633addfa664d8ff4d03d29937d6e38f2d21072a7c860e57ad
000179 514068453193a45a7bf277a18472474874bf6b37f74b83d261e5e11cac563dee
digest 0974535e960373a9ff096e0aa5576ef89be15f2347f503a1918f58ba90136393
```

`tests/golden/hydraulic-press-135x240.txt` holds the full output of that command and is checked by
the test suite.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | Success. |
| 1 | The scene is invalid (any command), or `check` reported an error. |
| 2 | Usage or environment problem: bad flag or value, missing or unreadable file, output that cannot be written. |
| 3 | Internal error. This is a bug. |

With `--json` every command prints one JSON document with the keys `command` and `ok`, plus
`diagnostics` for an invalid scene or `error` for a usage problem. It goes to standard output,
except for `render --raw`, where standard output carries the frames and the document goes to
standard error. Files are written under a temporary name and renamed into place.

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
font, and a character without a glyph is an error, not a box.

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

## Diagnostics

Codes are stable. `FS00xx` is about JSON and structure, `FS01xx` about values, `FS02xx` about the
timeline, `FS03xx` about text, `FS04xx` about limits, `FS05xx` are findings of `check`. Every
problem is reported; the "did you mean" hints stop after a while in a very large file with very
many mistakes.

| Code | Meaning |
|---|---|
| FS0001 | Not valid JSON. |
| FS0002 | The same key appears twice in one object. |
| FS0003 | A key the format does not define. |
| FS0004 | A required key is missing. |
| FS0005 | A value has the wrong JSON type or shape. |
| FS0101 | `format` is not `"flatshade/0.0"`. |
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
| FS0304 | Caption words or chunks are empty, out of order or overlapping. |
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
buffers and gives the same bytes as `render_frame`. The library has no threads, clocks or file
access of its own.

Cargo features, all on by default: `text` (labels and captions; without it a scene that contains
text is rejected at load), `bundled-fonts` (`FontSet::bundled()`), `cli` (the `flatshade` command).
The library without `cli` builds for WebAssembly:

```sh
cargo build -p flatshade --lib --no-default-features --features text,bundled-fonts --target wasm32-unknown-unknown
```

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
- No object hierarchy, attachment of one object to another, named states, particles or fluids.
- No gradients, textures, lighting or shadows on objects. Outlines have one width and one colour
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
`(MIT OR Apache-2.0) AND OFL-1.1`. If you pass a built binary on, pass `fonts/OFL.txt` on with it.
