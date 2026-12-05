// Salin kamus kuromoji (untuk romaji) ke public/dict agar bisa dimuat lazy oleh WebView.
import { cpSync, existsSync, mkdirSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const target = join(root, "public", "dict");

let src;
try {
  src = join(dirname(require.resolve("kuromoji/package.json")), "dict");
} catch {
  console.warn("[copy-dict] kuromoji belum terpasang, lewati.");
  process.exit(0);
}
if (!existsSync(src)) {
  console.warn(`[copy-dict] folder kamus tidak ditemukan: ${src}`);
  process.exit(0);
}
mkdirSync(target, { recursive: true });
for (const f of readdirSync(src)) {
  if (f.endsWith(".dat.gz")) cpSync(join(src, f), join(target, f));
}
console.log(`[copy-dict] kamus kuromoji disalin ke ${target}`);
