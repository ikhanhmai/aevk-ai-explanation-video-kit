// GPU tests of the palette snap and its ordered dither (look-gl/0.3 `palette`): a snapped frame holds only
// palette colours, a dithered pixel is one of two entries of one ramp, the matrix is anchored to the art
// pixels, a held shot does not change, the draw order does not matter, and the driver checks the palette's
// hash and puts its pixels in the look hash. Need the pinned Chrome for Testing and a Metal GPU (see README).
import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { withSession, readLook, framePixels, pixelHex } from "./support/session-helpers.mjs";
import { look as lookPath, runDriver } from "./support/driver-helpers.mjs";
import { buildPalette, writePalette } from "../scripts/build-palette-lut.js";
import { cellOf, lutPixelOf } from "../src/palette-assets.js";

const here = import.meta.dirname;
const litScene = join(here, "scenes/lit-pan.json");
const palette = JSON.parse(readFileSync(join(here, "palettes/neutral.json"), "utf8"));
const pixelFull = readLook(lookPath("pixel-full.json"));
const [W, H, N] = [1920, 1080, 3];
const FRAMES = 60;
const LAST_MOVING_FRAME = 42;

const hexes = palette.ramps.flatMap((r) => r.colours);
const rampOf = Object.fromEntries(palette.ramps.flatMap((r, ri) => r.colours.map((c) => [c, ri])));
const withPalette = (extra) => ({ ...pixelFull, palette: { ...pixelFull.palette, ...extra } });
const distinct = (frame) => {
  const set = new Set();
  for (let y = 0; y < frame.height; y += N) for (let x = 0; x < frame.width; x += N) set.add(pixelHex(frame, x, y));
  return set;
};

test("with dither 0 a frame holds only palette colours, at most as many as the palette has", async () => {
  await withSession({ scene: litScene, look: withPalette({ dither: 0 }) }, async (s) => {
    assert.deepEqual([s.info.width, s.info.height, s.info.pixelPasses.palette], [W, H, true]);
    for (const t of [0.2, 0.9, 1.7]) {
      const colours = distinct(await framePixels(s, t));
      for (const c of colours) assert.ok(hexes.includes(c), `${c} at t=${t} is not a palette colour`);
      assert.ok(colours.size <= hexes.length);
      assert.ok(colours.size >= 8, `only ${colours.size} colours: the frame should use much of the palette`);
    }
  });
});

test("a dithered pixel is one of two entries of one ramp: where dither changes a pixel, both colours are of one ramp", async () => {
  for (const matrix of ["bayer4", "bayer8"]) {
    const frames = {};
    await withSession({ scene: litScene, look: withPalette({ dither: 0 }) }, async (s) => (frames.plain = await framePixels(s, 0.9)));
    await withSession({ scene: litScene, look: withPalette({ dither: 1, matrix }) }, async (s) => (frames.dithered = await framePixels(s, 0.9)));
    let changed = 0;
    for (let y = 0; y < H; y += N) {
      for (let x = 0; x < W; x += N) {
        const [a, b] = [pixelHex(frames.plain, x, y), pixelHex(frames.dithered, x, y)];
        assert.ok(hexes.includes(b), `${b} is not a palette colour`);
        if (a !== b) {
          changed += 1;
          assert.equal(rampOf[a], rampOf[b], `${a} became ${b}: two ramps`);
        }
      }
    }
    console.log(`# ${matrix}, dither 1: ${changed} of ${(W / N) * (H / N)} art pixels take the second entry`);
    assert.ok(changed > 1000, `${matrix}: dither changed only ${changed} pixels`);
  }
});

/** A frame that is one colour from edge to edge, no light, drawn through the palette on a 32 x 32 art grid. */
const flatScene = (hex) => JSON.stringify({
  format: "flatshade/0.1",
  meta: { width: 96, height: 96, duration: 1, fps: 30 },
  style: { background: hex, outline: { color: "#000000", px: 1 } },
  camera: { fov: 35, position: [0, 0, 28], target: [0, 0, 0], near: 1, far: 200 },
  objects: [{ id: "all", type: "polygon", z: -5, outline: false, profile: [[-60, -60], [60, -60], [60, 60], [-60, 60]], fill: hex }],
  timeline: [],
});

