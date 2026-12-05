import test from "node:test";
import assert from "node:assert/strict";
import { validateLook, gridProblems, LookError, LOOK_FORMAT, LOOK_FORMAT_GRID, LOOK_FORMAT_PIXEL } from "../src/look-schema-validate.js";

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
  assert.match(p.find((x) => x.pointer === "/format").message, /look-gl\/0\.1" or "look-gl\/0\.2/);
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

test("look-gl/0.2: a grid draws one sample per pixel and snaps groups by default", () => {
  const look = validateLook({ format: LOOK_FORMAT_GRID, grid: { scale: 3 } });
  assert.deepEqual(look.grid, { scale: 3, snap: "group" });
  assert.equal(look.ssaa, 1);
  assert.equal(validateLook({ format: LOOK_FORMAT_GRID, ssaa: 1, grid: { scale: 4, snap: "object" } }).grid.snap, "object");
  assert.equal(validateLook({ format: LOOK_FORMAT_GRID }).grid, null, "0.2 without a grid is the 0.1 render");
  assert.equal(validateLook({ format: LOOK_FORMAT_GRID }).ssaa, 2);
});

test("look-gl/0.2: a grid scale outside 2 to 8, a fraction, a bad snap and supersampling are refused", () => {
  for (const scale of [1, 9, 2.5, "3"]) {
    assert.deepEqual(problemsOf({ format: LOOK_FORMAT_GRID, grid: { scale } }).map((p) => p.pointer), ["/grid/scale"], String(scale));
  }
  assert.deepEqual(problemsOf({ format: LOOK_FORMAT_GRID, grid: {} }).map((p) => p.pointer), ["/grid/scale"]);
  assert.deepEqual(problemsOf({ format: LOOK_FORMAT_GRID, grid: { scale: 3, snap: "pixel" } }).map((p) => p.pointer), ["/grid/snap"]);
  assert.deepEqual(problemsOf({ format: LOOK_FORMAT_GRID, ssaa: 2, grid: { scale: 3 } }).map((p) => p.pointer), ["/ssaa"]);
});

test("look-gl/0.2: grain and vignette may run after the upscale, only with a grid", () => {
  const look = validateLook({ format: LOOK_FORMAT_GRID, grid: { scale: 4 }, grain: { after_upscale: true }, vignette: {} });
  assert.equal(look.grain.after_upscale, true);
  assert.equal(look.vignette.after_upscale, false);
  assert.deepEqual(problemsOf({ format: LOOK_FORMAT_GRID, vignette: { after_upscale: true } }).map((p) => p.pointer), ["/vignette/after_upscale"]);
  assert.deepEqual(problemsOf({ format: LOOK_FORMAT_GRID, grid: { scale: 4 }, grain: { after_upscale: 1 } }).map((p) => p.pointer), ["/grain/after_upscale"]);
});

test("look-gl/0.1 refuses the grid keys, so an old look cannot drift into new meaning", () => {
  const p = problemsOf({ format: LOOK_FORMAT, grid: { scale: 3 }, grain: { after_upscale: true } });
  assert.deepEqual(p.map((x) => x.pointer).sort(), ["/grain/after_upscale", "/grid"]);
  assert.match(p.find((x) => x.pointer === "/grid").message, /needs "look-gl\/0\.2"/);
});

test("the grid scale must divide the frame size", () => {
  const three = validateLook({ format: LOOK_FORMAT_GRID, grid: { scale: 3 } });
  const four = validateLook({ format: LOOK_FORMAT_GRID, grid: { scale: 4 } });
  assert.deepEqual(gridProblems(three, 1920, 1080), []);
  assert.deepEqual(gridProblems(four, 1920, 1080), []);
  assert.deepEqual(gridProblems(four, 1080, 1920), []);
  assert.deepEqual(gridProblems(three, 640, 360).map((p) => p.pointer), ["/grid/scale"]);
  assert.deepEqual(gridProblems(validateLook({ format: LOOK_FORMAT }), 641, 359), []);
});

const SHA = "a".repeat(64);

