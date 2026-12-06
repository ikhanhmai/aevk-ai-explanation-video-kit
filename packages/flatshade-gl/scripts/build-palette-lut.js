#!/usr/bin/env node
// Builds the palette table of a `palette` look from a list of ramps.
//
//   node scripts/build-palette-lut.js <ramps.json> --out <dir>/<name>
//
// ramps.json: { "ramps": [ { "name": "stone", "colours": ["#1b1b2f", "#2f2f4a", ...] }, ... ] }
// A ramp is a list of sRGB colours, darkest to lightest by convention (the order is the palette index order,
// ramp after ramp, 256 entries at most). Writes <name>.lut.png and <name>.colours.png (see
// src/palette-assets.js for the layout) and prints one JSON line with both file names, the entry count and the
// `sha256` to put in the look.
//
// Every one of the 64 x 64 x 64 cells of the sRGB cube is given the palette entry nearest to the cell's colour
// in Oklab, the nearest other entry of the same ramp, and where the colour lies between them. A cell that
// holds a palette colour is represented by that colour, so each palette colour maps to itself.
//
// Determinism. The Oklab coordinates are rounded to integers (2^20 to the unit) and every comparison and the
// mix value are integer arithmetic (BigInt where a product could pass 2^53), so a tie is a tie on every
// machine and resolves to the lower palette index. The only floating-point steps are the conversion to those
// integers, and they use +, -, *, / and a fixed number of Newton steps for the roots, never the host's pow or cbrt.
//
// Oklab: B. Ottosson, "A perceptual color space for image processing", https://bottosson.github.io/posts/oklab/
// (the matrices below are the published constants of the colour space).
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { encodeRgba } from "../src/png-codec.js";
import { LUT_CELLS, LUT_SIZE, MAX_PALETTE_ENTRIES, cellOf, lutPixelOf, paletteHash } from "../src/palette-assets.js";

const SCALE = 1048576; // 2^20 per unit of Oklab
const HEX = /^#[0-9a-fA-F]{6}$/;

/** The k-th root of x >= 0 by fixed Newton steps from 1 (x is below 1.2 here), using only + - * /. */
function root(x, k) {
  if (x <= 0) return 0;
  let y = 1;
  for (let i = 0; i < 64; i++) {
    let pow = 1;
    for (let j = 0; j < k - 1; j++) pow *= y;
    y = ((k - 1) * y + x / pow) / k;
  }
  return y;
}

/** sRGB channel (0..255 integer) to linear light, with the 2.4 power as the fifth root of the 12th power. */
const LINEAR = new Float64Array(256).map((_, v) => {
  const c = v / 255;
  if (c <= 0.04045) return c / 12.92;
  const p = (c + 0.055) / 1.055;
  let p12 = 1;
  for (let i = 0; i < 12; i++) p12 *= p;
  return root(p12, 5);
});

/** Oklab of an 8-bit sRGB colour as integers [L, a, b] at 2^20 to the unit. */
export function oklabFixed(r, g, b) {
  const [lr, lg, lb] = [LINEAR[r], LINEAR[g], LINEAR[b]];
  const l = root(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb, 3);
  const m = root(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb, 3);
  const s = root(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb, 3);
  return [
    Math.round((0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s) * SCALE),
    Math.round((1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s) * SCALE),
    Math.round((0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s) * SCALE),
  ];
}

const distance2 = (p, q) => (p[0] - q[0]) ** 2 + (p[1] - q[1]) ** 2 + (p[2] - q[2]) ** 2;

/** Checks a ramps document; returns the palette entries { ramp, rgb: [r, g, b] } in index order. */
export function parseRamps(doc) {
  if (!doc || typeof doc !== "object" || !Array.isArray(doc.ramps) || doc.ramps.length === 0) throw new Error('the ramps file must be { "ramps": [ { "colours": [...] }, ... ] }');
  const entries = [];
  doc.ramps.forEach((ramp, ri) => {
    if (!ramp || !Array.isArray(ramp.colours) || ramp.colours.length === 0) throw new Error(`ramp ${ri} needs a non-empty "colours" list`);
    for (const c of ramp.colours) {
      if (typeof c !== "string" || !HEX.test(c)) throw new Error(`ramp ${ri}: ${JSON.stringify(c)} is not a colour like "#1a2b3c"`);
      entries.push({ ramp: ri, rgb: [1, 3, 5].map((o) => parseInt(c.slice(o, o + 2), 16)) });
    }
  });
  if (entries.length > MAX_PALETTE_ENTRIES) throw new Error(`the palette has ${entries.length} colours; at most ${MAX_PALETTE_ENTRIES}`);
  return entries;
}

