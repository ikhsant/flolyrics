import { defineConfig, type Plugin } from "vitest/config";
import { createReadStream, existsSync, statSync } from "node:fs";
import { join, normalize } from "node:path";

/**
 * Server dev Vite otomatis menambahkan "Content-Encoding: gzip" untuk file .gz,
 * sehingga browser sudah men-dekompresi sebelum kuromoji melakukannya sendiri
 * (hasilnya rusak). Plugin ini menyajikan /dict/*.gz apa adanya.
 */
function rawDictPlugin(): Plugin {
  const dictDir = join(__dirname, "public", "dict");
  return {
    name: "raw-kuromoji-dict",
    configureServer(server) {
      server.middlewares.use("/dict", (req, res, next) => {
        const name = normalize(decodeURIComponent((req.url || "").split("?")[0])).replace(/^[/\\]+/, "");
        const file = join(dictDir, name);
        if (!name || name.includes("..") || !existsSync(file) || !statSync(file).isFile()) return next();
        res.setHeader("Content-Type", "application/octet-stream");
        res.setHeader("Content-Length", String(statSync(file).size));
        createReadStream(file).pipe(res);
      });
    },
  };
}

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [rawDictPlugin()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  resolve: {
    // kuromoji (dipakai Kuroshiro) memanggil require("path") untuk menyusun URL kamus.
    alias: { path: "path-browserify" },
  },
  envPrefix: ["VITE_", "TAURI_ENV_*"],
  build: {
    target: process.env.TAURI_ENV_PLATFORM === "windows" ? "chrome105" : "safari13",
    minify: !process.env.TAURI_ENV_DEBUG ? "esbuild" : false,
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
    chunkSizeWarningLimit: 1500,
  },
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
  },
});
