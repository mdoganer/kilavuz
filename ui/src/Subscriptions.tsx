// Subscriptions UI, after the reference: a model chip top right (provider rail + model list) and a
// usage ring inside the prompt box (limit windows and reset times on click).
import { useEffect, useState } from "react";
import { AsteriskIcon, CheckIcon, ChevronDownIcon, SparklesIcon } from "lucide-react";
import type * as api from "@/api";
import { getLang, t } from "@/i18n";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { cn } from "@/lib/utils";

const WINDOW_ORDER = ["five_hour", "seven_day"];

function sorted(windows: api.UsageWindow[]): api.UsageWindow[] {
  const rank = (k: string) => (WINDOW_ORDER.includes(k) ? WINDOW_ORDER.indexOf(k) : 99);
  return [...windows].sort((a, b) => rank(a.kind) - rank(b.kind));
}

/** A small donut: share used, ember arc on a faint track; red and full when limited. */
function Ring({ used, limited, size = 18 }: { used: number; limited?: boolean; size?: number }) {
  const r = size / 2 - 2;
  const c = 2 * Math.PI * r;
  const share = limited ? 1 : Math.min(1, Math.max(0, used));
  return (
    <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} className="-rotate-90 shrink-0" aria-hidden>
      <defs>
        <linearGradient id="ring-ember" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stopColor="#df040a" />
          <stop offset="100%" stopColor="#ff6b27" />
        </linearGradient>
      </defs>
      <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="rgb(255 255 255 / 12%)" strokeWidth={2.5} />
      {share > 0 && <circle
        cx={size / 2}
        cy={size / 2}
        r={r}
        fill="none"
        stroke={limited ? "#df040a" : "url(#ring-ember)"}
        strokeWidth={2.5}
        strokeLinecap="round"
        strokeDasharray={`${share * c} ${c}`}
      />}
    </svg>
  );
}

function resetText(unix: number): string {
  const d = new Date(unix * 1000);
  const sameDay = d.toDateString() === new Date().toDateString();
  const fmt = new Intl.DateTimeFormat(getLang(), sameDay ? { hour: "2-digit", minute: "2-digit" } : { weekday: "short", hour: "2-digit", minute: "2-digit" });
  return t("subs.resets", { time: fmt.format(d) });
}

function agoText(unix: number, now: number): string {
  const mins = Math.round((unix * 1000 - now) / 60000);
  const rtf = new Intl.RelativeTimeFormat(getLang(), { numeric: "auto" });
  return Math.abs(mins) < 60 ? rtf.format(mins, "minute") : rtf.format(Math.round(mins / 60), "hour");
}

function WindowRow({ w }: { w: api.UsageWindow }) {
  const pct = Math.round(w.used * 100);
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-baseline justify-between text-xs">
        <span>{t(`subs.${w.kind}`)}</span>
        <span className={cn("tabular-nums", w.limited ? "text-destructive" : "text-muted-foreground")}>
          {w.limited ? t("subs.limited") : `${pct}%`}
        </span>
      </div>
      <div className="h-1.5 overflow-hidden rounded-full bg-white/10">
        <div className={cn("h-full rounded-full", w.limited ? "bg-[var(--ember-red)]" : "bg-ember")} style={{ width: `${w.limited ? 100 : pct}%` }} />
      </div>
      {w.resets_at > 0 && <span className="text-[0.7rem] text-muted-foreground">{resetText(w.resets_at)}</span>}
    </div>
  );
}

/** Re-renders each minute so "updated … ago" and reset times stay right. */
function useNow(): number {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 60_000);
    return () => clearInterval(id);
  }, []);
  return now;
}

function claudeWindows(status: api.StatusDto) {
  const usage = status.usage?.harness === "claude_code" ? status.usage : null;
  return { usage, windows: usage ? sorted(usage.windows) : [] };
}

