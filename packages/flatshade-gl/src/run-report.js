// The JSON document the render command ends with on stderr (and optionally writes to a file).
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));

export const sha256Hex = (data) => createHash("sha256").update(data).digest("hex");

/** SHA-256 of the wasm module the page loads, so a report says which geometry code ran. */
export function wasmHash() {
  try {
    return sha256Hex(readFileSync(join(here, "..", "wasm-pkg", "flatshade_wasm_bg.wasm")));
  } catch {
    return null;
  }
}

/** The q-quantile (0 to 1) of a list of numbers by nearest rank, or null for an empty list. */
export function percentile(values, q) {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.max(0, Math.ceil(q * sorted.length) - 1))];
}

const round = (v) => (v === null ? null : Math.round(v * 100) / 100);

/**
 * Builds the report. `exit` is { code, reason }; fields that were never reached stay null so the
 * document has the same shape for every outcome.
 */
export function buildReport({ exit, versions, gpu, sceneFrames, frames, wallMs, loopMs, batchMsPerFrame, reloads, sentinel, hashes, lookHash, grid, capture, message, diagnostics }) {
  return {
    format: "flatshade-gl-render-report/1",
    exit: { code: exit.code, reason: exit.reason, message: message ?? null, diagnostics: diagnostics ?? null },
    versions: { ...versions, wasmSha256: wasmHash(), lookSha256: lookHash ?? null },
    gpu: gpu ?? null,
    sentinel: sentinel ?? null,
    sceneFrames: sceneFrames ?? null,
    // the look's pixel grid: { scale, snap, width, height } (the internal size), or null
    grid: grid ?? null,
    // how the frames left the browser ("art": packed at the grid size, "raw": the pixels of the full frame, "png"), how many
    // were drawn (the rest equal the frame before), and the size written
    capture: capture ?? null,
    frames: frames ?? 0,
    wallMs: Math.round(wallMs),
    msPerFrame: { mean: frames && loopMs ? round(loopMs / frames) : null, p50: round(percentile(batchMsPerFrame, 0.5)), p95: round(percentile(batchMsPerFrame, 0.95)), per: "batch of frames" },
    reloads: reloads ?? 0,
    frameSha256: hashes ?? null,
  };
}
