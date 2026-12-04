import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { decodePng } from "../src/png-codec.js";
import { scenes, looks } from "./support/session-helpers.mjs";

const cli = join(dirname(fileURLToPath(import.meta.url)), "../src/cli-still-hash.js");
const run = (...args) => spawnSync(process.execPath, [cli, ...args], { encoding: "utf8" });
const dir = mkdtempSync(join(tmpdir(), "flatshade-gl-cli-"));

test("hash prints one line per frame and a digest, the same for forward and reverse", () => {
  const args = ["hash", scenes.hydraulicPress, "--look", looks.allPasses, "--size", "270x480", "--frames", "0-29"];
  const a = run(...args);
  const b = run(...args, "--order", "reverse");
  assert.equal(a.status, 0, a.stderr);
  assert.equal(b.status, 0, b.stderr);
  const lines = a.stdout.trim().split("\n");
  assert.equal(lines.length, 31);
  assert.match(lines[0], /^000000 [0-9a-f]{64}$/);
  assert.match(lines[30], /^digest [0-9a-f]{64}$/);
  assert.equal(a.stdout, b.stdout);
});

test("still writes PNGs whose pixels hash to the printed value, and an id image with --ids", () => {
  const out = join(dir, "stills");
  const r = run("still", scenes.gradients, "--look", looks.allPasses, "--at", "0.3,1.5", "--out", out, "--ids", "--size", "192x256");
  assert.equal(r.status, 0, r.stderr);
  assert.ok(existsSync(join(out, "still_0.300.png")) && existsSync(join(out, "still_1.500.png")));
  const png = decodePng(readFileSync(join(out, "still_1.500.png")));
  assert.deepEqual([png.width, png.height, png.channels], [192, 256, 4]);
  const printed = /still_1\.500\.png.*sha256 ([0-9a-f]{64})/.exec(r.stdout)[1];
  assert.equal(createHash("sha256").update(png.data).digest("hex"), printed);
  const ids = decodePng(readFileSync(join(out, "still_1.500.ids.png")));
  assert.equal(ids.depth, 8);
  assert.ok(Math.max(...ids.data) <= 7 && Math.max(...ids.data) >= 4);
  const table = JSON.parse(readFileSync(join(out, "still_1.500.ids.json"), "utf8"));
  assert.deepEqual(table.entities.map((e) => e.id), ["sky", "sun", "ground", "block", "push", "post", "term"]);
});

test("an invalid scene exits 1 and prints its diagnostics", () => {
  const bad = join(dir, "bad.json");
  writeFileSync(bad, '{"format": "flatshade/0.0"}');
  const r = run("hash", bad);
  assert.equal(r.status, 1);
  assert.match(r.stderr, /FS0004/);
});

test("an unknown look key exits 1 and names the pointer", () => {
  const look = join(dir, "bad-look.json");
  writeFileSync(look, '{"format": "look-gl/0.1", "bloom": {"glow": 1}}');
  const r = run("hash", scenes.gradients, "--look", look);
  assert.equal(r.status, 1);
  assert.match(r.stderr, /\/bloom\/glow/);
});

test("bad usage exits 2", () => {
  assert.equal(run("render", scenes.gradients).status, 2);
  assert.equal(run("still", scenes.gradients, "--out", dir).status, 2);
  assert.equal(run("still", scenes.gradients, "--at", "9", "--out", dir).status, 2);
  assert.equal(run("hash", scenes.gradients, "--order", "sideways").status, 2);
});

test("still --ids with a grid look writes the ids at the grid size, with the pixels each object owns", () => {
  const out = join(dir, "grid-stills");
  const scene = join(dirname(fileURLToPath(import.meta.url)), "scenes/pan-and-mover.json");
  const look = join(dirname(fileURLToPath(import.meta.url)), "looks/grid-4.json");
  const r = run("still", scene, "--look", look, "--at", "0.5", "--out", out, "--ids");
  assert.equal(r.status, 0, r.stderr);
  const png = decodePng(readFileSync(join(out, "still_0.500.png")));
  assert.deepEqual([png.width, png.height], [960, 540]);
  const ids = decodePng(readFileSync(join(out, "still_0.500.ids.png")));
  assert.deepEqual([ids.width, ids.height], [240, 135]);
  const table = JSON.parse(readFileSync(join(out, "still_0.500.ids.json"), "utf8"));
  assert.deepEqual([table.width, table.height], [240, 135]);
  const body = table.entities.find((e) => e.id === "body");
  assert.ok(body.drawn && body.pixels > 50, JSON.stringify(body));
  assert.equal(table.entities.reduce((sum, e) => sum + e.pixels, 0) <= 240 * 135, true);
});

test("a grid that does not divide the frame, or a grid with supersampling, is refused with exit 1", () => {
  const scene = join(dirname(fileURLToPath(import.meta.url)), "scenes/pan-and-mover.json");
  const bad = join(dir, "bad-grid.json");
  writeFileSync(bad, JSON.stringify({ format: "look-gl/0.2", grid: { scale: 7 } }));
  const r = run("hash", scene, "--look", bad, "--frames", "0-1");
  assert.equal(r.status, 1);
  assert.match(r.stderr, /\/grid\/scale: 7 does not divide the frame size 960x540/);
  writeFileSync(bad, JSON.stringify({ format: "look-gl/0.2", ssaa: 2, grid: { scale: 3 } }));
  const s = run("hash", scene, "--look", bad, "--frames", "0-1");
  assert.equal(s.status, 1);
  assert.match(s.stderr, /\/ssaa: must be 1 or absent with grid/);
});
