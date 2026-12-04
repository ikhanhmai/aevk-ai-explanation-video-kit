# Changelog

All notable changes to the crates in this workspace. The crates share one version number for now.

## Unreleased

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
- `flatshade`: the FS0101 error for an unsupported `format` has new `expected` and `hint` text (the code and pointer
  are unchanged).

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
