# flatshade-gl

A GPU player for [flatshade](../../crates/flatshade) scenes. It runs in headless Chrome on a Metal GPU,
asks `flatshade-wasm` for the triangles of a frame, shades them with the paints, outlines, soft edges,
haze, light, bloom, grade, palette and grain that a *look* file asks for, and writes PNGs or prints hashes. It never
interprets a scene itself, so the loader, the timeline and the diagnostics are flatshade's own.

No house look lives here: a look is data the caller supplies. Text is not drawn: labels and captions
are flatshade's, composited by the caller.

## What it needs, and what it promises

- **A Mac with a GPU.** The frames are drawn by Metal through ANGLE in Chrome for Testing. Linux and Windows machines,
  and any machine without a hardware GPU, are not supported: the driver refuses a software rasteriser (SwiftShader,
  llvmpipe, lavapipe) unless `--allow-software` is given, and then the frames are close to the GPU's but not equal
  (see "Software rendering" below). Node 22 or newer, Chrome for Testing as pinned in `package.json` (downloaded by
  `npm run install-chrome`, never bundled), and for a film the `ffmpeg` that encodes the raw frames.
- **Determinism has a scope.** On one machine, with the pinned Chrome and the same GPU driver, a frame is the same
  bytes whatever was drawn before it: forward, reverse and shuffled renders hash equal, and `verify-order` checks it.
  Across machines, drivers or Chrome builds the bytes can differ and the claim becomes a similarity one: the same
  picture to within a PSNR you measure (a pipeline can pin a PSNR floor, say 50 dB, and record a written cause whenever it
  accepts a difference). A golden frame belongs to one Chrome, one GPU string, one three.js, one geometry module and one look.
- **It is not part of the "one binary" path.** `flatshade` alone, on any machine and operating system, renders a
  scene to the same bytes everywhere (CI compares frame hashes on four systems). `flatshade-gl` is a second, opt-in
  renderer for scenes in format `flatshade/0.1` that want gradients, glow and soft edges; a project opts in with
  one line of its own configuration, and without that line nothing in this package runs.
- **A scene the player can hold.** The player's tables have a fixed size: at most 16,384 objects (the captions count
  as one), and in one frame at most 262,144 triangles, 65,536 faces and 1,024 gradients. Every frame carries every
  object, so a scene with more objects is refused when it loads, before a frame is drawn, by every command (exit 1,
  diagnostic `FSGL0001` at `/objects`): `the scene has 16385 objects; the GL player holds at most 16384`. Leave out
  the objects that are never on screen (`flatshade check` finds them) or split the scene. A frame over one of the other
  limits is refused when it is drawn, as an invalid scene too (`render` exit 1), with the count and the limit.
- **What CI covers.** The look schema, the PNG codec, the report document, the frame sampling and the `reap` logic
  run on Linux with no GPU. The GPU tests run on a Mac (`npm test`), and the CI has no Mac GPU runner for them.

```text
flatshade-gl still <scene.json> [--look look.json] --at t1,t2 --out dir|file.png [--ids] [--size WxH]
                    [--view final|colour|light|emit|depth|ids|presnap]
flatshade-gl hash  <scene.json> [--look look.json] [--order forward|reverse|shuffle|neighbour] [--frames a-b] [--size WxH]
flatshade-gl render <scene.json> [--look look.json] --raw [--frames a:b] [--chrome path] [--timeout-frame S]
                    [--reload-every N] [--expect-gpu REGEX] [--allow-software] [--json-report F] [--hashes F]
                    [--art-size | --packed] [--png-capture]
flatshade-gl render-parts <parts.json> [--look look.json] [--wait S] [the options of render for the browser and the page]
flatshade-gl verify-order <scene.json> [--look look.json] [--sample N]
flatshade-gl reap [--dry-run]
```

- `still` writes `still_<t>.png` per time (three decimals, as `flatshade still`) and prints the path, the time, the
  size and the SHA-256 of the frame's RGBA bytes. `--ids` also writes `still_<t>.ids.png` (entity numbers, indexed
  8-bit up to 255 entities, 16-bit grey above) and `.ids.json` (with the pixels each entity owns), from the GL id
  pass at the look's supersampling, or at the grid size for a look with a `grid`.
- `--view` writes a view of the frame instead of the picture, for a look-round sheet: `colour` (the scene's own colours,
  before any pass), `light` (the light pass alone, as it would light a white surface; the look needs a `light`
  section that lights something, else exit 1), `emit` (the emit mask), `depth` (near is light), `ids` (one colour
  per object), `presnap` (the frame as it enters the palette snap) and `final` (the default). The views have no grain
  or vignette. `--ids` is separate: it writes the numbers of the entities.
