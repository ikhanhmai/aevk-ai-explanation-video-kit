// The render driver's failure paths against a stand-in browser session: no browser and no GPU.
import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { renderRaw, isBlankFrame } from "../src/cli-render-raw.js";
import { encodeRgba } from "../src/png-codec.js";
import { sceneRefused } from "../src/gl-session.js";
import { sceneSizeMessage, sceneSizeProblems } from "../src/scene-size-guard.js";

const W = 2;
const H = 2;
const writable = () => ({ chunks: [], text: "", destroyed: false, on() {}, once() {}, off() {}, write(c, cb) { if (typeof c === "string") this.text += c; else this.chunks.push(c); if (typeof cb === "function") cb(); return true; } });

const uniformPng = (rgba) => encodeRgba(W, H, new Uint8Array(Array.from({ length: W * H }, () => rgba).flat()));
const mixedPng = () => encodeRgba(W, H, Uint8Array.from([255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 255]));

/** A session whose batches resolve through `behave`; closing it rejects any batch still running, as a closed browser does. */
function fakeSession({ frames, png, idPass, dropFrame }) {
  const uploads = new Map();
  const running = new Set();
  const session = {
    uploads,
    chromeVersion: "test",
    renderer: "Metal test",
    info: { frames, fps: 10, width: W, height: H, three: "test" },
    loadScene: async () => session.info,
    startWorkers: async () => {},
    contextLost: async () => false,
    call: async (method) => {
      assert.equal(method, "idPass");
      return idPass();
    },
    capture: (list) =>
      new Promise((resolve, reject) => {
        const entry = { reject };
        running.add(entry);
        setTimeout(() => {
          if (!running.delete(entry)) return;
          for (const { index } of list) if (index !== dropFrame) uploads.set(`frame-${index}`, png(index));
          resolve(list.map(() => true));
        }, list[0].index === 0 ? 5 : 50);
      }),
    close: async () => {
      await new Promise((r) => setTimeout(r, 10));
      for (const entry of running) entry.reject(new Error("Target closed"));
      running.clear();
    },
  };
  return session;
}

const run = async (session) => {
  const dir = mkdtempSync(join(tmpdir(), "fsgl-test-"));
  const scene = join(dir, "scene.json");
  writeFileSync(scene, "{}");
  const report = join(dir, "report.json");
  const out = writable();
  const err = writable();
  const code = await renderRaw(["render", scene, "--raw", "--json-report", report], { stdout: out, stderr: err }, { openCaptureSession: async () => session, runSentinel: async () => ({ status: "match", key: "k", sha256: "h" }) });
  return { code, out, err, report: JSON.parse(readFileSync(report, "utf8")) };
};

test("a failure while writing a batch exits 2 with a report, although the next batch was already running", async () => {
  // frame 1 never arrives, so batch 0 fails while batch 1 is in flight and is rejected by the closing browser
  const { code, report, err } = await run(fakeSession({ frames: 8, png: () => mixedPng(), idPass: () => "AQ==", dropFrame: 1 }));
  assert.equal(code, 2);
  assert.equal(report.exit.code, 2);
  assert.equal(report.exit.reason, "blank-frame");
  assert.match(err.text, /frame 1 never reached the driver/);
});

test("a single-colour frame whose id pass has entities is a finished render, and one with an empty id pass is blank", async () => {
  const ok = await run(fakeSession({ frames: 8, png: () => uniformPng([30, 40, 50, 255]), idPass: () => "AQID" }));
  assert.equal(ok.code, 0);
  assert.equal(ok.report.frames, 8);
  const blank = await run(fakeSession({ frames: 8, png: () => uniformPng([30, 40, 50, 255]), idPass: () => "AAAA" }));
  assert.equal(blank.code, 2);
  assert.equal(blank.report.exit.reason, "blank-frame");
});

test("only a uniform frame asks the id pass", async () => {
  const uniform = new Uint8Array(16).fill(7);
  const mixed = Uint8Array.from({ length: 16 }, (_, i) => i);
  let asked = 0;
  const entities = (answer) => async () => (asked++, answer);
  assert.equal(await isBlankFrame(mixed, entities(false)), false);
  assert.equal(asked, 0);
  assert.equal(await isBlankFrame(uniform, entities(true)), false);
  assert.equal(await isBlankFrame(uniform, entities(false)), true);
  assert.equal(asked, 2);
});

test("a scene the player cannot hold exits 1 as an invalid scene, with the count, the limit and the diagnostic in the report", async () => {
  const session = fakeSession({ frames: 8, png: () => mixedPng(), idPass: () => "AQ==" });
  const entities = Array.from({ length: 16400 }, (_, i) => ({ id: `o${i}`, kind: "polygon" }));
  session.loadScene = async () => {
    throw sceneRefused({ ok: false, kind: "scene", message: sceneSizeMessage(entities.length), diagnostics: sceneSizeProblems(entities) });
  };
  const { code, out, err, report } = await run(session);
  assert.equal(code, 1);
  assert.equal(out.chunks.length, 0, "no frame is written");
  assert.equal(report.exit.reason, "invalid-scene");
  assert.equal(report.exit.message, "the scene has 16400 objects; the GL player holds at most 16384");
  assert.equal(report.exit.diagnostics[0].code, "FSGL0001");
  assert.match(err.text, /FSGL0001 \/objects: found "16400 objects"/);
});

test("a frame over the player's triangle capacity, met while drawing, exits 1 as an invalid scene and names the count and the limit", async () => {
  const session = fakeSession({ frames: 8, png: () => mixedPng(), idPass: () => "AQ==" });
  session.capture = () => Promise.reject(new Error("Evaluation failed: Error: the frame has 300000 triangles; the player holds at most 262144"));
  const { code, report } = await run(session);
  assert.equal(code, 1);
  assert.equal(report.exit.reason, "invalid-scene");
  assert.equal(report.exit.message, "the frame has 300000 triangles; the player holds at most 262144");
});
