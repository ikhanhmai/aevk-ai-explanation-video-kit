// The render command end to end on the GPU: output size and bytes, the report, and every way it is
// meant to fail. After each test no browser of any driver may be left.
import test, { afterEach } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { anyDriverChrome, chromeOf, fixture, look, profileFilesOf, runDriver, startDriver, waitFor } from "./support/driver-helpers.mjs";

const pinned = JSON.parse(readFileSync(new URL("../package.json", import.meta.url), "utf8")).config.chrome;
const sceneArgs = (name, ...rest) => ["render", fixture(name), "--look", look("empty.json"), "--raw", ...rest];
const sha = (buf) => createHash("sha256").update(buf).digest("hex");

afterEach(() => {
  assert.deepEqual(anyDriverChrome(), [], "a browser was left running");
});

test("every frame of the scene is written, and the report says so", async () => {
  const r = await runDriver(sceneArgs("driver-scene.json"));
  assert.equal(r.code, 0, r.stderr);
  const frames = 12;
  assert.equal(r.stdout.length, frames * 96 * 64 * 4);
  assert.equal(r.report.frames, frames);
  assert.equal(r.report.sceneFrames, frames);
  assert.equal(r.report.exit.reason, "ok");
  assert.equal(r.report.versions.chrome, pinned);
  assert.match(r.report.gpu, /Metal/);
  assert.equal(r.report.sentinel.status, "match");
  assert.ok(r.report.msPerFrame.p50 > 0 && r.report.msPerFrame.p95 >= r.report.msPerFrame.p50);
  assert.match(r.report.versions.wasmSha256, /^[0-9a-f]{64}$/);
  assert.match(r.report.versions.lookSha256, /^[0-9a-f]{64}$/);
  assert.equal(r.report.frameSha256, null);
});

test("the frames are the bytes the player hashes, and --frames only narrows the range", async () => {
  const scratch = mkdtempSync(join(tmpdir(), "fsgl-driver-test-"));
  const full = await runDriver(sceneArgs("driver-scene.json", "--hashes", join(scratch, "hashes.txt")));
  rmSync(scratch, { recursive: true, force: true });
  assert.equal(full.code, 0, full.stderr);
  const player = await runDriver(["hash", fixture("driver-scene.json"), "--look", look("empty.json")]);
  assert.equal(player.code, 0, player.stderr);
  const playerHashes = new Map(player.stdout.toString().split("\n").flatMap((l) => (/^\d+ [0-9a-f]{64}$/.test(l) ? [[Number(l.split(" ")[0]), l.split(" ")[1]]] : [])));
  const frameBytes = 96 * 64 * 4;
  for (let i = 0; i < 12; i++) {
    const mine = sha(full.stdout.subarray(i * frameBytes, (i + 1) * frameBytes));
    assert.equal(mine, playerHashes.get(i), `frame ${i} differs from the player's own readback`);
    assert.equal(full.report.frameSha256[i], mine);
  }
  const part = await runDriver(sceneArgs("driver-scene.json", "--frames", "3:7"));
  assert.equal(part.code, 0, part.stderr);
  assert.equal(part.report.frames, 4);
  assert.equal(part.report.sceneFrames, 12);
  assert.ok(part.stdout.equals(full.stdout.subarray(3 * frameBytes, 7 * frameBytes)));
});

test("reloading the page between batches gives the same frames", async () => {
  const plain = await runDriver(sceneArgs("driver-scene.json"));
  const reloaded = await runDriver(sceneArgs("driver-scene.json", "--reload-every", "4"));
  assert.equal(reloaded.code, 0, reloaded.stderr);
  assert.equal(reloaded.report.reloads, 2);
  assert.ok(reloaded.stdout.equals(plain.stdout));
});

test("a scene with nothing in view renders its background without tripping the blank check", async () => {
  const r = await runDriver(sceneArgs("driver-nothing-in-view-scene.json"));
  assert.equal(r.code, 0, r.stderr);
  assert.equal(r.report.frames, 12);
  const px = r.stdout.subarray(0, 4);
  assert.deepEqual([...px.subarray(0, 3)], [0x10, 0x14, 0x2e]);
});

test("a scene that does not load exits 1 with the diagnostics and writes nothing", async () => {
  const r = await runDriver(sceneArgs("driver-bad-colour-scene.json"));
  assert.equal(r.code, 1);
  assert.equal(r.stdout.length, 0);
  assert.match(r.stderr, /FS0102/);
  assert.equal(r.report.exit.reason, "invalid-scene");
  assert.equal(r.report.exit.diagnostics[0].code, "FS0102");
});

test("a look that does not validate exits 1", async () => {
  const r = await runDriver(["render", fixture("driver-scene.json"), "--look", fixture("driver-bad-colour-scene.json"), "--raw"]);
  assert.equal(r.code, 1);
  assert.equal(r.report.exit.reason, "invalid-look");
});

test("a GPU that does not match --expect-gpu exits 2 before any frame", async () => {
  const r = await runDriver(sceneArgs("driver-scene.json", "--expect-gpu", "no such gpu"));
  assert.equal(r.code, 2);
  assert.equal(r.stdout.length, 0);
  assert.equal(r.report.exit.reason, "gpu");
  assert.match(r.report.exit.message, /Metal Renderer/);
});

test("a frame that takes longer than --timeout-frame exits 2 and removes the browser", async () => {
  const r = await runDriver(sceneArgs("driver-scene.json", "--timeout-frame", "0.001"));
  assert.equal(r.code, 2, r.stderr);
  assert.equal(r.report.exit.reason, "timeout");
});

test("bad usage exits 64", async () => {
  for (const args of [["render", fixture("driver-scene.json")], ["render", "--raw"], ["render", fixture("driver-scene.json"), "--raw", "--frames", "5"], ["render", fixture("driver-scene.json"), "--raw", "--bogus"]]) {
    const r = await runDriver(args);
    assert.equal(r.code, 64, args.join(" "));
  }
});

test("a closed standard output exits 2 and leaves no browser", async () => {
  const child = startDriver(sceneArgs("driver-long-scene.json"));
  let err = "";
  child.stderr.on("data", (c) => (err += c));
  const exited = new Promise((r) => child.on("close", r));
  await new Promise((r) => child.stdout.once("data", r));
  child.stdout.destroy();
  const code = await exited;
  assert.equal(code, 2, err);
  assert.equal(JSON.parse(err.trim().split("\n").at(-1)).exit.reason, "stdout");
  assert.deepEqual(chromeOf(child.pid), []);
  assert.deepEqual(profileFilesOf(child.pid), []);
});

test("SIGTERM in the middle of a run stops the browser and removes its profile", async () => {
  const child = startDriver(sceneArgs("driver-long-scene.json")); // nobody reads stdout: the driver stalls mid-run
  const exited = new Promise((r) => child.on("close", (code) => r(code)));
  await waitFor(() => chromeOf(child.pid), 30000, "the browser");
  await waitFor(() => profileFilesOf(child.pid).length >= 2, 10000, "the profile directory and pid file");
  child.kill("SIGTERM");
  assert.equal(await exited, 143);
  assert.deepEqual(chromeOf(child.pid), []);
  assert.deepEqual(profileFilesOf(child.pid), []);
});
