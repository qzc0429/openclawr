import { existsSync } from "node:fs";
import { join, normalize } from "node:path";

function readArg(name: string, fallback: string): string {
  const idx = Bun.argv.indexOf(`--${name}`);
  if (idx !== -1 && Bun.argv[idx + 1]) {
    return Bun.argv[idx + 1];
  }
  return fallback;
}

const host = readArg("host", "0.0.0.0");
const port = Number(readArg("port", "8787"));
const root = normalize(join(import.meta.dir, "..", "public"));

const server = Bun.serve({
  hostname: host,
  port,
  async fetch(req) {
    const url = new URL(req.url);
    let pathname = decodeURIComponent(url.pathname);
    if (pathname === "/") pathname = "/index.html";

    const filePath = normalize(join(root, pathname));
    if (!filePath.startsWith(root)) {
      return new Response("Forbidden", { status: 403 });
    }

    if (!existsSync(filePath)) {
      return new Response("Not Found", { status: 404 });
    }

    return new Response(Bun.file(filePath));
  },
});

console.log(`OpenClaw download page: http://${server.hostname}:${server.port}`);
