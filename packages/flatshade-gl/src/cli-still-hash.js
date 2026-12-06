#!/usr/bin/env node
// flatshade-gl still|hash: renders a flatshade scene on the GPU with a look and writes PNGs or
// prints the SHA-256 of every frame's RGBA bytes, in the layout of `flatshade hash`.
//
//   flatshade-gl still <scene.json> [--look look.json] --at t1,t2 --out dir|file.png [--ids] [--size WxH]
//                                   [--view final|colour|light|emit|depth|ids|presnap]
//   flatshade-gl hash  <scene.json> [--look look.json] [--order forward|reverse|shuffle|neighbour]
//                                   [--frames a-b] [--size WxH]
//
// Exit codes: 0 success, 1 the scene, the look or the GPU was refused or rendering failed, 2 bad usage.
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync, existsSync, statSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { pathToFileURL } from "node:url";
import { LOOK_FORMAT, VIEWS } from "./look-schema-validate.js";
import { openSession, SessionError, tooHeavyError } from "./gl-session.js";
import { encodeIds } from "./png-codec.js";

class UsageError extends Error {}

const USAGE = `usage:
  flatshade-gl still <scene.json> [--look look.json] --at t1,t2 --out dir|file.png [--ids] [--size WxH]
                     [--view ${VIEWS.join("|")}]
  flatshade-gl hash  <scene.json> [--look look.json] [--order forward|reverse|shuffle|neighbour] [--frames a-b] [--size WxH]`;

const VALUE_OPTIONS = new Set(["--look", "--at", "--out", "--size", "--order", "--frames", "--view"]);
const FLAG_OPTIONS = new Set(["--ids"]);

export function parseArgs(argv) {
  const [command, ...rest] = argv;
  if (command !== "still" && command !== "hash") throw new UsageError(`unknown command ${JSON.stringify(command ?? "")}`);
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
  if (positional.length !== 1) throw new UsageError("give exactly one scene file");
  if (opts.view !== undefined && command !== "still") throw new UsageError("--view belongs to still");
  if (opts.view !== undefined && !VIEWS.includes(opts.view)) throw new UsageError(`--view is one of ${VIEWS.join(", ")}; found ${JSON.stringify(opts.view)}`);
  return { command, scene: positional[0], opts };
}

function parseSize(text) {
  const m = /^(\d+)x(\d+)$/.exec(text ?? "");
  if (!m) throw new UsageError(`--size wants WxH, found ${JSON.stringify(text)}`);
  const [w, h] = [Number(m[1]), Number(m[2])];
  if (w < 1 || h < 1 || w > 4096 || h > 4096) throw new UsageError("--size sides must be 1 to 4096");
  return [w, h];
}

function readJson(path, what) {
  let text;
  try {
    text = readFileSync(path, "utf8");
  } catch (e) {
    throw new UsageError(`cannot read the ${what} ${path}: ${e.code ?? e.message}`);
  }
  return text;
}

function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** The order frames are drawn in: the frames of `[from, to]` as a list of { index, discard } entries. */
export function frameOrder(from, to, order) {
  const indices = [];
  for (let i = from; i <= to; i++) indices.push(i);
  switch (order) {
    case "forward":
      return indices.map((index) => ({ index, keep: true }));
    case "reverse":
      return indices.reverse().map((index) => ({ index, keep: true }));
    case "shuffle": {
      const r = mulberry32(20261203);
      for (let i = indices.length - 1; i > 0; i--) {
        const j = Math.floor(r() * (i + 1));
        [indices[i], indices[j]] = [indices[j], indices[i]];
      }
      return indices.map((index) => ({ index, keep: true }));
    }
    case "neighbour": {
      // each frame is drawn right after another frame, to show that a draw has no memory
      const out = [];
      for (const index of indices) {
        out.push({ index: index > 0 ? index - 1 : index + 1, keep: false }, { index, keep: true });
      }
      return out;
    }
    default:
      throw new UsageError(`--order is forward, reverse, shuffle or neighbour; found ${JSON.stringify(order)}`);
  }
}

async function runHash(session, opts) {
  const { fps, frames } = session.info;
  let from = 0;
  let to = frames - 1;
  if (opts.frames) {
    const m = /^(\d+)-(\d+)$/.exec(opts.frames);
    if (!m || Number(m[1]) > Number(m[2]) || Number(m[2]) >= frames) throw new UsageError(`--frames wants a-b inside 0-${frames - 1}`);
    [from, to] = [Number(m[1]), Number(m[2])];
  }
  const plan = frameOrder(from, to, opts.order ?? "forward");
  const hashes = new Map();
  const CHUNK = 60;
  for (let i = 0; i < plan.length; i += CHUNK) {
    const part = plan.slice(i, i + CHUNK);
    const got = await session.call("hashFrames", part.map((p) => ({ t: p.index / fps, index: p.index })));
    part.forEach((p, k) => {
      if (p.keep) hashes.set(p.index, got[k]);
    });
  }
  const all = createHash("sha256");
  let text = "";
  for (let i = from; i <= to; i++) {
    all.update(Buffer.from(hashes.get(i), "hex"));
    text += `${String(i).padStart(6, "0")} ${hashes.get(i)}\n`;
  }
  text += `digest ${all.digest("hex")}\n`;
  process.stdout.write(text);
}

