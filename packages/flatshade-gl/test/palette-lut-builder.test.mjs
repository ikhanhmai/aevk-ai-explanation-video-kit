// The palette table builder and the loader of its files (no GPU): every palette colour maps to itself, a tie
// resolves to the lower index, both entries of a cell belong to one ramp, the build is repeatable, and a
// changed or malformed file is refused.
import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync, rmSync, copyFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { buildPalette, parseRamps, writePalette, oklabFixed } from "../scripts/build-palette-lut.js";
import { cellOf, lutPixelOf, loadPaletteAssets, paletteHash, PaletteError, LUT_CELLS, LUT_SIZE } from "../src/palette-assets.js";
import { encodeRgba } from "../src/png-codec.js";

const neutralPath = join(import.meta.dirname, "palettes/neutral.json");
const neutral = JSON.parse(readFileSync(neutralPath, "utf8"));
const rgbOf = (hex) => [1, 3, 5].map((o) => parseInt(hex.slice(o, o + 2), 16));

/** The table's answer for an 8-bit colour: [nearest index, second index, mix 0..255]. */
const lookup = (lut, [r, g, b]) => {
  const o = lutPixelOf(cellOf(r), cellOf(g), cellOf(b));
  return [lut[o], lut[o + 1], lut[o + 2]];
};

test("every colour of the palette maps to itself, with no second entry pulling it away", () => {
  const { lut, colours, entries } = buildPalette(neutral);
  const all = neutral.ramps.flatMap((r) => r.colours);
  assert.equal(entries, all.length);
  all.forEach((hex, i) => {
    const [a, , mix] = lookup(lut, rgbOf(hex));
    assert.equal(a, i, hex);
    assert.equal(mix, 0, `${hex} lies on its own entry`);
    assert.deepEqual([...colours.subarray(i * 4, i * 4 + 4)], [...rgbOf(hex), 255]);
  });
});

test("both entries of every cell belong to one ramp, and the first is the nearer", () => {
  const { lut } = buildPalette(neutral);
  const ramp = neutral.ramps.flatMap((r, ri) => r.colours.map(() => ri));
  let withSecond = 0;
  for (let i = 0; i < LUT_SIZE * LUT_SIZE; i++) {
    const [a, b, mix] = [lut[i * 4], lut[i * 4 + 1], lut[i * 4 + 2]];
    assert.equal(ramp[a], ramp[b], `table pixel ${i}`);
    assert.ok(mix <= 128, "the first entry is the nearer, so the colour is at most halfway to the second");
    assert.equal(lut[i * 4 + 3], 255);
    if (b !== a) withSecond += 1;
  }
  assert.ok(withSecond > LUT_SIZE * LUT_SIZE * 0.9);
});

test("a colour halfway between two entries of a ramp has a mix near one half", () => {
  const { lut } = buildPalette({ ramps: [{ colours: ["#000000", "#ffffff"] }] });
  // the grey whose Oklab lightness is closest to halfway (0.5) between black and white
  const half = 524288; // 0.5 at 2^20 to the unit
  let mid = 0;
  for (let v = 1; v < 256; v++) if (Math.abs(oklabFixed(v, v, v)[0] - half) < Math.abs(oklabFixed(mid, mid, mid)[0] - half)) mid = v;
  const [a, b, mix] = lookup(lut, [mid, mid, mid]);
  assert.deepEqual([a, b].sort(), [0, 1]);
  assert.ok(mix >= 120 && mix <= 128, `mix ${mix} at grey ${mid}`);
});

test("a tie between equal colours resolves to the lower index, whatever the ramp order", () => {
  const dup = { ramps: [{ colours: ["#202040", "#808080"] }, { colours: ["#808080", "#e0e0f0"] }] };
  const { lut } = buildPalette(dup);
  assert.equal(lookup(lut, [0x80, 0x80, 0x80])[0], 1, "the grey of the first ramp (index 1), not the second (index 2)");
  // cells near the grey: the nearer of two equal entries is always the lower one
  for (const c of [[0x7c, 0x7c, 0x7c], [0x84, 0x84, 0x84], [0x80, 0x7c, 0x84]]) assert.notEqual(lookup(lut, c)[0], 2, c.join(","));
});