/**
 * Builds the two images' pixels from the ramps document.
 * Returns { lut, colours, entries, sharedCells, hash }: `sharedCells` counts palette colours that fall in a
 * cell already held by a lower-index colour (the higher one then maps to the lower).
 */
export function buildPalette(doc) {
  const entries = parseRamps(doc);
  const lab = entries.map((e) => oklabFixed(...e.rgb));
  const members = doc.ramps.map((_, ri) => entries.flatMap((e, i) => (e.ramp === ri ? [i] : [])));

  // the palette colour that represents a cell: the lowest index among those that fall in it
  const held = new Map();
  let sharedCells = 0;
  entries.forEach((e, i) => {
    const key = e.rgb.map(cellOf).join(",");
    if (held.has(key)) sharedCells += 1;
    else held.set(key, i);
  });

  const lut = new Uint8Array(LUT_SIZE * LUT_SIZE * 4);
  const cellColour = (c) => Math.floor((c * 255 + 31) / 63);
  for (let cb = 0; cb < LUT_CELLS; cb++) {
    for (let cg = 0; cg < LUT_CELLS; cg++) {
      for (let cr = 0; cr < LUT_CELLS; cr++) {
        const owner = held.get(`${cr},${cg},${cb}`);
        const c = owner !== undefined ? lab[owner] : oklabFixed(cellColour(cr), cellColour(cg), cellColour(cb));
        // nearest entry overall, then nearest other entry of its ramp; the first of equals wins
        let a = 0;
        let best = Infinity;
        for (let i = 0; i < lab.length; i++) {
          const d = distance2(c, lab[i]);
          if (d < best) {
            best = d;
            a = i;
          }
        }
        let b = a;
        best = Infinity;
        for (const i of members[entries[a].ramp]) {
          if (i === a) continue;
          const d = distance2(c, lab[i]);
          if (d < best) {
            best = d;
            b = i;
          }
        }
        // where the colour lies from a toward b: t = (c - a) . (b - a) / |b - a|^2, 0 to 1/2 because a is the nearer
        let mix = 0;
        if (b !== a) {
          const ab = [lab[b][0] - lab[a][0], lab[b][1] - lab[a][1], lab[b][2] - lab[a][2]];
          const num = BigInt((c[0] - lab[a][0]) * ab[0] + (c[1] - lab[a][1]) * ab[1] + (c[2] - lab[a][2]) * ab[2]);
          const den = BigInt(ab[0] ** 2 + ab[1] ** 2 + ab[2] ** 2);
          if (num > 0n) mix = Number((510n * num + den) / (2n * den)); // round(255 * num / den)
          mix = Math.min(255, mix);
        }
        const o = lutPixelOf(cr, cg, cb);
        lut[o] = a;
        lut[o + 1] = b;
        lut[o + 2] = mix;
        lut[o + 3] = 255;
      }
    }
  }
  const colours = new Uint8Array(entries.length * 4);
  entries.forEach((e, i) => colours.set([...e.rgb, 255], i * 4));
  return { lut, colours, entries: entries.length, sharedCells, hash: paletteHash(lut, colours) };
}

/** Writes the two PNGs next to `out` (a path without extension) and returns the summary line's object. */
export function writePalette(doc, out) {
  const built = buildPalette(doc);
  const lutFile = `${out}.lut.png`;
  const coloursFile = `${out}.colours.png`;
  mkdirSync(dirname(resolve(lutFile)), { recursive: true });
  writeFileSync(lutFile, encodeRgba(LUT_SIZE, LUT_SIZE, built.lut));
  writeFileSync(coloursFile, encodeRgba(built.entries, 1, built.colours));
  return { lut: basename(lutFile), colours: basename(coloursFile), entries: built.entries, sharedCells: built.sharedCells, sha256: built.hash };
}

function main(argv) {
  let input = null;
  let out = null;
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--out") out = argv[++i];
    else if (argv[i].startsWith("--")) throw new Error(`unknown option ${argv[i]}`);
    else if (input === null) input = argv[i];
    else throw new Error("give exactly one ramps file");
  }
  if (!input || !out) throw new Error("usage: build-palette-lut.js <ramps.json> --out <dir>/<name>");
  const summary = writePalette(JSON.parse(readFileSync(input, "utf8")), out);
  if (summary.sharedCells > 0) console.error(`build-palette-lut: ${summary.sharedCells} palette colour(s) share a table cell with a lower-index colour and map to it`);
  console.log(JSON.stringify(summary));
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    main(process.argv.slice(2));
  } catch (e) {
    console.error(`build-palette-lut: ${e.message}`);
    process.exit(1);
  }
}
