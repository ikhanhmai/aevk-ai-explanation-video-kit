// GPU tests of the debug views of `still --view`: the unlit colour, the light alone, the emit mask, depth, ids
// and the frame before the palette snap. Need the pinned Chrome for Testing and a Metal GPU (see README).
import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { withSession, readLook, framePixels, pixelHex } from "./support/session-helpers.mjs";
import { look as lookPath } from "./support/driver-helpers.mjs";
import { decodePng } from "../src/png-codec.js";
import { createHash } from "node:crypto";

const here = import.meta.dirname;
const litScene = join(here, "scenes/lit-pan.json");
const pixelFull = readLook(lookPath("pixel-full.json"));
const palette = JSON.parse(readFileSync(join(here, "palettes/neutral.json"), "utf8")).ramps.flatMap((r) => r.colours);
const N = 3;
const T = 0.9;
const cli = join(here, "../src/cli-still-hash.js");
const run = (...args) => spawnSync(process.execPath, [cli, ...args], { encoding: "utf8" });

const colours = (frame) => {
  const set = new Set();
  for (let y = 0; y < frame.height; y += N) for (let x = 0; x < frame.width; x += N) set.add(pixelHex(frame, x, y));
  return set;
};
const hashOf = (frame) => createHash("sha256").update(frame.data).digest("hex");
async function view(look, name) {
  return withSession({ scene: litScene, look }, async (s) => {
    await s.call("setView", name);
    return framePixels(s, T);
  });
}

test("the colour view is the scene before any light: the same with and without a light section, and flat mid-tones", async () => {
  const lit = await view(pixelFull, "colour");
  const unlit = await view({ format: "look-gl/0.3", grid: { scale: N }, outline: {} }, "colour");
  assert.equal(hashOf(lit), hashOf(unlit));
  assert.equal(hashOf(lit), hashOf(await view({ ...pixelFull, light: { ...pixelFull.light, clamp: 0.2 } }, "colour")));
  for (const c of colours(lit)) {
    const luma = parseInt(c.slice(1, 3), 16) * 0.2126 + parseInt(c.slice(3, 5), 16) * 0.7152 + parseInt(c.slice(5, 7), 16) * 0.0722;
    assert.ok(luma < 250, `${c} is white`);
  }
});

test("the light view shows the light alone; the final frame is palette colours only and the presnap view has more", async () => {
  const light = await view(pixelFull, "light");
  const colour = await view(pixelFull, "colour");
  assert.notEqual(hashOf(light), hashOf(colour));
  // lit white: every pixel is grey or tinted by the ambient tints and the lamps, never a palette snap
  assert.ok(colours(light).size > palette.length, "the light view is not snapped to the palette");
  const final = await view(pixelFull, "final");
  const presnap = await view(pixelFull, "presnap");
  for (const c of colours(final)) assert.ok(palette.includes(c), `${c} is not a palette colour`);
  assert.ok(colours(presnap).size > palette.length);
  assert.ok(colours(presnap).size > colours(final).size);
});

test("emit, depth and ids views show their attachments", async () => {
  const emit = await view(pixelFull, "emit");
  const lit = [...colours(emit)].filter((c) => c !== "#000000");
  assert.ok(lit.length >= 1 && lit.length <= 12, `${lit.length} emitted colours`);
  assert.ok(colours(emit).has("#000000"), "what does not emit is black");
  const depth = await view(pixelFull, "depth");
  assert.ok(colours(depth).size >= 5);
  const near = pixelHex(depth, 600, 800); // the fish, near
  const far = pixelHex(depth, 100, 100); // the sky, far
  assert.ok(parseInt(near.slice(1, 3), 16) > parseInt(far.slice(1, 3), 16), "near is lighter than far");
  const ids = await view(pixelFull, "ids");
  assert.ok(colours(ids).size >= 10, `${colours(ids).size} id colours`);
});

test("a view that needs a light section is refused when the look has none", async () => {
  const plain = { format: "look-gl/0.3", grid: { scale: N } };
  await withSession({ scene: litScene, look: plain }, async (s) => {
    await assert.rejects(s.call("setView", "light"), /light/);
    await assert.rejects(s.call("setView", "nonsense"), /unknown view/);
    await s.call("setView", "colour");
    await s.call("setView", "final");
  });
});

test("still --view writes the view, and exits 1 for a light view without light and 2 for an unknown view", () => {
  const out = mkdtempSync(join(tmpdir(), "flatshade-gl-views-"));
  const ok = run("still", litScene, "--look", lookPath("pixel-full.json"), "--at", "0.9", "--view", "light", "--out", join(out, "light.png"));
  assert.equal(ok.status, 0, ok.stderr);
  assert.ok(existsSync(join(out, "light.png")));
  const png = decodePng(readFileSync(join(out, "light.png")));
  assert.deepEqual([png.width, png.height], [1920, 1080]);
  const noLight = run("still", litScene, "--look", lookPath("grid-3.json"), "--at", "0.9", "--view", "light", "--out", join(out, "x.png"));
  assert.equal(noLight.status, 1);
  assert.match(noLight.stderr, /light/);
  assert.ok(!existsSync(join(out, "x.png")));
  const bad = run("still", litScene, "--at", "0.9", "--view", "sepia", "--out", join(out, "y.png"));
  assert.equal(bad.status, 2);
  assert.match(bad.stderr, /--view is one of/);
  assert.equal(run("hash", litScene, "--view", "light").status, 2);
});
