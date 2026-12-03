// Starts the pinned Chrome for Testing in new headless mode and makes sure it never outlives us.
//
// The browser is the full Chrome for Testing build, not chrome-headless-shell: the shell build
// hangs in getContext('webgl2') on this machine. Every launch gets its own user-data-dir. Every
// browser started here is recorded with its process group, and the group is killed when the
// session closes, when the process exits and on a signal.
import { mkdtempSync, rmSync, existsSync, readFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { Browser, computeExecutablePath } from "@puppeteer/browsers";
import puppeteer from "puppeteer-core";

const here = dirname(fileURLToPath(import.meta.url));
const pkg = JSON.parse(readFileSync(join(here, "..", "package.json"), "utf8"));

/** The Chrome for Testing build this package is pinned to. */
export const chromeBuildId = () => pkg.config.chrome;

/** Where browsers are cached: FLATSHADE_GL_BROWSERS_DIR, else ~/.cache/flatshade-gl/browsers. */
export const browsersDir = () => process.env.FLATSHADE_GL_BROWSERS_DIR || join(homedir(), ".cache", "flatshade-gl", "browsers");

/** The pinned Chrome executable (FLATSHADE_GL_CHROME overrides the path). */
export function chromeExecutable() {
  const exe = process.env.FLATSHADE_GL_CHROME
    || computeExecutablePath({ browser: Browser.CHROME, buildId: chromeBuildId(), cacheDir: browsersDir() });
  if (!existsSync(exe)) {
    throw new Error(`Chrome for Testing ${chromeBuildId()} is not at ${exe}; run \`npm run install-chrome\` (or set FLATSHADE_GL_BROWSERS_DIR)`);
  }
  return exe;
}

const tracked = new Set();

function killGroup(pid, signal) {
  for (const target of [-pid, pid]) {
    try {
      process.kill(target, signal);
    } catch {
      // the group or process is already gone
    }
  }
}

function killAllTracked() {
  for (const pid of tracked) killGroup(pid, "SIGKILL");
  tracked.clear();
}

process.on("exit", killAllTracked);
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) {
  process.on(signal, () => {
    killAllTracked();
    process.exit(130);
  });
}

/**
 * Launches a fresh browser and opens a page in it.
 * Returns { browser, page, pid, close }; `close` is idempotent and always removes the process group.
 */
export async function launchChrome({ viewport = { width: 1280, height: 720 }, protocolTimeout = 180000, onPageError } = {}) {
  const userDataDir = mkdtempSync(join(tmpdir(), "flatshade-gl-"));
  let browser;
  try {
    browser = await puppeteer.launch({
      executablePath: chromeExecutable(),
      headless: true,
      userDataDir,
      args: ["--no-first-run", "--no-default-browser-check", "--hide-scrollbars", "--mute-audio"],
      defaultViewport: { ...viewport, deviceScaleFactor: 1 },
      protocolTimeout,
      handleSIGINT: false,
      handleSIGTERM: false,
      handleSIGHUP: false,
    });
  } catch (e) {
    rmSync(userDataDir, { recursive: true, force: true });
    throw e;
  }
  const pid = browser.process()?.pid;
  if (pid) tracked.add(pid);
  let closed = false;
  async function close() {
    if (closed) return;
    closed = true;
    try {
      await Promise.race([browser.close(), new Promise((r) => setTimeout(r, 5000))]);
    } catch {
      // the browser is killed below either way
    }
    if (pid) {
      killGroup(pid, "SIGTERM");
      await new Promise((r) => setTimeout(r, 200));
      killGroup(pid, "SIGKILL");
      tracked.delete(pid);
    }
    rmSync(userDataDir, { recursive: true, force: true });
  }
  try {
    const page = await browser.newPage();
    page.on("pageerror", (e) => (onPageError ? onPageError(e) : console.error("[page error]", e.message)));
    return { browser, page, pid, close };
  } catch (e) {
    await close();
    throw e;
  }
}
