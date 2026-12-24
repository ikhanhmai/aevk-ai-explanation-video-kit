// The buffers and data textures that carry one frame of flatshade geometry to the GPU.
//
// Everything here is allocated once, at a fixed capacity, when the scene loads. A frame only
// rewrites the contents: the interleaved vertex buffer is refilled from the geometry export, and the
// face, entity and paint tables are refilled from the face words and the JSON tables. Nothing about
// a program, texture size or buffer size depends on the time asked for.
import * as THREE from "three";
import { MAX_OBJECTS } from "/src/scene-size-guard.js";
import { MAX_SPRITE_OBJECTS, spriteOfId, cellRect } from "/src/sprite-binding.js";

export const TEX_WIDTH = 1024; // must match TEX_WIDTH in common.glsl
const FLOATS_PER_VERTEX = 7;   // x y z w u v face

/** The most point lights a frame carries (the light pass has a fixed array of this size). */
export const MAX_POINT_LIGHTS = 16;

/** What one frame may hold. A scene with more entities is refused at load (src/scene-size-guard.js); the rest per frame. */
export const CAPACITY = {
  triangles: 1 << 18,
  faces: 1 << 16,
  entities: MAX_OBJECTS,
  paints: 1 << 10,
};

const FACE_TEXELS = 2;
const ENTITY_TEXELS = 2;
const PAINT_TEXELS = 8;
const MAX_STOPS = 6;

function dataTexture(texels, width, height) {
  const tex = new THREE.DataTexture(new Float32Array(width * height * 4), width, height, THREE.RGBAFormat, THREE.FloatType);
  tex.minFilter = THREE.NearestFilter;
  tex.magFilter = THREE.NearestFilter;
  tex.generateMipmaps = false;
  tex.flipY = false;
  tex.colorSpace = THREE.NoColorSpace;
  tex.needsUpdate = true;
  return tex;
}

const hexToRgb = (hex) => [
  parseInt(hex.slice(1, 3), 16) / 255,
  parseInt(hex.slice(3, 5), 16) / 255,
  parseInt(hex.slice(5, 7), 16) / 255,
];

/** The Node side reads this message as an invalid scene (TOO_HEAVY in src/scene-size-guard.js): keep the two in step. */
function tooMany(what, count, capacity) {
  return new Error(`the frame has ${count} ${what}; the player holds at most ${capacity}`);
}

/** Whether two typed arrays hold the same bits (so NaN equals the same NaN, and 0 differs from -0). */
function sameBits(a, b) {
  if (!b || a.length !== b.length) return false;
  const x = new Uint32Array(a.buffer, a.byteOffset, a.length);
  const y = new Uint32Array(b.buffer, b.byteOffset, b.length);
  for (let i = 0; i < x.length; i++) if (x[i] !== y[i]) return false;
  return true;
}

/** Texels a row of the sprite table: (left, top, right, bottom) of the object on screen, then its atlas cell (x, y, w, h). */
const SPRITE_TEXELS = 2;

/**
 * Owns the vertex buffer and the three data textures. `look` is the validated look: it decides
 * how an object's outline colour and width are resolved into the entity table. `spriteLayout` is
 * where each sprite's atlas sits in the player's atlas texture ({ name: { x, y, cell, cols, count } },
 * from the look's assets), or null for a look without sprites: then no sprite table exists and a
 * frame is filled exactly as before sprites.
 */
