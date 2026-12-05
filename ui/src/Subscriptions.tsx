// Subscriptions UI, after the reference: a model chip top right (provider rail + model list) and a
// usage ring inside the prompt box (limit windows and reset times on click).
import { useEffect, useState } from "react";
import { AsteriskIcon, CheckIcon, ChevronDownIcon, SparklesIcon, TerminalIcon } from "lucide-react";
import * as api from "@/api";
import { ringWindows } from "@/usage";
import { getLang, t } from "@/i18n";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { cn } from "@/lib/utils";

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

export function WindowRow({ w }: { w: api.UsageWindow }) {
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

/** Token count, short: 1.2k, 11k. */
export function formatTokens(n: number): string {
  return new Intl.NumberFormat(getLang(), { notation: "compact", maximumFractionDigits: 1 }).format(n);
}

/** The ring in the prompt box: the provider in use, its 5-hour limit used; click for every window.
 *  OpenCode reports no limits: its ring stays empty and the popup shows today's tokens. */
export function UsageRing({ settings, status }: { settings: api.Settings; status: api.StatusDto }) {
  const now = useNow();
  const harness = settings.harness;
  const usage = status.usages[harness] ?? null;
  const windows = ringWindows(harness, settings, status.usages);
  const primary = windows[0];
  const [today, setToday] = useState<api.TokenCount | null>(null);
  const name = api.harnessName(harness);
  const group = windows.find((w) => w.group)?.group;
  return (
    <Popover
      onOpenChange={(open) => {
        if (!open || harness !== "opencode") return;
        void api.usageReport().then((r) => {
          const rows = r.tokens.filter((x) => x.harness === "opencode");
          setToday(rows.reduce((a, x) => ({ input: a.input + x.today.input, output: a.output + x.today.output }), { input: 0, output: 0 }));
        });
      }}
    >
      <PopoverTrigger
        aria-label={t("subs.usage")}
        title={primary ? `${t(`subs.${primary.kind}`)}: ${Math.round(primary.used * 100)}%` : t("subs.usage")}
        className="grid size-8 shrink-0 place-items-center rounded-full outline-none hover:bg-accent focus-visible:ring-3 focus-visible:ring-ring/40"
      >
        <Ring used={primary?.used ?? 0} limited={primary?.limited} size={20} />
      </PopoverTrigger>
      <PopoverContent side="top" align="end" className="w-64 gap-3 p-4">
        <div className="flex flex-col">
          <span className="text-sm font-medium">{name} · {t("subs.usage")}</span>
          {group && <span className="text-xs text-muted-foreground">{group}</span>}
        </div>
        {harness === "opencode" ? (
          <>
            <p className="text-xs text-muted-foreground">{t("subs.no_limits")}</p>
            {today && <p className="text-xs">{t("usage.today")}: {t("usage.tokens", { input: formatTokens(today.input), output: formatTokens(today.output) })}</p>}
          </>
        ) : windows.length ? (
          windows.map((w) => <WindowRow key={`${w.group}-${w.kind}`} w={w} />)
        ) : (
          <p className="text-xs text-muted-foreground">{t("subs.no_reading")}</p>
        )}
        {usage && harness !== "opencode" && <span className="text-[0.7rem] text-muted-foreground">{t("subs.updated", { ago: agoText(usage.read_at, now) })}</span>}
      </PopoverContent>
    </Popover>
  );
}

export type Provider = "claude_code" | "antigravity" | "opencode";

const PROVIDERS: { id: Provider; label: string; icon: typeof AsteriskIcon; models: (s: api.StatusDto) => api.ModelChoice[]; setting: "claude_model" | "antigravity_model" | "opencode_model"; program: string; installed: (s: api.StatusDto) => boolean }[] = [
  { id: "claude_code", label: "Claude", icon: AsteriskIcon, models: (s) => s.claude_models, setting: "claude_model", program: "Claude Code", installed: () => true },
  { id: "antigravity", label: "Antigravity", icon: SparklesIcon, models: (s) => s.antigravity_models, setting: "antigravity_model", program: "Antigravity CLI", installed: (s) => s.antigravity_installed },
  { id: "opencode", label: "OpenCode", icon: TerminalIcon, models: (s) => s.opencode_models, setting: "opencode_model", program: "OpenCode", installed: (s) => s.opencode_installed },
];

function ModelList({ models, selected, onPick }: { models: api.ModelChoice[]; selected: string | null; onPick: (id: string) => void }) {
  return (
    <div className="mt-2 flex max-h-72 flex-col overflow-y-auto">
      {models.map((m) => {
        const on = m.id === selected;
        return (
          <button
            key={m.id}
            type="button"
            onClick={() => onPick(m.id)}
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
  );
}

/** Top-right chip: provider and model. The panel has a provider rail and that provider's models;
 *  picking a model switches to its provider. */
export function ModelPicker({
  settings,
  status,
  onModel,
  onNeedConnect,
}: {
  settings: api.Settings;
  status: api.StatusDto;
  onModel: (harness: Provider, id: string) => void;
  /** A model of a provider that isn't connected was picked: show that provider's card instead. */
  onNeedConnect: (id: Provider) => void;
}) {
  const [open, setOpen] = useState(false);
  const connected = (id: Provider) => !!settings.connected[id];
  const active = PROVIDERS.find((p) => p.id === settings.harness);
  const [provider, setProvider] = useState<Provider>(active?.id ?? "claude_code");
  const shown = PROVIDERS.find((p) => p.id === provider)!;
  const inUse = settings.harness === provider;
  const chipModel = active ? (active.models(status).find((m) => m.id === settings[active.setting])?.label ?? settings[active.setting]) : t("ai.command");
  const ChipIcon = active?.icon ?? AsteriskIcon;
  const ember = (id: Provider) => id === "claude_code" && "text-[var(--ember-orange)]";

  return (
    <Popover open={open} onOpenChange={(o) => { setOpen(o); if (o && active) setProvider(active.id); }}>
      <PopoverTrigger
        aria-label={t("subs.title")}
        className="flex items-center gap-1.5 rounded-lg bg-secondary py-1 pr-2 pl-2 text-xs transition-colors outline-none hover:bg-accent focus-visible:ring-3 focus-visible:ring-ring/40"
      >
        <ChipIcon className={cn("size-3.5", active && ember(active.id))} strokeWidth={2.5} />
        {active && <span className="font-medium">{active.label}</span>}
        <span className="text-muted-foreground">{active ? "· " : ""}{chipModel}</span>
        <ChevronDownIcon className="size-3.5 text-muted-foreground" />
      </PopoverTrigger>
      <PopoverContent align="end" className="w-80 flex-row gap-0 p-0">
        <nav className="flex flex-col gap-1 border-r p-1.5">
          {PROVIDERS.map((r) => (
            <button
              key={r.id}
              type="button"
              aria-label={r.label}
              title={r.label}
              onClick={() => setProvider(r.id)}
              className={cn(
                "relative grid size-9 place-items-center rounded-lg text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/40",
                provider === r.id && "bg-accent text-foreground",
              )}
            >
              <r.icon className={cn("size-4.5", provider === r.id && ember(r.id))} />
              {!connected(r.id) && <span title={t("providers.not_connected")} className="absolute top-1.5 right-1.5 size-1.5 rounded-full bg-muted-foreground/60" />}
            </button>
          ))}
        </nav>
        <div className="flex min-w-0 flex-1 flex-col gap-1 p-3">
          <div className="flex items-center gap-2">
            <span className="text-sm font-medium">{shown.label}</span>
            {inUse && <span className="rounded-full bg-[var(--ember-orange)]/15 px-2 py-0.5 text-[0.7rem] text-[var(--ember-orange)]">{t("subs.in_use")}</span>}
            {!connected(provider) && <span className="text-xs text-muted-foreground">· {t("providers.not_connected")}</span>}
            {!shown.installed(status) && <span className="text-xs text-muted-foreground">· {t("subs.not_installed")}</span>}
          </div>
          {!shown.installed(status) ? (
            <p className="text-xs text-muted-foreground">{t(`subs.${provider}_hint`)}</p>
          ) : (
            <>
              <span className="truncate text-xs text-muted-foreground">
                {(inUse && status.harness?.version) || shown.program}
              </span>
              {provider === "antigravity" && inUse && status.harness?.signed_in === false && (
                <p className="text-xs text-muted-foreground">{t("subs.antigravity_signin")}</p>
              )}
              {provider === "opencode" && <p className="text-xs text-muted-foreground">{t("subs.opencode_models")}</p>}
              <ModelList models={shown.models(status)} selected={inUse ? settings[shown.setting] : null} onPick={(id) => {
                  if (!connected(provider)) {
                    setOpen(false);
                    onNeedConnect(provider);
                  } else onModel(provider, id);
                }} />
            </>
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
