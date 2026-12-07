// The two images a `palette` look names, read and checked on the Node side before the page sees them.
//
//   <name>.lut.png      512 x 512 RGBA: a 64 x 64 x 64 table of the sRGB cube cut into 8 x 8 tiles of 64 x 64.
//                       The tile is the blue cell (row-major), the pixel inside it is (red cell, green cell).
//                       R: palette index of the nearest entry, G: palette index of the nearest other entry of the
//                       same ramp, B: how far from the first toward the second the colour lies (0 to 255, which
//                       is 0 to 1), A: 255.
//   <name>.colours.png  N x 1 RGBA, N from 1 to 256: the palette colours in index order.
//
// The look's `sha256` is taken over the decoded pixels of both images, not over the PNG files, so another
// PNG encoder (or another zlib) writing the same table gives the same hash. `paletteHash` is also what the
// look hash of a render report includes.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { isAbsolute, resolve } from "node:path";
import { decodePng } from "./png-codec.js";
import { LOOK_FORMAT_SPRITE } from "./look-schema-validate.js";
import { loadSpriteAtlases } from "./sprite-atlas-assets.js";

export const LUT_CELLS = 64;
export const LUT_TILES = 8;
export const LUT_SIZE = LUT_CELLS * LUT_TILES; // 512
export const MAX_PALETTE_ENTRIES = 256;

export class PaletteError extends Error {
  constructor(message) {
    super(message);
    this.name = "PaletteError";
  }
}

/** The pixel of the table for the 8-bit colour (r, g, b): the cell of a channel value v is round(v * 63 / 255). */
export const cellOf = (v) => Math.floor((v * 63 + 127) / 255);
export const lutPixelOf = (cr, cg, cb) => (((cb >> 3) * LUT_CELLS + cg) * LUT_SIZE + (cb & 7) * LUT_CELLS + cr) * 4;

/** SHA-256 (hex) of the table and the palette colours, as decoded pixels with their sizes. */
export function paletteHash(lutRgba, coloursRgba) {
  const head = Buffer.alloc(8);
  head.write("lut1", 0, "latin1");
  head.writeUInt32BE(coloursRgba.length / 4, 4);
  return createHash("sha256").update(head).update(lutRgba).update(coloursRgba).digest("hex");
}

/** The colours image that belongs to a table file: `x.lut.png` goes with `x.colours.png`. */
export function coloursFileOf(lutFile) {
  if (!lutFile.endsWith(".lut.png")) throw new PaletteError(`the table file ${JSON.stringify(lutFile)} must end in .lut.png (its colours are in the .colours.png beside it)`);
  return lutFile.slice(0, -".lut.png".length) + ".colours.png";
}

function readRgba(path, what, expect) {
  let buf;
  try {
    buf = readFileSync(path);
  } catch (e) {
    throw new PaletteError(`cannot read the ${what} ${path}: ${e.code ?? e.message}`);
  }
  let png;
  try {
    png = decodePng(buf);
  } catch (e) {
    throw new PaletteError(`the ${what} ${path} is not a usable PNG: ${e.message}`);
  }
  if (png.channels !== 4 || png.depth !== 8) throw new PaletteError(`the ${what} ${path} must be 8-bit RGBA`);
  const problem = expect(png);
  if (problem) throw new PaletteError(`the ${what} ${path} ${problem}`);
  return Uint8Array.from(png.data);
}

/**
 * Reads the images a validated look's `palette` names, relative to `baseDir`, and checks them against
 * the look's `sha256`. Returns the decoded pixels and the hash, which a caller adds to the look hash.
 */
export function loadPaletteAssets(palette, baseDir) {
  const lutPath = isAbsolute(palette.lut) ? palette.lut : resolve(baseDir, palette.lut);
  const coloursPath = coloursFileOf(lutPath);
  const lut = readRgba(lutPath, "palette table", (p) => (p.width === LUT_SIZE && p.height === LUT_SIZE ? null : `must be ${LUT_SIZE}x${LUT_SIZE}, found ${p.width}x${p.height}`));
  const colours = readRgba(coloursPath, "palette colours", (p) => (p.height === 1 && p.width >= 1 && p.width <= MAX_PALETTE_ENTRIES ? null : `must be 1 to ${MAX_PALETTE_ENTRIES} pixels wide and 1 high, found ${p.width}x${p.height}`));
  const entries = colours.length / 4;
  for (let i = 0; i < lut.length; i += 4) {
    if (lut[i] >= entries || lut[i + 1] >= entries) throw new PaletteError(`the palette table ${lutPath} names an entry beyond the ${entries} colours`);
  }
  const hash = paletteHash(lut, colours);
  if (hash !== palette.sha256) {
    throw new PaletteError(`the palette ${palette.lut} has sha256 ${hash}, not the ${palette.sha256} the look names; rebuild the look's hash with the palette`);
  }
  return { lut, colours, entries, hash };
}

/**
 * What the page gets for a look: the palette images as base64 pixels and the sprite atlases stacked (a look-gl/0.4
 * `sprites`), or null when the look has neither. `lookDir` is the directory of the look file (the working directory
 * when the look came from elsewhere). Throws PaletteError or SpriteAtlasError.
 */
export function resolveLookAssets(lookJson, lookDir = process.cwd()) {
  const look = lookJson && typeof lookJson === "object" ? lookJson : {};
  const palette = look.palette;
  const hasPalette = palette !== undefined && palette !== null && typeof palette === "object" && typeof palette.lut === "string" && typeof palette.sha256 === "string";
  const sprites = look.format === LOOK_FORMAT_SPRITE ? loadSpriteAtlases(look.sprites, lookDir) : null;
  if (!hasPalette && !sprites) return null;
  const out = {};
  if (hasPalette) {
    const a = loadPaletteAssets(palette, lookDir);
    out.palette = {
      lut: Buffer.from(a.lut).toString("base64"),
      colours: Buffer.from(a.colours).toString("base64"),
      entries: a.entries,
      hash: a.hash,
    };
  }
  if (sprites) out.sprites = sprites;
  return out;
}

/**
 * The SHA-256 of a look as the render report names it: the look text, then the palette pixels and the sprite atlas
 * pixels when it has them. A look without sprites hashes as it did before sprites existed.
 */
export function lookHashInput(lookJson, assets) {
  let input = JSON.stringify(lookJson);
  if (assets?.palette) input += `\npalette ${assets.palette.hash}`;
  if (assets?.sprites) input += `\nsprites ${assets.sprites.hash}`;
  return input;
}