export class SceneGeometryBuffers {
  constructor(look, spriteLayout = null) {
    this.look = look;
    this.spriteLayout = spriteLayout;
    /** Per entity number, its sprite row + 1 this frame (0: not a sprite); and the cell an id shows, by id. */
    this.entitySprite = spriteLayout ? new Int32Array(CAPACITY.entities + 1) : null;
    this.spriteCells = new Map();
    this.spriteTex = spriteLayout ? dataTexture(SPRITE_TEXELS, SPRITE_TEXELS, MAX_SPRITE_OBJECTS) : null;
    const verts = CAPACITY.triangles * 3;
    this.vertexData = new Float32Array(verts * FLOATS_PER_VERTEX);
    this.interleaved = new THREE.InterleavedBuffer(this.vertexData, FLOATS_PER_VERTEX);
    this.interleaved.setUsage(THREE.DynamicDrawUsage);
    const position = new THREE.InterleavedBufferAttribute(this.interleaved, 4, 0);
    const uv = new THREE.InterleavedBufferAttribute(this.interleaved, 2, 4);
    const face = new THREE.InterleavedBufferAttribute(this.interleaved, 1, 6);
    // One geometry per draw list (opaque, then overlay), sharing one GPU buffer.
    this.opaque = new THREE.BufferGeometry();
    this.overlay = new THREE.BufferGeometry();
    for (const g of [this.opaque, this.overlay]) {
      g.setAttribute("aPos", position);
      g.setAttribute("aUv", uv);
      g.setAttribute("aFace", face);
    }
    this.faceTex = dataTexture(FACE_TEXELS, TEX_WIDTH, Math.ceil((CAPACITY.faces * FACE_TEXELS) / TEX_WIDTH));
    this.entityTex = dataTexture(ENTITY_TEXELS, TEX_WIDTH, Math.ceil((CAPACITY.entities * ENTITY_TEXELS) / TEX_WIDTH));
    this.paintTex = dataTexture(PAINT_TEXELS, PAINT_TEXELS, CAPACITY.paints);
    /** Face words of the last frame, for reading ids back. */
    this.lastFaceWords = new Uint32Array(0);
    /** What the last update read from the geometry export, to tell what the next one has to refill. */
    this.last = { handle: null, generation: -1, tables: null, vertices: null, triFaces: null, faceWords: null, anchors: null, maxOutlinePx: 0, maxSoftPx: 0 };
    /** Counts the updates, so a caller can tell whether the buffers still hold the frame it drew. */
    this.serial = 0;
    /** Facts of the last frame: tables, counts, the widest outline and softest object. */
    this.frame = null;
    /** Whole-pixel offsets per entity number (x, y), for a look with a snapping grid. */
    this.snapOffsets = new Float64Array((CAPACITY.entities + 1) * 2);
    /** Per entity number: screen area, area-weighted centroid x and y and colour r g b, summed over the entity's triangles. */
    this.emitSums = new Float64Array((CAPACITY.entities + 1) * 6);
  }

  /**
   * The point lights of the frame: one per emitting object (emit above 0) that has area on screen, at
   * the area-weighted centroid of its triangles as drawn (after any grid snap), in the object's mean
   * face colour (a gradient face counts as the mean of its stops). When more than MAX_POINT_LIGHTS
   * emit, those with the most emitting area (emit times area) are kept, equal ones by object order.
   * A pure function of the frame. Each light is { entity, id, x, y, rgb, emit, area }, x and y in output pixels, y down.
   */
  pointLights(tables, triangles, triFaces, faceWords) {
    const sums = this.emitSums;
    const count = tables.entities.length;
    sums.fill(0, 0, (count + 1) * 6);
    const v = this.vertexData;
    const stopMean = tables.paints.map((p) => {
      const mean = [0, 0, 0];
      for (const [, colour] of p.stops) hexToRgb(colour).forEach((c, k) => (mean[k] += c / p.stops.length));
      return mean;
    });
    for (let i = 0; i < triangles; i++) {
      const w = triFaces[i] * 5;
      const e = faceWords[w];
      if (e === 0 || !(tables.entities[e - 1].emit > 0)) continue;
      const o = i * 3 * FLOATS_PER_VERTEX;
      const [x0, y0, x1, y1, x2, y2] = [v[o], v[o + 1], v[o + FLOATS_PER_VERTEX], v[o + FLOATS_PER_VERTEX + 1], v[o + 2 * FLOATS_PER_VERTEX], v[o + 2 * FLOATS_PER_VERTEX + 1]];
      const area = Math.abs((x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0)) / 2;
      if (!(area > 0)) continue;
      const paint = faceWords[w + 4];
      const rgb = paint > 0 ? stopMean[paint - 1] : hexToRgb(`#${(faceWords[w + 1] & 0xffffff).toString(16).padStart(6, "0")}`);
      const at = e * 6;
      sums[at] += area;
      sums[at + 1] += (area * (x0 + x1 + x2)) / 3;
      sums[at + 2] += (area * (y0 + y1 + y2)) / 3;
      for (let k = 0; k < 3; k++) sums[at + 3 + k] += area * rgb[k];
    }
    const lights = [];
    for (let e = 1; e <= count; e++) {
      const at = e * 6;
      const area = sums[at];
      if (!(area > 0)) continue;
      lights.push({
        entity: e, id: tables.entities[e - 1].id, emit: tables.entities[e - 1].emit, area,
        x: sums[at + 1] / area, y: sums[at + 2] / area, rgb: [sums[at + 3] / area, sums[at + 4] / area, sums[at + 5] / area],
      });
    }
    lights.sort((a, b) => b.emit * b.area - a.emit * a.area || a.entity - b.entity);
    return lights.slice(0, MAX_POINT_LIGHTS);
  }

