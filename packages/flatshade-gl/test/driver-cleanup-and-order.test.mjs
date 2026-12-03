// The reap command, the sentinel, context loss, the capture units and verify-order.
import test, { afterEach } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { anyDriverChrome, chromeOf, fixture, look, profileFilesOf, runDriver, startDriver, waitFor } from "./support/driver-helpers.mjs";
import { percentile } from "../src/run-report.js";
import { sampleFrames, shuffled } from "../src/cli-verify-order.js";
import { reapStale } from "../src/process-group-cleanup.js";
import { openCaptureSession, EnvironmentError } from "../src/capture-session.js";
import { runSentinel, sentinelFrame, sentinelKey } from "../src/sentinel-check.js";

afterEach(() => {
  assert.deepEqual(anyDriverChrome(), [], "a browser was left running");
});

test("percentiles, the frame sample and the fixed shuffle", () => {
  assert.equal(percentile([], 0.5), null);
  assert.equal(percentile([5, 1, 3, 2, 4], 0.5), 3);
  assert.equal(percentile([1, 2, 3, 4, 5, 6, 7, 8, 9, 10], 0.95), 10);
  assert.deepEqual(sampleFrames(100, 5), [0, 25, 50, 74, 99]);
  assert.deepEqual(sampleFrames(3, 12), [0, 1, 2]);
  const list = [0, 1, 2, 3, 4, 5, 6, 7];
  assert.deepEqual(shuffled(list), shuffled(list));
  assert.deepEqual([...shuffled(list)].sort((a, b) => a - b), list);
  assert.notDeepEqual(shuffled(list), list);
});

/** A process that carries a profile directory in its command line, as a browser's does. */
function fakeBrowser(driverPid) {
  const dir = join(tmpdir(), `flatshade-gl-${driverPid}-abc123`);
  const child = spawn(process.execPath, ["-e", "setTimeout(() => {}, 120000)", "--", `--user-data-dir=${dir}`], { detached: true, stdio: "ignore" });
  child.unref();
  return child;
}

const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

test("reap stops only browsers of this package whose driver is dead", async () => {
  // a pid that is certainly not running
  const gone = spawn(process.execPath, ["-e", ""], { stdio: "ignore" });
  await new Promise((r) => gone.on("close", r));
  const orphan = fakeBrowser(gone.pid);
  const ofLiveDriver = fakeBrowser(process.pid);
  const stranger = spawn(process.execPath, ["-e", "setTimeout(() => {}, 120000)", "--", `--user-data-dir=${join(tmpdir(), "somebody-elses-profile")}`], { detached: true, stdio: "ignore" });
  stranger.unref();
  try {
    await new Promise((r) => setTimeout(r, 400));
    const dry = await reapStale({ dryRun: true });
    // another user of the package may have stale browsers of its own: look at the one made here
    const mine = (list) => list.killed.filter((k) => k.dir.includes(`flatshade-gl-${gone.pid}-`)).map((k) => k.pid);
    assert.deepEqual(mine(dry), [orphan.pid]);
    assert.ok(alive(orphan.pid), "a dry run kills nothing");
    const real = await reapStale({ graceMs: 1000 });
    assert.deepEqual(mine(real), [orphan.pid]);
    await waitFor(() => !alive(orphan.pid), 5000, "the orphan to die");
    assert.ok(alive(ofLiveDriver.pid), "a browser whose driver runs is left alone");
    assert.ok(alive(stranger.pid), "a process that is not ours is left alone");
  } finally {
    for (const c of [orphan, ofLiveDriver, stranger]) if (alive(c.pid)) process.kill(c.pid, "SIGKILL");
  }
});

test("a driver killed with SIGKILL leaves a browser that `reap` then finds and removes", async () => {
  const child = startDriver(["render", fixture("driver-long-scene.json"), "--look", look("empty.json"), "--raw"]);
  const exited = new Promise((r) => child.on("close", r));
  await waitFor(() => chromeOf(child.pid), 30000, "the browser");
  child.kill("SIGKILL");
  await exited;
  assert.ok(chromeOf(child.pid).length > 0, "SIGKILL cannot be handled, so the browser is still there");
  const dry = await runDriver(["reap", "--dry-run"]);
  assert.match(dry.stderr + dry.stdout.toString(), /would stop pid \d+/);
  const r = await runDriver(["reap"]);
  assert.equal(r.code, 0);
  assert.match(r.stdout.toString(), new RegExp(`driver ${child.pid} is gone`));
  await waitFor(() => chromeOf(child.pid).length === 0, 8000, "the browser to be gone");
  assert.deepEqual(profileFilesOf(child.pid), []);
});

test("the sentinel frame matches its golden here, and a wrong golden is an environment error", async () => {
  const session = await openCaptureSession();
  try {
    const first = await runSentinel(session);
    assert.equal(first.status, "match", `no golden for ${first.key}? run: flatshade-gl render --print-sentinel`);
    const key = sentinelKey(session.chromeVersion, session.renderer);
    const real = sentinelFrame.goldens[key];
    sentinelFrame.goldens[key] = "0".repeat(64);
    try {
      await assert.rejects(() => runSentinel(session), (e) => e instanceof EnvironmentError && e.reason === "sentinel" && e.message.includes(first.sha256) && e.message.includes("0".repeat(64)));
    } finally {
      sentinelFrame.goldens[key] = real;
    }
  } finally {
    await session.close();
  }
});

test("a lost WebGL context is reported instead of producing frames", async () => {
  const session = await openCaptureSession();
  try {
    await session.loadScene({ sceneText: readFileSync(fixture("driver-scene.json"), "utf8"), lookJson: { format: "look-gl/0.1" } });
    await session.startWorkers(2);
    const ok = await session.capture([{ t: 0, index: 0 }], 2);
    assert.deepEqual(ok, [true]);
    await session.evaluate(() => document.querySelector("canvas").getContext("webgl2").getExtension("WEBGL_lose_context").loseContext());
    for (let i = 0; i < 30 && !(await session.contextLost()); i++) await new Promise((r) => setTimeout(r, 100));
    assert.equal(await session.contextLost(), true);
    await assert.rejects(() => session.capture([{ t: 0, index: 1 }], 2), /context lost/);
  } finally {
    await session.close();
  }
});

test("a browser of another version is refused unless --chrome names one", async () => {
  const dir = mkdtempSync(join(tmpdir(), "fsgl-driver-test-"));
  try {
    const r = await runDriver(["render", fixture("driver-scene.json"), "--raw", "--chrome", join(dir, "no-chrome")]);
    assert.equal(r.code, 2);
    assert.equal(r.report.exit.reason, "chrome");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("verify-order: forward, reverse, shuffled and neighbour renders give the same hashes", async () => {
  const r = await runDriver(["verify-order", fixture("driver-scene.json"), "--look", look("all-passes.json"), "--sample", "6"]);
  assert.equal(r.code, 0, r.stderr);
  const doc = JSON.parse(r.stdout.toString());
  assert.equal(doc.identical, true);
  assert.deepEqual(doc.mismatches, []);
  assert.equal(doc.sampledFrames.length, 6);
  assert.equal(new Set(Object.values(doc.orders)).size, 1);
});
