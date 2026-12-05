import { describe, expect, it } from "vitest";
import { applySetting, type ApplyDeps } from "./apply";
import type * as api from "@/api";

const saved = { game: "Elden Ring", hotkey: "Ctrl+Shift+G", connected: { claude_code: 5 } } as unknown as api.Settings;

function deps(over: Partial<ApplyDeps> = {}) {
  const writes: api.Settings[] = [];
  const d: ApplyDeps = {
    getSettings: async () => structuredClone(saved),
    validateHotkey: async (h) => h.toUpperCase(),
    saveSettings: async (s) => void writes.push(s),
    ...over,
  };
  return { d, writes };
}

describe("applySetting", () => {
  it("saves only the patch on top of the latest saved settings", async () => {
    const { d, writes } = deps();
    await applySetting({ game: "Hades" }, d);
    expect(writes).toEqual([{ ...saved, game: "Hades" }]);
  });
  it("validates a hotkey and saves the validated form", async () => {
    const { d, writes } = deps();
    await applySetting({ hotkey: "ctrl+k" }, d);
    expect(writes[0].hotkey).toBe("CTRL+K");
  });
  it("saves nothing when the hotkey is refused", async () => {
    const { d, writes } = deps({ validateHotkey: async () => { throw new Error("bad key"); } });
    await expect(applySetting({ hotkey: "x" }, d)).rejects.toThrow("bad key");
    expect(writes).toEqual([]);
  });
});
