import { describe, expect, it } from "vitest";
import { filterRows, visibleRows } from "./search";

const rows = [
  { id: "hotkey", section: "keyboard" },
  { id: "voice_tr", section: "voice" },
];
const text = (id: string) => ({ hotkey: "Kısayol Basılı tut", voice_tr: "Türkçe ses Okuma sesi" })[id]!;

describe("filterRows", () => {
  it("matches title or description, case-insensitive, Turkish-aware", () => {
    expect(filterRows(rows, "KISAYOL", text).map((r) => r.id)).toEqual(["hotkey"]);
    expect(filterRows(rows, "okuma", text).map((r) => r.id)).toEqual(["voice_tr"]);
  });
  it("returns [] for an empty query or no match", () => {
    expect(filterRows(rows, "   ", text)).toEqual([]);
    expect(filterRows(rows, "zzz", text)).toEqual([]);
  });
});

describe("visibleRows", () => {
  const all = [{ id: "game", section: "general" }, { id: "notes", section: "advanced", devOnly: true }];
  it("hides developer-only rows unless developer mode is on", () => {
    expect(visibleRows(all, false).map((r) => r.id)).toEqual(["game"]);
    expect(visibleRows(all, true).map((r) => r.id)).toEqual(["game", "notes"]);
  });
});