test("the ordered matrix is anchored to the art pixels: a flat colour between two entries makes a repeating pattern with the right share", async () => {
  const { lut } = buildPalette(palette);
  const flat = [0x56, 0x56, 0x69];
  const o = lutPixelOf(cellOf(flat[0]), cellOf(flat[1]), cellOf(flat[2]));
  const [a, b, mix] = [lut[o], lut[o + 1], lut[o + 2]];
  assert.ok(mix > 30 && mix <= 128, `the test colour should lie between two entries (mix ${mix})`);
  const [colourA, colourB] = [hexes[a], hexes[b]];
  for (const [matrix, period] of [["bayer4", 4], ["bayer8", 8]]) {
    const look = { format: "look-gl/0.3", grid: { scale: 3 }, palette: { ...pixelFull.palette, dither: 1, matrix } };
    await withSession({ sceneText: flatScene("#565669"), look }, async (s) => {
      const frame = await framePixels(s, 0);
      const side = 32;
      const art = (x, y) => pixelHex(frame, x * N, y * N);
      const seen = new Set();
      let second = 0;
      for (let y = 0; y < side; y++) {
        for (let x = 0; x < side; x++) {
          seen.add(art(x, y));
          if (art(x, y) === colourB) second += 1;
          assert.equal(art(x, y), art((x + period) % side, y), `${matrix}: row ${y} repeats every ${period}`);
          assert.equal(art(x, y), art(x, (y + period) % side), `${matrix}: column ${x} repeats every ${period}`);
        }
      }
      assert.deepEqual([...seen].sort(), [colourA, colourB].sort());
      const share = second / (side * side);
      const cells = period * period;
      assert.ok(Math.abs(share - mix / 255) <= 1 / cells + 1e-9, `${matrix}: ${share} of pixels take the second entry, the table says ${mix / 255}`);
    });
  }
});

test("held shot: with the dither on, no pixel changes between frames of a held shot", async () => {
  await withSession({ scene: litScene, look: pixelFull }, async (s) => {
    const list = [];
    for (let i = LAST_MOVING_FRAME + 1; i < FRAMES; i++) list.push({ t: i / 30, index: i });
    const hashes = await s.call("hashFrames", list);
    assert.equal(new Set(hashes).size, 1, "the held frames differ");
  });
});

test("forward, reverse, shuffled and neighbour orders give the same hash for 60 frames with every pass on", async () => {
  const { frameOrder } = await import("../src/cli-still-hash.js");
  const byOrder = {};
  for (const order of ["forward", "reverse", "shuffle", "neighbour"]) {
    await withSession({ scene: litScene, look: pixelFull }, async (s) => {
      assert.ok([...Object.values(s.info.passes), ...Object.values(s.info.pixelPasses)].every(Boolean), "every pass is built");
      const plan = frameOrder(0, FRAMES - 1, order);
      const hashes = new Map();
      const got = await s.call("hashFrames", plan.map((p) => ({ t: p.index / s.info.fps, index: p.index })));
      plan.forEach((p, k) => p.keep && hashes.set(p.index, got[k]));
      byOrder[order] = Array.from({ length: FRAMES }, (_, i) => hashes.get(i));
    });
  }
  for (const order of ["reverse", "shuffle", "neighbour"]) assert.deepEqual(byOrder[order], byOrder.forward, order);
  assert.ok(new Set(byOrder.forward).size >= 30, "the frames are not blank or repeated");
});

test("the driver refuses a palette whose hash differs, and the palette's pixels are part of the look hash", async () => {
  const dir = mkdtempSync(join(tmpdir(), "palette-driver-"));
  try {
    const first = writePalette(palette, join(dir, "a"));
    const changed = JSON.parse(JSON.stringify(palette));
    changed.ramps[0].colours[2] = "#484a5c";
    const second = writePalette(changed, join(dir, "b"));
    assert.notEqual(first.sha256, second.sha256);
    const lookFor = (name, sha256, file) => {
      const path = join(dir, name);
      writeFileSync(path, JSON.stringify({ ...pixelFull, palette: { ...pixelFull.palette, lut: file, sha256 } }));
      return path;
    };
    const run = (look) => runDriver(["render", litScene, "--look", look, "--raw", "--frames", "10:12"]);
    const a = await run(lookFor("look-a.json", first.sha256, "a.lut.png"));
    const b = await run(lookFor("look-b.json", second.sha256, "b.lut.png"));
    assert.equal(a.code, 0, a.stderr);
    assert.equal(b.code, 0, b.stderr);
    assert.notEqual(a.report.versions.lookSha256, b.report.versions.lookSha256);
    assert.ok(!a.stdout.equals(b.stdout), "a different palette gives different frames");

    const wrong = await run(lookFor("look-wrong.json", first.sha256, "b.lut.png"));
    assert.equal(wrong.code, 1);
    assert.equal(wrong.report.exit.reason, "invalid-look");
    assert.match(wrong.stderr, /has sha256 .* not the .* the look names/);
    assert.equal(wrong.stdout.length, 0);

    const missing = await run(lookFor("look-missing.json", first.sha256, "nope.lut.png"));
    assert.equal(missing.code, 1);
    assert.match(missing.stderr, /cannot read the palette table/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