  /**
   * On a pixel grid of `n` output pixels, the offset that moves each entity's anchor onto the grid,
   * written into `snapOffsets` by entity number (0, the background, never moves). `group`: the
   * anchor the geometry export gives (the outermost group's pivot, or the object's depth plane
   * under the camera), so every object of a group moves by the same whole pixels. `object`: the
   * top-left corner of the object's own triangles. An entity without an anchor is not moved. A pure
   * function of the frame: nothing is kept from the frame before.
   */
  computeSnap(anchors, mode, n, triangles, vertices, triFaces, faceWords, entityCount) {
    const off = this.snapOffsets;
    off.fill(0, 0, (entityCount + 1) * 2);
    const anchor = new Float64Array((entityCount + 1) * 2).fill(NaN);
    if (mode === "group") {
      const a = anchors;
      for (let e = 0; e < entityCount; e++) {
        anchor[(e + 1) * 2] = a[e * 2];
        anchor[(e + 1) * 2 + 1] = a[e * 2 + 1];
      }
    } else {
      for (let i = 0; i < triangles; i++) {
        const e = faceWords[triFaces[i] * 5];
        for (let k = 0; k < 3; k++) {
          const src = (i * 3 + k) * 6;
          for (let c = 0; c < 2; c++) {
            const v = vertices[src + c];
            const at = e * 2 + c;
            if (!(anchor[at] <= v)) anchor[at] = v; // NaN (none yet) or larger
          }
        }
      }
    }
    for (let e = 1; e <= entityCount; e++) {
      for (let c = 0; c < 2; c++) {
        const v = anchor[e * 2 + c];
        if (Number.isFinite(v)) off[e * 2 + c] = Math.round(v / n) * n - v;
      }
    }
  }

  /** Forgets the update before, so that the next one refills everything from the geometry export alone. */
  forget() {
    Object.assign(this.last, { handle: null, generation: -1, tables: null, vertices: null, triFaces: null, faceWords: null, anchors: null });
    this.frame = null;
  }

