// GPU tests of the light pass (look-gl/0.3 `light`) and of bloom.land: ambient bands by depth, the key light's
// facing, point lights from the emitting objects (smooth or in stepped pools) and the luma ceiling, emitters left alone, the contact shade,
// glow that lands on surfaces, and the rule that a look without the new keys keeps its bytes. Need the pinned
// Chrome for Testing and a Metal GPU (see README).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { withSession, glIds, readLook, framePixels, looks, scenes } from "./support/session-helpers.mjs";
import { scene400 } from "./support/scene-400-objects.mjs";

const here = import.meta.dirname;
const litScene = join(here, "scenes/lit-pan.json");
const sceneJson = JSON.parse(readFileSync(litScene, "utf8"));
const N = 3;
const T = 0.9;
const entityValue = (id) => sceneJson.objects.filter((o) => o.type !== "group").findIndex((o) => o.id === id) + 1;
const base = { format: "look-gl/0.3", grid: { scale: N }, outline: {} };
const flatAmbient = [{ to: 1000, level: 0.5 }];
const lumaAt = (frame, x, y) => {
  const o = (y * frame.width + x) * 4;
  return 0.2126 * frame.data[o] + 0.7152 * frame.data[o + 1] + 0.0722 * frame.data[o + 2];
};
const same = (frame, a, x, y) => {
  const o = (y * frame.width + x) * 4;
  return [0, 1, 2].every((k) => frame.data[o + k] === a.data[o + k]);
};

/** The frame and the entity number of each art pixel, for one look. */
async function draw(look, t = T) {
  return withSession({ scene: litScene, look }, async (s) => {
    const frame = await framePixels(s, t);
    return { frame, ids: await glIds(s, t), gw: s.info.idWidth, gh: s.info.idHeight };
  });
}

/** Art pixels (x, y in grid units) whose owner satisfies `owner(entityNumber)`, as [x, y] pairs. */
function pixelsOf({ ids, gw, gh }, owner) {
  const out = [];
  for (let y = 0; y < gh; y++) for (let x = 0; x < gw; x++) if (owner(ids[y * gw + x])) out.push([x, y]);
  return out;
}

const emitters = ["window", "lamp"].map(entityValue);

test("a point light changes a share of the non-emissive pixels and never lifts one above the clamp", async () => {
  const clamp = 0.6;
  const without = await draw({ ...base, light: { ambient: flatAmbient, clamp } });
  const withPoints = await draw({ ...base, light: { ambient: flatAmbient, clamp, points: { radius: 0.25, strength: 1.5 } } });
  const surfaces = pixelsOf(without, (v) => v > 0 && !emitters.includes(v));
  let changed = 0;
  for (const [x, y] of surfaces) {
    if (!same(without.frame, withPoints.frame, x * N, y * N)) changed += 1;
    assert.ok(lumaAt(withPoints.frame, x * N, y * N) <= clamp * 255 + 1.5, `pixel ${x},${y} is above the clamp`);
  }
  const share = changed / surfaces.length;
  console.log(`# point lights change ${(share * 100).toFixed(1)}% of ${surfaces.length} non-emissive art pixels`);
  assert.ok(share >= 0.05, `only ${share} of the pixels changed`);
  // the clamp is doing work: without it the lit surfaces go higher
  const unclamped = await draw({ ...base, light: { ambient: flatAmbient, points: { radius: 0.25, strength: 1.5 } } });
  assert.ok(surfaces.some(([x, y]) => lumaAt(unclamped.frame, x * N, y * N) > clamp * 255 + 10));
});

/** The light view (the light alone, as it lights a white surface) and the entity of each art pixel, for one look. */
async function lightView(look, t = T) {
  return withSession({ scene: litScene, look }, async (s) => {
    await s.call("setView", "light");
    const frame = await framePixels(s, t);
    return { frame, ids: await glIds(s, t), gw: s.info.idWidth, gh: s.info.idHeight };
  });
}

