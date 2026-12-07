// The page's interface for the Node side: load a scene and a look, then ask for frames.
//
//   await glPlayer.init({ sceneText, lookJson, size })   scene diagnostics or look problems come back as data (a scene
//                                                         with more objects than the player holds is one of them)
//   glPlayer.setView(name)                                the debug view later draws show ("final" is the picture)
//   glPlayer.seek(t, frameIndex)                          draws the frame to the canvas; a pure function of its arguments
//   glPlayer.readPixels()                                 RGBA bytes of the last frame, top row first
//   await glPlayer.hashFrames([{ t, index }, ...])        SHA-256 of each frame's RGBA bytes, drawn in the given order
//   glPlayer.idPass(t, frameIndex)                        entity number per pixel (base64 of Uint16, little endian),
//                                                         info.idWidth x info.idHeight (the grid size with a grid)
//   await glPlayer.postPng(name)                          the last frame as PNG, POSTed to the page server's sink
//
// There are no clocks, random numbers or animation frames in the draw path. `benchmark` reads a
// clock only around a loop of draws, outside them.
import * as THREE from "three";
import wasmInit, { load } from "/wasm/flatshade_wasm.js";
import { validateLook, gridProblems, LookError, VIEWS } from "/src/look-schema-validate.js";
import { sceneSizeProblems, sceneSizeMessage } from "/src/scene-size-guard.js";
import { spriteBindingProblems } from "/src/sprite-binding.js";
import { loadShaders, buildPassGraph } from "./pass-graph-builder.js";

THREE.ColorManagement.enabled = false;

const state = { handle: null, renderer: null, graph: null, width: 0, height: 0, fps: 30, pixels: null, look: null, info: null, view: "final" };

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
function readPixels() {
  const { renderer, width, height, pixels } = state;
  const gl = renderer.getContext();
  const raw = new Uint8Array(width * height * 4);
  renderer.setRenderTarget(null);
  gl.readPixels(0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, raw);
  const stride = width * 4;
  for (let y = 0; y < height; y++) pixels.set(raw.subarray((height - 1 - y) * stride, (height - y) * stride), y * stride);
  return pixels;
}

async function sha() {
  return toHex(await crypto.subtle.digest("SHA-256", readPixels()));
}

async function hashFrames(list) {
  const out = [];
  for (const { t, index } of list) {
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
  Object.assign(state, { handle: null, renderer: null, graph: null, view: "final" });
}

/** The frame facts of the last drawn frame (entities, paints, background). */
const tables = () => state.graph.buffers.frame.tables;

window.glPlayer = { init, tables, setView, seek, readPixels, sha, hashFrames, idPass, postPng, benchmark, stats, dispose, info: () => state.info };
window.glPlayerReady = true;
