// The scene size guard without a browser: the limit, the diagnostic that names the count and the limit, and how
// an error from the page about a frame over one of the player's capacities is read (an invalid scene).
import test from "node:test";
import assert from "node:assert/strict";
import { MAX_OBJECTS, SCENE_TOO_HEAVY, sceneSizeMessage, sceneSizeProblems } from "../src/scene-size-guard.js";
import { SessionError, sceneRefused, tooHeavyError } from "../src/gl-session.js";

const entities = (n, captions = false) => Array.from({ length: n }, (_, i) => ({ id: captions && i === n - 1 ? "captions" : `o${i}`, kind: captions && i === n - 1 ? "captions" : "polygon" }));

test("the player holds 16384 objects: a scene at the limit has no problem, one more is refused with the count and the limit", () => {
  assert.equal(MAX_OBJECTS, 16384);
  assert.deepEqual(sceneSizeProblems(entities(MAX_OBJECTS)), []);
  const [p, ...rest] = sceneSizeProblems(entities(MAX_OBJECTS + 1));
  assert.deepEqual(rest, []);
  assert.equal(p.code, SCENE_TOO_HEAVY);
  assert.equal(p.severity, "error");
  assert.equal(p.pointer, "/objects");
  assert.equal(p.found, "16385 objects");
  assert.match(p.expected, /^at most 16384\b/);
  assert.match(p.hint, /leave out 1 or more/);
  assert.equal(sceneSizeMessage(16385), "the scene has 16385 objects; the GL player holds at most 16384");
});

test("the captions count as one object, and the diagnostic says so", () => {
  assert.deepEqual(sceneSizeProblems(entities(MAX_OBJECTS, true)), []);
  assert.equal(sceneSizeProblems(entities(MAX_OBJECTS + 1, true))[0].found, "16385 objects (the captions count as one)");
});

test("a page refusal keeps the guard's own message and diagnostic; flatshade's diagnostics keep their count", () => {
  const heavy = sceneRefused({ ok: false, kind: "scene", message: sceneSizeMessage(20000), diagnostics: sceneSizeProblems(entities(20000)) });
  assert.ok(heavy instanceof SessionError);
  assert.equal(heavy.kind, "scene");
  assert.equal(heavy.message, "the scene has 20000 objects; the GL player holds at most 16384");
  assert.equal(heavy.details[0].found, "20000 objects");
  const loader = sceneRefused({ ok: false, kind: "scene", diagnostics: [{ code: "FS0102" }, { code: "FS0004" }] });
  assert.equal(loader.message, "the scene is invalid (2 problem(s))");
});

test("an error from the page about a frame over a capacity is an invalid scene with a clean message; any other error is not", () => {
  for (const text of [
    "the frame has 279400 triangles; the player holds at most 262144",
    "Evaluation failed: Error: the frame has 70000 faces; the player holds at most 65536\n    at update (scene-geometry-buffers.js:182)",
    "the player failed to start: Error: the frame has 2000 gradients; the player holds at most 1024",
  ]) {
    const e = tooHeavyError(new Error(text));
    assert.ok(e instanceof SessionError, text);
    assert.equal(e.kind, "scene");
    assert.match(e.message, /^the frame has \d+ [a-z]+; the player holds at most \d+$/);
    assert.deepEqual(e.details, []);
  }
  assert.equal(tooHeavyError(new Error("webgl context lost")), null);
  assert.equal(tooHeavyError(new Error(sceneSizeMessage(16385))), null, "the load guard's refusal already is a scene error");
  assert.equal(tooHeavyError(undefined), null);
});
