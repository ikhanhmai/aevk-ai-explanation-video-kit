# Changelog

All notable changes to the crates in this workspace. The crates share one version number for now.

## 0.1.1

- `serde_json` 1.0.158, and at least 1.0.157 for anyone who builds on these crates. It fixes RUSTSEC-2026-0649,
  RUSTSEC-2026-0650 and RUSTSEC-2026-0659. No format, flag or output changes.

## 0.1.0

Formats and flags can still change.

- A guide, [Make your first film](docs/guide.md), with an example scene and word timeline.
- `tools/publish`: two optional Python scripts that upload a film to YouTube and post a picture to Instagram, with keys
  that stay outside the repository.

- `flatshade`: scene format `flatshade/0.1` (gradient fills, `emit`, `soft`, per-object outline, `group` rigid
  transforms), `flatshade still --ids`, and the frame geometry export. A 0.0 scene renders to the same bytes as before.
- `flatshade-wasm`: scene loading and per-frame geometry for WebAssembly (not published).
- `flatshade-gl` (a Node package, not a crate): an opt-in GPU renderer for 0.1 scenes in headless Chrome on a Mac GPU,
  with a capture driver, a draw-order check and a `reap` command for stray browsers.
- `flatshade`: the frame geometry export has `anchors`, one screen point per entity that its rigid motion carries
  (outermost group pivot, or the object's depth plane under the camera); `flatshade-wasm` returns them from
  `SceneHandle::anchors`. They are not in the tables document: rendered bytes and geometry digests are unchanged.
- `flatshade-gl`: look format `look-gl/0.2`, which adds an optional pixel grid (`grid`: scale 2 to 8, whole-pixel
  snap of groups or objects, outlines in whole art pixels, every pass at grid size, nearest-neighbour upscale) and
  `after_upscale` for grain and vignette. 0.1 looks render to the same bytes as before; the render report has `grid`,
  and `still --ids` writes the pixel count of each entity.
- `flatshade-gl`: look format `look-gl/0.3`, which adds optional `light` (ambient by depth band, a key light that follows a
  gradient's facing, point lights from the emitting objects, a luma ceiling, contact shade from soft objects), `bloom.land`
  (glow that lands on surfaces) and `palette` (snap to a palette table built by `scripts/build-palette-lut.js`, with an ordered
  dither between two entries of one ramp; needs `grid`), and `still --view` for the colour, light, emit, depth, ids and pre-snap
  views. Looks of earlier formats, and 0.3 looks without the new keys, render to the same bytes as before; the render report's look
  hash includes the palette's pixels.
- `flatshade-gl`: `light.points.steps` (look-gl/0.3, a whole number 1 to 8, off by default) draws each point light's pool
  as that many hard bands, the falloff rounded up to whole steps; on a grid every band edge is a whole art pixel. Looks without
  it render to the same bytes as before.
- `flatshade-gl`: a scene with more objects than the player holds (16,384, the captions counting as one) is refused when it
  loads, before a frame is drawn, as an invalid scene (exit 1, diagnostic `FSGL0001`) whose message names the count and the
  limit. A frame over the triangle, face or gradient capacity is now an invalid scene too (`render` and `verify-order` exited 3,
  internal, before), with the count and the limit.
- `flatshade-gl`: a neutral example pixel look and palette (`examples/neutral-pixel.look.json`, its ramps and table), with a
  test that they validate and still build to the look's hash.
- `flatshade`: the FS0101 error for an unsupported `format` has new `expected` and `hint` text (the code and pointer
  are unchanged).
- `flatshade-gl`: look format `look-gl/0.4`, which adds `sprites`: a rectangle of the scene whose id ends in
  `sprite-<name>-<cell>` shows that cell of a texture atlas, texel for texel. An atlas over the GPU's texture limit is refused
  by name. Looks of earlier formats, and 0.4 looks without sprites, render to the same bytes as before.
- `flatshade`: `overlay` draws a scene's labels and captions over picture frames that another program rendered and writes YUV
  4:2:0 frames for an encoder, the bytes ffmpeg gives for the same blend, fades and conversion (compared with 9.1 on Apple silicon); in
  the library, `Overlay` and `Fade`.
- `flatshade`: `ids` writes the entity-id buffers of many times in one run, without drawing the pictures; in the library,
  `Renderer::render_ids` and `ids_in_order`. `check` has `--threads` (`check_on_threads`) and draws no pictures either. The
  reports are the same.
- `flatshade`: text that does not change is rasterised once, shapes hidden behind an opaque one are not drawn, and an object
  in a group at scale 0 costs nothing. Every frame has the same bytes as before.
- `flatshade-wasm`: `SceneHandle::tables_generation` and `drawn_flags` let a renderer keep the tables it parsed until they
  change. `flatshade-gl` uses them: run `npm run build-wasm` after an update.
- `flatshade-gl`: `render` hands frames over at the grid size, packed as the change from the frame before, or for other looks
  as raw pixels instead of PNGs; a frame whose draw inputs did not change is not drawn again. The bytes written are the same.
  `--art-size` and `--packed` write the small frames.
- `flatshade-gl`: `render-parts` draws several frame ranges of several scenes side by side in one browser and checks their
  draw order, delivered frames included.
- `flatshade-gl`: `verify-order` uses two browsers instead of one for each order, hashes a look with a grid at its grid size
  (and compares those frames with the full canvas once), and has one order more, `capture`: the frames as `render` takes them.
- `flatshade-gl`: haze and bloom at strength 0 are left out, and a grade pass that only clamped before a palette snap. The
  frames are the same.
- `vidlint`: the picture analysis gives ffmpeg's scaler four threads. On a machine with many cores that takes a sixth less
  processor time; the report is the same.

## 0.0.1 (2026-12-01)

First release, pre-release quality: formats and flags will change.

- `flatshade`: declarative JSON scenes rendered on the CPU to PNG files or raw RGBA frames; strict
  loading with every problem reported at once; frame hashes; an experimental layout check.
- `wordstamp`: the word-timeline format, strict validation, anchors, one- or two-word caption
  chunks, and SRT, WebVTT and ASS export.
- `vidlint`: lint for rendered video through ffmpeg and ffprobe: container and stream facts, black,
  frozen and still picture, loudness, true peak, silence and clipping.
- `aevk`: `aevk doctor` and `aevk demo`, which runs the whole chain on a bundled six-second scene.

Published on crates.io: [aevk](https://crates.io/crates/aevk),
[flatshade](https://crates.io/crates/flatshade), [wordstamp](https://crates.io/crates/wordstamp),
[vidlint](https://crates.io/crates/vidlint).
