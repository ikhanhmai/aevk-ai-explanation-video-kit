#!/usr/bin/env node
// flatshade-gl render: every frame of a scene, drawn in one pinned browser on the GPU, as raw RGBA
// on standard output (the contract of `flatshade render --raw`), so an encoder can read it from a
// pipe. Standard error carries progress lines and ends with one JSON report.
//
//   flatshade-gl render <scene.json> [--look look.json] --raw [--frames a:b] [--chrome path]
//       [--timeout-frame S] [--reload-every N] [--expect-gpu REGEX] [--allow-software]
//       [--json-report F] [--hashes F] [--art-size | --packed]
//
// A look with a pixel grid (and no grain or vignette per output pixel) hands its frames over at the grid
// size, packed (art-frame-codec.js); any other look, the pixels of the full frame; --png-capture has either
// sent as PNGs, to compare with. The bytes written are the same. With --art-size they are the frames at the grid size, for an encoder that enlarges them itself by
// nearest neighbour; a look whose frames are more than their art pixels is refused. With --packed they are
// those frames as they left the page, each as its change from the one before (art-frame-codec.js says how),
// for `flatshade overlay --packed`, which draws the text and hands the encoder its frames.
//
// Exit codes: 0 ok; 1 invalid scene or look; 2 environment (no GPU, wrong renderer, Chrome missing
// or not the pinned version, timeout, lost context, blank frame, closed output); 3 internal;
// 64 bad usage.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { LOOK_FORMAT } from "./look-schema-validate.js";
import { SessionError, lookAssetsFor, tooHeavyError } from "./gl-session.js";
import { lookHashInput } from "./palette-assets.js";
import { openCaptureSession, EnvironmentError, DEFAULT_EXPECT_GPU } from "./capture-session.js";
import { runSentinel } from "./sentinel-check.js";
import { MAX_SINK_BYTES } from "./page-server.js";
import { decodePng } from "./png-codec.js";
import { unpackFrame, frameChecksum, enlargeFrame, packedHead, packedFrame } from "./art-frame-codec.js";
import { buildReport, sha256Hex } from "./run-report.js";
import { installCleanupHandlers, terminationSignal } from "./process-group-cleanup.js";

const pkg = JSON.parse(readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "package.json"), "utf8"));

export class UsageError extends Error {}

export const RENDER_USAGE = `usage:
  flatshade-gl render <scene.json> [--look look.json] --raw [--frames a:b] [--chrome <path>]
                      [--timeout-frame S] [--reload-every N] [--expect-gpu REGEX] [--allow-software]
                      [--json-report F] [--hashes F] [--art-size | --packed]
  stdout: frames * width * height * 4 bytes (the grid size with --art-size; with --packed, only what changed), in frame order;
          stderr: progress, then one JSON report
  exit:   0 ok; 1 invalid scene or look; 2 environment; 3 internal; 64 bad usage`;

const VALUE_OPTIONS = new Set(["--look", "--frames", "--chrome", "--timeout-frame", "--reload-every", "--expect-gpu", "--json-report", "--hashes"]);
const FLAG_OPTIONS = new Set(["--raw", "--allow-software", "--print-sentinel", "--art-size", "--packed", "--png-capture"]);

/** Frames drawn and encoded per round trip to the page, and encodes in flight. */
const BATCH = 4;
const WORKERS = 4;
/** Frames per round trip when they come packed at the grid size: they are small, so the trip is the cost. */
const ART_BATCH = 20;
/** Frames between reloads of the page: the soak of 9,000 frames grew memory 3 to 7% without one. */
export const DEFAULT_RELOAD_EVERY = 3000;
/** The id pass is compared with the picture once in this many frames, as a second blank-frame check. */
const ID_CHECK_EVERY_FRAMES = 100;

