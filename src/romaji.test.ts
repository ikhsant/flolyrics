import { describe, expect, it } from "vitest";
import { looksJapanese, needsRomaji } from "./romaji";

describe("japanese detection", () => {
  it("detects kana", () => {
    expect(looksJapanese("無敵の笑顔")).toBe(true);
    expect(looksJapanese("アイドル")).toBe(true);
    expect(looksJapanese("我爱你")).toBe(false); // kanji saja: bisa Mandarin
    expect(looksJapanese("hello")).toBe(false);
  });
  it("needsRomaji for kana or kanji lines", () => {
    expect(needsRomaji("完璧")).toBe(true);
    expect(needsRomaji("Oh yeah")).toBe(false);
  });
});
