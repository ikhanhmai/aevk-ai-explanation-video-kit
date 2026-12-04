import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { decodePng } from "../../src/png-codec.js";
import { fileURLToPath } from "node:url";
import { openSession } from "../../src/gl-session.js";

const here = dirname(fileURLToPath(import.meta.url));
export const repo = resolve(here, "../../../..");
export const scenes = {
  hydraulicPress: join(repo, "crates/flatshade/scenes/hydraulic-press.json"),
  gradients: join(repo, "crates/flatshade/tests/fixtures/v0_1/gradients.json"),
  overlayAndSoft: join(here, "../scenes/overlay-and-soft.json"),
};
export const looks = {
  empty: join(here, "../looks/empty.json"),
  allPasses: join(here, "../looks/all-passes.json"),
  ids1x: join(here, "../looks/ids-1x.json"),
};
export const readLook = (path) => JSON.parse(readFileSync(path, "utf8"));

/** Opens a session on a scene file (or scene text), runs `fn`, and always closes the browser. `lookDir` is where a look's palette files are. */
export async function withSession({ scene, sceneText, look, size = null, lookDir = typeof look === "string" ? dirname(look) : join(here, "../looks") }, fn) {
  const text = sceneText ?? readFileSync(scene, "utf8");
  const session = await openSession({ sceneText: text, lookJson: typeof look === "string" ? readLook(look) : look, size, lookDir });
  try {
    return await fn(session);
  } finally {
    await session.close();
  }
}

/** The entity number of every pixel the page's id pass reports, as a Uint16Array. */
export async function glIds(session, t) {
  const b64 = await session.call("idPass", t, Math.round(t * session.info.fps));
  const bytes = Buffer.from(b64, "base64");
  return new Uint16Array(bytes.buffer, bytes.byteOffset, bytes.length / 2);
}

/** The frame at time `t` as { width, height, data }: RGBA bytes, top row first (drawn now, read back as the PNG the page writes). */
export async function framePixels(session, t) {
  await session.call("seek", t, Math.round(t * session.info.fps));
  session.uploads.delete("frame");
  await session.call("postPng", "frame");
  const png = decodePng(session.uploads.get("frame"));
  return { width: png.width, height: png.height, data: png.data };
}

/** The colour of the pixel at (x, y) of a frame as a "#rrggbb" string. */
export function pixelHex({ width, data }, x, y) {
  const o = (y * width + x) * 4;
  return `#${[0, 1, 2].map((k) => data[o + k].toString(16).padStart(2, "0")).join("")}`;
}
