# flatshade-wasm

[flatshade](../flatshade) for WebAssembly: load a scene (format `flatshade/0.0` or `flatshade/0.1`),
then ask for the geometry of any frame. A GPU page shades the triangles it gets; it does not
interpret the scene, so there is one loader, one timeline evaluator and one set of diagnostics.
Text is not part of the geometry.

```js
import init, { load } from "./pkg/flatshade_wasm.js";
await init();

const scene = load(sceneText);            // throws a JSON array of diagnostics when the scene is invalid
const triangles = scene.geometry(1.9, 0, 0); // time in seconds; width and height 0 mean the scene's own size
const vertices = scene.vertices();        // Float32Array: x y z w u v per vertex, 3 vertices per triangle
const faces = scene.triangle_faces();     // Uint32Array: the face of each triangle
const faceTable = scene.face_words();     // Uint32Array: entity, 0xRRGGBB, alpha 0..256, flags, paint + 1
const tables = JSON.parse(scene.tables_json()); // background, outline, entities, paints
```

The meaning of every field is in the "Geometry export" section of the
[flatshade README](../flatshade/README.md). Every call is a pure function of the scene and its
arguments: a time asked for after another gives the same bytes as asked for first.

## Build

The `wasm-bindgen` command line tool must be exactly the version of the `wasm-bindgen` crate pinned
in `Cargo.toml`.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo build -p flatshade-wasm --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir pkg target/wasm32-unknown-unknown/release/flatshade_wasm.wasm
```

## Tests

- `cargo test -p flatshade-wasm` checks the native build against `tests/geometry-digests.txt`:
  SHA-256 digests of the geometry of ten times of two scenes. After an intended change,
  `FLATSHADE_BLESS=1 cargo test -p flatshade-wasm` rewrites the file.
- `node tests/smoke.mjs` (after the release build above, with `wasm-bindgen` on the path) computes
  the same digests from the WebAssembly build and compares them with the same file, so native and
  WebAssembly output are byte-identical. It also checks that an earlier time asked for after a
  later one is unchanged, that a broken scene throws its diagnostics, and that the geometry of an
  animated scene of 400 objects costs at most 5 ms per frame (`GEOMETRY_BUDGET_MS` changes the limit).

## Licences

The code is MIT OR Apache-2.0. The module has the two Poppins fonts of flatshade built in, so that a
scene with labels loads; they are under the SIL Open Font License 1.1, whose text `bundled_font_licence()`
returns and which must travel with any copy of the `.wasm` file.