test("two palette colours in one table cell are counted, and the lower index wins", () => {
  const near = { ramps: [{ colours: ["#808080", "#818181", "#202020"] }] };
  const built = buildPalette(near);
  assert.equal(built.sharedCells, 1);
  assert.equal(lookup(built.lut, [0x81, 0x81, 0x81])[0], 0);
});

test("the same ramps give the same table and hash, and the committed neutral palette still builds to the same pixels", () => {
  const a = buildPalette(neutral);
  const b = buildPalette(JSON.parse(JSON.stringify(neutral)));
  assert.equal(a.hash, b.hash);
  assert.ok(Buffer.from(a.lut).equals(Buffer.from(b.lut)));
  const look = JSON.parse(readFileSync(join(import.meta.dirname, "looks/pixel-full.json"), "utf8"));
  assert.equal(a.hash, look.palette.sha256, "rebuild test/palettes with scripts/build-palette-lut.js and update the hash in test/looks/pixel-full.json");
  const loaded = loadPaletteAssets(look.palette, join(import.meta.dirname, "looks"));
  assert.ok(Buffer.from(loaded.lut).equals(Buffer.from(a.lut)));
  assert.ok(Buffer.from(loaded.colours).equals(Buffer.from(a.colours)));
});

test("ramps are checked: colours, count, and an empty ramp", () => {
  assert.throws(() => parseRamps({}), /ramps/);
  assert.throws(() => parseRamps({ ramps: [{ colours: [] }] }), /ramp 0/);
  assert.throws(() => parseRamps({ ramps: [{ colours: ["red"] }] }), /not a colour/);
  const many = { ramps: [{ colours: Array.from({ length: 257 }, (_, i) => `#${(i * 0x010203 + 0x101010).toString(16).padStart(6, "0").slice(-6)}`) }] };
  assert.throws(() => parseRamps(many), /at most 256/);
});

test("a changed, missing or malformed palette file is refused by the loader", () => {
  const dir = mkdtempSync(join(tmpdir(), "palette-test-"));
  try {
    const summary = writePalette(neutral, join(dir, "p"));
    const palette = { lut: "p.lut.png", sha256: summary.sha256 };
    assert.equal(loadPaletteAssets(palette, dir).hash, summary.sha256);
    assert.throws(() => loadPaletteAssets({ ...palette, sha256: "0".repeat(64) }, dir), (e) => e instanceof PaletteError && /has sha256/.test(e.message));
    assert.throws(() => loadPaletteAssets({ lut: "q.lut.png", sha256: summary.sha256 }, dir), /cannot read the palette table/);
    assert.throws(() => loadPaletteAssets({ lut: "p.png", sha256: summary.sha256 }, dir), /\.lut\.png/);
    // a table of the wrong size
    writeFileSync(join(dir, "w.lut.png"), encodeRgba(2, 2, new Uint8Array(16)));
    copyFileSync(join(dir, "p.colours.png"), join(dir, "w.colours.png"));
    assert.throws(() => loadPaletteAssets({ lut: "w.lut.png", sha256: summary.sha256 }, dir), /must be 512x512/);
    // a table that names an entry the colours image does not have
    const bad = new Uint8Array(LUT_SIZE * LUT_SIZE * 4);
    bad[0] = 200;
    writeFileSync(join(dir, "b.lut.png"), encodeRgba(LUT_SIZE, LUT_SIZE, bad));
    copyFileSync(join(dir, "p.colours.png"), join(dir, "b.colours.png"));
    assert.throws(() => loadPaletteAssets({ lut: "b.lut.png", sha256: summary.sha256 }, dir), /beyond the 30 colours/);
    // the hash is over decoded pixels, so a repacked PNG of the same pixels is accepted
    const px = loadPaletteAssets(palette, dir);
    assert.equal(paletteHash(px.lut, px.colours), summary.sha256);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the builder keeps to 64 cells a side and 8 by 8 tiles", () => {
  assert.equal(LUT_CELLS * 8, LUT_SIZE);
  assert.equal(cellOf(0), 0);
  assert.equal(cellOf(255), 63);
  assert.equal(cellOf(128), 32);
});
