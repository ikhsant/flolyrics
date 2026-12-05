// Konversi Jepang → Romaji dengan Kuroshiro, dimuat secara lazy.
//
// Kamus kuromoji (~18 MB) hanya dimuat saat lirik Jepang terdeteksi DAN romaji
// diaktifkan. Hasil konversi di-cache per baris.

const KANA = /[぀-ゟ゠-ヿｦ-ﾟ]/;
const KANJI = /[一-鿿㐀-䶿]/;

/** Teks dianggap Jepang jika mengandung kana (kanji saja bisa berarti Mandarin). */
export function looksJapanese(text: string): boolean {
  return KANA.test(text);
}

/** Baris perlu dikonversi jika berisi kana atau kanji. */
export function needsRomaji(line: string): boolean {
  return KANA.test(line) || KANJI.test(line);
}

type KuroshiroLike = {
  convert(text: string, opts: Record<string, unknown>): Promise<string>;
};

let instance: Promise<KuroshiroLike> | null = null;
const cache = new Map<string, string>();

function unwrapDefault<T>(mod: unknown): T {
  let m = mod as { default?: unknown };
  // CJS lewat bundler kadang menjadi { default: { default: X } }
  while (m && typeof m === "object" && "default" in m && m.default) m = m.default as { default?: unknown };
  return m as T;
}

async function load(): Promise<KuroshiroLike> {
  const [kuroMod, analyzerMod] = await Promise.all([import("kuroshiro"), import("kuroshiro-analyzer-kuromoji")]);
  const Kuroshiro = unwrapDefault<new () => KuroshiroLike & { init(a: unknown): Promise<void> }>(kuroMod);
  const Analyzer = unwrapDefault<new (o: { dictPath: string }) => unknown>(analyzerMod);
  const k = new Kuroshiro();
  // Path relatif (bukan URL penuh): kuromoji memakai path.join yang merusak "tauri://".
  const init = k.init(new Analyzer({ dictPath: "/dict/" }));
  // Jika kamus gagal di-decode, kuromoji bisa diam tanpa error: beri batas waktu.
  const timeout = new Promise<never>((_, reject) =>
    setTimeout(() => reject(new Error("Kamus romaji gagal dimuat (timeout)")), 45_000),
  );
  await Promise.race([init, timeout]);
  return k;
}

export function romajiReady(): boolean {
  return instance !== null;
}

export async function toRomaji(line: string): Promise<string> {
  if (!needsRomaji(line)) return line;
  const hit = cache.get(line);
  if (hit !== undefined) return hit;
  if (!instance) {
    instance = load().catch((e) => {
      instance = null; // izinkan coba lagi
      throw e;
    });
  }
  const k = await instance;
  const out = await k.convert(line, { to: "romaji", mode: "spaced", romajiSystem: "hepburn" });
  const clean = out.replace(/\s+/g, " ").trim();
  cache.set(line, clean);
  return clean;
}

/** Hasil romaji yang sudah ada di cache (sinkron), atau undefined. */
export function romajiCached(line: string): string | undefined {
  if (!needsRomaji(line)) return line;
  return cache.get(line);
}

/**
 * Konversi semua baris di latar belakang agar saat baris berganti romaji sudah siap
 * (tidak ada kedip teks Jepang → romaji). `isStale` menghentikan jika lagu sudah berganti.
 */
export async function prefetchRomaji(lines: readonly string[], isStale: () => boolean): Promise<void> {
  for (const l of lines) {
    if (isStale()) return;
    if (!needsRomaji(l) || cache.has(l)) continue;
    await toRomaji(l);
  }
}
