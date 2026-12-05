import { describe, expect, it } from "vitest";
import {
  stableLineIndex,
  effectivePosition,
  findLineIndex,
  formatTimeTag,
  linesForTapSync,
  parseLrc,
  serializeLrc,
  setOffsetTag,
  stripTimestamps,
} from "./lrc";

describe("parseLrc", () => {
  it("parses common timestamp formats", () => {
    const p = parseLrc("[00:01]a\n[00:02.5]b\n[00:03.25]c\n[00:04.125]d\n[01:05:50]e");
    expect(p.synced).toBe(true);
    expect(p.lines.map((l) => l.timeMs)).toEqual([1000, 2500, 3250, 4125, 65500]);
    expect(p.lines.map((l) => l.text)).toEqual(["a", "b", "c", "d", "e"]);
  });

  it("handles multiple timestamps per line and sorts", () => {
    const p = parseLrc("[00:30.00][00:10.00]chorus\n[00:20.00]verse");
    expect(p.lines).toEqual([
      { timeMs: 10000, text: "chorus" },
      { timeMs: 20000, text: "verse" },
      { timeMs: 30000, text: "chorus" },
    ]);
  });

  it("reads meta and offset tags", () => {
    const p = parseLrc("[ar:YOASOBI]\n[ti:Idol]\n[offset:+250]\n[length: 03:33]\n[00:01.00]x");
    expect(p.meta.ar).toBe("YOASOBI");
    expect(p.meta.ti).toBe("Idol");
    expect(p.offsetMs).toBe(250);
    expect(parseLrc("[offset:-500]\n[00:01.00]x").offsetMs).toBe(-500);
  });

  it("strips enhanced word-level timestamps", () => {
    const p = parseLrc("[00:01.00]<00:01.00>Hello <00:01.50>world");
    expect(p.lines[0].text).toBe("Hello world");
  });

  it("treats text without timestamps as unsynced plain lyrics", () => {
    const p = parseLrc("\n\nline one\n\n\nline two\n\n");
    expect(p.synced).toBe(false);
    expect(p.lines.map((l) => l.text)).toEqual(["line one", "", "line two"]);
    expect(p.lines.every((l) => l.timeMs === -1)).toBe(true);
  });

  it("handles CRLF, BOM and empty synced lines", () => {
    const p = parseLrc("﻿[00:01.00]a\r\n[00:02.00]\r\n[00:03.00]b");
    expect(p.lines.map((l) => l.text)).toEqual(["a", "", "b"]);
  });

  it("keeps Japanese text intact", () => {
    const p = parseLrc("[00:12.34]無敵の笑顔で荒らすメディア");
    expect(p.lines[0]).toEqual({ timeMs: 12340, text: "無敵の笑顔で荒らすメディア" });
  });
});

describe("findLineIndex", () => {
  const lines = parseLrc("[00:01.00]a\n[00:05.00]b\n[00:10.00]c").lines;
  it("finds the active line", () => {
    expect(findLineIndex(lines, 0)).toBe(-1);
    expect(findLineIndex(lines, 999)).toBe(-1);
    expect(findLineIndex(lines, 1000)).toBe(0);
    expect(findLineIndex(lines, 4999)).toBe(0);
    expect(findLineIndex(lines, 5000)).toBe(1);
    expect(findLineIndex(lines, 99999)).toBe(2);
    expect(findLineIndex([], 1000)).toBe(-1);
  });

  it("applies offsets (positive = earlier)", () => {
    // offset +500: pada posisi 4.5s baris b (5s) sudah tampil
    expect(findLineIndex(lines, effectivePosition(4500, 500, 0))).toBe(1);
    // offset pengguna -1000: pada 5.5s masih baris a
    expect(findLineIndex(lines, effectivePosition(5500, 0, -1000))).toBe(0);
  });
});

describe("serialize & helpers", () => {
  it("formats time tags", () => {
    expect(formatTimeTag(0)).toBe("[00:00.00]");
    expect(formatTimeTag(65_432)).toBe("[01:05.43]");
    expect(formatTimeTag(-5)).toBe("[00:00.00]");
  });

  it("round-trips through serializeLrc", () => {
    const src = "[00:01.00]a\n[00:02.50]b";
    const p = parseLrc(src);
    const out = serializeLrc(p.lines, { ar: "X", offset: "100" });
    expect(out).toBe("[ar:X]\n[offset:100]\n[00:01.00]a\n[00:02.50]b\n");
    expect(parseLrc(out).lines).toEqual(p.lines);
  });

  it("sets, replaces and removes the offset tag", () => {
    const src = "[ar:X]\n[00:01.00]a";
    const withOffset = setOffsetTag(src, 300);
    expect(withOffset).toBe("[ar:X]\n[offset:+300]\n[00:01.00]a");
    expect(parseLrc(withOffset).offsetMs).toBe(300);
    expect(setOffsetTag(withOffset, -200)).toBe("[ar:X]\n[offset:-200]\n[00:01.00]a");
    expect(setOffsetTag(withOffset, 0)).toBe(src);
  });

  it("strips timestamps and prepares tap-sync lines", () => {
    expect(stripTimestamps("[00:01.00]a\n[00:02.00]b")).toBe("a\nb");
    expect(linesForTapSync("a\n\n b \n[00:03.00]c")).toEqual(["a", "b", "c"]);
    expect(linesForTapSync("[ar:X]\n[00:01.00]a\nb\n[offset:+100]")).toEqual(["a", "b"]);
  });
});

describe("stableLineIndex", () => {
  const lines = parseLrc("[00:01.00]a\n[00:05.00]b\n[00:10.00]c").lines;
  it("does not flicker back on small jitter", () => {
    expect(stableLineIndex(lines, 5000, -1)).toBe(1);
    expect(stableLineIndex(lines, 4800, 1)).toBe(1); // jitter 200ms
    expect(stableLineIndex(lines, 3600, 1)).toBe(1); // masih dalam toleransi
  });
  it("goes back on a real backwards seek and forward normally", () => {
    expect(stableLineIndex(lines, 2000, 1)).toBe(0);
    expect(stableLineIndex(lines, 10_000, 1)).toBe(2);
    expect(stableLineIndex(lines, 500, 0)).toBe(0); // 500ms sebelum baris a: tetap
    expect(stableLineIndex(lines, 0, 0, 200)).toBe(-1);
  });
});
