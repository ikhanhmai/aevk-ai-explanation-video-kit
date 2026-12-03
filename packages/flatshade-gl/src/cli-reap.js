#!/usr/bin/env node
// flatshade-gl reap: stops the browsers a driver left behind when it was killed without cleaning up.
//
//   flatshade-gl reap [--dry-run]
//
// Only a process whose --user-data-dir is `flatshade-gl-<pid>-<random>` under the temp directory,
// with a <pid> that is no longer running, is touched. Prints what it stopped (or, with --dry-run,
// what it would stop). Exit codes: 0 done, 64 bad usage.
import { pathToFileURL } from "node:url";
import { reapStale } from "./process-group-cleanup.js";

export async function reap(argv, out = process.stdout, err = process.stderr) {
  const flags = argv[0] === "reap" ? argv.slice(1) : argv;
  const bad = flags.find((a) => a !== "--dry-run");
  if (bad) {
    err.write(`flatshade-gl: unknown argument ${bad}\nusage: flatshade-gl reap [--dry-run]\n`);
    return 64;
  }
  const dryRun = flags.includes("--dry-run");
  const { killed, leftovers } = await reapStale({ dryRun });
  const verb = dryRun ? "would stop" : "stopped";
  for (const k of killed) out.write(`${verb} pid ${k.pid} (group ${k.pgid}), driver ${k.driverPid} is gone, profile ${k.dir}\n`);
  for (const f of leftovers) out.write(`${dryRun ? "would remove" : "removed"} ${f}\n`);
  out.write(`reap: ${killed.length} process(es) ${verb}, ${leftovers.length} file(s) ${dryRun ? "found" : "removed"}\n`);
  return 0;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  reap(process.argv.slice(2)).then((code) => process.exit(code));
}
