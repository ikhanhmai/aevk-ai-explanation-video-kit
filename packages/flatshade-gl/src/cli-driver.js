#!/usr/bin/env node
// The `flatshade-gl` command: still and hash (cli-still-hash.js), and the capture driver's render,
// render-parts, verify-order and reap.
import { pathToFileURL } from "node:url";

const DRIVER_COMMANDS = {
  render: async (argv) => (await import("./cli-render-raw.js")).renderRaw(argv),
  "render-parts": async (argv) => (await import("./cli-render-parts.js")).renderParts(argv),
  "verify-order": async (argv) => (await import("./cli-verify-order.js")).verifyOrder(argv),
  reap: async (argv) => (await import("./cli-reap.js")).reap(argv),
};

export async function main(argv) {
  const run = DRIVER_COMMANDS[argv[0]];
  if (run) return run(argv);
  return (await import("./cli-still-hash.js")).main(argv);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).then((code) => process.exit(code));
}
