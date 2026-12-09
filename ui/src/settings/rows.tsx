// Every setting, declared once: its section, its strings (settings.row.<id>.title/.desc) and its control.
import { useEffect, useState, type ReactNode } from "react";
import { BotIcon, GaugeIcon, KeyboardIcon, MicIcon, SettingsIcon, WrenchIcon, PlayIcon, TriangleAlertIcon, type LucideIcon } from "lucide-react";
import * as api from "@/api";
import { toast } from "sonner";
import { t } from "@/i18n";
import { accelFrom } from "@/hotkey";
import { hotkeyKey, keySetBySystem } from "./keys";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { ProviderCard, type ProvidersState } from "@/ProviderCard";

export type SectionId = "general" | "ai" | "usage" | "voice" | "keyboard" | "advanced";

export const SECTIONS: { id: SectionId; icon: LucideIcon }[] = [
  { id: "general", icon: SettingsIcon },
  { id: "ai", icon: BotIcon },
  { id: "usage", icon: GaugeIcon },
  { id: "voice", icon: MicIcon },
  { id: "keyboard", icon: KeyboardIcon },
  { id: "advanced", icon: WrenchIcon },
];

export interface RowCtx {
  settings: api.Settings;
  status: api.StatusDto;
  /** Saves these keys at once, on top of the latest saved settings. */
  apply: (patch: Partial<api.Settings>) => Promise<void>;
  lists: { mics: string[]; tr: string[]; en: string[] };
  providers: ProvidersState;
}

export interface RowDef {
  id: string;
  section: SectionId;
  render: (ctx: RowCtx) => ReactNode;
  /** Spans the card (the provider cards) instead of title left, control right. */
  wide?: boolean;
  /** Shown only in developer mode. */
  devOnly?: boolean;
  /** A description that depends on the state (default: settings.row.<id>.desc). */
  desc?: (ctx: RowCtx) => string;
}

export const rowTitle = (id: string) => t(`settings.row.${id}.title`);
export const rowDesc = (id: string) => t(`settings.row.${id}.desc`);
/** What search looks through. */
export const rowText = (id: string) => `${rowTitle(id)} ${rowDesc(id)}`;

// Base UI selects need a non-empty value for "no choice".
const AUTO = "__auto";

interface Item { value: string; label: string }