- `hash` prints `<frame index> <sha256>` per frame and a final `digest` line, the layout of `flatshade hash`. The
  frames are drawn in the order asked for and printed in frame order, so equal output for `forward` and `reverse` shows
  that a frame does not depend on the ones drawn before it. `neighbour` draws each frame straight after the frame
  before it.
- `--size` renders at another size; lengths the scene gives in pixels scale by the change in height, as in flatshade.
- Exit codes: 0 done, 1 the scene, the look or the GPU was refused or rendering failed (the scene's diagnostics, or
  the look's pointers, are printed), 2 bad usage.

## The capture driver: `render`, `render-parts`, `verify-order`, `reap`

`render` draws every frame of a scene in one pinned browser and writes raw RGBA to standard output: `frames *
width * height * 4` bytes in frame order and nothing else, the contract of `flatshade render --raw`, so an encoder
reads it from a pipe. Standard error carries progress lines and ends with one JSON report. The command writes no
file except `--json-report` and `--hashes`; write the video to a `.part` file and rename it on success.

```sh
flatshade-gl render scene.json --look look.json --raw 2>report.log | ffmpeg -f rawvideo -pix_fmt rgba -s 1080x1920 -r 30 -i - out.mp4
```

| Exit | Meaning |
|---|---|
| 0 | Every frame was written. |
| 1 | The scene or look is invalid (the diagnostics are printed and are in the report), or the scene is more than the player holds. |
| 2 | The environment failed: no usable GPU, a renderer that does not match `--expect-gpu` or is a software rasteriser, Chrome missing or not the pinned version, the sentinel frame differs from its golden, a timeout, a lost WebGL context, a blank frame, or a closed output. |
| 3 | An internal error. |
| 64 | Bad usage. |

- **Frames.** The count is the scene's own, never a default. `--frames a:b` draws frames `a` up to but not including
  `b` (either side may be left out) and only narrows the range; frame `i` shows the time `i / fps`.
- **Browser.** The Chrome for Testing build pinned in `package.json`; another version is refused unless `--chrome`
  names an executable. The version, the GPU string, three.js, the SHA-256 of the wasm module and of the look are in
  the report.
- **GPU.** The renderer string must match `--expect-gpu` (default: an Apple GPU on Metal, in either word order) and
  SwiftShader, llvmpipe and lavapipe are refused unless `--allow-software` is given. Before the scene, a fixed
  sentinel frame (`src/sentinel-frame.json`) is drawn and its hash compared with the golden filed under the Chrome
  version and GPU string; a mismatch exits 2 and prints both hashes. A browser and GPU pair with no golden is
  reported as `unverified` with a warning. `render --print-sentinel` prints the hash to file a golden for a new
  machine.
- **Blank and lost frames.** The page asks flatshade's geometry whether any triangle reaches the frame; a frame with
  geometry in view that comes out as one colour exits 2, and so does an empty id pass on every 100th frame. A frame
  with nothing in view renders the background and is fine. A `webglcontextlost` event fails the next frame.
- **Timeouts.** Launch 30 s, scene load 30 s, `--timeout-frame` (default 10 s) for each frame of a batch, four at most,
  and `frames * 0.5 s + 60 s` for the whole run. A timeout kills the browser and exits 2.
- **Orphans.** The browser runs in its own process group with a profile directory
  `$TMPDIR/flatshade-gl-<driver pid>-<random>` and a `<dir>.pid` file. On exit, SIGINT, SIGTERM, SIGHUP, an uncaught
  error or a closed output the group gets SIGTERM, SIGKILL after 3 s, and the directory is removed. If the driver
  itself is killed with SIGKILL, `flatshade-gl reap` stops the browsers whose `--user-data-dir` starts with
  `flatshade-gl-<pid>-` and whose driver `<pid>` is no longer running, and removes their directories; it touches
  nothing else. `--dry-run` only lists them.
- **Memory.** The page is reloaded every `--reload-every` frames (default 3000; the 9,000-frame soak grew memory 3
  to 7% without a reload) and the sentinel is drawn again. A frame does not depend on history, so this changes no byte.
- **Capture path, a look with a grid.** Every output pixel is a copy of its art pixel, so the page reads the frame at the
  grid size and sends it as the change from the frame before, twenty frames a trip, each with a checksum the driver
  verifies (`src/art-frame-codec.js`). A frame whose draw inputs (vertices, faces, tables, anchors) are bit for bit those
  of the frame before is not drawn again. One such frame in sixteen is drawn after all and must equal the pixels it would
  have reused, and once in a hundred frames the small frame is compared with the whole canvas; a difference stops the
  render. `--art-size` writes the frames at the grid size, for an encoder that enlarges them itself (ffmpeg:
  `scale=W:H:flags=neighbor`). `--packed` writes them as they left the page, each as its change from the one before, for
  `flatshade overlay --packed`, which refuses a damaged one: `"FSGLPACK"`, the width, the height and the number of frames,
  then for every frame its length in words, its checksum, 1 when it is a change from an empty frame, and its words. A look
  with grain or a vignette `after_upscale` takes the path below.
- **Capture path, any other look.** Frames are drawn on the main thread and read back, and four workers POST their pixels to the
  local page server. `--png-capture` has them sent as PNGs instead, for a look with a grid too: three times as slow, and
  the same bytes, which the tests compare. Cost is in the report: `msPerFrame` is the mean over the frame loop and p50 and
  p95 over batches of frames (four, or twenty packed ones), measured between finished batches, so it includes decoding and writing.
- **Report.** One line of JSON: `exit` (code, reason, message, diagnostics), `versions`, `gpu`, `sentinel`,
  `sceneFrames`, `grid` (the look's pixel grid: `scale`, `snap`, and the internal `width` and `height`, or null), `capture` (how the frames left the browser, how many were drawn, the size written), `frames`, `wallMs`, `msPerFrame`, `reloads`, and `frameSha256` (one SHA-256 of the RGBA bytes per
  frame when `--hashes F` is given; the file `F` has `<frame> <sha256>` lines).

`render-parts <parts.json>` draws several frame ranges side by side, each in a page of its own of one browser, into files or
named pipes, as `render --packed --frames a:b` writes them. The ranges belong to parts, which may be different scenes (a film
chapter too large for one). When the picture is drawn it checks the draw order of every part with a `sample`, in two fresh
browsers, and writes the document to `check`. With `--wait S` the browser starts at once and the parts file may come up to S
seconds later. The look must have a grid. Exit codes are those of `render`, and 2 when a frame depends on the draw order.

```json
{ "parts": [{ "scene": "p1.json", "sample": 24, "check": "order.p1.json",
              "ranges": [{ "frames": [0, 900], "out": "a.pipe", "report": "a.json" }, { "frames": [900, 1712], "out": "b.pipe" }] }] }
```

`verify-order` draws `--sample N` frames (default 12, spread over the scene) forward, each from nothing kept of the frame
before, in a browser of its own; and in a second browser in reverse, shuffled with a fixed seed, and each straight after its
neighbour. For a look taken at the grid size it hashes those small frames, proves once that each is the full frame on the
canvas, and also takes every sampled frame after its neighbour the way `render` does, reuse included (`capture`).
`render-parts` adds `render`, the frames it handed over. It prints a JSON document with the hashes compared, and exits 0 when
they are identical and 2 when they are not.

## Setup

```sh
npm ci
npm run install-chrome     # Chrome for Testing, pinned in package.json; downloaded, never redistributed
npm run build-wasm         # builds crates/flatshade-wasm into wasm-pkg (needs rustup, wasm-bindgen-cli 0.2.130)
npm test
```

The browser is the full Chrome for Testing in new headless mode, not `chrome-headless-shell`, which hangs in
`getContext('webgl2')`. `FLATSHADE_GL_BROWSERS_DIR` points at an existing browser cache (default
`~/.cache/flatshade-gl/browsers`); `FLATSHADE_GL_CHROME` names an executable. A session refuses a renderer that does
not match `Metal` (`FLATSHADE_GL_RENDERER_PATTERN` changes the pattern), because a software rasteriser draws
different bytes. Every Chrome started is killed with its process group when the session closes, when the process
exits and on a signal.

## The look: `look-gl/0.1` to `look-gl/0.4`

A JSON object. Every key is optional and a pass whose key is absent is off; `{"format": "look-gl/0.1"}` renders the
plain scene. A present section, even `{}`, turns its pass on with the defaults below. Unknown keys, bad colours and
out-of-range numbers are refused at load with the JSON pointer of the key (`src/look-schema-validate.js`).

| Key | Values (default) | Pass |
|---|---|---|
| `format` | `"look-gl/0.1"`, `"look-gl/0.2"`, `"look-gl/0.3"` or `"look-gl/0.4"` (required) | |
| `ssaa` | whole number 1 to 4 (2) | The scene is drawn this many times larger on each side and averaged down. |
| `outline` | `colour` (scene's), `px` 0.5 to 8 (scene's), `scale` (1) | Lines where the face changes, in the colour and width of the object in front; an object's own outline wins over `colour` and `px`; `scale` multiplies every width. Decals without an outline draw none. |
| `haze` | `colour`, `far` (required), `near` (0), `strength` 0 to 1 (1) | Colour pulled toward `colour` with the view distance between `near` and `far`, in scene units. The background is left alone. |
| `bloom` | `threshold` (0), `strength` (0.6), `radius` 0 to 1 (0.5), `levels` 1 to 8 (5), `land` 0 to 1 (0, 0.3) | The emit mask, through a fixed mip chain of that many levels from half the output size down; `radius` mixes the wide levels in. `land`: this share of the glow is multiplied by the surface colour on pixels that do not emit, instead of added over them. |
| `key` | `direction` `[x, y]` (required, y down), `strength` -1 to 1 (0.2) | A wash across the frame: brighter by `strength` on the side the light comes from, darker on the other. |
| `grade` | `saturation` 0 to 4 (1), `curve` 2 to 16 points `[x, y]` | Saturation about luma; a piecewise-linear tone curve baked into a 256-entry table. |
| `vignette` | `strength` (0.3), `radius` (0.5), `softness` (0.6) | Darkening from `radius` to `radius + softness`, where 1 is the corner of the frame. |
| `grain` | `amount` 0 to 0.5 (0.03), `seed` (0) | Integer noise of the pixel, the frame index and the seed, added at the output size. |
| `grid` (0.2) | `scale` whole number 2 to 8 (required), `snap` `"off"`, `"group"` or `"object"` (`"group"`) | A pixel grid: every pass runs at the frame size divided by `scale`, one sample per pixel, and the last pass shows each art pixel as a `scale` x `scale` block (nearest neighbour). See below. |
| `grain`, `vignette` (0.2) | `after_upscale` true or false (false) | With a grid: run after the upscale, at output pixels, instead of at the grid size. Only with `grid`. |
| `light` (0.3) | `ambient`, `key`, `points`, `clamp`, `contact`; every part optional | Light computed from depth, position and emitters, multiplied by the surface colour. See below. |
| `palette` (0.3) | `lut` and `sha256` (required), `dither` 0 to 1 (0), `matrix` `"bayer4"` or `"bayer8"` (`"bayer4"`) | Snaps the frame to a palette, with an ordered dither between two entries of one ramp. Needs `grid`. See below. |
| `sprites` (0.4) | `{ name: { atlas, sha256, cell: [w, h], count } }`, 1 to 16 names of `a-z`, `0-9`, `_` | Texture atlases that sprite objects of the scene show. See below. |

Colours are `#rrggbb`.

`look-gl/0.2` is 0.1 plus the grid keys, the rule flatshade follows for scene formats: a 0.1 look renders to the same
bytes as ever, and the 0.2 keys in a look that says 0.1 are refused (the message names the format that has them). A
0.2 look without `grid` draws the bytes of the same look as 0.1. `look-gl/0.3` is 0.2 plus `light`, `palette` and
`bloom.land` by the same rule: a 0.3 look without them draws the bytes of the 0.2 (and so the 0.1) look, and a look
that says an earlier format and has them is refused with the format that has them named. `look-gl/0.4` is 0.3 plus
`sprites` by the same rule; without a sprite in the look the shader sources are those of 0.3, so the bytes are too.

### The pixel grid (`grid`, look-gl/0.2)

The output stays the scene size (or `--size`): the grid is internal. `scale` must divide the width and the height
(1920x1080: 3 gives a 640x360 grid, 4 a 480x270 grid), else the look is refused with exit 1; `ssaa` must be absent or
1. Text is not drawn here, so labels and captions composited by the caller stay at the output resolution.

- **Coverage.** A triangle covers an art pixel when it covers the pixel's centre; there is no antialiasing, so every
  `scale` x `scale` block of the output is one colour (unless grain or vignette run after the upscale).
- **Snap.** Before the triangles are drawn, every object is moved by the offset that puts its anchor on the grid, so
  rigid motion moves whole art pixels and a slowly moving shape does not change from frame to frame. `group`: the
  anchor is the geometry export's (`SceneHandle::anchors`): the pivot of the object's outermost group, so all objects
  of a group (nested groups too) move together, or, for an object that follows no group, the world origin on the
  object's own depth, so a camera pan moves every object of one depth alike. `object`: the top-left corner of the
  object's own triangles. `off`: no offset. Rotation and scale are not snapped, and parts at other depths still move
  apart under a camera move (that is perspective). The offset depends only on the frame.
- **Outlines.** A line is a whole number of art pixels: the object's width divided by `scale`, rounded, at least 1.
  It lies outside the nearer face, starting at the first pixel beyond the boundary; at equal depth the face drawn later
  is the nearer, so a decal without an outline draws none. An object without an outline draws none.
- **Other passes.** Feather, haze, bloom, key and grade run at the grid size (a `soft` width is divided by `scale`),
  and so do grain and vignette unless `after_upscale` says otherwise.
- **Ids.** The id pass, `still --ids` and the blank-frame check work at the grid size. The spelling is `colour` throughout the look; the scene format keeps `color`.

### Light (`light`, look-gl/0.3)

Light is computed from what the scene attachments hold, in its own pass between the soft-edge feather and the haze,
and multiplies the surface colour: `lit = colour * (ambient + key + points) * contact`. The scene's own colours stay
as drawn (the `colour` view), and the `light` view shows the light alone. Background pixels (what no object covers)
and the pixels of objects with `emit` above 0 are left as they are, so an emitter keeps its authored brightness. All
parts are pure functions of the frame; nothing is kept from the frame before. Colours are display-referred sRGB, so
the multiplication is of encoded values, as everywhere in this player.

| Part | Values | Effect |
|---|---|---|
| `ambient` | 1 to 8 bands `{ "to": depth, "level": 0..1, "tint": colour ("#ffffff") }`, `to` rising | The ambient light of a pixel is the tint times the level of the first band whose `to` is at least the pixel's view distance (the last band beyond all of them). The bands are steps, so an object that spans a band edge shows a seam: put each plane's `to` just past it. Absent: ambient is 1. |
| `key` | `direction` `[x, y, z]` (required; toward the light, y down, z toward the viewer), `strength` 0 to 4 (1), `wrap` 0 to 1 (0) | A key light: `strength * clamp((n . direction + wrap) / (1 + wrap), 0, 1)` added to the light. |
| `points` | `radius` in frame heights, above 0 to 2 (0.2), `strength` 0 to 8 (1), `steps` whole number 1 to 8 (absent: smooth), `overrides` `{ "<object id>": { "radius", "strength" } }` | One point light for each object with `emit` above 0 that has area on screen, at the area-weighted centroid of its triangles as drawn, in the object's mean colour (a gradient counts as the mean of its stops), with a smooth falloff `(1 - (d / radius)^2)^2` in screen distance, or with `steps` a stepped pool (below). At most 16 lights a frame: with more emitters those with the most `emit` times area are kept, equal ones in object order. No occlusion and no bounce: a light reaches a far plane as it reaches a near one. |
| `clamp` | above 0 to 1 | A luma ceiling for lit pixels that do not emit; anything brighter is scaled down in colour, so emitters stay the brightest thing in the frame. |
| `contact` | `strength` 0 to 1 (0.5) | A contact shade from the `soft` objects that do not emit: the light is multiplied by `1 - strength * coverage`, where the coverage is those objects' feathered shape where they are in front. Draw the shadow under an actor as a `soft` polygon in the ground's colour (so only the shade shows), or in a darker colour (then it is darkened further). It is off in a frame with no soft object in view. |

**Stepped pools.** With `points.steps` a light's falloff is rounded up to a whole step of `1 / steps` instead of
falling off smoothly, so each pool is `steps` hard bands of even light levels around its emitter, the brightest the
smooth peak and the outermost ending where the smooth pool ends; a pixel is never darker than with the smooth
falloff. On a grid the light is computed once per art pixel, so every band edge is a whole art pixel. It is off by
default, and a look without `steps` draws the bytes it drew before (the stepped code is compiled in only when asked
for). Where pools overlap their steps add up. For example, three bands from every emitter, on a 4x grid:

```json
{
  "format": "look-gl/0.3",
  "grid": { "scale": 4 },
  "light": { "ambient": [{ "to": 1000, "level": 0.5 }], "points": { "radius": 0.24, "strength": 1.1, "steps": 3 } }
}
```

**No normals.** Format 0.1 has no surface normals, so the key light cannot shade a form. The facing it uses is that of
the face's paint: a face with a linear gradient leans 45 degrees toward the brighter end of the gradient (the side
that faces the light in a shaded drawing); every other face, flat or radial, faces the viewer. So the key can show a
painted gradient and cannot round a flat shape; ambient bands and point lights carry the value structure. Normals
would be a scene format change.

