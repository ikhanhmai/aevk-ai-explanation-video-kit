// GPU tests of the pixel grid (look-gl/0.2 `grid`): whole art pixels, whole-pixel snapping of rigid
// motion, held shots, order independence, the id pass at grid size and the cost. Need the pinned
// Chrome for Testing and a Metal GPU (see README).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { withSession, glIds, readLook, scenes, looks } from "./support/session-helpers.mjs";
import { look as lookPath, runDriver } from "./support/driver-helpers.mjs";
import { cpuFrame } from "./support/flatshade-cli.mjs";
import { idAgreement, overlayEntityValues } from "./support/agreement.mjs";
import { decodePng } from "../src/png-codec.js";
import { scene400 } from "./support/scene-400-objects.mjs";

const panScene = join(import.meta.dirname, "scenes/pan-and-mover.json");
const panSceneJson = JSON.parse(readFileSync(panScene, "utf8"));
const [W, H] = [panSceneJson.meta.width, panSceneJson.meta.height];
const FRAMES = 60;
// the camera and the fish move from 0 to 1.4 s (frame 42) and hold after it
const LAST_MOVING_FRAME = 42;

/** The number of n x n output blocks that hold more than one colour. */
function mixedBlocks(rgba, width, height, n) {
  let mixed = 0;
  for (let by = 0; by < height; by += n) {
    for (let bx = 0; bx < width; bx += n) {
      const first = (by * width + bx) * 4;
      let same = true;
      for (let y = by; y < by + n && same; y++) {
        for (let x = bx; x < bx + n; x++) {
          const o = (y * width + x) * 4;
          if (rgba[o] !== rgba[first] || rgba[o + 1] !== rgba[first + 1] || rgba[o + 2] !== rgba[first + 2] || rgba[o + 3] !== rgba[first + 3]) {
            same = false;
            break;
          }
        }
      }
      if (!same) mixed += 1;
    }
  }
  return mixed;
}

for (const n of [3, 4]) {
  test(`render --raw with grid ${n}: every ${n}x${n} block is one colour on all ${FRAMES} frames, held frames do not change, the report names the grid`, async () => {
    const r = await runDriver(["render", panScene, "--look", lookPath(`grid-${n}.json`), "--raw"]);
    assert.equal(r.code, 0, r.stderr);
    const frameBytes = W * H * 4;
    assert.equal(r.stdout.length, FRAMES * frameBytes, "the output stays at the scene size");
    assert.deepEqual(r.report.grid, { scale: n, snap: "group", width: W / n, height: H / n });
    for (let i = 0; i < FRAMES; i++) {
      const frame = r.stdout.subarray(i * frameBytes, (i + 1) * frameBytes);
      assert.equal(mixedBlocks(frame, W, H, n), 0, `frame ${i}`);
    }
    let changed = 0;
    for (let i = LAST_MOVING_FRAME + 1; i < FRAMES - 1; i++) {
      const a = r.stdout.subarray(i * frameBytes, (i + 1) * frameBytes);
      const b = r.stdout.subarray((i + 1) * frameBytes, (i + 2) * frameBytes);
      for (let k = 0; k < frameBytes; k += 4) if (a.readUInt32LE(k) !== b.readUInt32LE(k)) changed += 1;
    }
    assert.equal(changed, 0, "pixels changed between held frames");
    console.log(`# grid ${n}: ${r.report.msPerFrame.mean} ms a frame (mean, capture included) at ${W}x${H}`);
  });
}

test("grain and vignette after the upscale vary inside a block; at grid size they do not", async () => {
  const base = { format: "look-gl/0.2", grid: { scale: 4 }, vignette: { strength: 0.6 } };
  const mixedOf = (look) => withSession({ scene: panScene, look }, async (s) => {
    await s.call("seek", 0.5, 15);
    await s.call("postPng", "f");
    return mixedBlocks(decodePng(s.uploads.get("f")).data, W, H, 4);
  });
  assert.equal(await mixedOf({ ...base, grain: { amount: 0.1, seed: 3 } }), 0);
  assert.ok(await mixedOf({ ...base, grain: { amount: 0.1, seed: 3, after_upscale: true } }) > 1000);
  assert.ok(await mixedOf({ ...base, vignette: { strength: 0.6, after_upscale: true } }) > 100);
});

test("forward, reverse, shuffled and neighbour orders give the same hash for 60 frames on the grid, every pass on", async () => {
  const { frameOrder } = await import("../src/cli-still-hash.js");
  const look = { ...readLook(lookPath("grid-3.json")), grain: { amount: 0.03, seed: 7 } };
  const byOrder = {};
  for (const order of ["forward", "reverse", "shuffle", "neighbour"]) {
    await withSession({ scene: panScene, look }, async (s) => {
      const plan = frameOrder(0, FRAMES - 1, order);
      const hashes = new Map();
      const got = await s.call("hashFrames", plan.map((p) => ({ t: p.index / s.info.fps, index: p.index })));
      plan.forEach((p, k) => p.keep && hashes.set(p.index, got[k]));
      byOrder[order] = Array.from({ length: FRAMES }, (_, i) => hashes.get(i));
    });
  }
  for (const order of ["reverse", "shuffle", "neighbour"]) assert.deepEqual(byOrder[order], byOrder.forward, order);
  assert.ok(new Set(byOrder.forward).size >= 40, "the frames are not blank or repeated");
});

