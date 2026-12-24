// The page's interface for the Node side: load a scene and a look, then ask for frames.
//
//   await glPlayer.init({ sceneText, lookJson, size })   scene diagnostics or look problems come back as data (a scene
//                                                         with more objects than the player holds is one of them)
//   glPlayer.setView(name)                                the debug view later draws show ("final" is the picture)
//   glPlayer.seek(t, frameIndex)                          draws the frame to the canvas; a pure function of its arguments
//   glPlayer.readPixels(into)                             RGBA bytes of the last frame, top row first (into: an array of yours)
//   await glPlayer.hashFrames([{ t, index }, ...], fresh) SHA-256 of each frame's RGBA bytes, drawn in the given order
//                                                         (fresh: each from nothing kept of the frame before)
//   await glPlayer.hashArt([{ t, index }, ...], { fresh, whole })  the same at the grid size (info.artCapture)
//   glPlayer.idPass(t, frameIndex)                        entity number per pixel (base64 of Uint16, little endian),
//                                                         info.idWidth x info.idHeight (the grid size with a grid)
//   glPlayer.captureArt([{ t, index, audit }, ...])      draws the frames in order and returns them packed at the grid size
//                                                         (info.artCapture says whether the look allows it)
//   await glPlayer.postPng(name)                          the last frame as PNG, POSTed to the page server's sink
//
// There are no clocks, random numbers or animation frames in the draw path. `benchmark` reads a
// clock only around a loop of draws, outside them.
import * as THREE from "three";
import wasmInit, { load } from "/wasm/flatshade_wasm.js";
import { validateLook, gridProblems, LookError, VIEWS } from "/src/look-schema-validate.js";
import { sceneSizeProblems, sceneSizeMessage } from "/src/scene-size-guard.js";
import { spriteBindingProblems } from "/src/sprite-binding.js";
import { packFrame, maxPackedWords, frameChecksum } from "/src/art-frame-codec.js";
import { loadShaders, buildPassGraph } from "./pass-graph-builder.js";

THREE.ColorManagement.enabled = false;

const state = { handle: null, renderer: null, graph: null, width: 0, height: 0, fps: 30, pixels: null, raw: null, look: null, info: null, view: "final", art: null };

const toHex = (buf) => Array.from(new Uint8Array(buf), (b) => b.toString(16).padStart(2, "0")).join("");

function rendererString(gl) {
  const dbg = gl.getExtension("WEBGL_debug_renderer_info");
  return dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER);
}

