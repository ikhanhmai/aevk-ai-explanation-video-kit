// Helpers for the capture driver tests: run the command, read its report, and look for browsers.
import { spawn, spawnSync } from "node:child_process";
import { readdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
export const pkgRoot = resolve(here, "../..");
export const cliDriver = join(pkgRoot, "src/cli-driver.js");
export const fixture = (name) => join(pkgRoot, "test/fixtures", name);
export const look = (name) => join(pkgRoot, "test/looks", name);

const spawnedPids = new Set();

/** Runs the command to the end. Resolves to { code, stdout: Buffer, stderr: string, report }. */
export function runDriver(args, { stdoutMode = "buffer" } = {}) {
  return new Promise((resolveRun, reject) => {
    const child = spawn(process.execPath, [cliDriver, ...args], { stdio: ["ignore", "pipe", "pipe"] });
    spawnedPids.add(child.pid);
    const out = [];
    let err = "";
    child.stdout.on("data", (c) => out.push(c));
    child.stderr.on("data", (c) => (err += c));
    child.on("error", reject);
    child.on("close", (code) => {
      const lastLine = err.trim().split("\n").at(-1);
      let report = null;
      try {
        report = JSON.parse(lastLine);
      } catch {
        // not a render run
      }
      resolveRun({ code, stdout: stdoutMode === "buffer" ? Buffer.concat(out) : null, stderr: err, report });
    });
  });
}

/** Command lines of the browsers started by the driver with this pid (empty when none). */
export function chromeOf(driverPid) {
  const r = spawnSync("pgrep", ["-f", `flatshade-gl-${driverPid}-`], { encoding: "utf8" });
  return r.stdout.split("\n").filter(Boolean);
}

/** Browsers left by any driver this test run started (another user of the package may have its own). */
export function anyDriverChrome() {
  return [...spawnedPids].flatMap(chromeOf);
}

/** Profile directories and pid files of one driver left in the temp directory. */
export function profileFilesOf(driverPid) {
  return readdirSync(tmpdir()).filter((n) => n.startsWith(`flatshade-gl-${driverPid}-`));
}

export async function waitFor(fn, ms, what) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const v = fn();
    if (v && (!Array.isArray(v) || v.length)) return v;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`timed out waiting for ${what}`);
}

/** Starts the driver and gives back the child, to be signalled by the test. */
export function startDriver(args, stdio = ["ignore", "pipe", "pipe"]) {
  const child = spawn(process.execPath, [cliDriver, ...args], { stdio });
  spawnedPids.add(child.pid);
  return child;
}