test("stepped light pools: a pool is whole steps, reaches as far as the smooth pool and is never darker than it", async () => {
  const steps = 3;
  // the lamp's pool alone (the window's light has strength 0) over a flat ambient, in the light view
  const lamp = (points) => ({ ...base, light: { ambient: [{ to: 1000, level: 0.3 }], points: { radius: 0.3, strength: 1, ...points } } });
  const ambient = await lightView(lamp({ overrides: { window: { strength: 0 }, lamp: { strength: 0 } } }));
  const smooth = await lightView(lamp({ overrides: { window: { strength: 0 } } }));
  const stepped = await lightView(lamp({ overrides: { window: { strength: 0 } }, steps }));
  const rgb = (d, x, y) => {
    const o = (y * N * d.frame.width + x * N) * 4;
    return [d.frame.data[o], d.frame.data[o + 1], d.frame.data[o + 2]];
  };
  const surfaces = pixelsOf(smooth, (v) => v > 0 && !emitters.includes(v));
  const lit = (d) => surfaces.filter(([x, y]) => rgb(d, x, y).join() !== rgb(ambient, x, y).join());
  const levels = (d) => new Set(surfaces.map(([x, y]) => rgb(d, x, y).join()));
  console.log(`# lamp pool on ${lit(smooth).length} of ${surfaces.length} surface art pixels: ${levels(smooth).size} levels smooth, ${levels(stepped).size} stepped`);
  assert.ok(lit(smooth).length > 500, "the lamp's pool falls on the surfaces");
  // the ambient level and one level per step: hard bands, not a ramp
  assert.ok(levels(stepped).size <= steps + 1 && levels(stepped).size >= 3, `${levels(stepped).size} levels`);
  assert.ok(levels(smooth).size > 2 * (steps + 1), "the smooth falloff has many levels");
  // the falloff is rounded up to a whole step: the pool keeps its reach and no pixel gets darker (one level for rounding)
  const steppedLit = new Set(lit(stepped).map((p) => p.join()));
  for (const p of lit(smooth)) assert.ok(steppedLit.has(p.join()), `pixel ${p} is lit by the smooth pool only`);
  for (const [x, y] of surfaces) {
    const [a, b] = [rgb(smooth, x, y), rgb(stepped, x, y)];
    for (let k = 0; k < 3; k++) assert.ok(b[k] >= a[k] - 1, `pixel ${x},${y} channel ${k}: stepped ${b[k]} below smooth ${a[k]}`);
  }
});

test("stepped light pools are a pure function of the frame, and change the picture of a full look", async () => {
  const full = readLook(join(here, "looks/pixel-full.json"));
  const stepped = { ...full, light: { ...full.light, points: { ...full.light.points, steps: 4 } } };
  const at = (s, t) => s.call("hashFrames", [{ t, index: Math.round(t * 30) }]).then((h) => h[0]);
  const smoothHash = await withSession({ scene: litScene, look: full }, (s) => at(s, T));
  await withSession({ scene: litScene, look: stepped }, async (s) => {
    const alone = await at(s, T);
    for (const other of [0.1, 1.9, 0.8, 1.0]) {
      await at(s, other);
      assert.equal(await at(s, T), alone, `after t=${other}`);
    }
    assert.notEqual(alone, smoothHash);
  });
});

