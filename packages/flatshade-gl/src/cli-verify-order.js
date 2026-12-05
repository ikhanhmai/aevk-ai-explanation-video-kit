#!/usr/bin/env node
// flatshade-gl verify-order: draws a sample of frames in four orders, each in a fresh browser, and
// compares the RGBA hashes. A frame that depends on the frames drawn before it shows up as a
// difference.
//
//   flatshade-gl verify-order <scene.json> [--look look.json] [--sample N] [--chrome path]
//                             [--expect-gpu REGEX] [--allow-software]
//
// Orders: forward, reverse, shuffled (a fixed seed), and neighbour (each sampled frame drawn right
// after the frame before it). Prints one JSON document on standard output. Exit codes: 0 identical,
// 1 invalid scene or look, 2 the hashes differ or the environment failed, 3 internal, 64 bad usage.
import { readFileSync } from "node:fs";
import { dirname } from "node:path";
import { pathToFileURL } from "node:url";
import { LOOK_FORMAT } from "./look-schema-validate.js";
import { SessionError, lookAssetsFor, tooHeavyError } from "./gl-session.js";
import { openCaptureSession, EnvironmentError } from "./capture-session.js";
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

export async function verifyOrder(argv, out = process.stdout, err = process.stderr) {
  installCleanupHandlers();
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
    const session0 = { chromePath: opts.chrome, expectGpu: opts["expect-gpu"], allowSoftware: Boolean(opts.allowSoftware) };
    const hashesOf = async (order) => {
      const session = await openCaptureSession(session0);
      try {
        const info = await session.loadScene({ sceneText, lookJson, assets });
        const frames = sampleFrames(info.frames, sample);
        const ask = (indices) => session.call("hashFrames", indices.map((index) => ({ t: index / info.fps, index })));
        const got = new Map();
        if (order === "neighbour") {
          for (const f of frames) {
            const pair = f > 0 ? [f - 1, f] : [f];
            got.set(f, (await ask(pair)).at(-1));
          }
        } else {
          const sequence = order === "reverse" ? [...frames].reverse() : order === "shuffle" ? shuffled(frames) : frames;
          (await ask(sequence)).forEach((h, k) => got.set(sequence[k], h));
        }
        return { frames, got, renderer: session.renderer, chrome: session.chromeVersion, total: info.frames };
      } finally {
        await session.close();
      }
    };
    const results = {};
    for (const order of ["forward", "reverse", "shuffle", "neighbour"]) results[order] = await hashesOf(order);
    const base = results.forward;
    const mismatches = [];
    for (const order of ["reverse", "shuffle", "neighbour"]) {
      for (const f of base.frames) if (results[order].got.get(f) !== base.got.get(f)) mismatches.push({ order, frame: f, forward: base.got.get(f), other: results[order].got.get(f) });
    }
    const document = {
      scene,
      sceneFrames: base.total,
      sampledFrames: base.frames,
      chrome: base.chrome,
      gpu: base.renderer,
      orders: Object.fromEntries(Object.entries(results).map(([o, r]) => [o, sha256Hex(base.frames.map((f) => r.got.get(f)).join("\n"))])),
      identical: mismatches.length === 0,
      mismatches,
    };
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
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  verifyOrder(process.argv.slice(2)).then((code) => process.exit(code));
}
