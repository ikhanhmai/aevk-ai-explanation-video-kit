// render-parts: the ranges of a chapter's parts, drawn side by side in one browser, are the frames `render` gives, and the
// draw-order check beside them covers the frames that were handed over. Needs a Metal GPU (see README).
import test, { afterEach } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { anyDriverChrome, look, runDriver } from "./support/driver-helpers.mjs";
import { readPacked } from "./support/packed-stream.mjs";
import { sha256Hex } from "../src/run-report.js";

const scene = join(import.meta.dirname, "scenes/pan-and-mover.json");
const { width: W, height: H } = JSON.parse(readFileSync(scene, "utf8")).meta;
const grid = ["--look", look("grid-4.json")];

const dirs = [];
function scratch() {
  dirs.push(mkdtempSync(join(tmpdir(), "fsgl-parts-test-")));
  return dirs.at(-1);
}
afterEach(() => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true });
  assert.deepEqual(anyDriverChrome(), [], "a browser was left running");
});

test("every range is what render gives for its frames, and the check draws what was handed over", async () => {
  const dir = scratch();
  const file = (name) => join(dir, name);
  // the second part is another cut of the same scene: a part checks its own frames only
  const parts = [
    { scene, sample: 6, check: file("order.1"), ranges: [{ frames: [0, 25], out: file("a"), report: file("a.json") }, { frames: [25, 60], out: file("b") }] },
    { scene, sample: 4, check: file("order.2"), ranges: [{ frames: [30, 50], out: file("c") }] },
    { scene, ranges: [{ frames: [58, 60], out: file("d") }] },
  ];
  writeFileSync(file("parts.json"), JSON.stringify({ parts }));
  const r = await runDriver(["render-parts", file("parts.json"), ...grid]);
  assert.equal(r.code, 0, r.stderr);

  const whole = await runDriver(["render", scene, ...grid, "--raw", "--art-size"]);
  assert.equal(whole.code, 0, whole.stderr);
  const size = (W / 4) * (H / 4) * 4;
  const frame = (f) => whole.stdout.subarray(f * size, (f + 1) * size);
  for (const { frames: [a, b], out } of parts.flatMap((p) => p.ranges)) {
    const got = readPacked(readFileSync(out));
    assert.deepEqual([got.width, got.height, got.frames.length], [W / 4, H / 4, b - a]);
    got.frames.forEach((pixels, k) => assert.ok(frame(a + k).equals(Buffer.from(pixels.buffer)), `frame ${a + k}`));
  }
  assert.equal(JSON.parse(readFileSync(file("a.json"), "utf8")).frames, 25);

  const [one, two] = ["order.1", "order.2"].map((name) => JSON.parse(readFileSync(file(name), "utf8")));
  for (const doc of [one, two]) {
    assert.equal(doc.identical, true);
    assert.deepEqual(Object.keys(doc.orders).sort(), ["capture", "forward", "neighbour", "render", "reverse", "shuffle"]);
    assert.equal(new Set(Object.values(doc.orders)).size, 1);
  }
  // spread over the part's own frames, with both ends of every range
  assert.deepEqual(one.sampledFrames, [0, 12, 24, 25, 35, 47, 59]);
  assert.deepEqual(two.sampledFrames, [30, 36, 43, 49]);
  const forward = two.sampledFrames.map((f) => sha256Hex(frame(f))).join("\n");
  assert.equal(two.orders.render, sha256Hex(forward), "the hashes are those of the frames at the grid size");
});

test("with --wait the parts file may come later, and without it a missing one is refused at once", async () => {
  const dir = scratch();
  const file = join(dir, "parts.json");
  const missing = await runDriver(["render-parts", file, ...grid]);
  assert.equal(missing.code, 64, missing.stderr);
  assert.match(missing.stderr, /cannot read the parts file/);
  const run = runDriver(["render-parts", file, ...grid, "--wait", "60"]);
  await new Promise((r) => setTimeout(r, 1500));
  writeFileSync(`${file}.part`, JSON.stringify({ parts: [{ scene, ranges: [{ frames: [0, 2], out: join(dir, "out") }] }] }));
  renameSync(`${file}.part`, file);
  const late = await run;
  assert.equal(late.code, 0, late.stderr);
  assert.equal(readPacked(readFileSync(join(dir, "out"))).frames.length, 2);
});

test("a range that cannot be drawn fails the run, names its frames and leaves no check", async () => {
  const dir = scratch();
  const write = (parts) => writeFileSync(join(dir, "parts.json"), JSON.stringify({ parts }));
  const refused = async (parts, code, says) => {
    write(parts);
    const r = await runDriver(["render-parts", join(dir, "parts.json"), ...grid]);
    assert.equal(r.code, code, r.stderr);
    assert.match(r.stderr, says);
    assert.equal(existsSync(join(dir, "check")), false);
  };
  const [out, check] = [join(dir, "out"), join(dir, "check")];
  const good = { frames: [0, 5], out };
  await refused([{ scene, sample: 4, check, ranges: [good, { frames: [50, 70], out: join(dir, "late") }] }], 64, /frames 50:70: .*--frames/);
  await refused([{ scene, ranges: [{ frames: [5, 5], out }] }], 64, /parts file wants/);
  await refused([{ scene, sample: 4, ranges: [good] }], 64, /parts file wants/);
  await refused([], 64, /parts file wants/);
  await refused([{ scene: join(dir, "none.json"), ranges: [good] }], 64, /cannot read a scene/);
  writeFileSync(join(dir, "broken.json"), JSON.stringify({ format: "flatshade/0.0" }));
  await refused([{ scene: join(dir, "broken.json"), sample: 4, check, ranges: [good] }], 1, /FS0/);
  await refused([{ scene, sample: 4, check, ranges: [{ frames: [0, 5], out: join(dir, "no", "such", "place") }] }], 2, /cannot open/);
});