test("ambient bands set the level by depth: moving the far band changes the far objects and leaves the near ones", async () => {
  // the camera is 28 from the plane z = 0, where the fish is; the sky is at 58
  const near = { to: 30, level: 0.8 };
  const a = await draw({ ...base, light: { ambient: [near, { to: 1000, level: 0.2 }] } });
  const b = await draw({ ...base, light: { ambient: [near, { to: 1000, level: 0.6 }] } });
  const fish = ["body", "eye", "fin"].map(entityValue);
  for (const [x, y] of pixelsOf(a, (v) => fish.includes(v))) assert.ok(same(a.frame, b.frame, x * N, y * N), `fish pixel ${x},${y} changed`);
  const sky = pixelsOf(a, (v) => v === entityValue("sky"));
  assert.ok(sky.length > 1000);
  const brighter = sky.filter(([x, y]) => lumaAt(b.frame, x * N, y * N) > lumaAt(a.frame, x * N, y * N)).length;
  assert.equal(brighter, sky.length, "every far pixel is brighter with the higher far level");
  // a tint multiplies the level
  const tinted = await draw({ ...base, light: { ambient: [{ to: 1000, level: 1, tint: "#ff0000" }] } });
  const [fx, fy] = pixelsOf(tinted, (v) => v === entityValue("body"))[0];
  const o = (fy * N * tinted.frame.width + fx * N) * 4;
  assert.equal(tinted.frame.data[o + 1], 0, "a red tint leaves no green");
  assert.equal(tinted.frame.data[o + 2], 0);
});

test("the key light follows a gradient's facing and leaves flat objects alone", async () => {
  const key = (direction) => ({ ...base, light: { ambient: [{ to: 1000, level: 0.4 }], key: { direction, strength: 1, wrap: 0 } } });
  const left = await draw(key([-1, 0, 0.3]));
  const right = await draw(key([1, 0, 0.3]));
  // the pillar is painted with a gradient that grows brighter toward its top right, so it leans that way
  const pillar = pixelsOf(left, (v) => v === entityValue("pillar"));
  const meanLuma = (d) => pillar.reduce((sum, [x, y]) => sum + lumaAt(d.frame, x * N, y * N), 0) / pillar.length;
  console.log(`# pillar mean luma: key from the left ${meanLuma(left).toFixed(1)}, from the right ${meanLuma(right).toFixed(1)}`);
  assert.ok(meanLuma(right) > meanLuma(left) + 3);
  // a flat colour has no direction of its own, so the rock does not care where the key comes from sideways
  for (const [x, y] of pixelsOf(left, (v) => v === entityValue("rock"))) assert.ok(same(left.frame, right.frame, x * N, y * N), `rock pixel ${x},${y}`);
  // wrap lights the side facing away
  const wrapped = await draw({ ...base, light: { ambient: [{ to: 1000, level: 0.4 }], key: { direction: [-1, 0, 0.3], strength: 1, wrap: 1 } } });
  assert.ok(meanLuma(wrapped) > meanLuma(left));
});

test("emitting objects are not lit, dimmed or clamped", async () => {
  const unlit = await draw(base);
  const lit = await draw({
    ...base,
    light: { ambient: [{ to: 1000, level: 0.1 }], key: { direction: [1, 1, 1], strength: 2 }, points: { radius: 0.4, strength: 4 }, clamp: 0.3, contact: {} },
  });
  const own = pixelsOf(unlit, (v) => emitters.includes(v));
  assert.ok(own.length > 500);
  for (const [x, y] of own) assert.ok(same(unlit.frame, lit.frame, x * N, y * N), `emitter pixel ${x},${y} changed`);
});

test("contact shade darkens the frame under a soft object that does not emit, and nowhere else", async () => {
  const light = { ambient: flatAmbient };
  const off = await draw({ ...base, light });
  const on = await draw({ ...base, light: { ...light, contact: { strength: 0.8 } } });
  let darker = 0;
  let other = 0;
  const total = on.gw * on.gh;
  for (let y = 0; y < on.gh; y++) {
    for (let x = 0; x < on.gw; x++) {
      if (same(off.frame, on.frame, x * N, y * N)) continue;
      if (lumaAt(on.frame, x * N, y * N) < lumaAt(off.frame, x * N, y * N)) darker += 1;
      else other += 1;
    }
  }
  console.log(`# contact shade darkens ${darker} of ${total} art pixels`);
  assert.equal(other, 0, "contact shade only darkens");
  assert.ok(darker > 100 && darker < total * 0.03, `${darker} art pixels darkened`);
});

