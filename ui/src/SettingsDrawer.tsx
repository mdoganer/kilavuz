// Settings in a bottom drawer: one form, saved as a whole.
import { useEffect, useState, type ReactNode } from "react";
import { toast } from "sonner";
import { PlayIcon } from "lucide-react";
import * as api from "@/api";
import { setLang, t } from "@/i18n";
import { accelFrom } from "@/hotkey";
import { Button } from "@/components/ui/button";
import { Drawer, DrawerContent, DrawerFooter, DrawerHeader, DrawerTitle } from "@/components/ui/drawer";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { Switch } from "@/components/ui/switch";
import { ProviderCard, useProviders } from "@/ProviderCard";

// Base UI selects need a non-empty value for "no choice".
const AUTO = "__auto";

interface Item { value: string; label: string }

/** Label on the left; every control in the same fixed column, then a slot for an optional
 *  button (empty on most rows) so all controls line up on both edges. */
function Field({ label, children, action, narrow }: { label: string; children: ReactNode; action?: ReactNode; narrow?: boolean }) {
  return (
    <div className="flex items-center gap-3">
      <Label className="min-w-0 flex-1 truncate font-normal text-muted-foreground">{label}</Label>
      <div className={narrow ? "flex shrink-0 items-center" : "flex w-52 shrink-0 items-center justify-end"}>{children}</div>
      <div className="flex w-7 shrink-0 justify-center">{action}</div>
    </div>
  );
}