async function init({ sceneText, lookJson, size, assets = null }) {
  dispose();
  let look;
  try {
    look = validateLook(lookJson);
  } catch (e) {
    if (e instanceof LookError) return { ok: false, kind: "look", problems: e.problems };
    throw e;
  }
  if (look.palette && !assets?.palette) {
    return { ok: false, kind: "look", problems: [{ pointer: "/palette", message: "the palette images were not given to the player" }] };
  }
  if (look.sprites && !assets?.sprites) {
    return { ok: false, kind: "look", problems: [{ pointer: "/sprites", message: "the sprite atlases were not given to the player" }] };
  }
  await wasmInit();
  let handle;
  try {
    handle = load(sceneText);
  } catch (e) {
    try {
      return { ok: false, kind: "scene", diagnostics: JSON.parse(String(e.message ?? e)) };
    } catch {
      throw e;
    }
  }
  const width = size ? size[0] : handle.width();
  const height = size ? size[1] : handle.height();
  const sizeProblems = gridProblems(look, width, height);
  if (sizeProblems.length) {
    handle.free();
    return { ok: false, kind: "look", problems: sizeProblems };
  }
  // Every frame carries every object, so the first frame's entity table is the scene's: a scene the player cannot
  // hold is refused now, before any GPU work, naming the count and the limit.
  handle.geometry(0, width, height);
  const entities = JSON.parse(handle.tables_json()).entities;
  const heavy = sceneSizeProblems(entities);
  if (heavy.length) {
    handle.free();
    return { ok: false, kind: "scene", message: sceneSizeMessage(entities.length), diagnostics: heavy };
  }
  // A sprite object must name an atlas cell the look holds; refused now, before any GPU work.
  const unbound = spriteBindingProblems(entities, look.sprites);
  if (unbound.length) {
    handle.free();
    return { ok: false, kind: "scene", message: `${unbound.length} sprite object(s) the look cannot show`, diagnostics: unbound };
  }

  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  document.body.appendChild(canvas);
  const renderer = new THREE.WebGLRenderer({
    canvas, antialias: false, alpha: false, preserveDrawingBuffer: true, powerPreference: "high-performance",
  });
  renderer.outputColorSpace = THREE.LinearSRGBColorSpace;
  renderer.setPixelRatio(1);
  renderer.setSize(width, height, false);
  renderer.autoClear = false;
  const gl = renderer.getContext();
  if (!(gl instanceof WebGL2RenderingContext)) throw new Error("WebGL2 is not available");
  if (!gl.getExtension("EXT_color_buffer_float")) throw new Error("EXT_color_buffer_float is not available");
  // The look allows atlases up to MAX_ATLAS_PX a side, but a GPU may hold less (WebGL2 promises only 2048):
  // refuse the look by name here rather than fail on texture upload.
  const maxTexture = gl.getParameter(gl.MAX_TEXTURE_SIZE);
  if (look.sprites && (assets.sprites.width > maxTexture || assets.sprites.height > maxTexture)) {
    handle.free();
    return { ok: false, kind: "look", problems: [{ pointer: "/sprites", message: `the atlases stacked are ${assets.sprites.width}x${assets.sprites.height}; this GPU holds at most ${maxTexture} a side` }] };
  }

  // Whether an object is soft does not change over time, so the soft-edge resources are decided now.
  const hasSoft = entities.some((e) => e.soft > 0);
  const shaders = await loadShaders();
  const graph = buildPassGraph({ renderer, look, shaders, width, height, hasSoft, assets });

  Object.assign(state, {
    handle, renderer, graph, width, height, fps: handle.fps(), look,
    pixels: new Uint8Array(width * height * 4),
  });
  // One frame at load builds every program; frames after it only change buffers and uniforms.
  seek(0, 0);
  state.info = {
    renderer: rendererString(gl),
    three: THREE.REVISION,
    width, height, fps: handle.fps(), duration: handle.duration(), frames: handle.frame_count(),
    ssaa: look.ssaa, passes: graph.passes, pixelPasses: graph.pixelPasses,
    // the pixel grid: output pixels per art pixel, and the size the passes and the id pass work at
    grid: look.grid ? { scale: look.grid.scale, snap: look.grid.snap, width: graph.idSize[0], height: graph.idSize[1] } : null,
    // whether captureArt can hand frames over at the grid size (no grain or vignette per output pixel)
    artCapture: graph.artReadable,
    idWidth: graph.idSize[0], idHeight: graph.idSize[1],
    objects: JSON.parse(handle.object_ids_json()),
  };
  return { ok: true, info: state.info };
}

/** Chooses what the next draws show: "final" or a debug view (see VIEWS in look-schema-validate.js). */
function setView(name) {
  if (!VIEWS.includes(name)) throw new Error(`unknown view ${JSON.stringify(name)}; one of ${VIEWS.join(", ")}`);
  if (name === "light" && !state.graph.pixelPasses.light) throw new Error('the "light" view needs a look with a light section that lights something');
  state.view = name;
}

function seek(t, frameIndex) {
  const fr = state.graph.render(state.handle, t, frameIndex ?? Math.round(t * state.fps), state.view);
  return { triangles: fr.triangles };
}

/** Reads the canvas into the reused buffer, flipping to top-row-first. */
function readPixels(pixels = state.pixels) {
  const { renderer, width, height } = state;
  const gl = renderer.getContext();
  const raw = (state.raw ??= new Uint8Array(width * height * 4));
  renderer.setRenderTarget(null);
  gl.readPixels(0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, raw);
  const stride = width * 4;
  for (let y = 0; y < height; y++) pixels.set(raw.subarray((height - 1 - y) * stride, (height - y) * stride), y * stride);
  return pixels;
}

async function sha() {
  return toHex(await crypto.subtle.digest("SHA-256", readPixels()));
}

async function hashFrames(list, fresh = false) {
  const out = [];
  for (const { t, index } of list) {
    if (fresh) state.graph.buffers.forget();
    seek(t, index);
    out.push(await sha());
  }
  return out;
}