/**
 * Over the moving frames, how often the art pixels of `entities` are not the previous frame's
 * moved by a whole number of art pixels: the shape wobbled. Uses the id pass at grid size.
 */
async function wobbleCount(snap, n, entities) {
  const values = entities.map((id) => panSceneJson.objects.filter((o) => o.type !== "group").findIndex((o) => o.id === id) + 1);
  return withSession({ scene: panScene, look: { format: "look-gl/0.2", grid: { scale: n, snap } } }, async (s) => {
    const [gw, gh] = [s.info.idWidth, s.info.idHeight];
    assert.deepEqual([gw, gh], [W / n, H / n]);
    let prev = null;
    let wobbles = 0;
    let moves = 0;
    for (let i = 0; i <= LAST_MOVING_FRAME; i++) {
      const ids = await glIds(s, i / 30);
      const pixels = [];
      for (let k = 0; k < ids.length; k++) if (values.includes(ids[k])) pixels.push([k % gw, Math.floor(k / gw), ids[k]]);
      const minX = Math.min(...pixels.map((p) => p[0]));
      const minY = Math.min(...pixels.map((p) => p[1]));
      const shape = pixels.map(([x, y, v]) => `${x - minX},${y - minY},${v}`).sort().join(" ");
      if (prev !== null && shape !== prev.shape) wobbles += 1;
      if (prev !== null && (minX !== prev.minX || minY !== prev.minY)) moves += 1;
      prev = { shape, minX, minY };
    }
    return { wobbles, moves };
  });
}

test("with snap group a group's art pixels move by whole pixels without changing shape; without snap they wobble", async () => {
  const fish = ["body", "eye", "fin"];
  for (const n of [3, 4]) {
    const group = await wobbleCount("group", n, fish);
    const off = await wobbleCount("off", n, fish);
    const object = await wobbleCount("object", n, fish);
    console.log(`# grid ${n}, fish (a group with a nested group), ${LAST_MOVING_FRAME} moving frames: shape changed in ${group.wobbles} (snap group), ${object.wobbles} (snap object), ${off.wobbles} (off); moved in ${group.moves}`);
    assert.equal(group.wobbles, 0, `grid ${n}: the fish changed shape with snap group`);
    assert.ok(group.moves > 10, "the fish moved");
    assert.ok(off.wobbles > 0, "the scene is slow enough that an unsnapped shape wobbles");
  }
  // a flat object that follows no group moves with the camera pan alone (a prism's side walls do
  // change under a pan: that is perspective, not the grid)
  for (const n of [3, 4]) {
    const weed = await wobbleCount("group", n, ["weed"]);
    assert.equal(weed.wobbles, 0, `grid ${n}: the weed changed shape under the pan`);
    assert.ok(weed.moves > 5, "the weed moved");
  }
});

test("a look-gl/0.2 look without a grid draws the bytes of the same look as 0.1", async () => {
  const look01 = readLook(looks.allPasses);
  const hashes = async (look) => withSession({ scene: scenes.overlayAndSoft, look, size: [640, 360] }, (s) =>
    s.call("hashFrames", [0.1, 1.2, 2.4].map((t) => ({ t, index: Math.round(t * 30) }))));
  assert.deepEqual(await hashes({ ...look01, format: "look-gl/0.2" }), await hashes(look01));
});

test("without snap the id pass at grid size agrees with flatshade's at that size", async () => {
  const n = 3;
  const size = [W / n, H / n];
  const overlays = overlayEntityValues(panSceneJson);
  await withSession({ scene: panScene, look: { format: "look-gl/0.2", grid: { scale: n, snap: "off" } } }, async (s) => {
    for (const t of [0.2, 0.9, 1.7]) {
      const cpu = cpuFrame(panScene, t, size);
      const a = idAgreement(cpu.ids, await glIds(s, t), cpu.entities, overlays);
      console.log(`# grid ${n} ids t=${t}: ${a.percent.toFixed(3)}% of ${a.counted} pixels agree with flatshade at ${size.join("x")}`);
      assert.ok(a.percent >= 99, `t=${t}: ${a.percent.toFixed(3)}%`);
    }
  });
});

test("a grid look draws 400 animated objects at 1920x1080 within the page-time budget", async () => {
  const budget = Number(process.env.FLATSHADE_GL_FRAME_BUDGET_MS ?? 25);
  for (const n of [3, 4]) {
    const look = { ...readLook(lookPath(`grid-${n}.json`)), grain: { amount: 0.03, seed: 7 } };
    await withSession({ sceneText: scene400(), look }, async (s) => {
      assert.deepEqual([s.info.width, s.info.height, s.info.ssaa, s.info.grid.scale], [1920, 1080, 1, n]);
      await s.call("benchmark", 1.0, 10);
      const ms = await s.call("benchmark", 1.0, 60);
      console.log(`# grid ${n}, every pass, 400 objects, 1920x1080 out (${1920 / n}x${1080 / n} grid): ${ms.toFixed(2)} ms per frame`);
      assert.ok(ms <= budget, `${ms.toFixed(2)} ms is over the ${budget} ms budget`);
    });
  }
});