function Choice({ value, items, onChange }: { value: string; items: Item[]; onChange: (v: string) => void }) {
  return (
    <Select value={value} items={items} onValueChange={(v) => v != null && onChange(v as string)}>
      <SelectTrigger size="sm" className="w-56">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {items.map((i) => (
          <SelectItem key={i.value} value={i.value}>
            {i.label}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

const langs = (): Item[] => [
  { value: AUTO, label: t("settings.auto") },
  { value: "tr", label: t("lang.tr") },
  { value: "en", label: t("lang.en") },
];
const asItems = (xs: string[]) => xs.map((x) => ({ value: x, label: x }));

/** The game name: saved on blur or Enter, not on every letter (a save can rebuild the AI). */
function GameInput({ ctx }: { ctx: RowCtx }) {
  const [draft, setDraft] = useState(ctx.settings.game);
  useEffect(() => setDraft(ctx.settings.game), [ctx.settings.game]);
  const commit = () => {
    const game = draft.trim();
    if (game !== ctx.settings.game) void ctx.apply({ game });
  };
  return (
    <Input
      className="h-8 w-56 text-sm"
      value={draft}
      placeholder={t("main.game_placeholder")}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => e.key === "Enter" && (e.currentTarget as HTMLInputElement).blur()}
    />
  );
}

/** Press the keys: the combination is a draft until Enter or leaving the box, then saved (a refused
 *  one shows the saved hotkey again). Tab and Shift+Tab move focus and never become the hotkey. */
function HotkeyInput({ ctx }: { ctx: RowCtx }) {
  if (keySetBySystem(ctx.status.hotkey)) return <SystemHotkey status={ctx.status.hotkey} />;
  return <HotkeyBox ctx={ctx} />;
}

/** Wayland: show the key the desktop holds, and open the desktop's own dialog to change it. */
function SystemHotkey({ status }: { status: api.HotkeyStatus }) {
  return (
    <div className="flex items-center gap-2">
      <span className={status.active ? "text-sm" : "text-sm text-destructive"}>{status.active ? status.accel : t("settings.hotkey_none")}</span>
      <Button variant="outline" size="sm" onClick={() => void api.configureHotkey().catch((e) => toast.error(String(e)))}>
        {t("settings.hotkey_change")}
      </Button>
    </div>
  );
}

function HotkeyBox({ ctx }: { ctx: RowCtx }) {
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    if (draft === null || draft === ctx.settings.hotkey) return setDraft(null);
    void ctx.apply({ hotkey: draft }).then(() => setDraft(null));
  };
  return (
    <Input
      className="h-8 w-56 text-sm"
      readOnly
      value={draft ?? ctx.settings.hotkey}
      placeholder={t("settings.hotkey_help")}
      onBlur={commit}
      onKeyDown={(e) => {
        const what = hotkeyKey(e);
        if (what === "pass") return;
        e.preventDefault();
        if (what === "commit") return (e.currentTarget as HTMLInputElement).blur();
        const accel = accelFrom(e);
        if (accel) setDraft(accel);
      }}
    />
  );
}

/** A multi-line text setting, saved when the box loses focus (not on every letter). */
function PromptBox({ value, placeholder, disabled, onCommit }: { value: string; placeholder: string; disabled?: boolean; onCommit: (v: string) => void }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  return (
    <textarea
      className="min-h-24 w-full resize-y rounded-lg border border-input bg-transparent px-3 py-2 text-sm outline-none placeholder:text-muted-foreground focus-visible:ring-3 focus-visible:ring-ring/40 disabled:opacity-50"
      value={draft}
      placeholder={placeholder}
      disabled={disabled}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => draft !== value && onCommit(draft)}
    />
  );
}

/** The extra prompt for the game set in General; empty removes it. */
function GamePrompt({ ctx }: { ctx: RowCtx }) {
  const game = ctx.settings.game.trim();
  const map = ctx.settings.prompt_per_game;
  return (
    <PromptBox
      value={game ? (map[game] ?? "") : ""}
      placeholder={game ? t("settings.row.prompt_game.placeholder", { game }) : t("settings.row.prompt_game.no_game")}
      disabled={!game}
      onCommit={(v) => {
        const next = { ...map };
        if (v.trim()) next[game] = v.trim();
        else delete next[game];
        void ctx.apply({ prompt_per_game: next });
      }}
    />
  );
}

function Toggle({ ctx, k }: { ctx: RowCtx; k: "start_with_computer" | "show_popup" | "keep_history" | "developer_mode" }) {
  return <Switch checked={ctx.settings[k]} onCheckedChange={(v) => void ctx.apply({ [k]: v })} />;
}

function Voice({ ctx, lang }: { ctx: RowCtx; lang: api.Lang }) {
  const key = lang === "tr" ? "voice_tr" : "voice_en";
  const value = ctx.settings[key];
  const list = ctx.lists[lang];
  return (
    <div className="flex items-center gap-1">
      <Button variant="ghost" size="icon-sm" aria-label={t("main.sample")} onClick={() => void api.saySample(lang, value)}>
        <PlayIcon />
      </Button>
      <Choice value={value} items={asItems(list.length ? list : [value])} onChange={(v) => void ctx.apply({ [key]: v })} />
    </div>
  );
}

/** Whisper small or base. Base mishears Turkish (in our test most Turkish questions came out
 *  wrong, English was perfect), so choosing it shows a caution unless the player speaks English only. */
function SpeechModel({ ctx }: { ctx: RowCtx }) {
  const s = ctx.settings;
  const caution = s.whisper_model === "base" && s.language !== "en";
  return (
    <div className="flex w-56 flex-col items-end gap-1.5">
      <Choice
        value={s.whisper_model}
        items={[
          { value: "small", label: t("settings.speech_model.small") },
          { value: "base", label: t("settings.speech_model.base") },
        ]}
        onChange={(v) => void ctx.apply({ whisper_model: v as api.Settings["whisper_model"] })}
      />
      {caution && (
        <p role="alert" className="flex gap-1.5 text-xs leading-snug text-[var(--ember-orange)]">
          <TriangleAlertIcon className="mt-px size-3.5 shrink-0" />
          {t("settings.speech_model.caution")}
        </p>
      )}
    </div>
  );
}

function Model({ ctx }: { ctx: RowCtx }) {
  const s = ctx.settings;
  const [key, models] =
    s.harness === "antigravity"
      ? (["antigravity_model", ctx.status.antigravity_models] as const)
      : s.harness === "opencode"
        ? (["opencode_model", ctx.status.opencode_models] as const)
        : (["claude_model", ctx.status.claude_models] as const);
  return <Choice value={s[key]} items={models.map((m) => ({ value: m.id, label: m.label }))} onChange={(v) => void ctx.apply({ [key]: v })} />;
}

export const ROWS: RowDef[] = [
  { id: "game", section: "general", render: (c) => <GameInput ctx={c} /> },
  {
    id: "ui_language",
    section: "general",
    render: (c) => <Choice value={c.settings.ui_language ?? AUTO} items={langs()} onChange={(v) => void c.apply({ ui_language: v === AUTO ? null : (v as api.Lang) })} />,
  },
  {
    id: "speech_language",
    section: "general",
    render: (c) => (
      <Choice
        value={c.settings.language === "auto" ? AUTO : c.settings.language}
        items={langs()}
        onChange={(v) => void c.apply({ language: v === AUTO ? "auto" : (v as api.Lang) })}
      />
    ),
  },
  { id: "start_with_computer", section: "general", render: (c) => <Toggle ctx={c} k="start_with_computer" /> },
  { id: "show_popup", section: "general", render: (c) => <Toggle ctx={c} k="show_popup" /> },
  { id: "keep_history", section: "general", render: (c) => <Toggle ctx={c} k="keep_history" /> },
  {
    id: "providers",
    section: "ai",
    wide: true,
    render: (c) => (
      <div className="flex flex-col gap-2">
        {c.providers.statuses.map((p) => (
          <ProviderCard
            key={p.id}
            p={p}
            live={c.providers.live[p.id]}
            inSettings
            inUse={c.settings.harness === p.id}
            onRefresh={() => void c.providers.refresh()}
            onFail={c.providers.fail}
          />
        ))}
      </div>
    ),
  },
  { id: "model", section: "ai", render: (c) => <Model ctx={c} /> },
  {
    id: "mic",
    section: "voice",
    render: (c) => (
      <Choice
        value={c.settings.input_device ?? AUTO}
        items={[{ value: AUTO, label: t("settings.mic_default") }, ...asItems(c.lists.mics)]}
        onChange={(v) => void c.apply({ input_device: v === AUTO ? null : v })}
      />
    ),
  },
  { id: "speech_model", section: "voice", render: (c) => <SpeechModel ctx={c} /> },
  { id: "voice_tr", section: "voice", render: (c) => <Voice ctx={c} lang="tr" /> },
  { id: "voice_en", section: "voice", render: (c) => <Voice ctx={c} lang="en" /> },
  {
    id: "hotkey",
    section: "keyboard",
    desc: (c) => (keySetBySystem(c.status.hotkey) ? t("settings.row.hotkey.desc_system") : rowDesc("hotkey")),
    render: (c) => <HotkeyInput ctx={c} />,
  },
  {
    id: "talk_mode",
    section: "keyboard",
    render: (c) => (
      <Choice
        value={c.settings.talk_mode}
        items={[
          { value: "hold", label: t("settings.mode_hold") },
          { value: "toggle", label: t("settings.mode_toggle") },
        ]}
        onChange={(v) => void c.apply({ talk_mode: v as api.Settings["talk_mode"] })}
      />
    ),
  },
  { id: "developer_mode", section: "advanced", render: (c) => <Toggle ctx={c} k="developer_mode" /> },
  {
    id: "prompt_base",
    section: "advanced",
    wide: true,
    devOnly: true,
    render: (c) => (
      <PromptBox
        value={c.settings.prompt_base ?? ""}
        placeholder={t("settings.row.prompt_base.placeholder")}
        onCommit={(v) => void c.apply({ prompt_base: v.trim() ? v.trim() : null })}
      />
    ),
  },
  { id: "prompt_game", section: "advanced", wide: true, devOnly: true, render: (c) => <GamePrompt ctx={c} /> },
  {
    id: "notes",
    section: "advanced",
    wide: true,
    devOnly: true,
    render: (c) => <PromptBox value={c.settings.notes} placeholder={t("settings.row.notes.placeholder")} onCommit={(v) => void c.apply({ notes: v.trim() })} />,
  },
];
