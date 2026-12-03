// Loads the WebAssembly build in Node and checks it against the native build.
//
//   cargo build -p flatshade-wasm --target wasm32-unknown-unknown --release
//   node crates/flatshade-wasm/tests/smoke.mjs
//
// It runs the wasm-bindgen command line tool (the version that matches the wasm-bindgen crate,
// see Cargo.toml) on the built module, then:
//   1. compares the geometry of ten times of three scenes with tests/geometry-digests.txt, which the
//      native test of this crate checks against the native build, so native and wasm are
//      byte-identical;
//   2. asks for a later time before an earlier one and expects the earlier one to be unchanged;
//   3. expects a broken scene to throw its diagnostics as JSON;
//   4. times the geometry of an animated scene of 400 objects.
// Exit code 0 when everything holds; 1 otherwise.
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { readFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../../..");
const buildDir = process.env.CARGO_TARGET_DIR ?? join(root, "target");
const wasmFile = join(buildDir, "wasm32-unknown-unknown/release/flatshade_wasm.wasm");
const outDir = join(buildDir, "flatshade-wasm-pkg");
const budgetMs = Number(process.env.GEOMETRY_BUDGET_MS ?? 5);

let failures = 0;
const check = (ok, what) => {
  console.log(`${ok ? "PASS" : "FAIL"} ${what}`);
  if (!ok) failures += 1;
};

mkdirSync(outDir, { recursive: true });
const gen = spawnSync("wasm-bindgen", ["--target", "web", "--out-dir", outDir, wasmFile], { encoding: "utf8" });
if (gen.status !== 0) {
  console.error(gen.stderr || `wasm-bindgen could not be run (${gen.error ?? "exit " + gen.status})`);
  process.exit(1);
}
const glue = await import(pathToFileURL(join(outDir, "flatshade_wasm.js")).href);
glue.initSync({ module: readFileSync(join(outDir, "flatshade_wasm_bg.wasm")) });

const bytes = (typed) => new Uint8Array(typed.buffer, typed.byteOffset, typed.byteLength);

/** The digest the native test computes: vertices, triangle faces, face words, tables JSON. */
function digest(scene) {
  const h = createHash("sha256");
  h.update(bytes(scene.vertices()));
  h.update(bytes(scene.triangle_faces()));
  h.update(bytes(scene.face_words()));
  h.update(scene.tables_json());
  return h.digest("hex");
}

// ---- 1. native and wasm geometry are byte-identical
const scenes = {
  "hydraulic-press": readFileSync(join(root, "crates/flatshade/scenes/hydraulic-press.json"), "utf8"),
  gradients: readFileSync(join(root, "crates/flatshade/tests/fixtures/v0_1/gradients.json"), "utf8"),
  "group-nested": readFileSync(join(root, "crates/flatshade/tests/fixtures/v0_1/group-nested.json"), "utf8"),
};
const want = readFileSync(join(here, "geometry-digests.txt"), "utf8").trim().split("\n");
const got = [];
for (const [name, text] of Object.entries(scenes)) {
  const scene = glue.load(text);
  for (let i = 0; i < 10; i++) {
    const triangles = scene.geometry((scene.duration() * i) / 10, 0, 0);
    got.push(`${name} ${i} ${triangles} ${digest(scene)}`);
  }
  scene.free();
}
check(got.length === want.length && got.every((line, i) => line === want[i]), `wasm geometry equals the native digests (${got.length} frames)`);
for (let i = 0; i < got.length; i++) if (got[i] !== want[i]) console.log(`  differs: ${got[i]}\n  native:  ${want[i]}`);

// ---- 2. no history
{
  const scene = glue.load(scenes.gradients);
  scene.geometry(0.6, 0, 0);
  const alone = digest(scene);
  scene.geometry(1.7, 0, 0);
  scene.geometry(0.2, 0, 0);
  scene.geometry(0.6, 0, 0);
  check(digest(scene) === alone, "time 0.6 after times 1.7 and 0.2 equals time 0.6 alone");
  scene.free();
}

// ---- 3. diagnostics
try {
  glue.load('{"format": "flatshade/0.0"}');
  check(false, "a broken scene throws");
} catch (e) {
  const docs = JSON.parse(e.message ?? String(e));
  check(Array.isArray(docs) && docs[0]?.code === "FS0004", "a broken scene throws its diagnostics as JSON");
}

// ---- 4. cost of a 400-object animated scene
function bigScene() {
  const objects = [];
  const timeline = [];
  const cols = 20;
  const octagon = (r) => Array.from({ length: 8 }, (_, k) => [Math.round(r * Math.cos((k * Math.PI) / 4) * 100) / 100, Math.round(r * Math.sin((k * Math.PI) / 4) * 100) / 100]);
  for (let i = 0; i < 400; i++) {
    const x = ((i % cols) - cols / 2) * 3.2;
    const y = (Math.floor(i / cols) - 10) * 2.4;
    const move = (p) => p.map(([a, b]) => [a + x, b + y]);
    const id = `o${i}`;
    if (i < 280) {
      objects.push({ id, type: "prism", z: [-(i % 7), -(i % 7) - 1.5], profile: move(octagon(1.0)), fill: "#4aa3df", sideFill: "#2c6f9e" });
      timeline.push({ do: "morph-profile", target: id, to: move(octagon(1.3)), at: (i % 10) * 0.2, dur: 1.5 });
      timeline.push({ do: "tween", target: id, prop: "fill", to: "#ffb347", at: (i % 10) * 0.2, dur: 1.5 });
    } else if (i < 360) {
      objects.push({ id, type: "cylinder", base: [x, y, -(i % 5)], radiusTop: 0.5, radiusBottom: 0.9, height: 1.5, segments: 16, fill: "#8ecae6" });
      timeline.push({ do: "tween", target: id, prop: "height", to: 2.5, at: (i % 8) * 0.25, dur: 1.2 });
    } else {
      objects.push({ id, type: "arrow", z: 0.5, from: [x - 1, y], to: [x + 1, y + 0.5], width: 0.3, headWidth: 0.8, headLength: 0.7, fill: "#e63946" });
      timeline.push({ do: "grow-arrow", target: id, at: (i % 6) * 0.3, dur: 0.6 });
    }
  }
  timeline.push({ do: "camera-move", to: { position: [6, 4, 70] }, at: 0.5, dur: 3 });
  return JSON.stringify({
    format: "flatshade/0.0",
    meta: { width: 1280, height: 720, duration: 4, fps: 30 },
    style: { background: "#10142e", outline: { color: "#0b0d22", px: 2 } },
    camera: { fov: 40, position: [0, 0, 60], target: [0, 0, 0], near: 1, far: 300 },
    objects,
    timeline,
  });
}
{
  const scene = glue.load(bigScene());
  const frames = scene.frame_count();
  let triangles = 0;
  for (let f = 0; f < 10; f++) scene.geometry(f / scene.fps(), 0, 0); // warm up
  const start = performance.now();
  for (let f = 0; f < frames; f++) {
    triangles += scene.geometry(f / scene.fps(), 0, 0);
    // what a page reads each frame
    scene.vertices();
    scene.triangle_faces();
    scene.face_words();
  }
  const perFrame = (performance.now() - start) / frames;
  const withTables = (() => {
    const s = performance.now();
    for (let f = 0; f < frames; f++) { scene.geometry(f / scene.fps(), 0, 0); scene.tables_json(); }
    return (performance.now() - s) / frames;
  })();
  console.log(`400 objects, ${frames} frames, ${Math.round(triangles / frames)} triangles per frame: ${perFrame.toFixed(2)} ms per frame (geometry and the three buffers); ${withTables.toFixed(2)} ms with the JSON tables instead`);
  check(perFrame <= budgetMs, `400-object scene costs at most ${budgetMs} ms per frame`);
  scene.free();
}

process.exit(failures === 0 ? 0 : 1);
