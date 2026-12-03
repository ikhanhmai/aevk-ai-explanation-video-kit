import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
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

/** Opens a session on a scene file (or scene text), runs `fn`, and always closes the browser. */
export async function withSession({ scene, sceneText, look, size = null }, fn) {
  const text = sceneText ?? readFileSync(scene, "utf8");
  const session = await openSession({ sceneText: text, lookJson: typeof look === "string" ? readLook(look) : look, size });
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
