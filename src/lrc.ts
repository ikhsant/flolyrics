// Parser & serializer LRC.
//
// Mendukung:
//  - [mm:ss], [mm:ss.x], [mm:ss.xx], [mm:ss.xxx], [mm:ss:xx]
//  - beberapa timestamp di satu baris: [00:12.00][00:45.00]teks
//  - tag meta: [ar:], [ti:], [al:], [length:], [offset:+/-ms]
//  - enhanced LRC (<mm:ss.xx> per kata) → stempel kata dibuang, teks tetap
//  - lirik polos (tanpa timestamp) → synced = false

export interface LrcLine {
  /** Waktu mulai baris dalam ms (sebelum offset). -1 untuk lirik tidak tersinkron. */
  timeMs: number;
  text: string;
}

export interface ParsedLrc {
  lines: LrcLine[];
  synced: boolean;
  /** Nilai tag [offset:] dalam ms. Positif = lirik tampil lebih awal (sesuai spesifikasi LRC). */
  offsetMs: number;
  meta: Record<string, string>;
}

const TIME_TAG = /\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]/g;
const LEADING_TIME_TAGS = /^(\s*\[\d{1,3}:\d{1,2}(?:[.:]\d{1,3})?\])+/;
const META_TAG = /^\s*\[([a-zA-Z#]+):(.*)\]\s*$/;
const WORD_TAG = /<\d{1,3}:\d{1,2}(?:[.:]\d{1,3})?>/g;

function fracToMs(frac: string | undefined): number {
  if (!frac) return 0;
  // ".5" = 500 ms, ".05" = 50 ms, ".005" = 5 ms
  return Math.round(Number(frac.padEnd(3, "0").slice(0, 3)));
}

export function parseTimeTag(min: string, sec: string, frac?: string): number {
  return Number(min) * 60_000 + Number(sec) * 1000 + fracToMs(frac);
}

export function parseLrc(text: string): ParsedLrc {
  const meta: Record<string, string> = {};
  const timed: LrcLine[] = [];
  const plain: LrcLine[] = [];
  let offsetMs = 0;

  for (const raw of text.replace(/\r\n?/g, "\n").split("\n")) {
    const line = raw.replace(/﻿/g, "");
    const lead = line.match(LEADING_TIME_TAGS);
    if (lead) {
      const tags = lead[0];
      const body = line.slice(tags.length).replace(WORD_TAG, "").replace(/\s+/g, " ").trim();
      for (const m of tags.matchAll(TIME_TAG)) {
        timed.push({ timeMs: parseTimeTag(m[1], m[2], m[3]), text: body });
      }
      continue;
    }
    const metaMatch = line.match(META_TAG);
    if (metaMatch) {
      const key = metaMatch[1].toLowerCase();
      const value = metaMatch[2].trim();
      meta[key] = value;
      if (key === "offset") {
        const n = Number(value.replace(/^\+/, ""));
        if (Number.isFinite(n)) offsetMs = Math.round(n);
      }
      continue;
    }
    plain.push({ timeMs: -1, text: line.replace(WORD_TAG, "").trim() });
  }

  if (timed.length > 0) {
    // sort stabil berdasarkan waktu
    const sorted = timed.map((l, i) => ({ l, i })).sort((a, b) => a.l.timeMs - b.l.timeMs || a.i - b.i);
    return { lines: sorted.map((x) => x.l), synced: true, offsetMs, meta };
  }

  // Lirik polos: buang baris kosong di awal/akhir, rapatkan baris kosong berturut-turut.
  const cleaned: LrcLine[] = [];
  for (const l of plain) {
    if (l.text === "" && (cleaned.length === 0 || cleaned[cleaned.length - 1].text === "")) continue;
    cleaned.push(l);
  }
  while (cleaned.length && cleaned[cleaned.length - 1].text === "") cleaned.pop();
  return { lines: cleaned, synced: false, offsetMs, meta };
}

/**
 * Indeks baris aktif untuk posisi `positionMs` (posisi lagu + offset).
 * -1 jika belum mencapai baris pertama.
 */
export function findLineIndex(lines: readonly LrcLine[], positionMs: number): number {
  let lo = 0;
  let hi = lines.length - 1;
  let ans = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid].timeMs <= positionMs) {
      ans = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return ans;
}

/**
 * Seperti findLineIndex, tetapi tidak mundur ke baris sebelumnya karena jitter kecil.
 * Baris hanya mundur jika posisi turun lebih dari `toleranceMs` sebelum awal baris
 * yang sedang tampil (artinya pengguna benar-benar seek ke belakang).
 */
export function stableLineIndex(
  lines: readonly LrcLine[],
  positionMs: number,
  prevIndex: number,
  toleranceMs = 1500,
): number {
  const idx = findLineIndex(lines, positionMs);
  if (prevIndex >= 0 && prevIndex < lines.length && idx < prevIndex) {
    if (positionMs >= lines[prevIndex].timeMs - toleranceMs) return prevIndex;
  }
  return idx;
}

/** Posisi efektif untuk mencari baris: posisi lagu + [offset:] + offset pengguna. */
export function effectivePosition(positionMs: number, lrcOffsetMs: number, userOffsetMs: number): number {
  return positionMs + lrcOffsetMs + userOffsetMs;
}

export function formatTimeTag(ms: number): string {
  const t = Math.max(0, Math.round(ms / 10)); // centiseconds
  const min = Math.floor(t / 6000);
  const sec = Math.floor((t % 6000) / 100);
  const cs = t % 100;
  return `[${String(min).padStart(2, "0")}:${String(sec).padStart(2, "0")}.${String(cs).padStart(2, "0")}]`;
}

export function serializeLrc(lines: readonly LrcLine[], meta: Record<string, string> = {}): string {
  const out: string[] = [];
  for (const key of ["ti", "ar", "al", "length", "offset"]) {
    if (meta[key] !== undefined && meta[key] !== "") out.push(`[${key}:${meta[key]}]`);
  }
  for (const l of lines) {
    out.push(l.timeMs >= 0 ? `${formatTimeTag(l.timeMs)}${l.text}` : l.text);
  }
  return out.join("\n") + "\n";
}

/** Ganti/sisipkan tag [offset:] pada teks LRC tanpa mengubah baris lain. 0 = hapus tag. */
export function setOffsetTag(text: string, offsetMs: number): string {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const filtered = lines.filter((l) => !/^\s*\[offset:[^\]]*\]\s*$/i.test(l));
  if (offsetMs !== 0) {
    const sign = offsetMs > 0 ? "+" : "";
    // sisipkan setelah blok tag meta di awal
    let i = 0;
    while (i < filtered.length && META_TAG.test(filtered[i]) && !LEADING_TIME_TAGS.test(filtered[i])) i++;
    filtered.splice(i, 0, `[offset:${sign}${Math.round(offsetMs)}]`);
  }
  return filtered.join("\n");
}

/** Hapus semua timestamp → teks polos (untuk sync ulang). */
export function stripTimestamps(text: string): string {
  return parseLrc(text)
    .lines.map((l) => l.text)
    .join("\n");
}

/**
 * Ambil baris teks untuk mode tap-sync. Timestamp lama dibuang per baris (jadi
 * teks yang baru setengah tersinkron tetap utuh), tag meta & baris kosong dilewati.
 */
export function linesForTapSync(text: string): string[] {
  const out: string[] = [];
  for (const raw of text.replace(/\r\n?/g, "\n").split("\n")) {
    const line = raw.replace(/\uFEFF/g, "");
    if (!LEADING_TIME_TAGS.test(line) && META_TAG.test(line)) continue;
    const body = line.replace(LEADING_TIME_TAGS, "").replace(WORD_TAG, "").replace(/\s+/g, " ").trim();
    if (body !== "") out.push(body);
  }
  return out;
}
