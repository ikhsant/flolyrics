// Pakai: node scripts/bump-version.mjs 0.2.0
// Menyamakan versi di package.json, src-tauri/tauri.conf.json, dan src-tauri/Cargo.toml.
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const v = process.argv[2];
if (!/^\d+\.\d+\.\d+$/.test(v ?? "")) {
  console.error("Pakai: node scripts/bump-version.mjs X.Y.Z");
  process.exit(1);
}
const root = join(dirname(fileURLToPath(import.meta.url)), "..");
for (const f of ["package.json", "src-tauri/tauri.conf.json"]) {
  const p = join(root, f);
  const j = JSON.parse(readFileSync(p, "utf8"));
  j.version = v;
  writeFileSync(p, JSON.stringify(j, null, 2) + "\n");
}
const cargo = join(root, "src-tauri/Cargo.toml");
writeFileSync(cargo, readFileSync(cargo, "utf8").replace(/^version = ".*"$/m, `version = "${v}"`));
console.log(`Versi diubah ke ${v}. Lalu: git commit -am "v${v}" && git tag v${v} && git push --follow-tags`);