export function parseRenderArgs(argv) {
  const rest = argv[0] === "render" ? argv.slice(1) : argv;
  const opts = {};
  const positional = [];
  for (let i = 0; i < rest.length; i++) {
    const a = rest[i];
    if (VALUE_OPTIONS.has(a)) {
      if (i + 1 >= rest.length) throw new UsageError(`${a} needs a value`);
      opts[a.slice(2)] = rest[++i];
    } else if (FLAG_OPTIONS.has(a)) {
      opts[a.slice(2)] = true;
    } else if (a.startsWith("--")) {
      throw new UsageError(`unknown option ${a}`);
    } else {
      positional.push(a);
    }
  }
  if (opts["print-sentinel"]) return { scene: null, opts };
  if (positional.length !== 1) throw new UsageError("give exactly one scene file");
  if (!opts.raw) throw new UsageError("--raw is required: raw RGBA on standard output is the only output");
  const number = (name, fallback, min) => {
    if (opts[name] === undefined) return fallback;
    const v = Number(opts[name]);
    if (!Number.isFinite(v) || v < min) throw new UsageError(`--${name} wants a number of at least ${min}`);
    return v;
  };
  opts.timeoutFrame = number("timeout-frame", 10, 0.001);
  opts.reloadEvery = Math.floor(number("reload-every", DEFAULT_RELOAD_EVERY, 1));
  if (opts.packed && opts["art-size"]) throw new UsageError("--packed frames are at the grid size already: leave --art-size out");
  if (opts.frames !== undefined && !/^\d*:\d*$/.test(opts.frames)) throw new UsageError(`--frames wants a:b (frames a up to, not including, b), found ${JSON.stringify(opts.frames)}`);
  try {
    new RegExp(opts["expect-gpu"] ?? DEFAULT_EXPECT_GPU);
  } catch (e) {
    throw new UsageError(`--expect-gpu is not a regular expression: ${e.message}`);
  }
  return { scene: positional[0], opts };
}

function readText(path, what) {
  try {
    return readFileSync(path, "utf8");
  } catch (e) {
    throw new UsageError(`cannot read the ${what} ${path}: ${e.code ?? e.message}`);
  }
}

function frameRange(spec, total) {
  if (spec === undefined) return [0, total];
  const [a, b] = spec.split(":");
  const range = [a === "" ? 0 : Number(a), b === "" ? total : Number(b)];
  if (!(range[0] < range[1]) || range[1] > total) throw new UsageError(`--frames ${spec} is not inside the scene's ${total} frames (0 up to ${total})`);
  return range;
}

/** True when every pixel equals the first one: what a cleared or failed canvas looks like. */
export function isUniform(data) {
  const px = new Uint32Array(data.buffer, data.byteOffset, data.length >> 2);
  const first = px[0];
  for (let i = 1; i < px.length; i++) if (px[i] !== first) return false;
  return true;
}

/**
 * A frame with geometry in view is blank when it is one colour and the id pass finds no entity in it.
 * A single colour alone is not a failure: a full-frame colour card, or an object filled with the
 * background colour and no outline, is one colour on purpose, and its id pass is not empty.
 * `hasEntities` is asked only for a uniform frame.
 */
export async function isBlankFrame(data, hasEntities) {
  return isUniform(data) && !(await hasEntities());
}

/**
 * Renders. `io` is { stdout, stderr }; `deps` gives the browser session, and may hold `sampled`, a map of frame numbers in
 * which each one drawn here gets the SHA-256 of its RGBA bytes as they were handed over, at the grid size when it has
 * one (cli-render-parts.js). Resolves to the exit code.
 */
