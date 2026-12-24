#!/usr/bin/env node
// flatshade-gl verify-order: draws a sample of frames in several orders, and compares the RGBA hashes. A frame that
// depends on the frames drawn before it shows up as a difference.
//
//   flatshade-gl verify-order <scene.json> [--look look.json] [--sample N] [--chrome path]
//                             [--expect-gpu REGEX] [--allow-software]
//
// Orders: forward, the reference, every frame from nothing kept of the frame before, in a browser of its own; and in one
// page of a second browser, one order after the other: reverse, shuffled (a fixed seed), and neighbour (each sampled frame
// drawn right after the frame before it).
// For a look whose frames are taken at the grid size, those frames are what is hashed, and forward also proves that each is
// the full frame on the canvas, pixel for pixel. Then there is one order more, capture: each sampled frame after its
// neighbour through the render command's own path, which does not draw a frame whose inputs did not change, unpacked as the
// driver does. `render-parts` adds the order render: the frames it hands to the encoder. Prints one JSON document on
// standard output. Exit codes: 0 identical,
// 1 invalid scene or look, 2 the hashes differ or the environment failed, 3 internal, 64 bad usage.
import { readFileSync } from "node:fs";
import { dirname } from "node:path";
import { pathToFileURL } from "node:url";
import { LOOK_FORMAT } from "./look-schema-validate.js";
import { SessionError, lookAssetsFor, tooHeavyError } from "./gl-session.js";
import { openCaptureBrowser, EnvironmentError } from "./capture-session.js";
import { unpackFrame, frameChecksum } from "./art-frame-codec.js";
import { installCleanupHandlers, terminationSignal } from "./process-group-cleanup.js";
import { sha256Hex } from "./run-report.js";

const USAGE = "usage: flatshade-gl verify-order <scene.json> [--look look.json] [--sample N] [--chrome path] [--expect-gpu REGEX] [--allow-software]";
const VALUE_OPTIONS = new Set(["--look", "--sample", "--chrome", "--expect-gpu"]);

class UsageError extends Error {}

function parse(argv) {
  const rest = argv[0] === "verify-order" ? argv.slice(1) : argv;
  const opts = {};
  const positional = [];
  for (let i = 0; i < rest.length; i++) {
    const a = rest[i];
    if (VALUE_OPTIONS.has(a)) {
      if (i + 1 >= rest.length) throw new UsageError(`${a} needs a value`);
      opts[a.slice(2)] = rest[++i];
    } else if (a === "--allow-software") {
      opts.allowSoftware = true;
    } else if (a.startsWith("--")) {
      throw new UsageError(`unknown option ${a}`);
    } else {
      positional.push(a);
    }
  }
  if (positional.length !== 1) throw new UsageError("give exactly one scene file");
  const sample = Number(opts.sample ?? 12);
  if (!Number.isInteger(sample) || sample < 2) throw new UsageError("--sample wants a whole number of at least 2");
  return { scene: positional[0], opts, sample };
}

/** `count` frame indices spread evenly from the first to the last frame, without repeats. */
export function sampleFrames(total, count) {
  const out = new Set();
  for (let k = 0; k < count; k++) out.add(Math.round((k * (total - 1)) / Math.max(1, count - 1)));
  return [...out];
}

/** A fixed shuffle (Fisher-Yates over a small linear congruential generator), the same every run. */
export function shuffled(list, seed = 20261203) {
  const a = [...list];
  let s = seed >>> 0;
  for (let i = a.length - 1; i > 0; i--) {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    const j = s % (i + 1);
    [a[i], a[j]] = [a[j], a[i]];
  }
  return a;
}

/** The hash of each listed frame at the grid size, taken after the frame before it as `render` takes them. */
async function captureHashes(session, info, frames) {
  const art = new Uint32Array(info.idWidth * info.idHeight);
  const got = new Map();
  let reused = 0;
  for (const f of frames) {
    const pair = f > 0 ? [f - 1, f] : [f];
    const packed = await session.captureArt(pair.map((index) => ({ t: index / info.fps, index })));
    const bytes = Buffer.from(packed.data, "base64");
    const words = new Uint32Array(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length));
    let at = 0;
    for (const p of packed.frames) {
      unpackFrame(words.subarray(at, at + p.words), art);
      at += p.words;
      if (frameChecksum(art) !== p.checksum) throw new Error(`frame ${f} reached the driver damaged (its checksum differs)`);
    }
    if (!packed.frames.at(-1).drawn) reused += 1;
    got.set(f, sha256Hex(new Uint8Array(art.buffer)));
  }
  return { got, reused };
}

/** Opens the two browsers the orders are drawn in. Close them in a `finally`. */
export async function openOrderBrowsers(options) {
  const [reference, others] = await Promise.all([openCaptureBrowser(options), openCaptureBrowser(options)]);
  return { reference, others, close: () => Promise.all([reference.close(), others.close()]) };
}

/**
 * Draws some frames of a scene in every order: those `pick` gives for the scene's number of frames, in rising order.
 * Returns { frames, total, chrome, renderer, orders }, where `orders` has a map from frame number to SHA-256 for each
 * order, and `reused` for the capture order.
 */