### Palette snap and ordered dither (`palette`, look-gl/0.3)

`palette` needs `grid`. After the grade, every art pixel is snapped to a palette colour, on the grid, before the upscale,
so the output holds only palette colours (unless grain or vignette run after the upscale).

- **The files.** `lut` names `<name>.lut.png`, a 512 x 512 RGBA table of the 64 x 64 x 64 sRGB cube (8 x 8 tiles of 64 x 64:
  the tile is the blue cell, the pixel in it is the red and green cell; a cell of a channel value `v` is `round(v * 63 / 255)`).
  Each cell holds, in R, the nearest palette entry, in G, the nearest other entry **of the same ramp**, in B, how far the cell's
  colour lies from the first toward the second (0 to 255; at most 128, because the first is the nearer), and 255 in A. The palette
  colours are in `<name>.colours.png` beside it (N x 1, N up to 256). Paths are relative to the look file.
- **The hash.** `sha256` is the SHA-256 of the decoded pixels of both images (so a PNG written by another encoder with the same
  pixels matches). The driver refuses a palette whose hash differs from the look's (exit 1) and the pixels are part of the look
  hash in the render report, so a changed palette changes the look hash and, with it, any golden keyed by it.
- **The dither.** With `dither` 0 the first entry is taken: pure nearest. Otherwise the second entry replaces it where an ordered
  Bayer matrix (`matrix`, 4 x 4 or 8 x 8) falls below a share `u`: the table's `t` within a band of width `dither / 2` below the
  halfway point (all of 0 to 1/2 at `dither` 1, where the average colour is the input's; a smaller `dither` dithers only near
  the border between the two entries). The matrix is anchored to the art-pixel grid, so it does not move when the camera does, and
  a held shot does not change. A dither anchored to the grid reads as a screen door when the picture pans; keep `dither` low and look at it
  after encoding. All fetches are exact (`texelFetch`, no filtering).
