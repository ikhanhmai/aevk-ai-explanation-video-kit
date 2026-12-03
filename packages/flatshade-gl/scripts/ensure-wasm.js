// Builds the WebAssembly package when it is missing, so `npm test` works from a clean checkout.
import { existsSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const glue = join(here, "..", "wasm-pkg", "flatshade_wasm.js");
if (!existsSync(glue)) {
  const r = spawnSync("bash", [join(here, "build-wasm.sh")], { stdio: "inherit" });
  if (r.status !== 0) {
    console.error("could not build flatshade-wasm (see the output above)");
    process.exit(1);
  }
}
