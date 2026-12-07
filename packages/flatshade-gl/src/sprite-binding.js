// Sprite objects: how a scene object shows a cell of a texture atlas. Pure functions with no Node or browser APIs,
// so the page and the Node side share them.
//
// A sprite is a texture atlas of equal cells (a look-gl/0.4 `sprites` entry) and a frame index into it. The scene
// format has no bitmap object, so a sprite object is an ordinary flat polygon of the scene, a rectangle the size of
// one cell, whose id ends in the segment `sprite-<name>-<index>`:
//
//   "fish.turn.h07.sprite-coho-7"   shows cell 7 of the atlas the look names "coho"
//
// The polygon keeps every scene rule: its place, its depth against the other objects, the group it moves with,
// its timeline (a pose is shown or hidden like any drawn pose) and its draw order. The player only replaces the
// polygon's colour with the cell's pixels, read by exact fetches (nearest, never filtered or rotated), and drops the
// cell's transparent pixels (alpha under half), so what lies behind shows through. Palette snap, light and the
// other passes then treat those pixels as any other object's. Every CPU tool (flatshade check, the text layers)
// still reads the scene as plain polygons.

/** A sprite name in the look and in an id: lower-case letters, digits and underscores. */
export const SPRITE_NAME = /^[a-z0-9_]{1,24}$/;
/** The most sprites a look names. */
export const MAX_SPRITES = 16;
/** The most cells one atlas holds. */
export const MAX_SPRITE_CELLS = 4096;
/** The widest and tallest cell, in pixels. */
export const MAX_SPRITE_CELL_PX = 1024;
/** The largest side of one atlas, and of all atlases stacked (the player's atlas texture). */
export const MAX_ATLAS_PX = 8192;
/** The most sprite objects one frame holds (rows of the player's sprite table). */
export const MAX_SPRITE_OBJECTS = 1024;

/** The diagnostic code of a sprite object the look cannot show. */
export const SPRITE_UNBOUND = "FSGL0002";

const SPRITE_SEGMENT = /(?:^|\.)sprite-([a-z0-9_]{1,24})-(\d{1,4})$/;

/** { name, index } when `id` names a sprite cell, else null. */
export function spriteOfId(id) {
  const m = SPRITE_SEGMENT.exec(id);
  return m ? { name: m[1], index: Number(m[2]) } : null;
}

/**
 * The problems of a scene's sprite objects against a validated look's `sprites` (null when the look has none): each
 * sprite id must name a sprite the look declares and a cell it holds. A scene with sprite ids and a look without
 * sprites is refused too, so a sprite is never drawn as its placeholder rectangle by mistake. Diagnostics in
 * flatshade's shape (`code`, `severity`, `pointer`, `found`, `expected`, `hint`).
 */
export function spriteBindingProblems(entities, sprites) {
  const problems = [];
  for (const e of entities) {
    const s = spriteOfId(e.id);
    if (!s) continue;
    const entry = sprites ? sprites[s.name] : undefined;
    if (!entry) {
      problems.push({
        code: SPRITE_UNBOUND, severity: "error", pointer: `/objects/${e.id}`,
        found: `the sprite object ${e.id} names the sprite "${s.name}"`,
        expected: sprites ? `one of the look's sprites: ${Object.keys(sprites).join(", ")}` : "a look-gl/0.4 look whose sprites section names it",
        hint: "add the atlas to the look's sprites, or rename the object",
      });
    } else if (s.index >= entry.count) {
      problems.push({
        code: SPRITE_UNBOUND, severity: "error", pointer: `/objects/${e.id}`,
        found: `cell ${s.index} of the sprite "${s.name}"`,
        expected: `a cell from 0 to ${entry.count - 1}`,
        hint: "the atlas holds fewer cells than the scene asks for",
      });
    }
  }
  return problems;
}

/**
 * Where each sprite's atlas sits in the player's one atlas texture: the atlases stacked top to bottom in name order.
 * `sizes` is { name: [width, height] } of each atlas image. Returns { width, height, at: { name: { x, y } } }.
 */
export function stackAtlases(sizes) {
  let width = 0;
  let height = 0;
  const at = {};
  for (const name of Object.keys(sizes).sort()) {
    const [w, h] = sizes[name];
    at[name] = { x: 0, y: height };
    width = Math.max(width, w);
    height += h;
  }
  return { width, height, at };
}

/**
 * The atlas pixel rectangle of cell `index` of a sprite: { x, y, w, h }. Cells run row-major across the atlas image,
 * `cols` of them a row; `origin` is the atlas's place in the stacked texture.
 */
export function cellRect(origin, cell, cols, index) {
  const [w, h] = cell;
  return { x: origin.x + (index % cols) * w, y: origin.y + Math.floor(index / cols) * h, w, h };
}