export async function drawOrders({ sceneText, lookJson, assets, pick }, browsers) {
  /** Loads the scene into a page of a browser and runs `work` there. */
  const inPage = async (browser, work) => {
    const session = await browser.openSession();
    try {
      const info = await session.loadScene({ sceneText, lookJson, assets });
      const frames = pick(info.frames);
      /** The hash of every frame of a list, drawn in its order. */
      const draw = async (list, fresh = false) => {
        const at = list.map((index) => ({ t: index / info.fps, index }));
        const got = await (info.artCapture ? session.call("hashArt", at, { fresh, whole: fresh }) : session.call("hashFrames", at, fresh));
        return new Map(list.map((f, k) => [f, got[k]]));
      };
      const orders = await work({ session, info, frames, draw });
      return { frames, total: info.frames, chrome: session.chromeVersion, renderer: session.renderer, orders };
    } finally {
      await session.close();
    }
  };
  let reused = null;
  const [reference, others] = await Promise.all([
    inPage(browsers.reference, async ({ frames, draw }) => ({ forward: await draw(frames, true) })),
    inPage(browsers.others, async ({ session, info, frames, draw }) => {
      // reverse comes first, so the first frame this browser draws is not the first of the other
      const reverse = await draw([...frames].reverse());
      const shuffle = await draw(shuffled(frames));
      const neighbour = new Map();
      for (const f of frames) neighbour.set(f, (await draw(f > 0 ? [f - 1, f] : [f])).get(f));
      if (!info.artCapture) return { reverse, shuffle, neighbour };
      const capture = await captureHashes(session, info, frames);
      reused = capture.reused;
      return { reverse, shuffle, neighbour, capture: capture.got };
    }),
  ]);
  const machines = new Set([reference, others].map((f) => `${f.chrome} on ${f.renderer}`));
  if (machines.size !== 1) throw new EnvironmentError("gpu", `the two browsers drew on different Chromes or GPUs: ${[...machines].join("; ")}`);
  return { ...reference, orders: { ...reference.orders, ...others.orders }, reused };
}

/** The document of a check: every order against forward. The order render holds only the frames that were rendered. */
export function orderDocument(scene, { frames, total, chrome, renderer, orders, reused }) {
  const mismatches = [];
  const framesOf = (order) => (order === "render" ? frames.filter((f) => orders.render.has(f)) : frames);
  for (const order of Object.keys(orders).filter((o) => o !== "forward")) {
    for (const f of framesOf(order)) {
      const [forward, other] = [orders.forward.get(f), orders[order].get(f)];
      if (other !== forward) mismatches.push({ order, frame: f, forward, other: other ?? null });
    }
  }
  return {
    scene,
    sceneFrames: total,
    sampledFrames: frames,
    chrome,
    gpu: renderer,
    orders: Object.fromEntries(Object.entries(orders).map(([o, got]) => [o, sha256Hex(framesOf(o).map((f) => got.get(f)).join("\n"))])),
    // sampled frames the capture order did not draw again, or null for a look taken as full frames
    reusedFrames: reused,
    identical: mismatches.length === 0,
    mismatches,
  };
}

export async function verifyOrder(argv, out = process.stdout, err = process.stderr) {
  installCleanupHandlers();
  let browsers = null;
  try {
    const { scene, opts, sample } = parse(argv);
    let sceneText;
    let lookJson = { format: LOOK_FORMAT };
    try {
      sceneText = readFileSync(scene, "utf8");
      if (opts.look) lookJson = JSON.parse(readFileSync(opts.look, "utf8"));
    } catch (e) {
      throw new UsageError(`cannot read or parse an input file: ${e.code ?? e.message}`);
    }
    const assets = lookAssetsFor(lookJson, opts.look ? dirname(opts.look) : process.cwd());
    browsers = await openOrderBrowsers({ chromePath: opts.chrome, expectGpu: opts["expect-gpu"], allowSoftware: Boolean(opts.allowSoftware) });
    const document = orderDocument(scene, await drawOrders({ sceneText, lookJson, assets, pick: (total) => sampleFrames(total, sample) }, browsers));
    out.write(JSON.stringify(document, null, 2) + "\n");
    return document.identical ? 0 : 2;
  } catch (raw) {
    if (terminationSignal()) return 128 + terminationSignal();
    const e = tooHeavyError(raw) ?? raw;
    if (e instanceof UsageError) err.write(`flatshade-gl: ${e.message}\n${USAGE}\n`);
    else if (e instanceof SessionError && (e.kind === "scene" || e.kind === "look")) {
      err.write(`flatshade-gl: ${e.message}\n`);
      for (const d of e.details ?? []) if (d.code) err.write(`  ${d.code} ${d.pointer}: found ${JSON.stringify(d.found)}, expected ${JSON.stringify(d.expected)}. ${d.hint ?? ""}\n`);
      return 1;
    } else if (e instanceof EnvironmentError) {
      err.write(`flatshade-gl: ${e.message}\n`);
      return 2;
    } else {
      err.write(`flatshade-gl: ${e?.stack ?? e}\n`);
      return 3;
    }
    return 64;
  } finally {
    await browsers?.close();
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  verifyOrder(process.argv.slice(2)).then((code) => process.exit(code));
}
