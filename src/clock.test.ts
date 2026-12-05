import { describe, expect, it } from "vitest";
import { PlaybackClock } from "./clock";

describe("PlaybackClock", () => {
  it("interpolates while playing", () => {
    const c = new PlaybackClock();
    c.update({ positionMs: 10_000, playing: true, capturedAtMs: 1_000_000 }, 1_000_100, 500);
    // 100 ms jeda event + 2 dtk berjalan
    expect(c.positionAt(2500)).toBe(12_100);
  });

  it("freezes while paused", () => {
    const c = new PlaybackClock();
    c.update({ positionMs: 10_000, playing: false, capturedAtMs: 1_000_000 }, 1_005_000, 0);
    expect(c.positionAt(60_000)).toBe(10_000);
  });

  it("caps lag compensation and clamps to duration", () => {
    const c = new PlaybackClock();
    c.update({ positionMs: 0, playing: true, capturedAtMs: 0, durationMs: 5000 }, 999_999, 0);
    expect(c.positionAt(0)).toBe(2000);
    expect(c.positionAt(10_000)).toBe(5000);
  });

  it("ignores negative lag from clock skew", () => {
    const c = new PlaybackClock();
    c.update({ positionMs: 3000, playing: true, capturedAtMs: 2000 }, 1000, 0);
    expect(c.positionAt(0)).toBe(3000);
  });
});

describe("PlaybackClock smoothing", () => {
  const play = (positionMs: number, capturedAtMs: number) => ({ positionMs, playing: true, capturedAtMs });

  it("never goes backwards on a small negative correction", () => {
    const c = new PlaybackClock();
    c.update(play(10_000, 0), 0, 0);
    expect(c.positionAt(5000)).toBe(15_000);
    // resync melaporkan 14.4s padahal prediksi 15s → jangan mundur
    c.update(play(14_400, 5000), 5000, 5000, true);
    let prev = c.positionAt(5000);
    expect(prev).toBe(15_000);
    for (let t = 5016; t <= 9000; t += 16) {
      const p = c.positionAt(t);
      expect(p).toBeGreaterThanOrEqual(prev);
      prev = p;
    }
    // setelah slew selesai, koreksi penuh sudah diterapkan
    expect(c.positionAt(5000 + 3000)).toBe(14_400 + 3000);
  });

  it("jumps on a real seek", () => {
    const c = new PlaybackClock();
    c.update(play(10_000, 0), 0, 0);
    c.update(play(60_000, 1000), 1000, 1000, true);
    expect(c.positionAt(1000)).toBe(60_000);
  });

  it("jumps when not continuous (new track) or when pausing", () => {
    const c = new PlaybackClock();
    c.update(play(10_000, 0), 0, 0);
    c.update(play(9_500, 0), 0, 0, false);
    expect(c.positionAt(0)).toBe(9_500);
    c.update({ positionMs: 9_000, playing: false, capturedAtMs: 0 }, 0, 0, true);
    expect(c.positionAt(5000)).toBe(9_000);
  });
});
