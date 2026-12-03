// GPU tests: need the pinned Chrome for Testing and a Metal GPU (see README). Each test opens
// its own browser and closes it afterwards.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { scenes, looks, readLook, withSession, glIds } from "./support/session-helpers.mjs";
import { cpuFrame } from "./support/flatshade-cli.mjs";
import { idAgreement, overlayEntityValues } from "./support/agreement.mjs";
import { decodePng } from "../src/png-codec.js";
import { DEFAULT_EXPECT_GPU } from "../src/capture-session.js";
import { scene400 } from "./support/scene-400-objects.mjs";

const AGREEMENT_MIN_PERCENT = 99.5;

test("the browser reports a hardware Metal renderer", async () => {
  await withSession({ scene: scenes.gradients, look: looks.empty }, async (s) => {
    const pattern = new RegExp(process.env.FLATSHADE_GL_RENDERER_PATTERN || DEFAULT_EXPECT_GPU, "i");
    console.log(`# renderer: ${s.info.renderer}; three ${s.info.three}`);
    assert.match(s.info.renderer, pattern);
  });
});

const AGREEMENT_CASES = [
  { name: "hydraulic-press", scene: scenes.hydraulicPress, size: [540, 960], times: [0.4, 1.5, 2.6, 3.7, 4.8, 5.8] },
  { name: "gradients", scene: scenes.gradients, size: [384, 512], times: [0.1, 0.5, 0.9, 1.3, 1.7, 1.95] },
  { name: "overlay-and-soft", scene: scenes.overlayAndSoft, size: [640, 360], times: [0.1, 0.7, 1.2, 1.8, 2.4, 2.9] },
];

for (const c of AGREEMENT_CASES) {
  test(`the GL id pass agrees with the CPU id buffer on ${c.name} (at least ${AGREEMENT_MIN_PERCENT}% per frame)`, async () => {
    const overlays = overlayEntityValues(JSON.parse(readFileSync(c.scene, "utf8")));
    await withSession({ scene: c.scene, look: looks.ids1x, size: c.size }, async (s) => {
      for (const t of c.times) {
        const cpu = cpuFrame(c.scene, t, c.size);
        const gl = await glIds(s, t);
        const a = idAgreement(cpu.ids, gl, cpu.entities, overlays);
        console.log(`# ${c.name} t=${t}: ${a.percent.toFixed(3)}% of ${a.counted} pixels (${a.overlayOnly} overlay-only pixels left out)`);
        assert.ok(a.percent >= AGREEMENT_MIN_PERCENT, `${c.name} t=${t}: ${a.percent.toFixed(3)}%`);
      }
    });
  });
}

for (const c of AGREEMENT_CASES.slice(0, 2)) {
  test(`with the empty look the interiors of opaque flat faces have exactly their fill colour on ${c.name}`, async () => {
    const sceneJson = JSON.parse(readFileSync(c.scene, "utf8"));
    // Outline colours: a CPU pixel inside a thick line is uniform too, and the empty look draws no lines.
    const lineColours = new Set([sceneJson.style.outline.color.toLowerCase()]);
    for (const o of sceneJson.objects) if (o.outline && typeof o.outline === "object") lineColours.add(o.outline.color.toLowerCase());
    const hex = (r, g, b) => `#${[r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("")}`;
    await withSession({ scene: c.scene, look: looks.empty, size: c.size }, async (s) => {
      let compared = 0;
      for (const t of c.times.slice(0, 3)) {
        const cpu = cpuFrame(c.scene, t, c.size);
        await s.call("seek", t, Math.round(t * s.info.fps));
        await s.call("postPng", "frame");
        const gl = decodePng(s.uploads.get("frame")).data;
        const { width, height } = cpu;
        const flat = new Set();
        sceneJson.objects.forEach((o, i) => {
          if (typeof o.fill === "string" && (o.opacity ?? 1) === 1 && o.type !== "label") flat.add(i + 1);
        });
        const same4 = (a, b) => cpu.rgba[a] === cpu.rgba[b] && cpu.rgba[a + 1] === cpu.rgba[b + 1] && cpu.rgba[a + 2] === cpu.rgba[b + 2];
        for (let y = 3; y < height - 3; y++) {
          for (let x = 3; x < width - 3; x++) {
            const o = (y * width + x) * 4;
            if (!flat.has(cpu.ids[y * width + x]) || lineColours.has(hex(cpu.rgba[o], cpu.rgba[o + 1], cpu.rgba[o + 2]))) continue;
            let interior = true;
            for (let dy = -3; dy <= 3 && interior; dy++) for (let dx = -3; dx <= 3; dx++) if (!same4(o, ((y + dy) * width + x + dx) * 4)) { interior = false; break; }
            if (!interior) continue;
            compared += 1;
            for (let k = 0; k < 4; k++) assert.equal(gl[o + k], cpu.rgba[o + k], `${c.name} t=${t} pixel ${x},${y} channel ${k}`);
          }
        }
      }
      console.log(`# ${c.name}: ${compared} interior pixels equal their fill`);
      assert.ok(compared > 1000, "enough interior pixels were compared");
    });
  });
}

