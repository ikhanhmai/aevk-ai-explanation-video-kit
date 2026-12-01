# Changelog

All notable changes to the crates in this workspace. The crates share one version number for now.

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
