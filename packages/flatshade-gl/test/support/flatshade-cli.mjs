// The native flatshade command, for the CPU side of the comparisons: found (or built) once.
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { decodePng } from "../../src/png-codec.js";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
export const repoRoot = repo;

let binary = null;
function flatshadeBinary() {
  if (binary) return binary;
  const dir = process.env.CARGO_TARGET_DIR ?? join(repo, "target");
  const exe = process.env.FLATSHADE_BIN ?? join(dir, "release", "flatshade");
  if (!existsSync(exe)) {
    const cargo = join(process.env.HOME ?? "", ".cargo", "bin", "cargo");
    const r = spawnSync(existsSync(cargo) ? cargo : "cargo", ["build", "-p", "flatshade", "--release", "--locked"], { cwd: repo, stdio: "inherit" });
    if (r.status !== 0) throw new Error("could not build the flatshade command");
  }
  binary = exe;
  return binary;
}

function run(args) {
  const r = spawnSync(flatshadeBinary(), args, { encoding: "utf8" });
  if (r.status !== 0) throw new Error(`flatshade ${args.join(" ")} failed: ${r.stderr}`);
  return r.stdout;
}

const scratch = mkdtempSync(join(tmpdir(), "flatshade-gl-test-"));

/** CPU render of one time: { rgba, ids, entities } at `size` ([w, h]); ids use one sample per pixel. */
export function cpuFrame(scenePath, t, size) {
  const base = join(scratch, `cpu-${t}-${size.join("x")}`);
  run(["still", scenePath, "--at", String(t), "--size", size.join("x"), "--samples", "1", "--out", `${base}.png`, "--ids", `${base}.ids.png`]);
  const image = decodePng(readFileSync(`${base}.png`));
  const ids = decodePng(readFileSync(`${base}.ids.png`));
  const table = JSON.parse(readFileSync(`${base}.ids.json`, "utf8"));
  return { width: image.width, height: image.height, rgba: image.data, ids: ids.data, entities: table.entities };
}
