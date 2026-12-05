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