- **Building a palette.** `node scripts/build-palette-lut.js ramps.json --out dir/name` reads
  `{ "ramps": [ { "name": "stone", "colours": ["#16161d", ...] }, ... ] }` (up to 256 colours in all, a ramp's colours in order),
  writes `dir/name.lut.png` and `dir/name.colours.png`, and prints one JSON line with the entry count and the `sha256` for the look.
  Distances are in Oklab, as integers (2^20 to the unit), and the mix is integer arithmetic, so a tie resolves to the lower palette
  index on every machine. A cell that holds a palette colour is represented by that colour, so each palette colour maps to itself;
  two palette colours in one cell are reported, and the lower index wins. The kit ships only neutral palettes, for tests
  (`test/palettes/neutral.json`) and for the example below; a film's own ramps live with the film.

### Sprite objects (`sprites`, look-gl/0.4)

A sprite is a texture atlas of equal cells and a frame index into it (`src/sprite-binding.js`). The scene format has no
bitmap object, so a sprite object is an ordinary flat polygon of the scene, a rectangle, whose id ends in the segment
`sprite-<name>-<cell>` (`"fish.turn.h07.sprite-coho-7"` shows cell 7 of the atlas `coho`). It keeps every scene rule:
its place, its depth against other objects, its group and timeline, its draw order (decals in file order), so other
objects pass in front of it or behind it. The player replaces the polygon's colour with the cell, mapped over the
polygon's box as drawn (after any grid snap), read by exact texel fetches: nearest, never filtered, scaled by its own
rule or rotated. A texel with alpha under half is dropped, so what lies behind shows through. Palette snap, light,
haze and the rest then treat its pixels as any object's. Every CPU tool still reads the scene as plain polygons.

```json
"sprites": { "coho": { "atlas": "coho.atlas.png", "sha256": "<64 hex>", "cell": [167, 97], "count": 32 } }
```

- **Atlas.** An 8-bit RGBA PNG, relative to the look file, its width and height whole multiples of `cell`, holding at
  least `count` cells row-major. `sha256` is over the decoded pixels: SHA-256 of `"atlas1"`, the width and the height
  (32-bit big endian) and the RGBA bytes (`src/sprite-atlas-assets.js`, `atlasHash`); the render report's look hash
  includes it. All atlases are stacked into one texture of at most 8192 a side.
- **Whole pixels.** On a grid, a polygon of `w x h` art pixels shows a `w x h` cell one texel an art pixel. A
  heading, a pose or any other change of picture is a change of cell on a whole frame (the scene shows one cell's
  polygon and hides the others); the player never rotates a sprite.
- **Outlines.** Draw a sprite's line into its cells (one outer line of the finished picture) and write the polygon as
  a decal (`"outline": false`). An outlined sprite object gets the look's line round its visible texels.
- **Refusals.** A scene whose sprite id names a sprite the look does not hold, or a cell beyond `count`, is refused at
  load (`FSGL0002`), and so is one with sprite ids under a look without `sprites`. A frame holds at most 1024 sprite
  objects. A sprite that emits lights the frame with its polygon's colour, not its texels.

## Example looks

A look is data the caller supplies; these are neutral starting points, not a house style.

| Look | Format | What it shows |
|---|---|---|
| [`examples/neutral-pixel.look.json`](examples/neutral-pixel.look.json) | `look-gl/0.3` | A pixel look: a 4x grid (480x270 art pixels at 1920x1080) with group snap and grid outlines, two ambient bands (warm near, cool far), a key light on painted gradients, stepped light pools of three bands from the emitters, a luma ceiling, contact shade, and a snap to a neutral 30-colour palette (five ramps of six: slate, dusk, fern, clay, lamp) with a light Bayer dither. |

The palette's ramps are [`examples/neutral-pixel.ramps.json`](examples/neutral-pixel.ramps.json); its table and colours
were built with `node scripts/build-palette-lut.js examples/neutral-pixel.ramps.json --out examples/neutral-pixel`, and
`test/example-looks-no-gpu.test.mjs` checks that they still build to the hash in the look. To see it on the test scene
(1920x1080, two emitters):

```sh
node src/cli-driver.js still test/scenes/lit-pan.json --look examples/neutral-pixel.look.json --at 0.9 --out still.png
node src/cli-driver.js still test/scenes/lit-pan.json --look examples/neutral-pixel.look.json --at 0.9 --view light --out light.png
```

In the still, the two pools also fall on the blue sky behind the emitters, and the palette snap turns those lit sky pixels
into slate grey bands. That is not a fault: point lights have no occlusion (`points`, above), so a pool lights whatever
lies in its reach. Where it matters, keep emitters clear of the sky or lower `points.radius`.

## Passes

All at the supersampled size (the grid size with a `grid`) unless noted: scene (paints and ids of the triangles), outline (from id and depth
edges), feather (soft objects), light, haze, bloom, grade, palette snap (with a `palette`), then resolve to the output size with the grain.

- **Paints.** Gradients are evaluated per pixel from the world x and y the geometry export carries, perspective
  correct, as an interpolation of the stops in sRGB. Opaque faces draw first with a depth test; overlay faces (decals
  and translucent objects) draw after, in file order, blended, and own a pixel from half opacity up.
- **Feather (`soft`).** For the objects whose `soft` is above 0 the frame is drawn twice, with and without them. At
  output resolution their coverage is blurred by a Gaussian whose width is `soft / 4` pixels per source, and put
  over the frame without them where they are in front, so a nearer hard object keeps its edge. The feather
  applies to colour; their emission is smoothed by the bloom. A translucent soft object is not recomposed.
- **Colour.** Everything is display-referred sRGB: colour management is off and a flat fill leaves as the bytes
  it was given.

## Determinism rules

1. Programs, materials, render targets, the bloom chain and the curve table are created at load from the scene and
   the look. The tests check that the program, texture and geometry counts do not change from frame to frame.
2. A frame only rewrites buffers and sets uniforms; whether a pass runs depends on the look and on counts in the
   frame, never on the time.
3. No random numbers, clocks or animation frames in the draw path; the grain takes `(frame index, seed)`.
4. No caches. The tests draw 60 frames forward, reverse, shuffled and each after its neighbour and require the same
   hashes, and repeat a frame after unrelated frames.

The hashes are for one machine and one Chrome: a SwiftShader fallback gives different bytes.

### Software rendering

`--allow-software` lets the driver run when the browser reports a software renderer, for example when `--chrome` names a
wrapper that starts Chrome with `--use-angle=swiftshader --use-gl=angle --enable-unsafe-swiftshader`. It is for
checking and for a machine with no GPU, not for a film: the sentinel frame has no golden for it (the report says
`unverified`), the frames are not the Mac's bytes, and the driver's whole-run timeout (0.5 s a frame plus 60 s) is
shorter than a software render of more than about 150 frames, so a long scene has to be drawn in `--frames` ranges.
Measured once, on an M3 Ultra with SwiftShader through such a wrapper: a 304-frame 1080p scene took 466 s (1.53 s a
frame) against 19.4 s on the GPU, and the frames were at least 49.8 dB (mean 52.7 dB) from the GPU's. The driver itself
never falls back silently.

## Tests

`npm test` (needs the Chrome and the wasm package above, and the native `flatshade` command, which it builds with
cargo when `target/release/flatshade` is missing; `FLATSHADE_BIN` overrides):

- look schema, PNG codec, the report document, the frame sample, the `reap` logic, the scene size guard and the example looks
  (no GPU: `npm run test:no-gpu`);
- the GL id pass at 1x against `flatshade still --ids --samples 1` on three scenes, at least 99.5% equal pixels per
  frame; text pixels and overlay-only stacks (see `test/support/agreement.mjs`) are left out and reported;
- with the empty look, the interiors of opaque flat faces equal the CPU render's bytes exactly;
- order independence over 60 frames with every pass on, and the count check above;
- the pixel grid at scales 3 and 4 (`test/grid-pixel-passes.test.mjs`, `test/scenes/pan-and-mover.json`, `test/looks/grid-*.json`):
  every block one colour on all 60 frames through `render --raw`, no pixel changes in a held shot, the four draw
  orders, whole-pixel motion of a group under a slow pan (no shape change with `snap: group`, a shape that changes
  without it), grain and vignette after the upscale, a 0.2 look without a grid equal to 0.1, the id pass at grid size
  against `flatshade still --ids --samples 1` at that size, and the cost on the 400-object scene;
- the light and the palette (`test/light-*.test.mjs`, `test/palette-*.test.mjs`, `test/scenes/lit-pan.json`, `test/looks/pixel-full.json`,
  `test/palettes/neutral.json`): the table builder (every palette colour maps to itself, ties go to the lower index, both entries of a cell
  are of one ramp, the committed palette still builds to its hash), a snapped frame of palette colours only, a dithered pixel that is one of two
  entries of one ramp, the matrix pattern of a flat colour, no change in a held shot with the dither on, the four draw orders over 60 frames
  with every pass on, the driver's refusal of a palette whose hash differs, point lights that change a share of the pixels and never pass the
  clamp, stepped pools (at most `steps + 1` levels, the reach of the smooth pool, never darker than it, a pure function of the frame),
  ambient bands, key facing, emitters left alone, contact shade, glow that lands, the debug views, a 0.3 look without the new keys equal to
  the 0.1 look, and the cost with every pass on;
- the scene size guard (`test/scene-size-guard*.test.mjs`): a scene of 16,384 objects draws, one more is refused at load by `still`, `hash`,
  `render` and `verify-order` with the count and the limit, and a frame over the triangle capacity is an invalid scene;
- the example looks validate and their palettes build to their hashes (`test/example-looks-no-gpu.test.mjs`);
- the cost of every pass on a 400-object 1920x1080 scene (`FLATSHADE_GL_FRAME_BUDGET_MS`, default 25);
- the command line: hash lines, stills, exit codes;
- the capture driver: output size and bytes against the player's own hashes, `--frames`, reloads, the sentinel,
  a lost context, the GPU, timeout, invalid scene, closed output and SIGTERM failure modes with a check after every
  test that no browser is left, `reap` with a stand-in process and after a SIGKILL, and `verify-order`;
- frames on their way out (`test/art-*.test.mjs`, `test/render-parts.test.mjs`): packed, raw and PNG frames are the same bytes,
  a wrong reuse, a damaged frame and a canvas that differs are caught, passes left out change no pixel, and the ranges of
  `render-parts` are the frames of `render`.

The GPU tests need a Mac with Metal. CI runs the no-GPU tests and the licence allow-list on Linux, and builds the wasm
module and compares its geometry with the native build's digests (`crates/flatshade-wasm/tests/smoke.mjs`).

## Licences

Code: MIT OR Apache-2.0. Dependencies are pinned exactly: three.js (MIT), puppeteer-core and `@puppeteer/browsers`
(Apache-2.0). `npm run licences` fails on any package outside a permissive allow-list.
