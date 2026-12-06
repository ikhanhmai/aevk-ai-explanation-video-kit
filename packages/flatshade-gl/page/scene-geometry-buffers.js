// The buffers and data textures that carry one frame of flatshade geometry to the GPU.
//
// Everything here is allocated once, at a fixed capacity, when the scene loads. A frame only
// rewrites the contents: the interleaved vertex buffer is refilled from the geometry export, and the
// face, entity and paint tables are refilled from the face words and the JSON tables. Nothing about
// a program, texture size or buffer size depends on the time asked for.
import * as THREE from "three";
import { MAX_OBJECTS } from "/src/scene-size-guard.js";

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

/**
 * Owns the vertex buffer and the three data textures. `look` is the validated look: it decides
 * how an object's outline colour and width are resolved into the entity table.
 */
export class SceneGeometryBuffers {
  constructor(look) {
    this.look = look;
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
  computeSnap(handle, mode, n, triangles, vertices, triFaces, faceWords, entityCount) {
    const off = this.snapOffsets;
    off.fill(0, 0, (entityCount + 1) * 2);
    const anchor = new Float64Array((entityCount + 1) * 2).fill(NaN);
    if (mode === "group") {
      const a = handle.anchors();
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

  /**
   * Computes the geometry of the frame at `t` with the wasm handle and refills every buffer.
   * Returns the facts the pass graph needs.
   */
  update(handle, t, width, height) {
    const triangles = handle.geometry(t, width, height);
    if (triangles > CAPACITY.triangles) throw tooMany("triangles", triangles, CAPACITY.triangles);
    const vertices = handle.vertices();
    const triFaces = handle.triangle_faces();
    const faceWords = handle.face_words();
    const tables = JSON.parse(handle.tables_json());
    this.lastFaceWords = faceWords;
    const faceCount = faceWords.length / 5;
    if (faceCount > CAPACITY.faces) throw tooMany("faces", faceCount, CAPACITY.faces);
    if (tables.entities.length > CAPACITY.entities) throw tooMany("objects", tables.entities.length, CAPACITY.entities);
    if (tables.paints.length > CAPACITY.paints) throw tooMany("gradients", tables.paints.length, CAPACITY.paints);
    const grid = this.look.grid;
    const snap = Boolean(grid && grid.snap !== "off");
    if (snap) this.computeSnap(handle, grid.snap, grid.scale, triangles, vertices, triFaces, faceWords, tables.entities.length);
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
    for (let f = 0; f < faceCount; f++) {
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
    this.faceTex.needsUpdate = true;

    const sceneOutline = { colour: tables.outline.color, px: tables.outline.px };
    const lookOutline = this.look.outline;
    const baseOutline = {
      colour: lookOutline?.colour ?? sceneOutline.colour,
      px: lookOutline?.px ?? sceneOutline.px,
    };
    const scale = lookOutline?.scale ?? 1;
    let maxOutlinePx = 0;
    let maxSoftPx = 0;
    const entities = this.entityTex.image.data;
    tables.entities.forEach((e, i) => {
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
    this.entityTex.needsUpdate = true;

    const paints = this.paintTex.image.data;
    tables.paints.forEach((p, i) => {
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
    this.paintTex.needsUpdate = true;

    const lights = this.look.light?.points ? this.pointLights(tables, triangles, triFaces, faceWords) : [];
    this.frame = { tables, triangles, overlayStart, maxOutlinePx, maxSoftPx, lights, width: tables.width, height: tables.height };
    return this.frame;
  }

  dispose() {
    this.opaque.dispose();
    this.overlay.dispose();
    this.faceTex.dispose();
    this.entityTex.dispose();
    this.paintTex.dispose();
  }
}
