// Fails when a package in package-lock.json has a licence outside the allow-list. Runs without
// the packages being installed. Allowed: permissive licences only; no copyleft, no custom terms.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ALLOWED = new Set([
  "MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "0BSD", "BlueOak-1.0.0", "Python-2.0", "CC0-1.0",
]);
const lock = JSON.parse(readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "package-lock.json"), "utf8"));

/** True when the SPDX expression can be satisfied with allowed licences only. */
function allowed(expr) {
  const text = String(expr).replace(/[()]/g, " ").trim();
  // `A OR B`: one allowed alternative is enough. `A AND B`: all must be allowed.
  return text.split(/\s+OR\s+/).some((alt) => alt.split(/\s+AND\s+/).every((id) => ALLOWED.has(id.trim())));
}

const bad = [];
let count = 0;
for (const [path, pkg] of Object.entries(lock.packages ?? {})) {
  if (path === "") continue;
  count += 1;
  if (!pkg.license || !allowed(pkg.license)) {
    bad.push(`${path.replace(/^.*node_modules\//, "")}@${pkg.version}: ${pkg.license ?? "no licence field"}`);
  }
}
if (bad.length) {
  console.error(`licence check failed for ${bad.length} of ${count} packages:\n  ${bad.join("\n  ")}`);
  process.exit(1);
}
console.log(`licence check: ${count} packages, all permissive`);
