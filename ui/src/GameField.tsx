// The game pill in the header. A click turns it into a text field in place:
// Enter or clicking away saves, Escape cancels.
import { useState } from "react";
import * as api from "@/api";
import { t } from "@/i18n";

export function GameField({ game, onSaved }: { game: string; onSaved: (s: api.Settings) => void }) {
  const [editing, setEditing] = useState(false);
  const [value, setValue] = useState(game);

  const save = async () => {
    setEditing(false);
    const next = value.trim();
    if (next === game) return;
    // Start from the saved settings so nothing else changed elsewhere is overwritten.
    const settings = { ...(await api.getSettings()), game: next };
    await api.saveSettings(settings);
    onSaved(await api.getSettings());
  };

  if (editing)
    return (
      <input
        autoFocus
        value={value}
        placeholder={t("main.game_placeholder")}
        onChange={(e) => setValue(e.target.value)}
        onFocus={(e) => e.target.select()}
        onBlur={() => void save()}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          if (e.key === "Escape") {
            setValue(game);
            setEditing(false);
          }
        }}
        className="ml-auto h-7 w-[55%] rounded-full border border-ring/60 bg-secondary px-3 text-xs outline-none placeholder:text-muted-foreground"
      />
    );

  return (
    <button
      type="button"
      onClick={() => {
        setValue(game);
        setEditing(true);
      }}
      className="ml-auto max-w-[55%] truncate rounded-full bg-secondary px-3 py-1 text-xs text-muted-foreground transition-colors hover:text-foreground"
    >
      {game || t("main.no_game")}
    </button>
  );
}
