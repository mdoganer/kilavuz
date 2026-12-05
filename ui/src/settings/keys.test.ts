import { describe, expect, it } from "vitest";
import { hotkeyKey, keySetBySystem, serialize } from "./keys";

const k = (key: string, mods: Partial<{ shiftKey: boolean; ctrlKey: boolean; altKey: boolean; metaKey: boolean }> = {}) => ({
  key, shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, ...mods,
});

describe("hotkeyKey", () => {
  it("lets Tab and Shift+Tab move focus instead of becoming a hotkey", () => {
    expect(hotkeyKey(k("Tab"))).toBe("pass");
    expect(hotkeyKey(k("Tab", { shiftKey: true }))).toBe("pass");
  });
  it("commits on Enter and captures other keys", () => {
    expect(hotkeyKey(k("Enter"))).toBe("commit");
    expect(hotkeyKey(k("g", { ctrlKey: true, shiftKey: true }))).toBe("capture");
    expect(hotkeyKey(k("Tab", { ctrlKey: true }))).toBe("capture");
  });
});

describe("serialize", () => {
  it("runs calls one after another, in order", async () => {
    const log: string[] = [];
    const run = serialize(async (name: string, ms: number) => {
      log.push(`start ${name}`);
      await new Promise((r) => setTimeout(r, ms));
      log.push(`end ${name}`);
    });
    await Promise.all([run("a", 30), run("b", 1)]);
    expect(log).toEqual(["start a", "end a", "start b", "end b"]);
  });
  it("keeps going after a failed call", async () => {
    const run = serialize(async (fail: boolean) => {
      if (fail) throw new Error("x");
      return "ok";
    });
    await expect(run(true)).rejects.toThrow("x");
    await expect(run(false)).resolves.toBe("ok");
  });
});

describe("keySetBySystem", () => {
  const st = (backend: string) => ({ active: true, backend, accel: "Ctrl+Shift+G", error: null });
  it("is true for the Wayland shortcut portal, where the desktop owns the key", () => {
    expect(keySetBySystem(st("portal"))).toBe(true);
  });
  it("is false where Kılavuz sets the key itself", () => {
    expect(keySetBySystem(st("plugin"))).toBe(false);
    expect(keySetBySystem(st("none"))).toBe(false);
  });
});
