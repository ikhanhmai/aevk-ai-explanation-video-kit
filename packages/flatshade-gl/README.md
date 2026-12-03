# flatshade-gl

A GPU player for [flatshade](../../crates/flatshade) scenes. It runs in headless Chrome on a Metal GPU,
asks `flatshade-wasm` for the triangles of a frame, shades them with the paints, outlines, soft edges,
haze, bloom, grade and grain that a *look* file asks for, and writes PNGs or prints hashes. It never
interprets a scene itself, so the loader, the timeline and the diagnostics are flatshade's own.

No house look lives here: a look is data the caller supplies. Text is not drawn: labels and captions
are flatshade's, composited by the caller.

```text
flatshade-gl still <scene.json> [--look look.json] --at t1,t2 --out dir|file.png [--ids] [--size WxH]
flatshade-gl hash  <scene.json> [--look look.json] [--order forward|reverse|shuffle|neighbour] [--frames a-b] [--size WxH]
```

- `still` writes `still_<t>.png` per time (three decimals, as `flatshade still`) and prints the path, the time, the
  size and the SHA-256 of the frame's RGBA bytes. `--ids` also writes `still_<t>.ids.png` (entity numbers, indexed
  8-bit up to 255 entities, 16-bit grey above) and `.ids.json`, from the GL id pass at the look's supersampling.
- `hash` prints `<frame index> <sha256>` per frame and a final `digest` line, the layout of `flatshade hash`. The
  frames are drawn in the order asked for and printed in frame order, so equal output for `forward` and `reverse` shows
  that a frame does not depend on the ones drawn before it. `neighbour` draws each frame straight after the frame
  before it.
- `--size` renders at another size; lengths the scene gives in pixels scale by the change in height, as in flatshade.
- Exit codes: 0 done, 1 the scene, the look or the GPU was refused or rendering failed (the scene's diagnostics, or
  the look's pointers, are printed), 2 bad usage.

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

## The look: `look-gl/0.1`

A JSON object. Every key is optional and a pass whose key is absent is off; `{"format": "look-gl/0.1"}` renders the
plain scene. A present section, even `{}`, turns its pass on with the defaults below. Unknown keys, bad colours and
out-of-range numbers are refused at load with the JSON pointer of the key (`src/look-schema-validate.js`).

| Key | Values (default) | Pass |
|---|---|---|
| `format` | `"look-gl/0.1"` (required) | |
| `ssaa` | whole number 1 to 4 (2) | The scene is drawn this many times larger on each side and averaged down. |
| `outline` | `colour` (scene's), `px` 0.5 to 8 (scene's), `scale` (1) | Lines where the face changes, in the colour and width of the object in front; an object's own outline wins over `colour` and `px`; `scale` multiplies every width. Decals without an outline draw none. |
| `haze` | `colour`, `far` (required), `near` (0), `strength` 0 to 1 (1) | Colour pulled toward `colour` with the view distance between `near` and `far`, in scene units. The background is left alone. |
| `bloom` | `threshold` (0), `strength` (0.6), `radius` 0 to 1 (0.5), `levels` 1 to 8 (5) | The emit mask, through a fixed mip chain of that many levels from half the output size down; `radius` mixes the wide levels in. |
| `key` | `direction` `[x, y]` (required, y down), `strength` -1 to 1 (0.2) | A wash across the frame: brighter by `strength` on the side the light comes from, darker on the other. |
| `grade` | `saturation` 0 to 4 (1), `curve` 2 to 16 points `[x, y]` | Saturation about luma; a piecewise-linear tone curve baked into a 256-entry table. |
| `vignette` | `strength` (0.3), `radius` (0.5), `softness` (0.6) | Darkening from `radius` to `radius + softness`, where 1 is the corner of the frame. |
| `grain` | `amount` 0 to 0.5 (0.03), `seed` (0) | Integer noise of the pixel, the frame index and the seed, added at the output size. |

Colours are `#rrggbb`. The spelling is `colour` throughout the look; the scene format keeps `color`.

## Passes

All at the supersampled size unless noted: scene (paints and ids of the triangles), outline (from id and depth
edges), feather and haze, bloom, grade, then resolve to the output size with the grain.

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

## Tests

`npm test` (needs the Chrome and the wasm package above, and the native `flatshade` command, which it builds with
cargo when `target/release/flatshade` is missing; `FLATSHADE_BIN` overrides):

- look schema and PNG codec (no GPU: `npm run test:no-gpu`);
- the GL id pass at 1x against `flatshade still --ids --samples 1` on three scenes, at least 99.5% equal pixels per
  frame; text pixels and overlay-only stacks (see `test/support/agreement.mjs`) are left out and reported;
- with the empty look, the interiors of opaque flat faces equal the CPU render's bytes exactly;
- order independence over 60 frames with every pass on, and the count check above;
- the cost of every pass on a 400-object 1920x1080 scene (`FLATSHADE_GL_FRAME_BUDGET_MS`, default 25);
- the command line: hash lines, stills, exit codes.

The GPU tests need a Mac with Metal; CI runs only the schema, codec and licence checks.

## Licences

Code: MIT OR Apache-2.0. Dependencies are pinned exactly: three.js (MIT), puppeteer-core and `@puppeteer/browsers`
(Apache-2.0). `npm run licences` fails on any package outside a permissive allow-list.
