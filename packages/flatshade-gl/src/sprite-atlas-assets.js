// The atlas images a look-gl/0.4 look's `sprites` names, read and checked on the Node side before the page sees them.
//
// Each atlas is an 8-bit RGBA PNG of equal cells (`cell` [w, h]) laid row-major; its width and height are whole
// multiples of the cell and it holds at least `count` cells. Its `sha256` is taken over the decoded pixels with the
// size (`atlasHash`), not over the PNG file, as for a palette: another encoder writing the same pixels keeps the hash.
// The page gets all atlases stacked into one image (sprite-binding.js `stackAtlases`) and each sprite's place in it.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { isAbsolute, resolve } from "node:path";
import { decodePng } from "./png-codec.js";
import { MAX_ATLAS_PX, stackAtlases } from "./sprite-binding.js";

export class SpriteAtlasError extends Error {
  constructor(message, pointer = "/sprites") {
    super(message);
    this.name = "SpriteAtlasError";
    this.pointer = pointer;
  }
}

/** SHA-256 (hex) of an atlas: "atlas1", the width and height (32-bit big endian), then the RGBA bytes. */
export function atlasHash(width, height, rgba) {
  const head = Buffer.alloc(14);
  head.write("atlas1", 0, "latin1");
  head.writeUInt32BE(width, 6);
  head.writeUInt32BE(height, 10);
  return createHash("sha256").update(head).update(rgba).digest("hex");
}

function readAtlas(name, entry, baseDir) {
  const at = `/sprites/${name}`;
  const path = isAbsolute(entry.atlas) ? entry.atlas : resolve(baseDir, entry.atlas);
  let png;
  try {
    png = decodePng(readFileSync(path));
  } catch (e) {
    throw new SpriteAtlasError(`the atlas of sprite "${name}" (${path}) cannot be read as a PNG: ${e.code ?? e.message}`, `${at}/atlas`);
  }
  if (png.channels !== 4 || png.depth !== 8) throw new SpriteAtlasError(`the atlas ${path} must be 8-bit RGBA`, `${at}/atlas`);
  const [cw, ch] = entry.cell;
  const { width, height } = png;
  if (width > MAX_ATLAS_PX || height > MAX_ATLAS_PX) throw new SpriteAtlasError(`the atlas ${path} is ${width}x${height}; at most ${MAX_ATLAS_PX} a side`, `${at}/atlas`);
  if (width % cw !== 0 || height % ch !== 0) {
    throw new SpriteAtlasError(`the atlas ${path} is ${width}x${height}, not a whole number of ${cw}x${ch} cells`, `${at}/cell`);
  }
  const cols = width / cw;
  const cells = cols * (height / ch);
  if (entry.count > cells) throw new SpriteAtlasError(`the atlas ${path} holds ${cells} cells, not the ${entry.count} the look names`, `${at}/count`);
  const rgba = Uint8Array.from(png.data);
  const hash = atlasHash(width, height, rgba);
  if (hash !== entry.sha256) {
    throw new SpriteAtlasError(`the atlas ${entry.atlas} has sha256 ${hash}, not the ${entry.sha256} the look names; rebake the look's hash with the atlas`, `${at}/sha256`);
  }
  return { width, height, rgba, hash, cols };
}

/**
 * Reads every atlas of a look's raw `sprites` section (relative to `baseDir`) and stacks them. Returns null when the
 * look has no sprites, else { width, height, rgba (base64), hash, sprites: { name: { x, y, cell, cols, count } } }.
 * `hash` covers every atlas by name, for the look hash. Throws SpriteAtlasError.
 */
export function loadSpriteAtlases(sprites, baseDir) {
  if (sprites === undefined || sprites === null || typeof sprites !== "object") return null;
  const names = Object.keys(sprites).sort();
  if (names.length === 0) return null;
  const read = {};
  for (const name of names) {
    const entry = sprites[name];
    if (!entry || typeof entry.atlas !== "string" || typeof entry.sha256 !== "string" || !Array.isArray(entry.cell)) {
      throw new SpriteAtlasError(`sprite "${name}" needs atlas, sha256, cell and count`, `/sprites/${name}`);
    }
    read[name] = readAtlas(name, entry, baseDir);
  }
  const layout = stackAtlases(Object.fromEntries(names.map((n) => [n, [read[n].width, read[n].height]])));
  if (layout.width > MAX_ATLAS_PX || layout.height > MAX_ATLAS_PX) {
    throw new SpriteAtlasError(`the atlases stacked are ${layout.width}x${layout.height}; at most ${MAX_ATLAS_PX} a side`);
  }
  const all = new Uint8Array(layout.width * layout.height * 4);
  const out = {};
  for (const name of names) {
    const a = read[name];
    const { x, y } = layout.at[name];
    for (let row = 0; row < a.height; row++) {
      all.set(a.rgba.subarray(row * a.width * 4, (row + 1) * a.width * 4), ((y + row) * layout.width + x) * 4);
    }
    out[name] = { x, y, cell: [...sprites[name].cell], cols: a.cols, count: sprites[name].count };
  }
  const hash = createHash("sha256").update(JSON.stringify(names.map((n) => [n, read[n].hash]))).digest("hex");
  return { width: layout.width, height: layout.height, rgba: Buffer.from(all).toString("base64"), hash, sprites: out };
}
