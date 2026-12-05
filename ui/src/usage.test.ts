import { describe, expect, it } from "vitest";
import { groupFor, ringWindows } from "./usage";
import type * as api from "@/api";

const w = (group: string | null, kind: string, used: number): api.UsageWindow => ({ group, kind, used, resets_at: 0, limited: false });
const agy = [w("Gemini Models", "seven_day", 0.02), w("Gemini Models", "five_hour", 0.1), w("Claude and GPT models", "five_hour", 0.5)];

describe("groupFor", () => {
  it("picks the Gemini group for gemini models and the Claude group otherwise", () => {
    expect(groupFor("gemini-4-hydrogen-low", agy)).toBe("Gemini Models");
    expect(groupFor("claude-sonnet-5-5-low", agy)).toBe("Claude and GPT models");
  });
  it("falls back to the first group when the model's group has no reading", () => {
    expect(groupFor("gemini-4-neon-high", [w("Claude and GPT models", "five_hour", 0.5)])).toBe("Claude and GPT models");
    expect(groupFor("gemini-4-neon-high", [])).toBeNull();
  });
});

describe("ringWindows", () => {
  const settings = { antigravity_model: "gemini-4-hydrogen-low" } as api.Settings;
  const usages: Record<string, api.Usage> = {
    antigravity: { harness: "antigravity", windows: agy, read_at: 1 },
    claude_code: { harness: "claude_code", windows: [w(null, "seven_day", 0.3), w(null, "five_hour", 0.6)], read_at: 1 },
  };
  it("gives the selected group's windows, 5-hour first", () => {
    expect(ringWindows("antigravity", settings, usages).map((x) => [x.group, x.kind])).toEqual([
      ["Gemini Models", "five_hour"],
      ["Gemini Models", "seven_day"],
    ]);
    expect(ringWindows("claude_code", settings, usages).map((x) => x.kind)).toEqual(["five_hour", "seven_day"]);
  });
  it("gives nothing for OpenCode and custom commands", () => {
    expect(ringWindows("opencode", settings, usages)).toEqual([]);
    expect(ringWindows("command", settings, usages)).toEqual([]);
  });
});