/** The ring in the prompt box: 5-hour limit used; click for every window. */
export function UsageRing({ status }: { status: api.StatusDto }) {
  const now = useNow();
  const { usage, windows } = claudeWindows(status);
  const primary = windows[0];
  return (
    <Popover>
      <PopoverTrigger
        aria-label={t("subs.usage")}
        title={primary ? `${t(`subs.${primary.kind}`)}: ${Math.round(primary.used * 100)}%` : t("subs.usage")}
        className="grid size-8 shrink-0 place-items-center rounded-full outline-none hover:bg-accent focus-visible:ring-3 focus-visible:ring-ring/40"
      >
        <Ring used={primary?.used ?? 0} limited={primary?.limited} size={20} />
      </PopoverTrigger>
      <PopoverContent side="top" align="end" className="w-64 gap-3 p-4">
        <div className="text-sm font-medium">Claude · {t("subs.usage")}</div>
        {windows.length ? windows.map((w) => <WindowRow key={w.kind} w={w} />) : <p className="text-xs text-muted-foreground">{t("subs.no_reading")}</p>}
        {usage && <span className="text-[0.7rem] text-muted-foreground">{t("subs.updated", { ago: agoText(usage.read_at, now) })}</span>}
      </PopoverContent>
    </Popover>
  );
}

type Provider = "claude" | "gemini";

/** Top-right chip: provider and model. The panel has a provider rail and that provider's models. */
export function ModelPicker({
  settings,
  status,
  onModel,
}: {
  settings: api.Settings;
  status: api.StatusDto;
  onModel: (id: string) => void;
}) {
  const [provider, setProvider] = useState<Provider>("claude");
  const model = status.models.find((m) => m.id === settings.claude_model)?.label ?? settings.claude_model;
  const rail: { id: Provider; label: string; icon: typeof AsteriskIcon }[] = [
    { id: "claude", label: "Claude", icon: AsteriskIcon },
    { id: "gemini", label: "Gemini", icon: SparklesIcon },
  ];

  return (
    <Popover>
      <PopoverTrigger
        aria-label={t("subs.title")}
        className="flex items-center gap-1.5 rounded-lg bg-secondary py-1 pr-2 pl-2 text-xs transition-colors outline-none hover:bg-accent focus-visible:ring-3 focus-visible:ring-ring/40"
      >
        <AsteriskIcon className="size-3.5 text-[var(--ember-orange)]" strokeWidth={2.5} />
        <span className="font-medium">Claude</span>
        <span className="text-muted-foreground">· {model}</span>
        <ChevronDownIcon className="size-3.5 text-muted-foreground" />
      </PopoverTrigger>
      <PopoverContent align="end" className="w-80 flex-row gap-0 p-0">
        <nav className="flex flex-col gap-1 border-r p-1.5">
          {rail.map((r) => (
            <button
              key={r.id}
              type="button"
              aria-label={r.label}
              title={r.label}
              onClick={() => setProvider(r.id)}
              className={cn(
                "grid size-9 place-items-center rounded-lg text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/40",
                provider === r.id && "bg-accent text-foreground",
              )}
            >
              <r.icon className={cn("size-4.5", r.id === "claude" && provider === r.id && "text-[var(--ember-orange)]")} />
            </button>
          ))}
        </nav>
        <div className="flex min-w-0 flex-1 flex-col gap-1 p-3">
          {provider === "claude" ? (
            <>
              <div className="flex items-center gap-2">
                <span className="text-sm font-medium">Claude</span>
                {settings.harness === "claude_code" && (
                  <span className="rounded-full bg-[var(--ember-orange)]/15 px-2 py-0.5 text-[0.7rem] text-[var(--ember-orange)]">{t("subs.in_use")}</span>
                )}
              </div>
              <span className="truncate text-xs text-muted-foreground">{status.harness?.version ?? "Claude Code"}</span>
              <div className="mt-2 flex flex-col">
                {status.models.map((m) => {
                  const on = m.id === settings.claude_model;
                  return (
                    <button
                      key={m.id}
                      type="button"
                      onClick={() => onModel(m.id)}
                      className="flex items-center gap-2.5 rounded-md px-1.5 py-1.5 text-left text-sm outline-none hover:bg-accent focus-visible:ring-3 focus-visible:ring-ring/40"
                    >
                      <span
                        className={cn(
                          "grid size-4 shrink-0 place-items-center rounded-full border",
                          on ? "border-transparent bg-foreground text-background" : "border-muted-foreground/50",
                        )}
                      >
                        {on && <CheckIcon className="size-3" strokeWidth={3} />}
                      </span>
                      {m.label}
                    </button>
                  );
                })}
              </div>
            </>
          ) : (
            <>
              <div className="flex items-center gap-2">
                <span className="text-sm font-medium">Gemini</span>
                {!status.gemini_installed && <span className="text-xs text-muted-foreground">· {t("subs.not_installed")}</span>}
              </div>
              <p className="text-xs text-muted-foreground">{t(status.gemini_installed ? "subs.gemini_ready" : "subs.gemini_hint")}</p>
            </>
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
