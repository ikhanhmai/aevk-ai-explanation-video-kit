// GPU tests of the scene size guard: a scene with more objects than the player holds is refused when it loads, by
// every command, naming the count and the limit, before a frame is drawn; a scene at the limit draws; a frame over
// the triangle capacity is an invalid scene too. Need the pinned Chrome for Testing and a Metal GPU (see README).
import test, { after, afterEach } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { looks, withSession, glIds } from "./support/session-helpers.mjs";
import { anyDriverChrome, runDriver } from "./support/driver-helpers.mjs";
import { SessionError } from "../src/gl-session.js";
import { MAX_OBJECTS } from "../src/scene-size-guard.js";

const dir = mkdtempSync(join(tmpdir(), "fsgl-size-"));
const cli = join(import.meta.dirname, "../src/cli-still-hash.js");
const REFUSAL = new RegExp(`the scene has ${MAX_OBJECTS + 1} objects; the GL player holds at most ${MAX_OBJECTS}`);

const sceneDoc = (objects) => ({
  format: "flatshade/0.1", meta: { width: 64, height: 64, duration: 1, fps: 30 },
  style: { background: "#000000", outline: { color: "#111111", px: 1 } },
  camera: { fov: 40, position: [0, 0, 60], target: [0, 0, 0] }, objects,
});

/** `count` small triangles spread over the frame, one object each. */
function trianglesScene(count) {
  const objects = Array.from({ length: count }, (_, i) => {
    const [x, y] = [-20 + (i % 128) * 0.3125, -20 + Math.floor(i / 128) * 0.3125];
    return { id: `t${i}`, type: "polygon", z: 0, profile: [[x, y], [x + 0.25, y], [x, y + 0.25]], fill: "#ffffff" };
  });
  return JSON.stringify(sceneDoc(objects));
}

/** 1100 discs of 256 sides: about 280,000 triangles in the first frame, over the player's 262,144. */
function manyTrianglesScene() {
  const profile = Array.from({ length: 256 }, (_, k) => [Math.cos((k / 256) * Math.PI * 2) * 3, Math.sin((k / 256) * Math.PI * 2) * 3]);
  return JSON.stringify(sceneDoc(Array.from({ length: 1100 }, (_, i) => ({ id: `o${i}`, type: "polygon", z: -i * 0.01, profile, fill: "#ffffff" }))));
}

const file = (name, text) => {
  const path = join(dir, name);
  writeFileSync(path, text);
  return path;
};
const overLimit = file("over-limit.json", trianglesScene(MAX_OBJECTS + 1));

afterEach(() => {
  assert.deepEqual(anyDriverChrome(), [], "a browser was left running");
});

after(() => rmSync(dir, { recursive: true, force: true }));

test(`a scene of ${MAX_OBJECTS} objects, the most the player holds, loads and draws`, async () => {
  await withSession({ sceneText: trianglesScene(MAX_OBJECTS), look: looks.empty }, async (s) => {
    assert.equal(s.info.objects.length, MAX_OBJECTS);
    const [hash] = await s.call("hashFrames", [{ t: 0, index: 0 }]);
    assert.match(hash, /^[0-9a-f]{64}$/);
    assert.ok(Math.max(...(await glIds(s, 0))) > 0, "the objects are drawn");
  });
});

test("one object more is refused at load as an invalid scene, naming the count and the limit", async () => {
  await assert.rejects(withSession({ sceneText: trianglesScene(MAX_OBJECTS + 1), look: looks.empty }, async () => {}), (e) => {
    assert.ok(e instanceof SessionError);
    assert.equal(e.kind, "scene");
    assert.match(e.message, REFUSAL);
    assert.equal(e.details[0].code, "FSGL0001");
    return true;
  });
});

test("still and hash exit 1 and print the refusal and its diagnostic", () => {
  for (const args of [["hash", overLimit], ["still", overLimit, "--at", "0", "--out", join(dir, "stills")]]) {
    const r = spawnSync(process.execPath, [cli, ...args], { encoding: "utf8" });
    assert.equal(r.status, 1, r.stderr);
    assert.match(r.stderr, REFUSAL);
    assert.match(r.stderr, /FSGL0001 \/objects: found "16385 objects"/);
  }
});

test("render --raw exits 1 as an invalid scene, writes no frame, and the report carries the count and the limit", async () => {
  const r = await runDriver(["render", overLimit, "--raw"]);
  assert.equal(r.code, 1, r.stderr);
  assert.equal(r.stdout.length, 0);
  assert.equal(r.report.exit.reason, "invalid-scene");
  assert.match(r.report.exit.message, REFUSAL);
  assert.equal(r.report.exit.diagnostics[0].code, "FSGL0001");
});

test("verify-order exits 1 on the first order and prints the refusal", async () => {
  const r = await runDriver(["verify-order", overLimit, "--sample", "2"]);
  assert.equal(r.code, 1, r.stderr);
  assert.match(r.stderr, REFUSAL);
});

test("render --raw on a frame over the triangle capacity exits 1 as an invalid scene, naming the count and the limit", async () => {
  const r = await runDriver(["render", file("many-triangles.json", manyTrianglesScene()), "--raw"]);
  assert.equal(r.code, 1, r.stderr);
  assert.equal(r.stdout.length, 0);
  assert.equal(r.report.exit.reason, "invalid-scene");
  assert.match(r.report.exit.message, /^the frame has \d+ triangles; the player holds at most 262144$/);
});
