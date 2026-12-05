import { useCallback } from "react";
import { toast } from "sonner";
import * as api from "@/api";
import { setLang } from "@/i18n";
import { applySetting } from "./apply";

/** `apply(patch)`: saves the change at once, then refreshes the app; errors become a toast. */
export function useApplySetting(onSaved: () => Promise<void>): (patch: Partial<api.Settings>) => Promise<void> {
  return useCallback(
    async (patch) => {
      try {
        const next = await applySetting(patch, api);
        if (next.ui_language) setLang(next.ui_language);
        await onSaved();
      } catch (err) {
        toast.error(String(err));
        await onSaved(); // show the saved values again (e.g. the old hotkey)
      }
    },
    [onSaved],
  );
}
