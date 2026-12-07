// GPU tests of sprite objects: a polygon whose id ends in sprite-<name>-<cell> shows that atlas cell, one texel an art
// pixel on the grid, with its transparent texels showing what lies behind and an opaque object in front hiding it;
// another cell of the same atlas shows other pixels; a scene without sprites draws the same bytes with or without a
// sprite look; an unknown sprite is refused at load. Need the pinned Chrome for Testing and a Metal GPU (see README).
import test, { after, afterEach } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { withSession, framePixels } from "./support/session-helpers.mjs";
import { anyDriverChrome } from "./support/driver-helpers.mjs";
import { SessionError } from "../src/gl-session.js";
import { atlasHash } from "../src/sprite-atlas-assets.js";
import { encodeRgba } from "../src/png-codec.js";

const dir = mkdtempSync(join(tmpdir(), "fsgl-sprite-gpu-"));
const SIZE = 64;
const GRID = 4;
// fov 30 at this distance: one scene unit is one output pixel on the plane z = 0
const DIST = SIZE / 2 / Math.tan((15 * Math.PI) / 180);
const BACK = [32, 64, 96];
const FRONT = [200, 180, 40];

// The atlas: two 4 x 4 cells side by side. Cell 0's texel (tx, ty) is (40 + 40 tx, 30 + 50 ty, 220); its top-left
// texel is transparent. Cell 1 is (250 - 20 tx, 10, 10 + 30 ty), all opaque.
const atlas = new Uint8Array(8 * 4 * 4);
const cell0 = (tx, ty) => [40 + 40 * tx, 30 + 50 * ty, 220];
const cell1 = (tx, ty) => [250 - 20 * tx, 10, 10 + 30 * ty];
for (let ty = 0; ty < 4; ty++) {
  for (let tx = 0; tx < 4; tx++) {
    atlas.set([...cell0(tx, ty), tx === 0 && ty === 0 ? 0 : 255], (ty * 8 + tx) * 4);
    atlas.set([...cell1(tx, ty), 255], (ty * 8 + 4 + tx) * 4);
  }
}
writeFileSync(join(dir, "coho.png"), encodeRgba(8, 4, atlas));
const spriteLook = {
  format: "look-gl/0.4",
  grid: { scale: GRID, snap: "group" },
  sprites: { coho: { atlas: "coho.png", sha256: atlasHash(8, 4, atlas), cell: [4, 4], count: 2 } },
};
const plainLook = { format: "look-gl/0.3", grid: { scale: GRID, snap: "group" } };

const hex = (rgb) => `#${rgb.map((c) => c.toString(16).padStart(2, "0")).join("")}`;
const rect = (x0, y0, x1, y1) => [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];

/** The sprite (a 16 x 16 unit square at the centre, 4 x 4 art pixels) over a backdrop, with an opaque block in front of its right half. */
function scene(spriteId, { front = true, decal = true } = {}) {
  const objects = [
    { id: "back", type: "polygon", z: -10, profile: rect(-60, -60, 60, 60), fill: hex(BACK) },
    { id: spriteId, type: "polygon", z: 0, profile: rect(-8, -8, 8, 8), fill: "#ff00ff", ...(decal ? { outline: false } : {}) },
  ];
  if (front) objects.push({ id: "front", type: "polygon", z: 5, profile: rect(0, -30, 30, 30), fill: hex(FRONT) });
  return JSON.stringify({
    format: "flatshade/0.1", meta: { width: SIZE, height: SIZE, duration: 1, fps: 30 },
    style: { background: "#000000", outline: { color: "#111111", px: 1 } },
    camera: { fov: 30, position: [0, 0, DIST], target: [0, 0, 0] }, objects,
  });
}

/** The colour at the centre of art pixel (col, row) of the frame. */
const artPixel = (frame, col, row) => {
  const o = ((row * GRID + GRID / 2) * frame.width + col * GRID + GRID / 2) * 4;
  return [frame.data[o], frame.data[o + 1], frame.data[o + 2]];
};
const near = (a, b) => a.every((v, k) => Math.abs(v - b[k]) <= 1);

afterEach(() => {
  assert.deepEqual(anyDriverChrome(), [], "a browser was left running");
});
after(() => rmSync(dir, { recursive: true, force: true }));

for (const decal of [true, false]) {
  test(`a sprite ${decal ? "decal" : "opaque object"} shows its cell one texel an art pixel, behind the block in front`, async () => {
    await withSession({ sceneText: scene("fish.sprite-coho-0", { decal }), look: spriteLook, lookDir: dir }, async (s) => {
      const frame = await framePixels(s, 0);
      // the square covers art pixels 6 to 9 on both axes; the block in front covers columns 8 and up
      for (let ty = 0; ty < 4; ty++) {
        for (let tx = 0; tx < 4; tx++) {
          const got = artPixel(frame, 6 + tx, 6 + ty);
          const want = tx >= 2 ? FRONT : tx === 0 && ty === 0 ? BACK : cell0(tx, ty);
          assert.ok(near(got, want), `texel ${tx},${ty}: ${got} is not ${want}`);
        }
      }
      assert.ok(near(artPixel(frame, 5, 6), BACK), "nothing of the sprite leaks out of its square");
    });
  });
}

test("another cell of the same atlas shows its own pixels", async () => {
  await withSession({ sceneText: scene("fish.sprite-coho-1", { front: false }), look: spriteLook, lookDir: dir }, async (s) => {
    const frame = await framePixels(s, 0);
    for (let ty = 0; ty < 4; ty++) {
      for (let tx = 0; tx < 4; tx++) assert.ok(near(artPixel(frame, 6 + tx, 6 + ty), cell1(tx, ty)), `texel ${tx},${ty}`);
    }
  });
});

test("a scene without sprites draws the same bytes with the sprite look and without it", async () => {
  const text = scene("fish", { front: true });
  const hashOf = (look) => withSession({ sceneText: text, look, lookDir: dir }, async (s) => (await s.call("hashFrames", [{ t: 0, index: 0 }]))[0]);
  assert.equal(await hashOf(spriteLook), await hashOf(plainLook));
});

test("a sprite the look does not hold is refused when the scene loads", async () => {
  for (const [id, look] of [["fish.sprite-pike-0", spriteLook], ["fish.sprite-coho-2", spriteLook], ["fish.sprite-coho-0", plainLook]]) {
    await assert.rejects(
      withSession({ sceneText: scene(id), look, lookDir: dir }, async () => {}),
      (e) => e instanceof SessionError && e.kind === "scene" && /FSGL0002|sprite/.test(JSON.stringify(e.details ?? e.message)),
      id,
    );
  }
});