  /**
   * Computes the geometry of the frame at `t` with the wasm handle and refills every buffer.
   * Returns the facts the pass graph needs. `unchanged` says that every input of the draw is, bit for
   * bit, that of the update before, so the buffers already hold this frame. The entity, paint and face
   * tables are refilled only when their own inputs changed; what they hold is the same either way.
   */
  update(handle, t, width, height) {
    const triangles = handle.geometry(t, width, height);
    if (triangles > CAPACITY.triangles) throw tooMany("triangles", triangles, CAPACITY.triangles);
    const vertices = handle.vertices();
    const triFaces = handle.triangle_faces();
    const faceWords = handle.face_words();
    const last = this.last;
    this.serial += 1;
    // Building and parsing the JSON of a scene of thousands of objects costs more than drawing it.
    const generation = handle.tables_generation();
    const sameTables = last.handle === handle && last.generation === generation;
    const tables = sameTables ? last.tables : JSON.parse(handle.tables_json());
    this.lastFaceWords = faceWords;
    const faceCount = faceWords.length / 5;
    if (faceCount > CAPACITY.faces) throw tooMany("faces", faceCount, CAPACITY.faces);
    if (tables.entities.length > CAPACITY.entities) throw tooMany("objects", tables.entities.length, CAPACITY.entities);
    if (tables.paints.length > CAPACITY.paints) throw tooMany("gradients", tables.paints.length, CAPACITY.paints);
    const grid = this.look.grid;
    const snap = Boolean(grid && grid.snap !== "off");
    const anchors = snap && grid.snap === "group" ? handle.anchors() : null;
    const sameFaces = sameTables && sameBits(faceWords, last.faceWords);
    const unchanged = sameFaces && this.frame !== null && sameBits(vertices, last.vertices) && sameBits(triFaces, last.triFaces)
      && (anchors === null || sameBits(anchors, last.anchors)) && last.width === width && last.height === height;
    // Kept until this update is complete: an update that throws leaves no frame to compare with.
    last.handle = null;
    if (unchanged) {
      last.handle = handle;
      this.frame = { ...this.frame, unchanged: true };
      return this.frame;
    }
    if (snap) this.computeSnap(anchors, grid.snap, grid.scale, triangles, vertices, triFaces, faceWords, tables.entities.length);
    const off = this.snapOffsets;

    // Vertices: the export's six floats plus the face of the triangle, fully rewritten; on a
    // snapping grid x and y move by their entity's whole-pixel offset.
    const out = this.vertexData;
    for (let i = 0; i < triangles; i++) {
      if (snap) {
        const e = faceWords[triFaces[i] * 5];
        const [ox, oy] = [off[e * 2], off[e * 2 + 1]];
        for (let k = 0; k < 3; k++) {
          const src = (i * 3 + k) * 6;
          const dst = (i * 3 + k) * FLOATS_PER_VERTEX;
          out[dst] = vertices[src] + ox;
          out[dst + 1] = vertices[src + 1] + oy;
          for (let c = 2; c < 6; c++) out[dst + c] = vertices[src + c];
          out[dst + 6] = triFaces[i];
        }
        continue;
      }
      for (let k = 0; k < 3; k++) {
        const src = (i * 3 + k) * 6;
        const dst = (i * 3 + k) * FLOATS_PER_VERTEX;
        out[dst] = vertices[src];
        out[dst + 1] = vertices[src + 1];
        out[dst + 2] = vertices[src + 2];
        out[dst + 3] = vertices[src + 3];
        out[dst + 4] = vertices[src + 4];
        out[dst + 5] = vertices[src + 5];
        out[dst + 6] = triFaces[i];
      }
    }
    this.interleaved.clearUpdateRanges();
    this.interleaved.addUpdateRange(0, triangles * 3 * FLOATS_PER_VERTEX);
    this.interleaved.needsUpdate = true;

    // Opaque triangles come first, then the overlay triangles in file order.
    let overlayStart = triangles;
    for (let i = 0; i < triangles; i++) {
      if (faceWords[triFaces[i] * 5 + 3] & 1) {
        overlayStart = i;
        break;
      }
    }
    this.opaque.setDrawRange(0, overlayStart * 3);
    this.overlay.setDrawRange(overlayStart * 3, (triangles - overlayStart) * 3);

    const faces = this.faceTex.image.data;
    for (let f = 0; f < faceCount && !sameFaces; f++) {
      const w = f * 5;
      const rgb = faceWords[w + 1];
      const o = f * FACE_TEXELS * 4;
      faces[o] = ((rgb >> 16) & 255) / 255;
      faces[o + 1] = ((rgb >> 8) & 255) / 255;
      faces[o + 2] = (rgb & 255) / 255;
      faces[o + 3] = faceWords[w + 2] / 256;
      faces[o + 4] = faceWords[w];
      faces[o + 5] = faceWords[w + 3] & 1;
      faces[o + 6] = faceWords[w + 4];
      faces[o + 7] = 0;
    }
    if (!sameFaces) this.faceTex.needsUpdate = true;

    const sceneOutline = { colour: tables.outline.color, px: tables.outline.px };
    const lookOutline = this.look.outline;
    const baseOutline = {
      colour: lookOutline?.colour ?? sceneOutline.colour,
      px: lookOutline?.px ?? sceneOutline.px,
    };
    const scale = lookOutline?.scale ?? 1;
    let maxOutlinePx = sameTables ? last.maxOutlinePx : 0;
    let maxSoftPx = sameTables ? last.maxSoftPx : 0;
    const entities = this.entityTex.image.data;
    if (!sameTables) tables.entities.forEach((e, i) => {
      const o = i * ENTITY_TEXELS * 4;
      const outlined = lookOutline !== null && e.outline && e.kind !== "captions" && e.kind !== "label";
      const style = e.outlineStyle ?? baseOutline;
      const px = style.px * scale;
      const [r, g, b] = hexToRgb(style.colour ?? style.color);
      entities[o] = e.emit;
      entities[o + 1] = e.soft;
      entities[o + 2] = outlined ? 1 : 0;
      entities[o + 3] = 0;
      entities[o + 4] = r;
      entities[o + 5] = g;
      entities[o + 6] = b;
      entities[o + 7] = px;
      if (outlined) maxOutlinePx = Math.max(maxOutlinePx, px);
      maxSoftPx = Math.max(maxSoftPx, e.soft);
    });
    if (!sameTables) this.entityTex.needsUpdate = true;

    const paints = this.paintTex.image.data;
    if (!sameTables) tables.paints.forEach((p, i) => {
      const o = i * PAINT_TEXELS * 4;
      if (p.stops.length > MAX_STOPS) throw new Error(`a gradient has ${p.stops.length} stops; at most ${MAX_STOPS}`);
      paints.fill(0, o, o + PAINT_TEXELS * 4);
      paints[o] = p.kind === "radial" ? 1 : 0;
      paints[o + 1] = p.stops.length;
      if (p.kind === "radial") {
        paints.set([p.center[0], p.center[1], p.radius, 0], o + 4);
      } else {
        paints.set([p.from[0], p.from[1], p.to[0], p.to[1]], o + 4);
      }
      p.stops.forEach(([offset, colour], s) => {
        paints.set([offset, ...hexToRgb(colour)], o + (2 + s) * 4);
      });
    });
    if (!sameTables) this.paintTex.needsUpdate = true;

    if (this.spriteLayout) this.fillSprites(tables, triangles, triFaces, faceWords, faceCount);

    const lights = this.look.light?.points ? this.pointLights(tables, triangles, triFaces, faceWords) : [];
    this.frame = { tables, triangles, overlayStart, maxOutlinePx, maxSoftPx, lights, width: tables.width, height: tables.height, unchanged: false };
    Object.assign(last, { handle, generation, tables, vertices, triFaces, faceWords, anchors, maxOutlinePx, maxSoftPx, width, height });
    return this.frame;
  }