function idPass(t, frameIndex) {
  seek(t, frameIndex);
  const ids = state.graph.readEntityIds();
  const bytes = new Uint8Array(ids.buffer, ids.byteOffset, ids.byteLength);
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

async function postPng(name) {
  const { width, height } = state;
  const rgba = readPixels();
  const oc = new OffscreenCanvas(width, height);
  oc.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(rgba.buffer, rgba.byteOffset, rgba.length), width, height), 0, 0);
  const blob = await oc.convertToBlob({ type: "image/png" });
  const sinkToken = new URLSearchParams(location.search).get("sink");
  // Retry a network error (not an HTTP answer) twice; see the capture worker. The upload is idempotent.
  let res;
  for (let attempt = 0; ; attempt++) {
    try {
      res = await fetch(`/sink/${sinkToken}?name=${encodeURIComponent(name)}`, { method: "POST", body: blob });
      break;
    } catch (err) {
      if (attempt >= 2) throw err;
    }
  }
  if (!res.ok) throw new Error(`sink answered ${res.status}`);
  return blob.size;
}

/** Every this many reused frames, one is drawn after all and compared with the pixels it would have reused. */
const AUDIT_REUSED_EVERY = 16;

/** Whether any triangle of the last frame reaches the frame (its bounding box does). */
function triangleInView() {
  const v = state.graph.buffers.last.vertices;
  const { width: w, height: h } = state;
  for (let i = 0; i + 17 < v.length; i += 18) {
    if (Math.max(v[i], v[i + 6], v[i + 12]) >= 0 && Math.min(v[i], v[i + 6], v[i + 12]) <= w
      && Math.max(v[i + 1], v[i + 7], v[i + 13]) >= 0 && Math.min(v[i + 1], v[i + 7], v[i + 13]) <= h) return true;
  }
  return false;
}

/** The frame of a tile that was read into `raw`, written into `out` top row first. */
function tileInto(raw, tile, [w, h], out) {
  for (let y = 0, from = (tile + 1) * w * h; y < h; y++) out.set(raw.subarray((from -= w), from + w), y * w);
}

/**
 * SHA-256 of each listed frame at the grid size: of the pixels captureArt hands over, but every frame is drawn, in the
 * given order. With `fresh`, each from nothing kept of the frame before; with `whole`, each is also drawn on the
 * canvas, which must show those pixels enlarged.
 */
async function hashArt(list, { fresh = false, whole = false } = {}) {
  const { graph, handle } = state;
  const pixels = graph.idSize[0] * graph.idSize[1];
  const together = whole ? 1 : graph.artTiles;
  const raw = new Uint32Array(pixels * together);
  const frame = new Uint32Array(pixels);
  const out = [];
  for (let k = 0; k < list.length; k += together) {
    const some = list.slice(k, k + together);
    some.forEach(({ t, index }, tile) => {
      if (fresh) graph.buffers.forget();
      graph.render(handle, t, index, "final", false, { tile, canvas: whole });
    });
    const canvas = whole ? new Uint32Array(readPixels().buffer) : null;
    graph.readTiles(some.length, new Uint8Array(raw.buffer));
    for (const [tile, { index }] of some.entries()) {
      tileInto(raw, tile, graph.idSize, frame);
      if (canvas) checkEnlarged(canvas, frame, index);
      out.push(toHex(await crypto.subtle.digest("SHA-256", frame)));
    }
  }
  if (state.renderer.getContext().isContextLost()) throw new Error("webgl context lost");
  return out;
}

/** Throws unless every pixel of the canvas (`full`, RGBA words) is that of its art pixel in `art`. */
function checkEnlarged(full, art, index) {
  const { width, height, graph, look } = state;
  const n = look.grid.scale;
  const w = graph.idSize[0];
  for (let y = 0; y < height; y++) {
    const row = Math.floor(y / n) * w;
    for (let x = 0; x < width; x++) {
      if (full[y * width + x] !== art[row + Math.floor(x / n)]) throw new Error(`frame ${index}: the frame read at the grid size is not the frame on the canvas`);
    }
  }
}

/**
 * Draws the listed frames in order and returns them at the grid size, each packed as its change from the frame
 * before (src/art-frame-codec.js); the first after a load, from an empty frame. A frame whose draw inputs are bit for
 * bit those of the frame before is not drawn again. An `audit` frame, and one reused frame in AUDIT_REUSED_EVERY, is
 * always drawn: its pixels must equal the ones that would have been reused, and an audit frame's must equal the canvas.
 */
