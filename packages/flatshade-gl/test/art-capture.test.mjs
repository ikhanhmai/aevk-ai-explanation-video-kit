// Frames taken at the grid size (art-frame-codec.js): the same bytes as the full-frame PNG path, still frames
// reused and moving ones drawn, and the checks that would catch a wrong reuse. Needs a Metal GPU (see README).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { look as lookPath, runDriver } from "./support/driver-helpers.mjs";
import { readLook } from "./support/session-helpers.mjs";
import { openCaptureSession } from "../src/capture-session.js";
import { unpackFrame } from "../src/art-frame-codec.js";
import { lookAssetsFor } from "../src/gl-session.js";
import { sha256Hex } from "../src/run-report.js";

const scene = join(import.meta.dirname, "scenes/pan-and-mover.json");
const { width: W, height: H } = JSON.parse(readFileSync(scene, "utf8")).meta;
const render = (...rest) => runDriver(["render", scene, "--look", lookPath("grid-4.json"), "--raw", ...rest]);

test("packed frames, reloaded pages and the PNG path give the same bytes, and still frames are not drawn again", async () => {
  const png = await render("--png-capture");
  const art = await render();
  const reloaded = await render("--reload-every", "20");
  for (const r of [png, art, reloaded]) assert.equal(r.code, 0, r.stderr);
  assert.ok(art.stdout.equals(png.stdout));
  assert.equal(reloaded.report.reloads, 2);
  assert.ok(reloaded.stdout.equals(png.stdout));
  assert.equal(png.report.capture.transfer, "png");
  assert.equal(art.report.capture.transfer, "art");
  // the scene moves up to frame 42 and holds to 59
  assert.ok(art.report.capture.drawn >= 40 && art.report.capture.drawn < 50, `${art.report.capture.drawn} frames drawn`);
});

test("a look without a grid sends its pixels as they are: the bytes of the PNG path, over more frames than are in flight", async () => {
  for (const name of ["all-passes.json", "empty.json"]) {
    const full = (...rest) => runDriver(["render", scene, "--look", lookPath(name), "--raw", "--frames", "20:47", ...rest]);
    const [raw, png] = [await full(), await full("--png-capture")];
    for (const r of [raw, png]) assert.equal(r.code, 0, r.stderr);
    assert.deepEqual([raw, png].map((r) => r.report.capture.transfer), ["raw", "png"]);
    assert.equal(raw.stdout.length, 27 * W * H * 4);
    assert.ok(raw.stdout.equals(png.stdout), name);
  }
});

test("--art-size writes one pixel per art pixel of the same frames", async () => {
  const full = await render("--frames", "30:50");
  const art = await render("--frames", "30:50", "--art-size");
  assert.equal(art.code, 0, art.stderr);
  const [w, h] = [W / 4, H / 4];
  assert.equal(art.stdout.length, 20 * w * h * 4);
  for (const f of [0, 7, 19]) {
    for (let y = 0; y < H; y += 3) {
      for (let x = 0; x < W; x += 5) {
        assert.equal(full.stdout.readUInt32LE((f * W * H + y * W + x) * 4), art.stdout.readUInt32LE((f * w * h + (y >> 2) * w + (x >> 2)) * 4));
      }
    }
  }
});

test("--art-size refuses a look without a grid", async () => {
  const r = await runDriver(["render", scene, "--look", lookPath("empty.json"), "--raw", "--art-size"]);
  assert.equal(r.code, 64, r.stderr);
  assert.equal(r.stdout.length, 0);
});

test("grain changes every frame, so no frame is reused; grain after the upscale goes by PNG", async () => {
  const session = await openCaptureSession();
  try {
    const load = (grain) => session.loadScene({ sceneText: readFileSync(scene, "utf8"), lookJson: { ...readLook(lookPath("grid-4.json")), grain } });
    const info = await load({ amount: 0.05, seed: 3 });
    assert.equal(info.artCapture, true);
    const { frames } = await session.captureArt([50, 51, 52].map((index) => ({ t: index / info.fps, index })));
    assert.ok(frames.every((f) => f.drawn));
    assert.equal(new Set(frames.map((f) => f.checksum)).size, 3);
    assert.equal((await load({ amount: 0.05, seed: 3, after_upscale: true })).artCapture, false);
  } finally {
    await session.close();
  }
});

test("an id pass in between, a stale picture and a lost context are all caught", async () => {
  const session = await openCaptureSession();
  try {
    const info = await session.loadScene({ sceneText: readFileSync(scene, "utf8"), lookJson: readLook(lookPath("grid-4.json")) });
    const at = (index, audit) => ({ t: index / info.fps, index, ...(audit ? { audit } : {}) });
    const held = (await session.captureArt([at(50), at(51)])).frames;
    assert.deepEqual(held.map((f) => f.drawn), [true, false]);
    // the id pass draws another frame: frame 10's geometry is now in the buffers, so frame 10 must be drawn, not reused
    await session.call("idPass", 10 / info.fps, 10);
    const [after] = (await session.captureArt([at(10)])).frames;
    assert.equal(after.drawn, true);
    assert.notEqual(after.checksum, held[0].checksum);
    // a picture that no longer matches its inputs: the audit of a frame that would be reused refuses it
    await session.captureArt([at(50)]);
    await session.evaluate(() => {
      const { getContext } = HTMLCanvasElement.prototype;
      const gl = getContext.call(document.querySelector("canvas"), "webgl2");
      const read = gl.readPixels;
      gl.readPixels = function (...a) {
        read.apply(gl, a);
        a[6][0] ^= 1;
      };
    });
    await assert.rejects(() => session.captureArt([at(51, true)]), /frame 51/);
    await session.evaluate(() => document.querySelector("canvas").getContext("webgl2").getExtension("WEBGL_lose_context").loseContext());
    await assert.rejects(() => session.captureArt([at(20)]), /context lost/);
  } finally {
    await session.close();
  }
});

