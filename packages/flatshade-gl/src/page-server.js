// A local static server for the player page, bound to 127.0.0.1 on a free port, plus a sink the
// page POSTs frames to. Nothing else is reachable: only the page, its shaders, the look
// validator, three.js and the wasm package are served.
import { randomBytes } from "node:crypto";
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

/** The most one POST to the sink may carry: the pixels of one 4K frame fit with room to spare. */
export const MAX_SINK_BYTES = 64 * 1024 * 1024;

/**
 * Starts the server. The sink answers only at `/sink/<token>`, where the token is random per run and
 * reaches the page through the `sink` query parameter of `url`, so another page in the same browser
 * (or another local process) cannot write into `uploads`. `uploads` maps the `name` of every POST
 * to the sink to its bytes.
 */
export function startPageServer() {
  const uploads = new Map();
  const token = randomBytes(16).toString("hex");
  const sinkPath = `/sink/${token}`;
  const server = createServer(async (req, res) => {
    try {
      const url = new URL(req.url, "http://127.0.0.1");
      if (req.method === "POST" && url.pathname === sinkPath) {
        const body = await readCapped(req, MAX_SINK_BYTES);
        if (body === null) {
          // Answer first, then close the socket once the answer is out, so the sender sees 413 and not a reset.
          res.on("finish", () => req.destroy());
          res.writeHead(413, { connection: "close" }).end();
          return;
        }
        uploads.set(url.searchParams.get("name") ?? "", body);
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
    // Keep idle sockets well past a slow frame (a long draw or an id pass), so the browser seldom reuses one the
    // server is closing; the workers also retry a failed upload.
    server.keepAliveTimeout = 60_000;
    server.headersTimeout = 65_000;
    server.listen(0, "127.0.0.1", () => {
      resolveStart({
        url: `http://127.0.0.1:${server.address().port}/?sink=${token}`,
        uploads,
        close: () => new Promise((r) => server.close(() => r())),
      });
    });
  });
}

/** Reads a request body, or stops reading and resolves null as soon as it passes `limit` bytes. */
function readCapped(req, limit) {
  return new Promise((resolveBody, reject) => {
    const chunks = [];
    let size = 0;
    const onData = (c) => {
      size += c.length;
      if (size > limit) {
        req.off("data", onData);
        req.off("end", onEnd);
        req.pause();
        resolveBody(null);
        return;
      }
      chunks.push(c);
    };
    const onEnd = () => resolveBody(Buffer.concat(chunks));
    req.on("data", onData);
    req.on("end", onEnd);
    req.on("error", reject);
  });
}
