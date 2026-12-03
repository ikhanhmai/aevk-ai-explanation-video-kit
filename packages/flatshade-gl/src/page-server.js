// A local static server for the player page, bound to 127.0.0.1 on a free port, plus a sink the
// page POSTs PNG bytes to. Nothing else is reachable: only the page, its shaders, the look
// validator, three.js and the wasm package are served.
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { dirname, extname, join, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const MIME = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".glsl": "text/plain", ".wasm": "application/wasm" };
const MOUNTS = [
  ["/three/", join(root, "node_modules", "three")],
  ["/wasm/", join(root, "wasm-pkg")],
  ["/src/", join(root, "src")],
  ["/", join(root, "page")],
];

/** Starts the server. `uploads` maps the `name` of every POST to /sink to its bytes. */
export function startPageServer() {
  const uploads = new Map();
  const server = createServer(async (req, res) => {
    try {
      const url = new URL(req.url, "http://127.0.0.1");
      if (req.method === "POST" && url.pathname === "/sink") {
        const chunks = [];
        for await (const c of req) chunks.push(c);
        uploads.set(url.searchParams.get("name") ?? "", Buffer.concat(chunks));
        res.writeHead(204).end();
        return;
      }
      if (req.method !== "GET") {
        res.writeHead(405).end();
        return;
      }
      const [prefix, dir] = MOUNTS.find(([p]) => url.pathname.startsWith(p));
      const rel = url.pathname === "/" ? "index.html" : url.pathname.slice(prefix.length);
      const file = resolve(dir, decodeURIComponent(rel));
      if (file !== dir && !file.startsWith(dir + sep)) {
        res.writeHead(403).end();
        return;
      }
      const data = await readFile(file);
      res.writeHead(200, { "content-type": MIME[extname(file)] ?? "application/octet-stream", "cache-control": "no-store" });
      res.end(data);
    } catch (e) {
      res.writeHead(e.code === "ENOENT" || e.code === "EISDIR" ? 404 : 500).end(String(e.code ?? e.message));
    }
  });
  return new Promise((resolveStart, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      resolveStart({
        url: `http://127.0.0.1:${server.address().port}/`,
        uploads,
        close: () => new Promise((r) => server.close(() => r())),
      });
    });
  });
}
