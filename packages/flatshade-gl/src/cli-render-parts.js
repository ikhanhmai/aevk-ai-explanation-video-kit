#!/usr/bin/env node
// flatshade-gl render-parts: the picture of one film chapter, drawn by several pages of one browser side by side, each
// page a range of frames into a file or named pipe of its own; and beside it the draw-order check of every part.
//
//   flatshade-gl render-parts <parts.json> [--look look.json] [--chrome path] [--expect-gpu REGEX] [--allow-software]
//                             [--timeout-frame S] [--reload-every N] [--wait S]
//
// With --wait the parts file may still be on its way: the browser starts at once, and the file is read when it is there,
// at most S seconds later. (Write it under another name and rename it.)
//
// parts.json: { "parts": [{ "scene": "p1.json", "sample": 24, "check": "order.p1.json",
//                           "ranges": [{ "frames": [0, 640], "out": "pic.1", "report": "report.1.json" }, ...] }, ...] }
//
// A range is what `render --packed --frames a:b` writes; its frames start from an empty one, so ranges do not need each
// other. The look must have a grid (see `render`). A part with a `sample` above 0 is checked as `verify-order`
// checks it, in two browsers that start when the picture is drawn and its browser has closed: the encoder waits for the
// picture, and every browser holds most of a gigabyte. The check draws `sample` frames spread
// over the part's own frames and the first and last frame of every range, and has one order more, render: the frames that
// were handed over.
//
// Exit codes: those of `render`; 2 also when a frame depends on the draw order (`check` then says which).
import { createWriteStream, existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { pathToFileURL } from "node:url";
import { LOOK_FORMAT } from "./look-schema-validate.js";
import { SessionError, lookAssetsFor, tooHeavyError } from "./gl-session.js";
import { openCaptureBrowser, EnvironmentError } from "./capture-session.js";
import { runSentinel } from "./sentinel-check.js";
import { renderRaw, UsageError } from "./cli-render-raw.js";
import { drawOrders, openOrderBrowsers, orderDocument, sampleFrames } from "./cli-verify-order.js";
import { installCleanupHandlers, terminationSignal } from "./process-group-cleanup.js";

const USAGE = "usage: flatshade-gl render-parts <parts.json> [--look look.json] [--chrome path] [--expect-gpu REGEX] [--allow-software] [--timeout-frame S] [--reload-every N] [--wait S]";
const PASSED_ON = ["--timeout-frame", "--reload-every", "--expect-gpu", "--look"];

function parse(argv) {
  const rest = argv[0] === "render-parts" ? argv.slice(1) : argv;
  const opts = {};
  const positional = [];
  for (let i = 0; i < rest.length; i++) {
    const a = rest[i];
    if (a === "--chrome" || a === "--wait" || PASSED_ON.includes(a)) {
      if (i + 1 >= rest.length) throw new UsageError(`${a} needs a value`);
      opts[a] = rest[++i];
    } else if (a === "--allow-software") {
      opts[a] = true;
    } else if (a.startsWith("--")) {
      throw new UsageError(`unknown option ${a}`);
    } else {
      positional.push(a);
    }
  }
  if (positional.length !== 1) throw new UsageError("give exactly one parts file");
  const wait = Number(opts["--wait"] ?? 0);
  if (!(wait >= 0)) throw new UsageError("--wait wants a number of seconds");
  return { file: positional[0], wait, opts };
}

/** The parts of the parts file, once it is there; its scenes are read into `text`. */
async function readParts(file, wait) {
  for (const until = Date.now() + wait * 1000; !existsSync(file) && Date.now() < until; ) await new Promise((r) => setTimeout(r, 20));
  let parts;
  try {
    ({ parts } = JSON.parse(readFileSync(file, "utf8")));
  } catch (e) {
    throw new UsageError(`cannot read the parts file ${file}: ${e.code ?? e.message}`);
  }
  const whole = (v) => Number.isInteger(v) && v >= 0;
  const good = Array.isArray(parts) && parts.length > 0 && parts.every((p) => typeof p?.scene === "string"
    && (p.sample === undefined || (whole(p.sample) && (p.sample === 0 || typeof p.check === "string")))
    && Array.isArray(p.ranges) && p.ranges.length > 0
    && p.ranges.every((r) => Array.isArray(r?.frames) && r.frames.length === 2 && r.frames.every(whole) && r.frames[0] < r.frames[1] && typeof r.out === "string"));
  if (!good) throw new UsageError("the parts file wants { parts: [{ scene, sample, check, ranges: [{ frames: [a, b], out, report }] }] }, a check file with every sample");
  try {
    for (const part of parts) part.text = readFileSync(part.scene, "utf8");
  } catch (e) {
    throw new UsageError(`cannot read a scene: ${e.code ?? e.message}`);
  }
  return parts;
}

/** Opens a file or named pipe for writing. A pipe opens when its reader does. */
const openOut = (path) => new Promise((resolve, reject) => {
  const stream = createWriteStream(path);
  stream.once("open", () => resolve(stream));
  stream.once("error", (e) => reject(new EnvironmentError("stdout", `cannot open ${path}: ${e.code ?? e.message}`)));
});

/** The exit code of an error, after a line on `err` that says what it was. */
function report(raw, err) {
  if (terminationSignal()) return 128 + terminationSignal();
  const e = tooHeavyError(raw) ?? raw;
  const say = (text) => err.write(`flatshade-gl: ${text}\n`);
  if (e instanceof UsageError) {
    say(`${e.message}\n${USAGE}`);
    return 64;
  }
  if (e instanceof SessionError && (e.kind === "scene" || e.kind === "look")) {
    say(e.message);
    return 1;
  }
  if (e instanceof EnvironmentError) {
    say(e.message);
    return 2;
  }
  say(e?.stack ?? e);
  return 3;
}

export async function renderParts(argv, err = process.stderr) {
  installCleanupHandlers();
  const open = [];
  try {
    const { file, wait, opts } = parse(argv);
    let lookJson = { format: LOOK_FORMAT };
    try {
      if (opts["--look"]) lookJson = JSON.parse(readFileSync(opts["--look"], "utf8"));
    } catch (e) {
      throw new UsageError(`cannot read or parse the look: ${e.code ?? e.message}`);
    }
    const assets = lookAssetsFor(lookJson, opts["--look"] ? dirname(opts["--look"]) : process.cwd());
    const machine = { chromePath: opts["--chrome"], expectGpu: opts["--expect-gpu"], allowSoftware: Boolean(opts["--allow-software"]) };
    const passed = PASSED_ON.flatMap((o) => (opts[o] === undefined ? [] : [o, opts[o]]));
    const [pictures, parts] = await Promise.all([
      openCaptureBrowser(machine).then((browser) => {
        open.push(browser);
        return browser;
      }),
      readParts(file, wait),
    ]);
    let code = 0;

    // one sentinel frame a browser: its pages share the GPU process that draws
    let sentinel = null;
    const sentinelOnce = (session) => (sentinel ??= runSentinel(session));

    // the picture: a page for every range
    const drawRange = async (part, { frames: [a, b], out, report: reportFile }) => {
      const lines = { write: (text) => err.write(text.replace(/^(?=.)/gm, `frames ${a}:${b}: `)) };
      const stdout = await openOut(out);
      const done = await renderRaw(
        ["render", part.scene, "--raw", "--packed", "--frames", `${a}:${b}`, ...passed, ...(reportFile ? ["--json-report", reportFile] : [])],
        { stdout, stderr: lines },
        { openCaptureSession: () => pictures.openSession(), runSentinel: sentinelOnce, sampled: part.drawn },
      );
      await new Promise((resolve) => stdout.end(resolve));
      return done;
    };
    await Promise.all(parts.flatMap((part) => {
      const ends = part.ranges.flatMap(({ frames: [a, b] }) => [a, b - 1]);
      const [first, last] = [Math.min(...ends), Math.max(...ends)];
      const spread = part.sample ? sampleFrames(last - first + 1, part.sample).map((f) => first + f) : [];
      part.checked = part.sample ? [...new Set([...spread, ...ends])].sort((a, b) => a - b) : [];
      // the frames the check draws, with what was handed over for each
      part.drawn = new Map(part.checked.map((f) => [f, null]));
      return part.ranges.map(async (range) => {
        const c = await drawRange(part, range).catch((e) => report(e, err));
        if (c === 0) return;
        if (code === 0) code = c;
        // the other ranges are of no use without this one, and stop when their browser does
        await pictures.close();
      });
    }));
    await pictures.close();
    if (code !== 0) return code;

    const checked = parts.filter((p) => p.sample);
    if (checked.length === 0) return 0;
    const browsers = await openOrderBrowsers(machine);
    open.push(browsers);
    for (const part of checked) {
      const drawn = await drawOrders({ sceneText: part.text, lookJson, assets, pick: () => part.checked }, browsers);
      drawn.orders.render = part.drawn;
      const document = orderDocument(part.scene, drawn);
      writeFileSync(part.check, JSON.stringify(document, null, 2) + "\n");
      if (!document.identical) {
        err.write(`flatshade-gl: a frame of ${part.scene} depends on the draw order: ${document.mismatches.length} mismatches, the first in the order ${document.mismatches[0].order} at frame ${document.mismatches[0].frame} (${part.check})\n`);
        code = 2;
      }
    }
    return code;
  } catch (e) {
    return report(e, err);
  } finally {
    await Promise.all(open.map((browser) => browser.close()));
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  renderParts(process.argv.slice(2)).then((code) => process.exit(code));
}