export async function renderRaw(argv, io = { stdout: process.stdout, stderr: process.stderr }, deps = { openCaptureSession, runSentinel }) {
  installCleanupHandlers();
  const started = Date.now();
  const log = (line) => io.stderr.write(line + "\n");
  const state = { frames: 0, reloads: 0, batchMs: [], loopMs: 0, hashes: [], drawn: 0, artSize: false, session: null, sceneFrames: null, sentinel: null, lookHash: null, abort: null };
  const timers = new Set();
  const arm = (ms, reason, message) => {
    const t = setTimeout(() => abort(new EnvironmentError(reason, message)), ms);
    timers.add(t);
    return () => {
      clearTimeout(t);
      timers.delete(t);
    };
  };
  // the first reason wins; closing the browser makes whatever the main flow awaits fail
  const abort = (error) => {
    if (state.abort) return;
    state.abort = error;
    state.session?.close().catch(() => {});
  };

  let exit = { code: 0, reason: "ok" };
  let message = null;
  let diagnostics = null;
  let opts = {};
  try {
    const parsed = parseRenderArgs(argv);
    opts = parsed.opts;
    if (opts["print-sentinel"]) {
      state.session = await deps.openCaptureSession({ chromePath: opts.chrome, expectGpu: opts["expect-gpu"], allowSoftware: true });
      const result = await deps.runSentinel(state.session);
      io.stdout.write(JSON.stringify(result) + "\n");
      return 0;
    }
    const sceneText = readText(parsed.scene, "scene");
    let lookJson = { format: LOOK_FORMAT };
    if (opts.look) {
      const text = readText(opts.look, "look");
      try {
        lookJson = JSON.parse(text);
      } catch (e) {
        throw new SessionError("look", `the look ${opts.look} is not JSON: ${e.message}`, []);
      }
    }
    // a palette's images are read here, checked against the look's hash, and are part of the look hash
    const assets = lookAssetsFor(lookJson, opts.look ? dirname(opts.look) : process.cwd());
    state.lookHash = sha256Hex(lookHashInput(lookJson, assets));
    io.stdout.on("error", (e) => abort(new EnvironmentError("stdout", `standard output was closed: ${e.code ?? e.message}`)));

    const session = await deps.openCaptureSession({
      chromePath: opts.chrome,
      expectGpu: opts["expect-gpu"],
      allowSoftware: Boolean(opts["allow-software"]),
    });
    state.session = session;
    const prepare = async () => {
      state.sentinel = await deps.runSentinel(session);
      if (state.sentinel.status === "unverified") log(`warning: no sentinel golden for "${state.sentinel.key}"; the browser and GPU are unverified`);
      const info = await session.loadScene({ sceneText, lookJson, assets });
      state.artCapture = Boolean(info.artCapture) && !opts["png-capture"];
      if (!state.artCapture) await session.startWorkers(WORKERS);
      return info;
    };
    const info = await prepare();
    const [first, end] = frameRange(opts.frames, info.frames);
    state.sceneFrames = info.frames;
    if ((opts["art-size"] || opts.packed) && !state.artCapture) throw new UsageError(`--${opts.packed ? "packed" : "art-size"} needs a look with a grid, and no grain or vignette after the upscale`);
    const art = state.artCapture ? new Uint32Array(info.idWidth * info.idHeight) : null;
    const batchSize = art ? ART_BATCH : BATCH;
    const idCheckEvery = ID_CHECK_EVERY_FRAMES / batchSize;
    const cancelRun = arm(((end - first) * 0.5 + 60) * 1000, "timeout", `the run did not finish within ${(end - first) * 0.5 + 60} s`);

    const indices = Array.from({ length: end - first }, (_, k) => first + k);
    const batches = [];
    for (let k = 0; k < indices.length; k += batchSize) batches.push(indices.slice(k, k + batchSize));
    const frameBytes = info.width * info.height * 4;
    // a full frame comes as its pixels, or as a PNG when it is asked for or the pixels are more than the server takes
    const asPng = !art && (Boolean(opts["png-capture"]) || frameBytes > MAX_SINK_BYTES);
    state.transfer = art ? "art" : asPng ? "png" : "raw";
    /** Each frame of a packed batch, in order: its pixels (overwritten by the next) and what it came as. */
    function* unpackBatch(result, batch) {
      const bytes = Buffer.from(result.packed, "base64");
      const words = new Uint32Array(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length));
      let at = 0;
      for (const [j, f] of result.frames.entries()) {
        const packed = words.subarray(at, at + f.words);
        unpackFrame(packed, art);
        at += f.words;
        // packed frames carry their checksum on, and their reader (`flatshade overlay`) refuses a damaged one
        if (!opts.packed && frameChecksum(art) !== f.checksum) throw new Error(`frame ${batch[j]} reached the driver damaged (its checksum differs)`);
        if (f.drawn) state.drawn += 1;
        yield { pixels: new Uint8Array(art.buffer), packed, checksum: f.checksum };
      }
    }
    const enlarged = () => new Uint8Array(enlargeFrame(art, info.idWidth, info.grid.scale, new Uint32Array(info.width * info.height)).buffer);
    const startBatch = (batch, k) => {
      const cancel = arm(opts.timeoutFrame * 1000 * Math.min(batch.length, BATCH), "timeout", `a frame took longer than --timeout-frame ${opts.timeoutFrame} s`);
      const list = batch.map((index, j) => ({ t: index / info.fps, index, ...(art && j === 0 && k % idCheckEvery === 0 ? { audit: true } : {}) }));
      const drawing = art
        ? session.captureArt(list).then((r) => ({ visible: r.frames.map((f) => f.visible), frames: r.frames, packed: r.data }))
        : session.capture(list, WORKERS, asPng).then((visible) => ({ visible }));
      const running = drawing
        .finally(cancel);
      // A batch runs ahead of the loop that awaits it. If the loop fails first, closing the browser
      // rejects this one with nobody listening; the loop's own failure is what gets reported.
      running.catch(() => {});
      return running;
    };
    const hasEntities = (index) => async () => {
      // the id pass redraws the page, so the batch that runs ahead must be finished first
      await pending.catch(() => {});
      const b64 = await session.call("idPass", index / info.fps, index);
      return Buffer.from(b64, "base64").some((v) => v !== 0);
    };
    const writeFrame = async (buf) => {
      if (state.abort) throw state.abort;
      if (!io.stdout.write(buf)) {
        await new Promise((resolve, reject) => {
          const drained = () => {
            io.stdout.off("error", failed);
            resolve();
          };
          const failed = (e) => {
            io.stdout.off("drain", drained);
            reject(e);
          };
          io.stdout.once("drain", drained);
          io.stdout.once("error", failed);
        });
      }
    };

    if (opts.packed) await writeFrame(packedHead(info.idWidth, info.idHeight, end - first));
    let fromEmpty = true; // the page packs its first frame, and the first after a reload, as a change from nothing
    const loopStart = Date.now();
    let lastDone = loopStart;
    let pending = startBatch(batches[0] ?? [], 0);
    let sinceReload = 0;
    let lastProgress = Date.now();
    for (let k = 0; k < batches.length; k++) {
      const batch = batches[k];
      let result;
      try {
        result = await pending;
      } catch (e) {
        if (state.abort) throw state.abort;
        if (/context lost/i.test(e.message)) throw new EnvironmentError("context-lost", "the WebGL context was lost");
        throw e;
      }
      if (state.abort) throw state.abort;
      // the time between two finished batches includes the driver's own decoding and writing
      const now = Date.now();
      state.batchMs.push((now - lastDone) / batch.length);
      lastDone = now;
      if (k % idCheckEvery === 0 && result.visible[0]) {
        const b64 = await session.call("idPass", batch[0] / info.fps, batch[0]);
        if (!Buffer.from(b64, "base64").some((v) => v !== 0)) throw new EnvironmentError("blank-frame", `frame ${batch[0]} has geometry in view but its id pass is empty`);
      }
      if (await session.contextLost()) throw new EnvironmentError("context-lost", "the WebGL context was lost");
      let reloadNow = false;
      let reloaded = false;
      if (k + 1 < batches.length) {
        sinceReload += batch.length;
        reloadNow = sinceReload >= opts.reloadEvery;
        if (reloadNow) {
          await session.reloadPage();
          await prepare();
          reloaded = true;
          sinceReload = 0;
          state.reloads += 1;
        }
        pending = startBatch(batches[k + 1], k + 1);
      }
      const unpacked = art ? unpackBatch(result, batch) : null;
      for (const [j, index] of batch.entries()) {
        if (art) {
          const { value, done } = unpacked.next();
          if (done) throw new EnvironmentError("blank-frame", `frame ${index} never reached the driver`);
          const { pixels, packed, checksum } = value;
          if (result.visible[j] && (await isBlankFrame(pixels, hasEntities(index)))) {
            throw new EnvironmentError("blank-frame", `frame ${index} has geometry in view but is a single colour with an empty id pass`);
          }
          const small = opts["art-size"] || opts.packed;
          const full = small && !opts.hashes ? null : enlarged();
          if (opts.hashes) state.hashes.push(sha256Hex(full));
          if (deps.sampled?.has(index)) deps.sampled.set(index, sha256Hex(pixels));
          await writeFrame(opts.packed ? packedFrame(packed, checksum, fromEmpty) : Buffer.from(small ? pixels.slice().buffer : full.buffer));
          fromEmpty = false;
          state.frames += 1;
          continue;
        }
        const upload = session.uploads.get(`frame-${index}`);
        session.uploads.delete(`frame-${index}`);
        if (!upload) throw new EnvironmentError("blank-frame", `frame ${index} never reached the driver`);
        const pixels = asPng ? decodePng(upload).data : upload;
        if (pixels.length !== frameBytes) throw new Error(`frame ${index} has ${pixels.length} bytes, expected ${frameBytes}`);
        if (result.visible[j] && (await isBlankFrame(pixels, hasEntities(index)))) {
          throw new EnvironmentError("blank-frame", `frame ${index} has geometry in view but is a single colour with an empty id pass`);
        }
        if (opts.hashes) state.hashes.push(sha256Hex(pixels));
        if (deps.sampled?.has(index)) deps.sampled.set(index, sha256Hex(pixels));
        await writeFrame(Buffer.from(pixels.buffer, pixels.byteOffset, pixels.length));
        state.frames += 1;
      }
      if (reloaded && art) {
        art.fill(0); // the page starts again from an empty frame
        fromEmpty = true;
      }
      if (Date.now() - lastProgress > 2000) {
        lastProgress = Date.now();
        log(`progress ${state.frames}/${indices.length} frames, ${(state.batchMs.at(-1)).toFixed(1)} ms/frame`);
      }
    }
    state.loopMs = Date.now() - loopStart;
    cancelRun();
    if (opts.hashes) writeFileSync(opts.hashes, state.hashes.map((h, i) => `${first + i} ${h}`).join("\n") + "\n");
  } catch (e) {
    // a frame over one of the player's capacities is the scene's fault (exit 1), wherever it was drawn
    const error = state.abort ?? tooHeavyError(e) ?? e;
    if (terminationSignal()) {
      // the browser was stopped on purpose, so what failed in the main flow is only the effect
      exit = { code: 128 + terminationSignal(), reason: "signal" };
      message = `stopped by signal ${terminationSignal()}`;
    } else if (error instanceof UsageError) {
      exit = { code: 64, reason: "usage" };
      message = `${error.message}\n${RENDER_USAGE}`;
    } else if (error instanceof SessionError && (error.kind === "scene" || error.kind === "look")) {
      exit = { code: 1, reason: error.kind === "scene" ? "invalid-scene" : "invalid-look" };
      message = error.message;
      diagnostics = error.details ?? null;
    } else if (error instanceof EnvironmentError) {
      exit = { code: 2, reason: error.reason };
      message = error.message;
    } else {
      exit = { code: 3, reason: "internal" };
      message = error?.stack ?? String(error);
    }
  } finally {
    for (const t of timers) clearTimeout(t);
    await state.session?.close().catch(() => {});
  }
  const info = state.session?.info;
  const report = buildReport({
    exit,
    versions: { chrome: state.session?.chromeVersion ?? null, three: info?.three ?? null, node: process.version, flatshadeGl: pkg.version },
    gpu: state.session?.renderer ?? null,
    sceneFrames: state.sceneFrames,
    frames: state.frames,
    wallMs: Date.now() - started,
    loopMs: state.loopMs,
    batchMsPerFrame: state.batchMs,
    reloads: state.reloads,
    sentinel: state.sentinel,
    hashes: opts.hashes ? state.hashes : null,
    lookHash: state.lookHash,
    grid: info?.grid ?? null,
    capture: info ? { transfer: state.transfer, drawn: state.artCapture ? state.drawn : state.frames, size: opts.packed ? "packed" : opts["art-size"] ? "art" : "full" } : null,
    message,
    diagnostics,
  });
  if (message) log(`flatshade-gl: ${message}`);
  if (diagnostics) for (const d of diagnostics) if (d.code) log(`  ${d.code} ${d.pointer}: found ${JSON.stringify(d.found)}, expected ${JSON.stringify(d.expected)}. ${d.hint ?? ""}`);
  log(JSON.stringify(report));
  if (opts["json-report"]) {
    try {
      writeFileSync(opts["json-report"], JSON.stringify(report, null, 2) + "\n");
    } catch (e) {
      log(`flatshade-gl: cannot write ${opts["json-report"]}: ${e.code ?? e.message}`);
    }
  }
  if (!io.stdout.destroyed) await new Promise((r) => io.stdout.write("", () => r()));
  return exit.code;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  renderRaw(process.argv.slice(2)).then((code) => process.exit(code));
}