test("look-gl/0.3: light, palette and bloom.land, with defaults filled in", () => {
  const look = validateLook({
    format: LOOK_FORMAT_PIXEL,
    grid: { scale: 3 },
    bloom: { land: 0.8 },
    light: {
      ambient: [{ to: 10, level: 0.5 }, { to: 40, level: 0.3, tint: "#AABBCC" }],
      key: { direction: [-1, -1, 1] },
      points: { overrides: { lamp: { strength: 2 } } },
      clamp: 0.6,
      contact: {},
    },
    palette: { lut: "p.lut.png", sha256: SHA },
  });
  assert.equal(look.bloom.land, 0.8);
  assert.deepEqual(look.light.ambient, [{ to: 10, level: 0.5, tint: "#ffffff" }, { to: 40, level: 0.3, tint: "#aabbcc" }]);
  assert.deepEqual(look.light.key, { direction: [-1, -1, 1], strength: 1, wrap: 0 });
  assert.deepEqual(look.light.points, { radius: 0.2, strength: 1, steps: null, overrides: { lamp: { radius: null, strength: 2 } } });
  assert.equal(look.light.clamp, 0.6);
  assert.deepEqual(look.light.contact, { strength: 0.5 });
  assert.deepEqual(look.palette, { lut: "p.lut.png", sha256: SHA, dither: 0, matrix: "bayer4" });
});

test("look-gl/0.3 without the new keys has them off, and bloom.land is 0", () => {
  const look = validateLook({ format: LOOK_FORMAT_PIXEL, bloom: {} });
  assert.equal(look.light, null);
  assert.equal(look.palette, null);
  assert.equal(look.bloom.land, 0);
});

test("look-gl/0.3: bad light and palette values are reported with their pointers", () => {
  const pointers = (look) => problemsOf({ format: LOOK_FORMAT_PIXEL, grid: { scale: 3 }, ...look }).map((p) => p.pointer).sort();
  assert.deepEqual(pointers({ light: { ambient: [{ to: 5, level: 2 }, { to: 3, level: 0.1 }] } }), ["/light/ambient/0/level", "/light/ambient/1/to"]);
  assert.deepEqual(pointers({ light: { ambient: [] } }), ["/light/ambient"]);
  assert.deepEqual(pointers({ light: { key: { direction: [0, 0, 0] } } }), ["/light/key/direction"]);
  assert.deepEqual(pointers({ light: { key: {} } }), ["/light/key/direction"]);
  assert.deepEqual(pointers({ light: { points: { radius: 0 }, clamp: 0 } }), ["/light/clamp", "/light/points/radius"]);
  assert.deepEqual(pointers({ light: { points: { overrides: { lamp: { radius: -1 } } } } }), ["/light/points/overrides/lamp/radius"]);
  assert.deepEqual(pointers({ light: { glow: 1 } }), ["/light/glow"]);
  assert.deepEqual(pointers({ palette: { lut: "p.png", sha256: "z", dither: 2, matrix: "bayer2" } }), ["/palette/dither", "/palette/lut", "/palette/matrix", "/palette/sha256"]);
  assert.deepEqual(pointers({ palette: {} }), ["/palette/lut", "/palette/sha256"]);
});

test("look-gl/0.3: stepped light pools take a whole number of steps from 1 to 8, and absent is the smooth falloff", () => {
  const points = (p) => validateLook({ format: LOOK_FORMAT_PIXEL, light: { points: p } }).light.points;
  assert.equal(points({}).steps, null);
  assert.equal(points({ steps: 1 }).steps, 1);
  assert.equal(points({ steps: 8 }).steps, 8);
  for (const steps of [0, 9, 2.5, "4", null, true]) {
    const p = problemsOf({ format: LOOK_FORMAT_PIXEL, light: { points: { steps } } });
    assert.deepEqual(p.map((x) => x.pointer), ["/light/points/steps"], JSON.stringify(steps));
  }
  // steps belong to the look, not to one object's override
  assert.deepEqual(problemsOf({ format: LOOK_FORMAT_PIXEL, light: { points: { overrides: { lamp: { steps: 2 } } } } }).map((x) => x.pointer),
    ["/light/points/overrides/lamp/steps"]);
});

test("look-gl/0.3: a palette needs a grid", () => {
  const p = problemsOf({ format: LOOK_FORMAT_PIXEL, palette: { lut: "p.lut.png", sha256: SHA } });
  assert.deepEqual(p.map((x) => x.pointer), ["/palette"]);
});

test("looks of an earlier format refuse the 0.3 keys and name the format that has them", () => {
  for (const format of [LOOK_FORMAT, LOOK_FORMAT_GRID]) {
    const p = problemsOf({ format, light: {}, palette: { lut: "p.lut.png", sha256: SHA } });
    assert.deepEqual(p.map((x) => x.pointer).sort(), ["/light", "/palette"]);
    assert.match(p[0].message, /needs "look-gl\/0\.3"/);
  }
  assert.deepEqual(problemsOf({ format: LOOK_FORMAT_GRID, bloom: { land: 0.5 } }).map((x) => x.pointer), ["/bloom/land"]);
});
