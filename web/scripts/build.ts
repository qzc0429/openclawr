import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const downloadsDir = join(here, "..", "public", "downloads");
const manifestPath = join(downloadsDir, "manifest.json");

mkdirSync(downloadsDir, { recursive: true });

if (!Bun.file(manifestPath).size) {
  const fallback = {
    app: "openclaw",
    version: "0.0.0",
    generated_at: new Date().toISOString(),
    packages: [],
  };
  writeFileSync(manifestPath, JSON.stringify(fallback, null, 2));
}

console.log(`Web build complete. Downloads dir: ${downloadsDir}`);
