// Saving one settings change at once: the logic, with the app calls passed in so it can be tested.
import type * as api from "@/api";

export interface ApplyDeps {
  getSettings: () => Promise<api.Settings>;
  validateHotkey: (hotkey: string) => Promise<string>;
  saveSettings: (s: api.Settings) => Promise<void>;
}

/** Saves `patch` on top of the latest saved settings (so a test result, the tray's game or another
 *  change is never overwritten). A hotkey is validated first; a refused one rejects and saves nothing. */
export async function applySetting(patch: Partial<api.Settings>, deps: ApplyDeps): Promise<api.Settings> {
  const next = { ...(await deps.getSettings()), ...patch };
  if (patch.hotkey !== undefined) next.hotkey = await deps.validateHotkey(patch.hotkey);
  await deps.saveSettings(next);
  return next;
}
