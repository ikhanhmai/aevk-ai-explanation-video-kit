// Starts the pinned Chrome for Testing in new headless mode and makes sure it never outlives us.
//
// The browser is the full Chrome for Testing build, not chrome-headless-shell: the shell build
// hangs in getContext('webgl2') on this machine. Every launch gets its own process group and its own
// profile directory (see process-group-cleanup.js for the naming and for what removes them).
import { existsSync, readFileSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { Browser, computeExecutablePath } from "@puppeteer/browsers";
import puppeteer from "puppeteer-core";
import { installCleanupHandlers, makeProfileDir, stopBrowser, trackBrowser } from "./process-group-cleanup.js";

const here = dirname(fileURLToPath(import.meta.url));
const pkg = JSON.parse(readFileSync(join(here, "..", "package.json"), "utf8"));

/** The Chrome for Testing build this package is pinned to. */
export const chromeBuildId = () => pkg.config.chrome;

/** Where browsers are cached: FLATSHADE_GL_BROWSERS_DIR, else ~/.cache/flatshade-gl/browsers. */
export const browsersDir = () => process.env.FLATSHADE_GL_BROWSERS_DIR || join(homedir(), ".cache", "flatshade-gl", "browsers");

/** The pinned Chrome executable (`override`, then FLATSHADE_GL_CHROME, name another path). */
export function chromeExecutable(override) {
  const exe = override
    || process.env.FLATSHADE_GL_CHROME
    || computeExecutablePath({ browser: Browser.CHROME, buildId: chromeBuildId(), cacheDir: browsersDir() });
  if (!existsSync(exe)) {
    throw new Error(`Chrome for Testing ${chromeBuildId()} is not at ${exe}; run \`npm run install-chrome\` (or set FLATSHADE_GL_BROWSERS_DIR)`);
  }
  return exe;
}

/** A browser that does not start, or is not the pinned version. The driver exits 2 on it. */
export class BrowserLaunchError extends Error {}

/**
 * Launches a fresh browser and opens a page in it. `executablePath` names a Chrome other than the
 * pinned one; without it the browser's version must be the pinned build.
 * Returns { browser, page, newPage, pid, version, close }; `newPage` opens another page (its own renderer
 * process and WebGL context, the same GPU process); `close` is idempotent and always removes the
 * process group and the profile directory.
 */
export async function launchChrome({
  viewport = { width: 1280, height: 720 },
  protocolTimeout = 180000,
  launchTimeoutMs = 30000,
  executablePath,
  onPageError,
} = {}) {
  installCleanupHandlers();
  const exe = chromeExecutable(executablePath);
  const userDataDir = makeProfileDir();
  let browser;
  try {
    browser = await puppeteer.launch({
      executablePath: exe,
      headless: true,
      userDataDir,
      // Nothing here asks what the page fetches, and each report of a request would bring a copy of the frame it uploads.
      networkEnabled: false,
      args: [
        "--no-first-run", "--no-default-browser-check", "--hide-scrollbars", "--mute-audio",
        // no spare renderer process kept ready for the next page: each holds memory, and a render opens few pages
        "--disable-features=SpareRendererForSitePerProcess",
        // the player's server is on this machine; asking macOS for its proxies takes a fifth of the time a start costs
        "--no-proxy-server",
      ],
      defaultViewport: { ...viewport, deviceScaleFactor: 1 },
      protocolTimeout,
      timeout: launchTimeoutMs,
      detached: true, // its own process group, so the whole tree can be signalled
      handleSIGINT: false,
      handleSIGTERM: false,
      handleSIGHUP: false,
    });
  } catch (e) {
    rmSync(userDataDir, { recursive: true, force: true });
    throw new BrowserLaunchError(`Chrome did not start within ${launchTimeoutMs / 1000} s: ${e.message}`);
  }
  const pid = browser.process()?.pid;
  if (pid) trackBrowser(pid, userDataDir);
  let closed = false;
  async function close() {
    if (closed) return;
    closed = true;
    let limit;
    try {
      await Promise.race([browser.close(), new Promise((r) => (limit = setTimeout(r, 5000)))]);
    } catch {
      // the group is stopped below either way
    }
    clearTimeout(limit); // it would keep the process alive
    await stopBrowser(pid);
  }
  try {
    const version = (await browser.version()).replace(/^.*\//, "");
    if (!executablePath && !process.env.FLATSHADE_GL_CHROME && version !== chromeBuildId()) {
      throw new BrowserLaunchError(`the browser is Chrome ${version} but this package is pinned to ${chromeBuildId()}; pass --chrome to use another`);
    }
    const watched = (page, onError) => {
      page.on("pageerror", (e) => (onError ? onError(e) : console.error("[page error]", e.message)));
      return page;
    };
    const [blank] = await browser.pages(); // the tab the browser opens with
    return {
      browser, pid, version, close,
      page: watched(blank ?? (await browser.newPage()), onPageError),
      newPage: async (onError = onPageError) => watched(await browser.newPage(), onError),
    };
  } catch (e) {
    await close();
    throw e;
  }
}
