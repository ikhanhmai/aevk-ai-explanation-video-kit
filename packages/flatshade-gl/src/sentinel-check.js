// The sentinel: a fixed tiny scene whose frame hash is known for a given Chrome and GPU string.
// If the hash differs, this browser and GPU draw different bytes than the ones the goldens were
// recorded on, and no frame from them can be trusted. A Chrome and GPU pair with no golden is not
// an error (nobody has recorded one yet): the result says "unverified" and carries the hash.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { EnvironmentError } from "./capture-session.js";

const file = join(dirname(fileURLToPath(import.meta.url)), "sentinel-frame.json");
const sentinel = JSON.parse(readFileSync(file, "utf8"));
/** The parsed sentinel file: scene, look and goldens (tests change the goldens). */
export const sentinelFrame = sentinel;

/** The key the goldens are filed under. */
export const sentinelKey = (chromeVersion, renderer) => `Chrome ${chromeVersion} | ${renderer}`;

/**
 * Renders the sentinel frame in the session's page and compares it with the golden. Leaves the
 * sentinel scene loaded: the caller loads its own scene afterwards.
 * Returns { key, sha256, status: "match" | "unverified" }; throws EnvironmentError on a mismatch.
 */
export async function runSentinel(session) {
  await session.loadScene({ sceneText: JSON.stringify(sentinel.scene), lookJson: sentinel.look });
  const [sha256] = await session.call("hashFrames", [{ t: 0, index: 0 }]);
  const key = sentinelKey(session.chromeVersion, session.renderer);
  const golden = sentinel.goldens[key];
  if (golden === undefined) return { key, sha256, status: "unverified" };
  if (golden !== sha256) {
    throw new EnvironmentError("sentinel", `the sentinel frame differs on "${key}": got ${sha256}, the golden is ${golden}`);
  }
  return { key, sha256, status: "match" };
}