test("hashes at the grid size are those of the captured pixels, in any order and any number at a time", async () => {
  const session = await openCaptureSession();
  try {
    const info = await session.loadScene({ sceneText: readFileSync(scene, "utf8"), lookJson: readLook(lookPath("grid-4.json")) });
    const at = (index) => ({ t: index / info.fps, index });
    // more frames than go into one readback
    const frames = Array.from({ length: 50 }, (_, k) => (k * 7) % 60);
    const inOrder = [...frames].sort((a, b) => a - b);
    const packed = await session.captureArt(inOrder.map(at));
    const words = new Uint32Array(new Uint8Array(Buffer.from(packed.data, "base64")).buffer);
    const held = new Uint32Array(info.idWidth * info.idHeight);
    const want = new Map();
    let from = 0;
    packed.frames.forEach((f, k) => {
      unpackFrame(words.subarray(from, (from += f.words)), held);
      want.set(inOrder[k], sha256Hex(new Uint8Array(held.buffer)));
    });
    assert.ok(new Set(want.values()).size > 30, "the scene moves");
    for (const options of [{}, { fresh: true }, { fresh: true, whole: true }]) {
      const got = await session.call("hashArt", frames.map(at), options);
      assert.deepEqual(got, frames.map((f) => want.get(f)), JSON.stringify(options));
    }
    // a canvas that shows something else than the grid-size frame
    await session.evaluate(() => {
      const gl = HTMLCanvasElement.prototype.getContext.call(document.querySelector("canvas"), "webgl2");
      const read = gl.readPixels;
      gl.readPixels = function (...a) {
        read.apply(gl, a);
        if (gl.getParameter(gl.READ_FRAMEBUFFER_BINDING) === null) a[6][a[6].length - 4] ^= 1;
      };
    });
    await assert.rejects(() => session.call("hashArt", [at(20)], { whole: true }), /frame 20: .*not the frame on the canvas/);
    assert.deepEqual(await session.call("hashArt", [at(20)]), [want.get(20)]);
  } finally {
    await session.close();
  }
});

test("passes at strength 0 are left out, which changes no pixel", async () => {
  const session = await openCaptureSession();
  try {
    const list = [0, 13, 26, 39].map((index) => ({ t: index / 30, index }));
    const { haze, bloom, ...base } = readLook(lookPath("grid-4.json"));
    const hashes = async (look, assets = null) => {
      const info = await session.loadScene({ sceneText: readFileSync(scene, "utf8"), lookJson: look, assets });
      return { passes: info.passes, hashes: await session.call("hashArt", list, { whole: true }) };
    };
    // not 0 for the page, which draws the passes, but 0 as the GPU's 32-bit number
    const nothing = 1e-60;
    const drawn = await hashes({ ...base, haze: { ...haze, strength: nothing }, bloom: { ...bloom, strength: nothing } });
    const left = await hashes({ ...base, haze: { ...haze, strength: 0 }, bloom: { ...bloom, strength: 0 } });
    assert.deepEqual([drawn.passes.haze, drawn.passes.bloom, left.passes.haze, left.passes.bloom], [true, true, false, false]);
    assert.deepEqual(left.hashes, drawn.hashes);
    assert.notDeepEqual((await hashes({ ...base, haze, bloom })).hashes, left.hashes);

    // with no other use for the grade pass, bloom at strength 0 keeps it: it clamps the colour
    const { key, grade, vignette, ...bare } = base;
    const clamped = await hashes({ ...bare, bloom: { ...bloom, strength: 0 } });
    assert.equal(clamped.passes.grade, true);
    assert.deepEqual(clamped.hashes, (await hashes({ ...bare, bloom: { ...bloom, strength: nothing } })).hashes);

    // but not before the palette snap, which clamps itself
    const { grade: _, key: __, vignette: ___, haze: ____, ...snapped } = readLook(lookPath("pixel-full.json"));
    const assets = lookAssetsFor(snapped, dirname(lookPath("pixel-full.json")));
    const [out, on] = [await hashes({ ...snapped, bloom: { ...bloom, strength: 0 } }, assets), await hashes({ ...snapped, bloom: { ...bloom, strength: nothing } }, assets)];
    assert.deepEqual([out.passes.grade, on.passes.grade], [false, true]);
    assert.deepEqual(out.hashes, on.hashes);
  } finally {
    await session.close();
  }
});

test("verify-order checks the capture path, reuse included", async () => {
  const good = await runDriver(["verify-order", scene, "--look", lookPath("grid-4.json"), "--sample", "12"]);
  assert.equal(good.code, 0, good.stderr);
  const doc = JSON.parse(good.stdout.toString());
  assert.equal(doc.orders.capture, doc.orders.forward);
  assert.ok(doc.reusedFrames >= 2, `${doc.reusedFrames} reused`);

});