test("bloom.land puts the glow on surfaces as light times their colour, and leaves emitters and far pixels as they are", async () => {
  const bloom = (land) => ({ ...base, bloom: { threshold: 0.05, strength: 1.2, radius: 0.6, levels: 4, land } });
  const none = await draw(base);
  const added = await draw(bloom(0));
  const landed = await draw(bloom(1));
  const sumLuma = (d, owner) => pixelsOf(d, owner).reduce((sum, [x, y]) => sum + lumaAt(d.frame, x * N, y * N), 0);
  const surface = (v) => v > 0 && !emitters.includes(v);
  const [s0, s1, s2] = [sumLuma(none, surface), sumLuma(landed, surface), sumLuma(added, surface)];
  console.log(`# glow on surfaces, summed luma: none ${s0.toFixed(0)}, landed ${s1.toFixed(0)}, added ${s2.toFixed(0)}`);
  assert.ok(s0 < s1 && s1 < s2, "landed glow adds less than glow added over the surface, and more than none");
  for (const [x, y] of pixelsOf(added, (v) => emitters.includes(v))) assert.ok(same(added.frame, landed.frame, x * N, y * N), `emitter pixel ${x},${y}`);
  assert.ok(same(added.frame, landed.frame, 0, 0) && same(none.frame, landed.frame, 0, 0), "the far corner has no glow");
});

test("a look-gl/0.3 look without the new keys draws the bytes of the same look as 0.1, and an empty light does nothing", async () => {
  const look01 = readLook(looks.allPasses);
  const hashes = async (look, size = [640, 360]) => withSession({ scene: scenes.overlayAndSoft, look, size }, (s) =>
    s.call("hashFrames", [0.1, 1.2, 2.4].map((t) => ({ t, index: Math.round(t * 30) }))));
  const old = await hashes(look01);
  assert.deepEqual(await hashes({ ...look01, format: "look-gl/0.3" }), old);
  assert.deepEqual(await hashes({ ...look01, format: "look-gl/0.3", light: {} }), old);
  const gridLook = { ...readLook(join(here, "looks/grid-3.json")) };
  assert.deepEqual(await hashes({ ...gridLook, format: "look-gl/0.3" }, [960, 540]), await hashes(gridLook, [960, 540]));
});

test("light and contact work without a grid, at the supersampled size", async () => {
  const look = { format: "look-gl/0.3", ssaa: 2, light: { ambient: [{ to: 1000, level: 0.5 }], points: { radius: 0.3, strength: 1 }, contact: {}, clamp: 0.7 } };
  await withSession({ scene: scenes.overlayAndSoft, look, size: [320, 180] }, async (s) => {
    assert.equal(s.info.pixelPasses.light, true);
    const a = await s.call("hashFrames", [{ t: 1.0, index: 30 }]);
    await s.call("hashFrames", [{ t: 2.0, index: 60 }]);
    assert.deepEqual(await s.call("hashFrames", [{ t: 1.0, index: 30 }]), a);
  });
});

test("a look with every pass on draws 400 animated objects at 1920x1080 within the page-time budget", async () => {
  const budget = Number(process.env.FLATSHADE_GL_FRAME_BUDGET_MS ?? 25);
  const look = { ...readLook(join(here, "looks/pixel-full.json")), grain: { amount: 0.03, seed: 7 } };
  await withSession({ sceneText: scene400(), look, lookDir: join(here, "looks") }, async (s) => {
    assert.deepEqual([s.info.width, s.info.height, s.info.grid.scale, s.info.pixelPasses.light, s.info.pixelPasses.palette], [1920, 1080, 3, true, true]);
    await s.call("benchmark", 1.0, 10);
    const ms = await s.call("benchmark", 1.0, 60);
    console.log(`# every pass with light and palette, 400 objects, 1920x1080 out (640x360 grid): ${ms.toFixed(2)} ms per frame`);
    assert.ok(ms <= budget, `${ms.toFixed(2)} ms is over the ${budget} ms budget`);
  });
});
