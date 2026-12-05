import { useMemo } from "react";
import { toast } from "sonner";
import * as api from "@/api";
import { applySetting } from "./apply";
import { serialize } from "./keys";

/** `apply(patch)`: saves the change at once (one save at a time, in order), shows it right away
 *  through `onApplied`, then refreshes the rest of the app in the background. Errors become a toast. */
export function useApplySetting(onApplied: (s: api.Settings) => void, onSaved: () => Promise<void>): (patch: Partial<api.Settings>) => Promise<void> {
  return useMemo(
    () =>
      serialize(async (patch: Partial<api.Settings>) => {
        try {
          onApplied(await applySetting(patch, api));
        } catch (err) {
          toast.error(String(err));
        }
        void onSaved(); // e.g. a refused hotkey: the saved value is shown again
      }),
    [onApplied, onSaved],
  );
}