async function runStill(session, opts) {
  if (!opts.at) throw new UsageError("still needs --at t1,t2");
  if (!opts.out) throw new UsageError("still needs --out");
  const times = opts.at.split(",").map(Number);
  const { duration, fps, width, height, idWidth, idHeight } = session.info;
  for (const t of times) {
    if (!Number.isFinite(t) || t < 0 || t > duration) throw new UsageError(`time ${t} is outside 0 to ${duration}`);
  }
  const asFile = opts.out.endsWith(".png");
  if (asFile && times.length !== 1) throw new UsageError("--out file.png takes one time; use a directory for several");
  const dir = asFile ? dirname(opts.out) : opts.out;
  if (asFile && !(existsSync(dir) && statSync(dir).isDirectory())) throw new UsageError(`cannot write ${opts.out}: the directory ${dir} does not exist`);
  if (!asFile) mkdirSync(dir, { recursive: true });
  const names = times.map((t) => `still_${t.toFixed(3)}.png`);
  if (new Set(names).size !== names.length) throw new UsageError("two times are closer than 0.001 s");

  for (const [k, t] of times.entries()) {
    const index = Math.round(t * fps);
    session.uploads.delete("still");
    const sha = await session.call("hashFrames", [{ t, index }]);
    await session.call("postPng", "still");
    const file = asFile ? opts.out : join(dir, names[k]);
    writeFileSync(file, session.uploads.get("still"));
    console.log(`${file}  t=${t}  ${width}x${height}  sha256 ${sha[0]}`);
    if (opts.ids) {
      const b64 = await session.call("idPass", t, index);
      const bytes = Buffer.from(b64, "base64");
      const ids = new Uint16Array(bytes.buffer, bytes.byteOffset, bytes.length / 2);
      const tables = await session.call("tables");
      const counts = [];
      for (const v of ids) counts[v] = (counts[v] ?? 0) + 1;
      const idFile = file.replace(/\.png$/, ".ids.png");
      // with a grid look the ids are one per art pixel: the grid size
      writeFileSync(idFile, encodeIds(idWidth, idHeight, ids, tables.entities.length));
      writeFileSync(
        idFile.replace(/\.png$/, ".json"),
        JSON.stringify({
          encoding: tables.entities.length <= 255 ? "indexed8" : "grey16",
          width: idWidth, height: idHeight, t,
          // pixels: how many id pixels each entity owns, so a check can find an object that is drawn
          // but too small to own a pixel (on a coarse grid, a thin shape can vanish)
          entities: tables.entities.map((e, i) => ({ value: i + 1, id: e.id, kind: e.kind, drawn: e.drawn, pixels: counts[i + 1] ?? 0 })),
        }, null, 2),
      );
      console.log(`${idFile}  ids`);
    }
  }
}

export async function main(argv) {
  let args;
  try {
    args = parseArgs(argv);
    const sceneText = readJson(args.scene, "scene");
    const lookJson = args.opts.look ? safeParse(readJson(args.opts.look, "look"), args.opts.look) : { format: LOOK_FORMAT };
    const size = args.opts.size ? parseSize(args.opts.size) : null;
    const session = await openSession({ sceneText, lookJson, size, lookDir: args.opts.look ? dirname(args.opts.look) : process.cwd() });
    try {
      if (args.opts.view) {
        try {
          await session.call("setView", args.opts.view);
        } catch (e) {
          // the page refuses a view the look cannot show (light without a light section)
          throw new SessionError("look", String(e.message).replace(/^Evaluation failed: (Error: )?/, "").split("\n")[0]);
        }
      }
      if (args.command === "hash") await runHash(session, args.opts);
      else await runStill(session, args.opts);
    } finally {
      await session.close();
    }
    return 0;
  } catch (raw) {
    const e = tooHeavyError(raw) ?? raw;
    if (e instanceof UsageError) {
      console.error(`flatshade-gl: ${e.message}\n${USAGE}`);
      return 2;
    }
    if (e instanceof SessionError) {
      console.error(`flatshade-gl: ${e.message}`);
      if (e.kind === "scene") for (const d of e.details) console.error(`  ${d.code} ${d.pointer}: found ${JSON.stringify(d.found)}, expected ${JSON.stringify(d.expected)}. ${d.hint ?? ""}`);
      return 1;
    }
    console.error(`flatshade-gl: ${e.stack ?? e}`);
    return 1;
  }
}

function safeParse(text, path) {
  try {
    return JSON.parse(text);
  } catch (e) {
    throw new UsageError(`the look ${basename(path)} is not JSON: ${e.message}`);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).then((code) => process.exit(code));
}
