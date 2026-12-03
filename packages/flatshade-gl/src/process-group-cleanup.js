// Keeps every browser this process starts from outliving it, and finds the ones a dead driver left.
//
// A browser is started in its own process group with a profile directory named
// `flatshade-gl-<driver pid>-<random>` under the temp directory, and a sibling `<dir>.pid` file that
// records the driver and browser pids. It is torn down (SIGTERM to the group, SIGKILL after a grace
// period, profile directory removed) when the session closes, when the process exits, on
// SIGINT, SIGTERM and SIGHUP, and on an uncaught error. `reapStale` finds browsers whose driver is
// gone, for the case where this process itself was killed with SIGKILL.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, sep } from "node:path";

/** Grace period between SIGTERM and SIGKILL, in milliseconds. */
export const KILL_GRACE_MS = 3000;
const PROFILE_PREFIX = "flatshade-gl-";
const PROFILE_PATTERN = /^flatshade-gl-(\d+)-[A-Za-z0-9]{6}$/;

const tracked = new Map(); // browser pid -> { dir, pidFile }

/** Creates the profile directory of a browser started by this process. */
export function makeProfileDir() {
  return mkdtempSync(join(tmpdir(), `${PROFILE_PREFIX}${process.pid}-`));
}

/** Records a started browser so that every exit path removes it. */
export function trackBrowser(pid, dir) {
  const pidFile = `${dir}.pid`;
  // "wx" refuses to follow or replace anything already at that path, such as a link planted in a shared /tmp.
  writeFileSync(pidFile, JSON.stringify({ driverPid: process.pid, chromePid: pid, dir }) + "\n", { flag: "wx" });
  tracked.set(pid, { dir, pidFile });
}

function signalGroup(pid, signal) {
  let sent = false;
  for (const target of [-pid, pid]) {
    try {
      process.kill(target, signal);
      sent = true;
    } catch {
      // the group or process is already gone
    }
  }
  return sent;
}

function groupAlive(pid) {
  try {
    process.kill(-pid, 0);
    return true;
  } catch (e) {
    return e.code === "EPERM";
  }
}

function forget(pid) {
  const entry = tracked.get(pid);
  if (!entry) return;
  tracked.delete(pid);
  rmSync(entry.dir, { recursive: true, force: true });
  rmSync(entry.pidFile, { force: true });
}

/** Stops the browser's process group: SIGTERM, SIGKILL after the grace period, then removes its files. */
export async function stopBrowser(pid, graceMs = KILL_GRACE_MS) {
  if (pid) {
    signalGroup(pid, "SIGTERM");
    const deadline = Date.now() + graceMs;
    while (groupAlive(pid) && Date.now() < deadline) await new Promise((r) => setTimeout(r, 50));
    if (groupAlive(pid)) signalGroup(pid, "SIGKILL");
    forget(pid);
  }
}

/** The same, for a handler that cannot wait (the process 'exit' event). */
export function stopAllBrowsersSync(graceMs = KILL_GRACE_MS) {
  const pids = [...tracked.keys()];
  for (const pid of pids) signalGroup(pid, "SIGTERM");
  const deadline = Date.now() + graceMs;
  const nap = new Int32Array(new SharedArrayBuffer(4));
  while (pids.some(groupAlive) && Date.now() < deadline) Atomics.wait(nap, 0, 0, 25);
  for (const pid of pids) {
    if (groupAlive(pid)) signalGroup(pid, "SIGKILL");
    forget(pid);
  }
}

/** Pids of the browsers this process still has running. */
export const trackedBrowsers = () => [...tracked.keys()];

let receivedSignal = 0;
/** The number of the signal (SIGINT 2, SIGHUP 1, SIGTERM 15) that is stopping this process, or 0. */
export const terminationSignal = () => receivedSignal;

let installed = false;
/** Installs the exit, signal and uncaught-error handlers once. */
export function installCleanupHandlers() {
  if (installed) return;
  installed = true;
  process.on("exit", () => stopAllBrowsersSync());
  for (const [signal, number] of [["SIGINT", 2], ["SIGTERM", 15], ["SIGHUP", 1]]) {
    process.on(signal, () => {
      receivedSignal = number;
      Promise.all(trackedBrowsers().map((pid) => stopBrowser(pid))).finally(() => process.exit(128 + number));
    });
  }
  process.on("uncaughtException", (e) => {
    stopAllBrowsersSync();
    console.error(`flatshade-gl: internal error: ${e?.stack ?? e}`);
    process.exit(3);
  });
}

function driverAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (e) {
    return e.code === "EPERM";
  }
}

/** Every process as { pid, pgid, command }. */
function listProcesses() {
  const out = execFileSync("ps", ["-axo", "pid=,pgid=,command="], { encoding: "utf8", maxBuffer: 64 << 20 });
  return out.split("\n").flatMap((line) => {
    const m = /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(line);
    return m ? [{ pid: Number(m[1]), pgid: Number(m[2]), command: m[3] }] : [];
  });
}

/** The temp directory as the OS names it and as it resolves, each with a trailing separator. */
function tempPrefixes() {
  const dirs = new Set([tmpdir()]);
  try {
    dirs.add(realpathSync(tmpdir()));
  } catch {
    // an unreadable temp dir has no second spelling
  }
  return [...dirs].map((d) => (d.endsWith(sep) ? d : d + sep));
}

/**
 * The profile directory a command line names with --user-data-dir, when it is one of ours: a
 * `flatshade-gl-<pid>-<random>` directly inside the temp directory. The path may contain spaces,
 * so it is read up to the end of the profile name instead of up to the next space.
 */
export function ourProfileOf(command) {
  const flag = "--user-data-dir=";
  let from = command.indexOf(flag);
  while (from !== -1) {
    const value = command.slice(from + flag.length);
    for (const prefix of tempPrefixes()) {
      if (!value.startsWith(prefix)) continue;
      const m = /^flatshade-gl-\d+-[A-Za-z0-9]{6}(?=\s|$)/.exec(value.slice(prefix.length));
      if (m) return prefix + m[0];
    }
    from = command.indexOf(flag, from + flag.length);
  }
  return null;
}

/**
 * Finds browsers started by a driver that is no longer running. Only a process whose
 * --user-data-dir is `flatshade-gl-<pid>-<random>` with a dead `<pid>` qualifies. With
 * `dryRun` nothing is killed or removed. Returns what was (or would be) stopped.
 */
export async function reapStale({ dryRun = false, graceMs = KILL_GRACE_MS } = {}) {
  const procs = listProcesses();
  const stale = [];
  for (const p of procs) {
    const dir = ourProfileOf(p.command);
    if (!dir || p.pid === process.pid) continue;
    const driverPid = Number(PROFILE_PATTERN.exec(basename(dir))[1]);
    if (!driverAlive(driverPid)) stale.push({ pid: p.pid, pgid: p.pgid, dir, driverPid });
  }
  const stalePids = new Set(stale.map((s) => s.pid));
  const groups = new Map();
  for (const s of stale) groups.set(s.pgid, [...(groups.get(s.pgid) ?? []), s.pid]);
  const killed = [];
  for (const [pgid, pids] of groups) {
    // kill the whole group only when every member of it is one of the stale browser's processes
    const members = procs.filter((p) => p.pgid === pgid);
    const wholeGroup = members.every((m) => stalePids.has(m.pid));
    if (!dryRun) {
      if (wholeGroup) {
        signalGroup(pgid, "SIGTERM");
        const deadline = Date.now() + graceMs;
        while (groupAlive(pgid) && Date.now() < deadline) await new Promise((r) => setTimeout(r, 50));
        if (groupAlive(pgid)) signalGroup(pgid, "SIGKILL");
      } else {
        for (const pid of pids) {
          try {
            process.kill(pid, "SIGKILL");
          } catch {
            // already gone
          }
        }
      }
    }
    for (const pid of pids) killed.push(stale.find((s) => s.pid === pid));
  }
  // profile directories and pid files whose driver is dead and whose browser is gone
  const leftovers = [];
  const running = new Set(stale.map((s) => s.dir));
  for (const name of readdirSync(tmpdir())) {
    const base = name.endsWith(".pid") ? name.slice(0, -4) : name;
    const m = PROFILE_PATTERN.exec(base);
    if (!m || driverAlive(Number(m[1])) || (dryRun && running.has(join(tmpdir(), base)))) continue;
    leftovers.push(join(tmpdir(), name));
    if (!dryRun) {
      try {
        rmSync(join(tmpdir(), name), { recursive: true, force: true });
      } catch {
        // another user's leftover, or a directory in use: leave it and go on with the rest
      }
    }
  }
  return { killed, leftovers };
}
