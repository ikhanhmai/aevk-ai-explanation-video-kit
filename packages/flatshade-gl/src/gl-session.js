// One browser, one page, one loaded scene: the Node side of the player.
import { launchChrome } from "./browser-launch.js";
import { startPageServer } from "./page-server.js";
import { resolveLookAssets, PaletteError } from "./palette-assets.js";
import { SpriteAtlasError } from "./sprite-atlas-assets.js";
import { TOO_HEAVY } from "./scene-size-guard.js";

/** A scene or look the player refused, or a GPU that cannot be used. `kind` says which. */
export class SessionError extends Error {
  constructor(kind, message, details) {
    super(message);
    this.name = "SessionError";
    this.kind = kind; // "scene" | "look" | "gpu" | "page"
    this.details = details;
  }
}

/**
 * An error from the page that refuses a frame over one of the player's capacities (triangles, faces or gradients in
 * one frame), as an invalid scene whose message names the count and the limit; null for any other error. The object
 * count is checked when the scene loads and comes back as the scene's own diagnostic instead.
 */
export function tooHeavyError(e) {
  const m = TOO_HEAVY.exec(String(e?.message ?? ""));
  return m ? new SessionError("scene", m[0], []) : null;
}

/** The SessionError of a scene the page refused: its own message (the scene size guard) or the count of diagnostics. */
export const sceneRefused = (result) =>
  new SessionError("scene", result.message ?? `the scene is invalid (${result.diagnostics.length} problem(s))`, result.diagnostics);

/**
 * The palette images and sprite atlases a look names (null for a look with neither), read from `lookDir` and checked
 * against the look's hashes. A missing, unreadable or changed file is a SessionError of kind "look".
 */
export function lookAssetsFor(lookJson, lookDir = process.cwd()) {
  try {
    return resolveLookAssets(lookJson, lookDir);
  } catch (e) {
    if (e instanceof PaletteError) throw new SessionError("look", e.message, [{ pointer: "/palette", message: e.message }]);
    if (e instanceof SpriteAtlasError) throw new SessionError("look", e.message, [{ pointer: e.pointer, message: e.message }]);
    throw e;
  }
}

/** The renderer must be a hardware Metal one unless FLATSHADE_GL_RENDERER_PATTERN says otherwise. */
const rendererPattern = () => new RegExp(process.env.FLATSHADE_GL_RENDERER_PATTERN || "Metal", "i");

/**
 * Opens a session. `lookJson` is the parsed look file; `size` is [width, height] or null for the
 * scene's own size. `lookDir` is where a look's palette files are looked for. Close the session when done, in a `finally`.
 */
export async function openSession({ sceneText, lookJson, size = null, lookDir = process.cwd() }) {
  const assets = lookAssetsFor(lookJson, lookDir);
  const server = await startPageServer();
  let chrome = null;
  const close = async () => {
    if (chrome) await chrome.close();
    await server.close();
  };
  try {
    const pageErrors = [];
    chrome = await launchChrome({ onPageError: (e) => pageErrors.push(e.message) });
    const { page } = chrome;
    await page.goto(server.url, { waitUntil: "load" });
    await page.waitForFunction("window.glPlayerReady || window.glPlayerError", { timeout: 30000 });
    const loadError = await page.evaluate(() => window.glPlayerError || null);
    if (loadError) throw new SessionError("page", `the player page failed to load: ${loadError}`);

    let result;
    try {
      result = await page.evaluate((args) => window.glPlayer.init(args), { sceneText, lookJson, size, assets });
    } catch (e) {
      throw tooHeavyError(e) ?? new SessionError("page", `the player failed to start: ${e.message}`, { pageErrors });
    }
    if (!result.ok && result.kind === "look") {
      throw new SessionError("look", result.problems.map((p) => `${p.pointer || "/"}: ${p.message}`).join("\n"), result.problems);
    }
    if (!result.ok) throw sceneRefused(result);
    if (!rendererPattern().test(result.info.renderer)) {
      throw new SessionError("gpu", `the GPU is "${result.info.renderer}", which does not match ${rendererPattern()}; frames would not be reproducible`);
    }
    return {
      info: result.info,
      uploads: server.uploads,
      /** Runs `window.glPlayer[method](...args)` in the page. */
      call: (method, ...args) => page.evaluate((m, a) => window.glPlayer[m](...a), method, args),
      close,
    };
  } catch (e) {
    await close();
    throw e;
  }
}