  /** The atlas cell a sprite id shows ({ x, y, w, h } in the atlas texture), or null; kept per id. */
  cellOf(id) {
    if (this.spriteCells.has(id)) return this.spriteCells.get(id);
    const s = spriteOfId(id);
    const entry = s ? this.spriteLayout[s.name] : undefined;
    // the player refused unknown names and cells at load, so an entry is always there for a sprite id
    const cell = entry && s.index < entry.count ? cellRect(entry, entry.cell, entry.cols, s.index) : null;
    this.spriteCells.set(id, cell);
    return cell;
  }

  /**
   * The sprite table of the frame: one row per sprite object (in entity order), holding the object's
   * box on screen (output pixels, y down, as drawn: after any grid snap) and its atlas cell; and the
   * row + 1 in the fourth float of each of its faces' second texel, which the scene shader reads. A
   * pure function of the frame.
   */
  fillSprites(tables, triangles, triFaces, faceWords, faceCount) {
    const slotOf = this.entitySprite;
    slotOf.fill(0, 0, tables.entities.length + 1);
    const rows = this.spriteTex.image.data;
    let count = 0;
    tables.entities.forEach((e, i) => {
      const cell = this.cellOf(e.id);
      if (!cell) return;
      if (count >= MAX_SPRITE_OBJECTS) throw tooMany("sprites", count + 1, MAX_SPRITE_OBJECTS);
      const o = count * SPRITE_TEXELS * 4;
      rows.set([Infinity, Infinity, -Infinity, -Infinity, cell.x, cell.y, cell.w, cell.h], o);
      count += 1;
      slotOf[i + 1] = count;
    });
    const faces = this.faceTex.image.data;
    for (let f = 0; f < faceCount; f++) faces[f * FACE_TEXELS * 4 + 7] = slotOf[faceWords[f * 5]];
    const v = this.vertexData;
    for (let i = 0; i < triangles; i++) {
      const slot = slotOf[faceWords[triFaces[i] * 5]];
      if (slot === 0) continue;
      const o = (slot - 1) * SPRITE_TEXELS * 4;
      for (let k = 0; k < 3; k++) {
        const at = (i * 3 + k) * FLOATS_PER_VERTEX;
        rows[o] = Math.min(rows[o], v[at]);
        rows[o + 1] = Math.min(rows[o + 1], v[at + 1]);
        rows[o + 2] = Math.max(rows[o + 2], v[at]);
        rows[o + 3] = Math.max(rows[o + 3], v[at + 1]);
      }
    }
    // a sprite with no triangle this frame is never sampled; keep its box finite
    for (let s = 0; s < count; s++) {
      const o = s * SPRITE_TEXELS * 4;
      if (!(rows[o] <= rows[o + 2])) rows.fill(0, o, o + 4);
    }
    this.spriteTex.needsUpdate = true;
  }

  dispose() {
    if (this.spriteTex) this.spriteTex.dispose();
    this.opaque.dispose();
    this.overlay.dispose();
    this.faceTex.dispose();
    this.entityTex.dispose();
    this.paintTex.dispose();
  }
}
