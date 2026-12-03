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