function captureArt(list) {
  const { graph, handle } = state;
  const gl = state.renderer.getContext();
  const [w, h] = graph.idSize;
  const pixels = w * h;
  if (!state.art) {
    const raw = new Uint32Array(pixels * graph.artTiles);
    state.art = { raw, bytes: new Uint8Array(raw.buffer), cur: new Uint32Array(pixels), prev: new Uint32Array(pixels), checksum: 0, serial: -1, visible: false, reused: 0 };
  }
  const art = state.art;
  let words = new Uint32Array(Math.max(maxPackedWords(pixels), 1 << 18));
  let at = 0;
  const frames = [];

  /** Reads the tiles of the frames drawn since the last time, and packs every frame since then in order. */
  let waiting = [];
  let tiles = 0;
  const finish = () => {
    if (tiles > 0) graph.readTiles(tiles, art.bytes);
    // a lost context reads as zeros
    if (gl.isContextLost()) throw new Error("webgl context lost");
    for (const { index, tile, same, canvas, visible } of waiting) {
      const drawn = tile !== null;
      if (drawn) {
        tileInto(art.raw, tile, graph.idSize, art.cur);
        if (canvas) checkEnlarged(canvas, art.cur, index);
        if (same && art.cur.some((v, i) => v !== art.prev[i])) throw new Error(`frame ${index}: its inputs are those of the frame before but its pixels are not`);
      }
      if (at + maxPackedWords(pixels) > words.length) {
        const more = new Uint32Array(words.length * 2 + maxPackedWords(pixels));
        more.set(words.subarray(0, at));
        words = more;
      }
      const from = at;
      if (drawn) {
        at = packFrame(art.cur, art.prev, words, at);
        [art.cur, art.prev] = [art.prev, art.cur];
        art.checksum = frameChecksum(art.prev);
      } else {
        // the frame before, as packFrame would say it
        words[at++] = pixels;
        words[at++] = 0;
      }
      frames.push({ words: at - from, checksum: art.checksum, visible, drawn });
    }
    waiting = [];
    tiles = 0;
  };

  for (const { t, index, audit } of list) {
    // the buffers may have been filled for another frame since (an id pass): then nothing can be reused
    const held = art.serial === graph.buffers.serial;
    const mayReuse = held && graph.still;
    const skip = mayReuse && !audit && (art.reused + 1) % AUDIT_REUSED_EVERY !== 0;
    const { unchanged } = graph.render(handle, t, index, "final", skip, { tile: tiles, canvas: Boolean(audit) });
    art.serial = graph.buffers.serial;
    const same = mayReuse && unchanged;
    if (same) art.reused += 1;
    const drawn = !(same && skip);
    if (drawn) art.visible = triangleInView();
    const canvas = audit ? new Uint32Array(readPixels().slice().buffer) : null;
    waiting.push({ index, tile: drawn ? tiles : null, same, canvas, visible: art.visible });
    if (drawn) tiles += 1;
    if (tiles === graph.artTiles) finish();
  }
  finish();
  return { frames, data: new Uint8Array(words.buffer, 0, at * 4).toBase64() };
}

/** Mean milliseconds of a draw plus a GPU sync, over `count` frames starting at time `t`. */
function benchmark(t, count) {
  const gl = state.renderer.getContext();
  const sync = new Uint8Array(4);
  seek(t, 0);
  gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, sync);
  const start = performance.now();
  for (let i = 0; i < count; i++) {
    seek(t, i);
    gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, sync);
  }
  return (performance.now() - start) / count;
}

function stats() {
  const { renderer } = state;
  return { programs: renderer.info.programs.length, textures: renderer.info.memory.textures, geometries: renderer.info.memory.geometries };
}

function dispose() {
  if (state.graph) state.graph.dispose();
  if (state.renderer) {
    state.renderer.dispose();
    state.renderer.domElement.remove();
  }
  if (state.handle) state.handle.free();
  Object.assign(state, { handle: null, renderer: null, graph: null, raw: null, view: "final", art: null });
}

/** The frame facts of the last drawn frame (entities, paints, background). */
function tables() {
  const { tables: t } = state.graph.buffers.frame;
  // kept from an earlier frame when nothing else in them changed, so the drawn flags are filled in here
  const drawn = state.handle.drawn_flags();
  return { ...t, entities: t.entities.map((e, i) => ({ ...e, drawn: drawn[i] === 1 })) };
}

window.glPlayer = { init, tables, setView, seek, readPixels, sha, hashFrames, hashArt, idPass, captureArt, postPng, benchmark, stats, dispose, info: () => state.info };
window.glPlayerReady = true;