function Choice({ value, items, onChange }: { value: string; items: Item[]; onChange: (v: string) => void }) {
  return (
    <Select value={value} items={items} onValueChange={(v) => v != null && onChange(v as string)}>
      <SelectTrigger size="sm" className="w-full">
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

function aiLine(status: api.StatusDto, s: api.Settings): string {
  const h = status.harness;
  if (!h) return t("ai.checking");
  if (s.harness === "command") return t("ai.command");
  const name = api.harnessName(s.harness);
  if (!h.installed) return t("ai.missing", { name });
  if (h.signed_in === false) return t("ai.signed_out", { name });
  return t("ai.ok", { name, model: api.activeModel(s) });
}

export function SettingsDrawer({
  open,
  onOpenChange,
  settings,
  status,
  onSaved,
  focusProvider,
  onStatus,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  settings: api.Settings;
  status: api.StatusDto;
  onSaved: () => Promise<void>;
  focusProvider?: api.ProviderId | null;
  onStatus?: () => void;
}) {
  const { statuses, live, refresh, fail } = useProviders(onStatus);
  const [draft, setDraft] = useState(settings);
  const [lists, setLists] = useState<{ mics: string[]; tr: string[]; en: string[] }>({ mics: [], tr: [], en: [] });
  const [saving, setSaving] = useState(false);

  // Start from the live settings each time the drawer opens.
  useEffect(() => {
    if (!open) return;
    setDraft(settings);
    void Promise.all([api.listMics(), api.listVoices("tr"), api.listVoices("en")]).then(([mics, tr, en]) => setLists({ mics, tr, en }));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  // "Use this" changes the saved harness; keep the unsaved copy in step so Save doesn't undo it.
  useEffect(() => {
    setDraft((d) => ({ ...d, harness: settings.harness }));
  }, [settings.harness]);

  // Opened from the model picker or the signed-out toast: bring that card into view.
  useEffect(() => {
    if (!open || !focusProvider) return;
    const id = setTimeout(() => document.getElementById(`provider-card-${focusProvider}`)?.scrollIntoView({ block: "center", behavior: "smooth" }), 400);
    return () => clearTimeout(id);
  }, [open, focusProvider, statuses.length]);

  const set = <K extends keyof api.Settings>(k: K, v: api.Settings[K]) => setDraft((d) => ({ ...d, [k]: v }));
  const asItems = (xs: string[]) => xs.map((x) => ({ value: x, label: x }));
  const langs: Item[] = [
    { value: AUTO, label: t("settings.auto") },
    { value: "tr", label: t("lang.tr") },
    { value: "en", label: t("lang.en") },
  ];

  const save = async () => {
    setSaving(true);
    try {
      const hotkey = await api.validateHotkey(draft.hotkey);
      // The tray may have changed the game while the drawer was open: start from the saved copy.
      const next: api.Settings = { ...(await api.getSettings()), ...draft, connected: (await api.getSettings()).connected, game: draft.game.trim(), hotkey };
      await api.saveSettings(next);
      if (next.ui_language) setLang(next.ui_language);
      await onSaved();
      toast.success(t("settings.saved"));
      onOpenChange(false);
    } catch (err) {
      toast.error(String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Drawer open={open} onOpenChange={onOpenChange}>
      <DrawerContent>
        <DrawerHeader className="pb-2">
          <DrawerTitle>{t("settings.title")}</DrawerTitle>
        </DrawerHeader>
        <div className="flex min-h-0 flex-col gap-3 overflow-y-auto px-4 pb-2 select-text">
          <Field label={t("settings.game")}>
            <Input
              className="h-7 w-full text-sm"
              value={draft.game}
              placeholder={t("main.game_placeholder")}
              onChange={(e) => set("game", e.target.value)}
            />
          </Field>
          <div className="flex flex-col gap-2">
            <span className="text-sm text-muted-foreground">{t("providers.title")}</span>
            {statuses.map((p) => (
              <ProviderCard key={p.id} p={p} live={live[p.id]} inSettings inUse={settings.harness === p.id} onRefresh={() => void refresh()} onFail={fail} />
            ))}
          </div>
          <Field label={t("main.ai")}>
            <span className="truncate text-sm">{aiLine(status, settings)}</span>
          </Field>
          <Field label={t("settings.model")}>
            {draft.harness === "antigravity" ? (
              <Choice value={draft.antigravity_model} items={status.antigravity_models.map((m) => ({ value: m.id, label: m.label }))} onChange={(v) => set("antigravity_model", v)} />
            ) : draft.harness === "opencode" ? (
              <Choice value={draft.opencode_model} items={status.opencode_models.map((m) => ({ value: m.id, label: m.label }))} onChange={(v) => set("opencode_model", v)} />
            ) : (
              <Choice value={draft.claude_model} items={status.claude_models.map((m) => ({ value: m.id, label: m.label }))} onChange={(v) => set("claude_model", v)} />
            )}
          </Field>

          <Separator />

          <Field label={t("settings.hotkey")}>
            <Input
              className="h-7 w-full text-sm"
              readOnly
              value={draft.hotkey}
              placeholder={t("settings.hotkey_help")}
              onKeyDown={(e) => {
                e.preventDefault();
                const accel = accelFrom(e);
                if (accel) set("hotkey", accel);
              }}
            />
          </Field>
          <Field label={t("settings.mode")}>
            <Choice
              value={draft.talk_mode}
              items={[
                { value: "hold", label: t("settings.mode_hold") },
                { value: "toggle", label: t("settings.mode_toggle") },
              ]}
              onChange={(v) => set("talk_mode", v as api.Settings["talk_mode"])}
            />
          </Field>
          <Field label={t("settings.mic")}>
            <Choice
              value={draft.input_device ?? AUTO}
              items={[{ value: AUTO, label: t("settings.mic_default") }, ...asItems(lists.mics)]}
              onChange={(v) => set("input_device", v === AUTO ? null : v)}
            />
          </Field>

          <Separator />

          <Field label={t("settings.voice_tr")}
            action={<Button variant="ghost" size="icon-sm" aria-label={t("main.sample")} onClick={() => void api.saySample("tr", draft.voice_tr)}><PlayIcon /></Button>}
          >
            <Choice value={draft.voice_tr} items={asItems(lists.tr.length ? lists.tr : [draft.voice_tr])} onChange={(v) => set("voice_tr", v)} />
          </Field>
          <Field label={t("settings.voice_en")}
            action={<Button variant="ghost" size="icon-sm" aria-label={t("main.sample")} onClick={() => void api.saySample("en", draft.voice_en)}><PlayIcon /></Button>}
          >
            <Choice value={draft.voice_en} items={asItems(lists.en.length ? lists.en : [draft.voice_en])} onChange={(v) => set("voice_en", v)} />
          </Field>
          <Field label={t("settings.speech_lang")}>
            <Choice value={draft.language === "auto" ? AUTO : draft.language} items={langs} onChange={(v) => set("language", v === AUTO ? "auto" : (v as api.Lang))} />
          </Field>
          <Field label={t("settings.ui_lang")}>
            <Choice value={draft.ui_language ?? AUTO} items={langs} onChange={(v) => set("ui_language", v === AUTO ? null : (v as api.Lang))} />
          </Field>

          <Separator />

          {(
            [
              ["start_with_computer", "settings.autostart"],
              ["show_popup", "settings.popup"],
              ["keep_history", "settings.history"],
              ["developer_mode", "settings.developer"],
            ] as const
          ).map(([k, label]) => (
            <Field key={k} label={t(label)} narrow>
              <Switch size="sm" checked={draft[k]} onCheckedChange={(v) => set(k, v)} />
            </Field>
          ))}
        </div>
        <DrawerFooter>
          <Button disabled={saving} onClick={() => void save()}>
            {t("settings.save")}
          </Button>
        </DrawerFooter>
      </DrawerContent>
    </Drawer>
  );
}
