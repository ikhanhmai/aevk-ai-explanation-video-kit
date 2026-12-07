// Sprite objects without a GPU: the look-gl/0.4 `sprites` schema, the id rule, the atlas loader and its hash, and
// the look hash of a look without sprites (unchanged).
import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { validateLook, LookError, LOOK_FORMAT_PIXEL, LOOK_FORMAT_SPRITE } from "../src/look-schema-validate.js";
import { spriteOfId, spriteBindingProblems, stackAtlases, cellRect, SPRITE_UNBOUND } from "../src/sprite-binding.js";
import { atlasHash, loadSpriteAtlases, SpriteAtlasError } from "../src/sprite-atlas-assets.js";
import { lookHashInput, resolveLookAssets } from "../src/palette-assets.js";
import { encodeRgba } from "../src/png-codec.js";

const SHA = "0".repeat(64);
const problemsOf = (look) => {
  try {
    validateLook(look);
    return [];
  } catch (e) {
    if (e instanceof LookError) return e.problems;
    throw e;
  }
};

/** A w x h RGBA atlas whose pixel (x, y) is (x, y, 7, 255). */
function atlasPixels(w, h) {
  const rgba = new Uint8Array(w * h * 4);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) rgba.set([x, y, 7, 255], (y * w + x) * 4);
  return rgba;
}

test("look-gl/0.4 takes sprites; 0.3 refuses them and names the format", () => {
  const sprites = { coho: { atlas: "coho.atlas.png", sha256: SHA, cell: [8, 4], count: 3 } };
  const look = validateLook({ format: LOOK_FORMAT_SPRITE, sprites });
  assert.deepEqual(look.sprites, { coho: { atlas: "coho.atlas.png", sha256: SHA, cell: [8, 4], count: 3 } });
  assert.equal(validateLook({ format: LOOK_FORMAT_SPRITE }).sprites, null);
  const p = problemsOf({ format: LOOK_FORMAT_PIXEL, sprites });
  assert.equal(p.length, 1);
  assert.equal(p[0].pointer, "/sprites");
  assert.match(p[0].message, /needs "look-gl\/0\.4"/);
});

test("a bad sprite entry is refused at its pointer", () => {
  const bad = (entry, name = "coho") => problemsOf({ format: LOOK_FORMAT_SPRITE, sprites: { [name]: entry } }).map((x) => x.pointer).sort();
  const ok = { atlas: "a.png", sha256: SHA, cell: [8, 4], count: 3 };
  assert.deepEqual(bad({ ...ok, cell: [0, 4] }), ["/sprites/coho/cell"]);
  assert.deepEqual(bad({ ...ok, cell: [8.5, 4] }), ["/sprites/coho/cell"]);
  assert.deepEqual(bad({ ...ok, count: 0 }), ["/sprites/coho/count"]);
  assert.deepEqual(bad({ ...ok, atlas: "a.jpg" }), ["/sprites/coho/atlas"]);
  assert.deepEqual(bad({ ...ok, extra: 1 }), ["/sprites/coho/extra"]);
  const { count, ...noCount } = ok;
  assert.equal(count, 3);
  assert.deepEqual(bad(noCount), ["/sprites/coho/count"]);
  assert.deepEqual(bad(ok, "Coho-1"), ["/sprites/Coho-1"]);
  assert.deepEqual(problemsOf({ format: LOOK_FORMAT_SPRITE, sprites: {} }).map((x) => x.pointer), ["/sprites"]);
});

test("a sprite id ends in sprite-<name>-<cell>; anything else is a plain object", () => {
  assert.deepEqual(spriteOfId("fish.turn.h07.sprite-coho-7"), { name: "coho", index: 7 });
  assert.deepEqual(spriteOfId("sprite-coho_2-12"), { name: "coho_2", index: 12 });
  for (const id of ["coho", "x.sprite-coho", "x.sprite-coho-7.y", "xsprite-coho-7", "x.sprite-Coho-7", "x.sprite-coho-"]) {
    assert.equal(spriteOfId(id), null, id);
  }
});

test("sprite objects must name a sprite and a cell the look holds", () => {
  const sprites = { coho: { count: 4 } };
  const ents = (...ids) => ids.map((id) => ({ id }));
  assert.deepEqual(spriteBindingProblems(ents("a", "f.sprite-coho-3"), sprites), []);
  const unknown = spriteBindingProblems(ents("f.sprite-pike-0"), sprites);
  assert.equal(unknown.length, 1);
  assert.equal(unknown[0].code, SPRITE_UNBOUND);
  assert.match(spriteBindingProblems(ents("f.sprite-coho-4"), sprites)[0].expected, /from 0 to 3/);
  assert.match(spriteBindingProblems(ents("f.sprite-coho-0"), null)[0].expected, /look-gl\/0\.4/);
  assert.deepEqual(spriteBindingProblems(ents("plain", "other"), null), []);
});

test("atlases stack in name order and cells run row-major", () => {
  const layout = stackAtlases({ zed: [16, 8], abc: [32, 4] });
  assert.deepEqual(layout, { width: 32, height: 12, at: { abc: { x: 0, y: 0 }, zed: { x: 0, y: 4 } } });
  assert.deepEqual(cellRect({ x: 0, y: 4 }, [8, 4], 2, 3), { x: 8, y: 8, w: 8, h: 4 });
});

test("the atlas loader checks size, cells and hash, and stacks the atlases", () => {
  const dir = mkdtempSync(join(tmpdir(), "fsgl-sprite-"));
  try {
    const rgba = atlasPixels(16, 8);
    writeFileSync(join(dir, "a.png"), encodeRgba(16, 8, rgba));
    const sha256 = atlasHash(16, 8, rgba);
    const ok = { atlas: "a.png", sha256, cell: [8, 4], count: 4 };
    const out = loadSpriteAtlases({ coho: ok }, dir);
    assert.equal(out.width, 16);
    assert.equal(out.height, 8);
    assert.deepEqual(Buffer.from(out.rgba, "base64"), Buffer.from(rgba));
    assert.deepEqual(out.sprites.coho, { x: 0, y: 0, cell: [8, 4], cols: 2, count: 4 });
    const refused = (entry) => assert.throws(() => loadSpriteAtlases({ coho: entry }, dir), SpriteAtlasError);
    refused({ ...ok, sha256: SHA });
    refused({ ...ok, cell: [5, 4] });
    refused({ ...ok, count: 5 });
    refused({ ...ok, atlas: "missing.png" });
    assert.equal(loadSpriteAtlases(undefined, dir), null);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a look without sprites hashes as before; one with sprites adds the atlas hash", () => {
  const plain = { format: LOOK_FORMAT_PIXEL };
  assert.equal(resolveLookAssets(plain), null);
  assert.equal(lookHashInput(plain, null), JSON.stringify(plain));
  const palette = { palette: { hash: "p" } };
  assert.equal(lookHashInput(plain, palette), `${JSON.stringify(plain)}\npalette p`);
  assert.equal(lookHashInput(plain, { ...palette, sprites: { hash: "s" } }), `${JSON.stringify(plain)}\npalette p\nsprites s`);
  // a 0.3 look's stray sprites key is never read (the schema refuses it)
  assert.equal(resolveLookAssets({ format: LOOK_FORMAT_PIXEL, sprites: { coho: { atlas: "nope.png" } } }), null);
});
