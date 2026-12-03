import test from "node:test";
import assert from "node:assert/strict";
import { validateLook, LookError, LOOK_FORMAT } from "../src/look-schema-validate.js";

const problemsOf = (look) => {
  try {
    validateLook(look);
  } catch (e) {
    assert.ok(e instanceof LookError, String(e));
    return e.problems;
  }
  assert.fail("expected the look to be refused");
};

test("a look with only its format is the plain render: 2x supersampling, every pass off", () => {
  const look = validateLook({ format: LOOK_FORMAT });
  assert.equal(look.ssaa, 2);
  for (const pass of ["outline", "bloom", "grain", "haze", "grade", "vignette", "key"]) assert.equal(look[pass], null, pass);
});

test("a present section is on, with defaults filled in", () => {
  const look = validateLook({ format: LOOK_FORMAT, ssaa: 1, bloom: {}, grain: { seed: 7 } });
  assert.equal(look.ssaa, 1);
  assert.deepEqual(look.bloom, { threshold: 0, strength: 0.6, radius: 0.5, levels: 5 });
  assert.deepEqual(look.grain, { amount: 0.03, seed: 7 });
});

test("unknown keys are refused with the pointer of the key", () => {
  assert.deepEqual(problemsOf({ format: LOOK_FORMAT, bloomm: {} }).map((p) => p.pointer), ["/bloomm"]);
  assert.deepEqual(problemsOf({ format: LOOK_FORMAT, bloom: { glow: 1 } }).map((p) => p.pointer), ["/bloom/glow"]);
});

test("a wrong format, a bad colour and out-of-range numbers are all reported at once", () => {
  const p = problemsOf({
    format: "look-gl/9",
    ssaa: 5,
    haze: { colour: "red", far: 10, near: 20 },
    vignette: { strength: 2 },
    bloom: { levels: 2.5 },
  });
  const pointers = p.map((x) => x.pointer).sort();
  assert.deepEqual(pointers, ["/bloom/levels", "/format", "/haze/colour", "/haze/far", "/ssaa", "/vignette/strength"].sort());
});

test("required keys are named when missing", () => {
  const p = problemsOf({ format: LOOK_FORMAT, haze: {}, key: {} });
  assert.deepEqual(p.map((x) => x.pointer).sort(), ["/haze/colour", "/haze/far", "/key/direction"].sort());
});

test("a grade curve needs increasing x values inside 0 to 1", () => {
  assert.ok(validateLook({ format: LOOK_FORMAT, grade: { curve: [[0, 0], [0.5, 0.4], [1, 1]] } }).grade.curve);
  assert.equal(problemsOf({ format: LOOK_FORMAT, grade: { curve: [[0, 0], [0, 1]] } })[0].pointer, "/grade/curve");
  assert.equal(problemsOf({ format: LOOK_FORMAT, grade: { curve: [[0, 0]] } })[0].pointer, "/grade/curve");
  assert.equal(problemsOf({ format: LOOK_FORMAT, grade: { curve: [[0, 0], [1, 2]] } })[0].pointer, "/grade/curve");
});

test("a value that is not an object is refused", () => {
  assert.equal(problemsOf(null)[0].pointer, "");
  assert.equal(problemsOf({ format: LOOK_FORMAT, outline: 3 })[0].pointer, "/outline");
});
