// Which limit windows the usage ring shows for the provider in use.
import type * as api from "@/api";

const WINDOW_ORDER = ["five_hour", "seven_day"];

/** 5-hour first, then weekly, then anything else. */
export function sortWindows(windows: api.UsageWindow[]): api.UsageWindow[] {
  const rank = (k: string) => (WINDOW_ORDER.includes(k) ? WINDOW_ORDER.indexOf(k) : 99);
  return [...windows].sort((a, b) => rank(a.kind) - rank(b.kind));
}

/** Antigravity's limit group for `model`: Gemini models share one, Claude/GPT models another.
 *  When that group has no reading, the first group that has one; null when nothing was read. */
export function groupFor(model: string, windows: api.UsageWindow[]): string | null {
  const groups = [...new Set(windows.map((w) => w.group).filter((g): g is string => !!g))];
  const wanted = model.startsWith("gemini") ? groups.find((g) => g === "Gemini Models") : groups.find((g) => g.startsWith("Claude"));
  return wanted ?? groups[0] ?? null;
}

/** The windows for the ring: Claude's; Antigravity's for the selected model's group; none otherwise. */
export function ringWindows(harness: api.Harness, settings: api.Settings, usages: Record<string, api.Usage>): api.UsageWindow[] {
  const u = usages[harness];
  if (!u) return [];
  if (harness === "claude_code") return sortWindows(u.windows);
  if (harness === "antigravity") {
    const group = groupFor(settings.antigravity_model, u.windows);
    return sortWindows(u.windows.filter((w) => w.group === group));
  }
  return [];
}
