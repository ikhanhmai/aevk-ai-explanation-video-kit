// The example looks (no GPU): each validates, its palette files are the ones its hash names, and the palette's
// ramps still build to that hash, so the example in the README can be run as written.
import test from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { validateLook } from "../src/look-schema-validate.js";
import { resolveLookAssets } from "../src/palette-assets.js";
import { buildPalette } from "../scripts/build-palette-lut.js";

const examples = join(import.meta.dirname, "../examples");
const lookFiles = readdirSync(examples).filter((n) => n.endsWith(".look.json"));

test("there is an example look", () => {
  assert.ok(lookFiles.length >= 1);
});

for (const name of lookFiles) {
  test(`${name} validates, its palette matches its hash, and its ramps build to the same hash`, () => {
    const raw = JSON.parse(readFileSync(join(examples, name), "utf8"));
    const look = validateLook(raw);
    if (!raw.palette) return;
    assert.equal(resolveLookAssets(raw, examples).palette.hash, look.palette.sha256);
    const ramps = join(examples, raw.palette.lut.replace(/\.lut\.png$/, ".ramps.json"));
    assert.equal(buildPalette(JSON.parse(readFileSync(ramps, "utf8"))).hash, look.palette.sha256);
  });
}

test("the neutral pixel example draws stepped light pools on a 4x grid", () => {
  const look = validateLook(JSON.parse(readFileSync(join(examples, "neutral-pixel.look.json"), "utf8")));
  assert.equal(look.grid.scale, 4);
  assert.equal(look.light.points.steps, 3);
});
