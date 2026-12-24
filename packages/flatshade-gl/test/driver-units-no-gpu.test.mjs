// The parts of the capture driver that need no browser and no GPU: the report document, the frame sample, the
// shuffle, and the logic of `reap` (which browsers it stops and which it leaves alone). CI runs this file on Linux.
import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { buildReport, percentile } from "../src/run-report.js";
import { orderDocument, sampleFrames, shuffled } from "../src/cli-verify-order.js";
import { reap } from "../src/cli-reap.js";
import { startPageServer, MAX_SINK_BYTES } from "../src/page-server.js";
import { ourProfileOf, reapStale } from "../src/process-group-cleanup.js";

const sink = () => ({ text: "", write(s) { this.text += s; } });
const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};
const waitFor = async (fn, ms, what) => {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (fn()) return;
    await new Promise((r) => setTimeout(r, 50));
  }
  assert.fail(`timed out waiting for ${what}`);
};
/** A process that carries a profile directory in its command line, as a browser's does. */
const standIn = (dir) => {
  const child = spawn(process.execPath, ["-e", "setTimeout(() => {}, 120000)", "--", `--user-data-dir=${dir}`], { detached: true, stdio: "ignore" });
  child.unref();
  return child;
};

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

test("the order document names every frame that differs from forward, delivered frames included", () => {
  const frames = [0, 5, 9];
  const hashes = (...h) => new Map(frames.map((f, k) => [f, h[k]]));
  const facts = { frames, total: 10, chrome: "1", renderer: "gpu", reused: 1 };
  const same = orderDocument("s.json", { ...facts, orders: { forward: hashes("a", "b", "c"), reverse: hashes("a", "b", "c"), render: hashes("a", "b", "c") } });
  assert.equal(same.identical, true);
  assert.equal(same.orders.render, same.orders.forward);
  const off = orderDocument("s.json", { ...facts, orders: { forward: hashes("a", "b", "c"), reverse: hashes("a", "x", "c"), render: hashes("a", "b", null) } });
  assert.equal(off.identical, false);
  assert.deepEqual(off.mismatches, [
    { order: "reverse", frame: 5, forward: "b", other: "x" },
    { order: "render", frame: 9, forward: "c", other: null },
  ]);
});

test("the report has one shape for a failure before any frame and for a finished run", () => {
  const failed = buildReport({ exit: { code: 2, reason: "environment" }, versions: { node: "x" }, wallMs: 12.4, batchMsPerFrame: [], message: "no GPU" });
  assert.equal(failed.format, "flatshade-gl-render-report/1");
  assert.deepEqual(failed.exit, { code: 2, reason: "environment", message: "no GPU", diagnostics: null });
  assert.equal(failed.frames, 0);
  assert.equal(failed.wallMs, 12);
  assert.deepEqual(failed.msPerFrame, { mean: null, p50: null, p95: null, per: "batch of frames" });
  assert.equal(failed.frameSha256, null);
  const done = buildReport({ exit: { code: 0, reason: "done" }, versions: {}, frames: 10, wallMs: 1000, loopMs: 500, batchMsPerFrame: [40, 60], hashes: ["a"], lookHash: "h" });
  assert.equal(done.msPerFrame.mean, 50);
  assert.equal(done.versions.lookSha256, "h");
  assert.deepEqual(Object.keys(done).sort(), Object.keys(failed).sort());
});

test("reap stops only browsers of this package whose driver is dead", async () => {
  const gone = spawn(process.execPath, ["-e", ""], { stdio: "ignore" });
  await new Promise((r) => gone.on("close", r));
  const orphan = standIn(join(tmpdir(), `flatshade-gl-${gone.pid}-abc123`));
  const ofLiveDriver = standIn(join(tmpdir(), `flatshade-gl-${process.pid}-abc123`));
  const stranger = standIn(join(tmpdir(), "somebody-elses-profile"));
  try {
    await new Promise((r) => setTimeout(r, 400));
    const mine = (list) => list.killed.filter((k) => k.dir.includes(`flatshade-gl-${gone.pid}-`)).map((k) => k.pid);
    const dry = await reapStale({ dryRun: true });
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

test("the reap command reports what it would do and refuses an unknown argument", async () => {
  const out = sink();
  const err = sink();
  assert.equal(await reap(["reap", "--dry-run"], out, err), 0);
  assert.match(out.text, /reap: \d+ process\(es\) would stop, \d+ file\(s\) found/);
  const bad = sink();
  assert.equal(await reap(["reap", "--now"], sink(), bad), 64);
  assert.match(bad.text, /unknown argument --now/);
});

test("a profile directory counts as ours only inside the temp directory, spaces in the path included", async () => {
  const gone = spawn(process.execPath, ["-e", ""], { stdio: "ignore" });
  await new Promise((r) => gone.on("close", r));
  const name = `flatshade-gl-${gone.pid}-abc123`;
  assert.equal(ourProfileOf(`chrome --user-data-dir=${join(tmpdir(), name)} --headless`), join(tmpdir(), name));
  assert.equal(ourProfileOf(`chrome --user-data-dir=/home/someone/${name} --headless`), null);
  assert.equal(ourProfileOf(`chrome --user-data-dir=${join(tmpdir(), "sub", name)}`), null);
  const outside = standIn(join("/", "private-not-temp", name));
  const savedTmp = process.env.TMPDIR;
  const spaced = mkdtempSync(join(tmpdir(), "with space "));
  const inSpaced = standIn(join(spaced, name));
  try {
    await new Promise((r) => setTimeout(r, 400));
    process.env.TMPDIR = spaced;
    mkdirSync(join(spaced, name));
    assert.equal(ourProfileOf(`chrome --user-data-dir=${join(spaced, name)} --headless`), join(spaced, name));
    const dry = await reapStale({ dryRun: true });
    const found = dry.killed.map((k) => k.pid);
    assert.ok(found.includes(inSpaced.pid), "a profile under a temp directory with spaces is found");
    assert.ok(!found.includes(outside.pid), "a profile outside the temp directory is left alone");
  } finally {
    if (savedTmp === undefined) delete process.env.TMPDIR;
    else process.env.TMPDIR = savedTmp;
    for (const c of [outside, inSpaced]) if (alive(c.pid)) process.kill(c.pid, "SIGKILL");
    rmSync(spaced, { recursive: true, force: true });
  }
});

test("the sink takes a POST only at this run's token and refuses an oversized body", async () => {
  const server = await startPageServer();
  try {
    const token = new URL(server.url).searchParams.get("sink");
    assert.match(token, /^[0-9a-f]{32}$/);
    const origin = new URL(server.url).origin;
    const post = (path, body) => fetch(origin + path, { method: "POST", body }).then((r) => r.status);
    assert.equal(await post("/sink?name=frame-0", "x"), 405, "the old tokenless path is gone");
    assert.equal(await post("/sink/wrong?name=frame-0", "x"), 405);
    assert.equal(await post(`/sink/${token}?name=frame-0`, "abc"), 204);
    assert.equal(server.uploads.get("frame-0").toString(), "abc");
    const big = await post(`/sink/${token}?name=frame-1`, new Uint8Array(MAX_SINK_BYTES + 1));
    assert.equal(big, 413);
    assert.ok(!server.uploads.has("frame-1"));
  } finally {
    await server.close();
  }
});
