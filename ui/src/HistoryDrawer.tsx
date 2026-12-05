// Question history in a bottom drawer: filter by game, grouped by day. An entry expands to its
// answer with copy and delete. Stored only on this computer (see crates/kilavuz-app/src/history.rs).
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { CopyIcon, Trash2Icon } from "lucide-react";
import * as api from "@/api";
import { getLang, t } from "@/i18n";
import { Button } from "@/components/ui/button";
import { Drawer, DrawerContent, DrawerFooter, DrawerHeader, DrawerTitle } from "@/components/ui/drawer";
import { cn } from "@/lib/utils";

function dayLabel(unix: number): string {
  const d = new Date(unix * 1000);
  const today = new Date();
  const days = Math.round((new Date(today.toDateString()).getTime() - new Date(d.toDateString()).getTime()) / 86_400_000);
  if (days < 2) return new Intl.RelativeTimeFormat(getLang(), { numeric: "auto" }).format(-days, "day");
  return new Intl.DateTimeFormat(getLang(), { weekday: "long", day: "numeric", month: "long" }).format(d);
}

function timeLabel(unix: number): string {
  return new Intl.DateTimeFormat(getLang(), { hour: "2-digit", minute: "2-digit" }).format(new Date(unix * 1000));
}

export function HistoryDrawer({
  open,
  onOpenChange,
  keepHistory,
  version,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  keepHistory: boolean;
  /** Bumped when a new answer arrives, so an open drawer refreshes. */
  version: number;
}) {
  const [entries, setEntries] = useState<api.HistoryEntry[]>([]);
  const [game, setGame] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<number | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);

  useEffect(() => {
    if (!open) return;
    void api.listHistory().then(setEntries);
  }, [open, version]);
  useEffect(() => {
    if (!open) setConfirmClear(false);
  }, [open]);

  const games = useMemo(() => [...new Set(entries.map((e) => e.game))], [entries]);
  const shown = game === null ? entries : entries.filter((e) => e.game === game);
  const groups = useMemo(() => {
    const out: { day: string; items: api.HistoryEntry[] }[] = [];
    for (const e of shown) {
      const day = dayLabel(e.at);
      if (out.at(-1)?.day !== day) out.push({ day, items: [] });
      out.at(-1)!.items.push(e);
    }
    return out;
  }, [shown]);

  const remove = async (id: number) => {
    await api.deleteHistory(id);
    setEntries((es) => es.filter((e) => e.id !== id));
  };
  const clear = async () => {
    if (!confirmClear) return setConfirmClear(true);
    await api.clearHistory();
    setEntries([]);
    setGame(null);
    setConfirmClear(false);
    toast.success(t("history.cleared"));
  };
  const copy = async (text: string) => {
    await navigator.clipboard.writeText(text);
    toast.success(t("history.copied"));
  };

  return (
    <Drawer open={open} onOpenChange={onOpenChange}>
      <DrawerContent>
        {/* One column as wide as the talk view; every row shares one left edge (px-5). */}
        <div className="mx-auto flex min-h-0 w-full max-w-xl flex-1 flex-col">
          <DrawerHeader className="px-5 pt-5 pb-3 text-left">
            <DrawerTitle>{t("history.title")}</DrawerTitle>
          </DrawerHeader>

          {games.length > 1 && (
            <div className="flex flex-wrap gap-1.5 px-5 pb-3">
              {[null, ...games].map((g) => (
                <button
                  key={g ?? "__all"}
                  type="button"
                  onClick={() => setGame(g)}
                  className={cn(
                    "max-w-48 truncate rounded-full px-3 py-1 text-xs transition-colors",
                    game === g ? "bg-foreground text-background" : "bg-secondary text-muted-foreground hover:text-foreground",
                  )}
                >
                  {g === null ? t("history.all") : g || t("history.no_game")}
                </button>
              ))}
            </div>
          )}

          <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto px-5 pb-4 select-text">
            {!shown.length && (
              <p className="py-8 text-center text-sm text-muted-foreground">{keepHistory ? t("history.empty") : t("history.off")}</p>
            )}
            {groups.map((g) => (
              <section key={g.day} className="flex flex-col gap-0.5">
                <h3 className="pb-1 text-xs font-medium text-muted-foreground first-letter:uppercase">{g.day}</h3>
                {g.items.map((e) => {
                  const isOpen = expanded === e.id;
                  return (
                    <div key={e.id} className={cn("-mx-3 rounded-xl transition-colors", isOpen ? "bg-secondary" : "hover:bg-secondary/60")}>
                      <button type="button" onClick={() => setExpanded(isOpen ? null : e.id)} className="flex w-full items-baseline gap-3 px-3 py-2 text-left">
                        <span className={cn("min-w-0 flex-1 text-sm", !isOpen && "truncate")}>{e.question}</span>
                        <span className="shrink-0 text-[0.7rem] text-muted-foreground tabular-nums">{timeLabel(e.at)}</span>
                      </button>
                      {isOpen && (
                        <div className="flex flex-col gap-2 px-3 pb-2.5">
                          <p className="border-l-2 border-[var(--ember-orange)] pl-2.5 text-sm leading-relaxed whitespace-pre-wrap">{e.answer}</p>
                          <div className="flex items-center gap-1 text-[0.7rem] text-muted-foreground">
                            <span className="truncate">{[e.game || t("history.no_game"), e.model].join(" · ")}</span>
                            <Button variant="ghost" size="icon-xs" className="ml-auto" aria-label={t("history.copy")} title={t("history.copy")} onClick={() => void copy(e.answer)}>
                              <CopyIcon />
                            </Button>
                            <Button variant="ghost" size="icon-xs" aria-label={t("history.delete")} title={t("history.delete")} onClick={() => void remove(e.id)}>
                              <Trash2Icon />
                            </Button>
                          </div>
                        </div>
                      )}
                    </div>
                  );
                })}
              </section>
            ))}
          </div>

          {/* Note centred in the drawer, Clear at the right: equal side columns keep the middle centred. */}
          <DrawerFooter className="grid grid-cols-[1fr_auto_1fr] items-center gap-3 border-t px-5 py-3">
            <p className="col-start-2 text-center text-[0.7rem] text-muted-foreground">{t("history.note")}</p>
            {entries.length > 0 && (
              <Button variant={confirmClear ? "destructive" : "ghost"} size="sm" className="justify-self-end" onClick={() => void clear()}>
                {confirmClear ? t("history.clear_confirm") : t("history.clear")}
              </Button>
            )}
          </DrawerFooter>
        </div>
      </DrawerContent>
    </Drawer>
  );
}
