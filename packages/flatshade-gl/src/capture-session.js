// A browser session for the capture driver: one pinned browser, one player page, a hard check of the
// GPU, and the page-side frame capture. gl-session.js is the lighter session of the still and hash
// commands; this one also hands out the page so the driver can watch the context and reload it.
import { launchChrome } from "./browser-launch.js";
import { startPageServer } from "./page-server.js";
import { SessionError, sceneRefused, tooHeavyError } from "./gl-session.js";
import { CAPTURE_PAGE_SOURCE } from "./capture-page-source.js";

/**
 * The GPU string a frame is only trusted from, unless --expect-gpu says otherwise: an Apple GPU on
 * Metal, in either word order (Chrome reports "ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Ultra, ...)").
 */
export const DEFAULT_EXPECT_GPU = "Metal.*Apple|Apple.*(Metal|Apple GPU)";
const SOFTWARE_RENDERER = /swiftshader|llvmpipe|lavapipe|software/i;

/** The machine, not the scene, is at fault. `reason` names which part; the driver exits 2. */
export class EnvironmentError extends Error {
  constructor(reason, message) {
    super(message);
    this.name = "EnvironmentError";
    this.reason = reason; // "chrome" | "gpu" | "timeout" | "context-lost" | "blank-frame" | "sentinel" | "stdout"
  }
}

const withTimeout = (promise, ms, reason, what) => {
  let timer;
  const limit = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new EnvironmentError(reason, `${what} did not finish within ${ms / 1000} s`)), ms);
  });
  return Promise.race([promise, limit]).finally(() => clearTimeout(timer));
};

/**
 * Opens a browser for capture sessions. Options: `chromePath`, `expectGpu` (regular expression source),
 * `allowSoftware`, `launchTimeoutMs`, `loadTimeoutMs`. Returns { chromeVersion, openSession, close }.
 *
 * Every session has a page, a renderer process and a WebGL context of its own; the GPU process is shared. Starting a
 * browser is what macOS does one at a time (about a quarter of a second each), so work that belongs together shares one.
 * Close it in a `finally`; its sessions end with it.
 */
export async function openCaptureBrowser({ chromePath, launchTimeoutMs = 30000, ...options } = {}) {
  const server = await startPageServer();
  let chrome = null;
  const close = async () => {
    if (chrome) await chrome.close();
    await server.close();
  };
  const pageErrors = [];
  try {
    chrome = await launchChrome({ executablePath: chromePath, launchTimeoutMs, onPageError: (e) => pageErrors.push(e.message) });
  } catch (e) {
    await close();
    // a missing, hung or wrong-version browser is the machine's fault
    throw new EnvironmentError("chrome", e.message);
  }
  // the first session takes the page the browser started with
  let first = { page: chrome.page, pageErrors };
  return {
    chromeVersion: chrome.version,
    async openSession() {
      let at = first;
      first = null;
      if (!at) {
        const errors = [];
        at = { page: await chrome.newPage((e) => errors.push(e.message)), pageErrors: errors };
      }
      return startSession({ chrome, server, ...at, ...options, close: () => at.page.close().catch(() => {}) });
    },
    close,
  };
}

/** One session in a browser of its own, with the options of `openCaptureBrowser`. Close it in a `finally`. */
export async function openCaptureSession(options = {}) {
  const browser = await openCaptureBrowser(options);
  try {
    const session = await browser.openSession();
    session.close = browser.close;
    return session;
  } catch (e) {
    await browser.close();
    throw e;
  }
}

/** Loads the player into a page and gives the session on it. */
async function startSession({ chrome, server, page, pageErrors, close, expectGpu = DEFAULT_EXPECT_GPU, allowSoftware = false, loadTimeoutMs = 30000 }) {
  const state = { renderer: null, info: null };

  async function loadPlayerPage() {
    await withTimeout(page.goto(server.url, { waitUntil: "load" }), loadTimeoutMs, "timeout", "loading the player page");
    // polled by a timer: a page behind another one gets no animation frames
    await withTimeout(page.waitForFunction("window.glPlayerReady || window.glPlayerError", { timeout: loadTimeoutMs, polling: 10 }), loadTimeoutMs, "timeout", "starting the player");
    const loadError = await page.evaluate(() => window.glPlayerError || null);
    if (loadError) throw new SessionError("page", `the player page failed to load: ${loadError}`);
    await page.evaluate(CAPTURE_PAGE_SOURCE);
  }

  /** Loads a scene and look into the page and checks the GPU. Throws SessionError for a bad scene or look. */
  async function loadScene({ sceneText, lookJson, size = null, assets = null }) {
    let result;
    try {
      result = await withTimeout(page.evaluate((args) => window.glPlayer.init(args), { sceneText, lookJson, size, assets }), loadTimeoutMs, "timeout", "loading the scene");
    } catch (e) {
      if (e instanceof EnvironmentError) throw e;
      const heavy = tooHeavyError(e);
      if (heavy) throw heavy;
      if (/WebGL2|EXT_color_buffer_float|context/i.test(e.message)) throw new EnvironmentError("gpu", `no usable WebGL2 context: ${e.message}`);
      throw new SessionError("page", `the player failed to start: ${e.message}`, { pageErrors });
    }
    if (!result.ok && result.kind === "look") throw new SessionError("look", result.problems.map((p) => `${p.pointer || "/"}: ${p.message}`).join("\n"), result.problems);
    if (!result.ok) throw sceneRefused(result);
    state.info = result.info;
    state.renderer = result.info.renderer;
    if (!allowSoftware && SOFTWARE_RENDERER.test(state.renderer)) {
      throw new EnvironmentError("gpu", `the renderer is a software rasteriser ("${state.renderer}"); pass --allow-software to render on it anyway`);
    }
    if (!new RegExp(expectGpu, "i").test(state.renderer)) {
      throw new EnvironmentError("gpu", `the renderer "${state.renderer}" does not match --expect-gpu /${expectGpu}/`);
    }
    await page.evaluate(() => window.frameCapture.watchContext());
    state.sceneText = sceneText;
    state.visibility = false;
    return result.info;
  }

  await loadPlayerPage();
  return {
    chromeVersion: chrome.version,
    chromePid: chrome.pid,
    uploads: server.uploads,
    pageErrors,
    get info() {
      return state.info;
    },
    get renderer() {
      return state.renderer;
    },
    loadScene,
    /** Loads the page again (a fresh renderer process state); the scene must be loaded afterwards. */
    reloadPage: loadPlayerPage,
    call: (method, ...args) => page.evaluate((m, a) => window.glPlayer[m](...a), method, args),
    startWorkers: (count) => page.evaluate((n) => window.frameCapture.startWorkers(n), count),
    /** Draws the listed frames; their RGBA rows, or with `png` their PNGs, land in `uploads` as `frame-<index>`. */
    capture: async (list, depth, png = false) => {
      if (!state.visibility) {
        // only this path asks a second handle whether a frame shows anything; it costs a second load of the scene
        await page.evaluate((text) => window.frameCapture.prepareVisibility(text), state.sceneText);
        state.visibility = true;
      }
      return page.evaluate((l, d, p) => window.frameCapture.capture(l, d, p), list, depth, png);
    },
    /** Draws the listed frames and returns them packed at the grid size (glPlayer.captureArt). */
    captureArt: (list) => page.evaluate((l) => window.glPlayer.captureArt(l), list),
    /** Runs a function in the page (tests use it to lose the context on purpose). */
    evaluate: (fn, ...args) => page.evaluate(fn, ...args),
    contextLost: () => page.evaluate(() => window.frameCapture.isLost()),
    close,
  };
}