test("forward, reverse, shuffled and neighbour orders give the same hash for 60 frames, all passes on", async () => {
  const { frameOrder } = await import("../src/cli-still-hash.js");
  const look = readLook(looks.allPasses);
  const byOrder = {};
  for (const order of ["forward", "reverse", "shuffle", "neighbour"]) {
    await withSession({ scene: scenes.hydraulicPress, look, size: [540, 960] }, async (s) => {
      const plan = frameOrder(0, 59, order);
      const hashes = new Map();
      const got = await s.call("hashFrames", plan.map((p) => ({ t: p.index / s.info.fps, index: p.index })));
      plan.forEach((p, k) => p.keep && hashes.set(p.index, got[k]));
      byOrder[order] = Array.from({ length: 60 }, (_, i) => hashes.get(i));
    });
  }
  for (const order of ["reverse", "shuffle", "neighbour"]) assert.deepEqual(byOrder[order], byOrder.forward, order);
  assert.ok(new Set(byOrder.forward).size >= 40, "the frames are not blank or repeated");
});

test("programs, textures and geometries stay the same from frame to frame", async () => {
  await withSession({ scene: scenes.overlayAndSoft, look: looks.allPasses, size: [640, 360] }, async (s) => {
    const first = await s.call("stats");
    for (const t of [2.9, 0.1, 1.4, 0.8, 2.2, 0.1]) await s.call("hashFrames", [{ t, index: Math.round(t * 30) }]);
    assert.deepEqual(await s.call("stats"), first);
  });
});

test("a repeated frame has the same hash after any other frame", async () => {
  await withSession({ scene: scenes.overlayAndSoft, look: looks.allPasses, size: [640, 360] }, async (s) => {
    const at = (t) => s.call("hashFrames", [{ t, index: Math.round(t * 30) }]).then((h) => h[0]);
    const alone = await at(1.2);
    for (const other of [0.1, 2.9, 1.1, 1.3]) {
      await at(other);
      assert.equal(await at(1.2), alone, `after t=${other}`);
    }
  });
});

test("a look with every pass on draws 400 animated objects at 1920x1080 within the page-time budget", async () => {
  const budget = Number(process.env.FLATSHADE_GL_FRAME_BUDGET_MS ?? 25);
  await withSession({ sceneText: scene400(), look: looks.allPasses }, async (s) => {
    assert.deepEqual([s.info.width, s.info.height, s.info.ssaa], [1920, 1080, 2]);
    assert.ok(Object.values(s.info.passes).every(Boolean), "every pass is built");
    await s.call("benchmark", 1.0, 10);
    const ms = await s.call("benchmark", 1.0, 60);
    console.log(`# every pass, 400 objects, 1920x1080, 2x SSAA: ${ms.toFixed(2)} ms per frame (draw plus GPU sync)`);
    assert.ok(ms <= budget, `${ms.toFixed(2)} ms is over the ${budget} ms budget`);
  });
});

test("a scene with more triangles than the player holds is refused with a message", async () => {
  const objects = [];
  const profile = Array.from({ length: 256 }, (_, k) => [Math.cos((k / 256) * Math.PI * 2) * 3, Math.sin((k / 256) * Math.PI * 2) * 3]);
  for (let i = 0; i < 1100; i++) objects.push({ id: `o${i}`, type: "polygon", z: -i * 0.01, profile, fill: "#ffffff" });
  const text = JSON.stringify({
    format: "flatshade/0.1", meta: { width: 64, height: 64, duration: 1, fps: 30 },
    style: { background: "#000000", outline: { color: "#111111", px: 1 } },
    camera: { fov: 40, position: [0, 0, 60], target: [0, 0, 0] }, objects,
  });
  await assert.rejects(withSession({ sceneText: text, look: looks.empty }, async (s) => s.call("seek", 0, 0)), /at most 262144/);
});
