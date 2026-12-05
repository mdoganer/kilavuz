// Main window: status, the last exchange, and a composer with the talk button. Everything
// else lives in the settings drawer; errors and confirmations are toasts.
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { ArrowUpIcon, HistoryIcon, SettingsIcon } from "lucide-react";
import * as api from "@/api";
import { setLang, t } from "@/i18n";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { Toaster } from "@/components/ui/sonner";
import { GameField } from "@/GameField";
import { HistoryDrawer } from "@/HistoryDrawer";
import { ConnectScreen } from "@/ConnectScreen";
import { SettingsPage } from "@/settings/SettingsPage";
import { ModelPicker, UsageRing, type Provider } from "@/Subscriptions";
import { SpectrumButton, levelToAmp } from "@/SpectrumButton";
import { cn } from "@/lib/utils";

interface Exchange { question: string; answer: string; error: boolean }
interface Download { model: string; pct: number }

function errorText(e: api.UserError): string {
  return t(`error.${e.code}`, { detail: e.detail ?? "" });
}

function harnessProblem(h: api.HarnessStatus | null, s: api.Settings): string | null {
  if (!h || s.harness === "command") return null;
  const name = api.harnessName(s.harness);
  if (!h.installed) return t("ai.missing", { name });
  if (h.signed_in === false) return t("ai.signed_out", { name });
  return null;
}

export function App() {
  const [settings, setSettings] = useState<api.Settings | null>(null);
  const [status, setStatus] = useState<api.StatusDto | null>(null);
  const [state, setState] = useState<api.State>("idle");
  const [last, setLast] = useState<Exchange | null>(null);
  const [download, setDownload] = useState<Download | null>(null);
  const [downloading, setDownloading] = useState(false);
  const [question, setQuestion] = useState("");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [historyVersion, setHistoryVersion] = useState(0);
  // Decided once, when the settings first load: the Connect screen stays up until dismissed.
  const [connectOpen, setConnectOpen] = useState<boolean | null>(null);
  const [focusProvider, setFocusProvider] = useState<api.ProviderId | null>(null);
  const [, setLangTick] = useState(0);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const holding = useRef(false);
  const level = useRef(0);

  // Refreshes can overlap (several quick settings changes): only the newest one is applied.
  const refreshSeq = useRef(0);
  const refresh = useCallback(async () => {
    const seq = ++refreshSeq.current;
    const [s, st] = await Promise.all([api.getSettings(), api.getStatus()]);
    if (seq !== refreshSeq.current) return;
    setLang(s.ui_language ?? st.ui_lang);
    setLangTick((n) => n + 1);
    setSettings(s);
    setStatus(st);
    setState(st.state);
    setConnectOpen((open) => open ?? (Object.keys(s.connected).length === 0 && s.harness !== "command"));
  }, []);
  // A settings change was saved: show it at once, without waiting for the status refresh.
  const applied = useCallback((s: api.Settings) => {
    refreshSeq.current++; // an older refresh still in flight must not show the previous values
    setSettings(s);
    if (s.ui_language) setLang(s.ui_language);
    setLangTick((n) => n + 1);
  }, []);
  // Just the status (OpenCode's model list, install state), without touching anything else.
  const refreshStatus = useCallback(() => void api.getStatus().then(setStatus).catch(() => undefined), []);
  const openProvider = useCallback((id: api.ProviderId) => {
    setFocusProvider(id);
    setSettingsOpen(true);
  }, []);

  useEffect(() => {
    void refresh();
    const unlisten = api.onEvent((e) => {
      switch (e.kind) {
        case "state":
          setState(e.state);
          if (e.state !== "listening") level.current = 0;
          break;
        case "level":
          level.current = levelToAmp(e.level);
          break;
        case "heard":
          setLast({ question: e.text, answer: "", error: false });
          break;
        case "answer":
          setLast({ question: e.question, answer: e.answer, error: false });
          setHistoryVersion((v) => v + 1);
          break;
        case "error": {
          // Signed out mid-game: the same Sign in action as the signed-out toast.
          const harness = settingsRef.current?.harness;
          const id = e.error.code === "not_signed_in" && harness && harness !== "command" ? harness : null;
          toast.error(errorText(e.error), id ? { action: { label: t("ai.sign_in"), onClick: () => openProvider(id) } } : undefined);
          setLast((l) => (l && !l.answer ? { ...l, answer: errorText(e.error), error: true } : l));
          break;
        }
        case "setup_needed":
          toast.warning(t("banner.setup"));
          setStatus((st) => (st && st.readiness.kind === "ready" ? { ...st, readiness: { kind: "models_missing", detail: [] } } : st));
          break;
        case "download":
          setDownload({ model: e.model, pct: e.total ? Math.floor((e.done / e.total) * 100) : 0 });
          break;
        case "readiness":
          setDownloading(false);
          setDownload(null);
          setStatus((st) => (st ? { ...st, readiness: e.readiness } : st));
          if (e.readiness.kind === "failed") toast.error(`${t("banner.failed")} ${e.readiness.detail}`);
          break;
        case "settings":
          setSettings(e.settings);
          break;
        case "hotkey":
          setStatus((st) => (st ? { ...st, hotkey: e.status } : st));
          if (!e.status.active && e.status.backend !== "none")
            toast.warning(
              `${t("banner.hotkey")} ${e.status.error ?? t("banner.hotkey_unknown")}`,
              e.status.backend === "portal"
                ? { id: "hotkey", action: { label: t("settings.hotkey_change"), onClick: () => void api.configureHotkey().catch((err) => toast.error(String(err))) } }
                : { id: "hotkey" },
            );
          else if (e.status.active) toast.dismiss("hotkey");
          break;
        case "harness":
          setStatus((st) => (st ? { ...st, harness: e.status } : st));
          break;
        case "usage":
          setStatus((st) => (st ? { ...st, usages: { ...st.usages, [e.usage.harness]: e.usage } } : st));
          break;
      }
    });
    return () => void unlisten.then((u) => u());
  }, [refresh, openProvider]);

  // A broken AI tool is worth one toast, not a permanent banner.
  const problem = settings && status ? harnessProblem(status.harness, settings) : null;
  const signedOutId = settings && status?.harness?.installed && status.harness.signed_in === false && settings.harness !== "command" ? settings.harness : null;
  useEffect(() => {
    // Signed in again (from a card): the old "signed out" toast no longer holds.
    if (!problem) return void toast.dismiss("harness");
    toast.error(problem, {
      id: "harness",
      action: signedOutId ? { label: t("ai.sign_in"), onClick: () => openProvider(signedOutId) } : undefined,
    });
  }, [problem, signedOutId, openProvider]);

  if (!settings || !status) return <div className="h-dvh bg-background" />;

  const hold = settings.talk_mode === "hold";
  const key = status.hotkey.accel || settings.hotkey;
  const needsModels = status.readiness.kind === "models_missing";

  const pressTalk = () => {
    if (state === "speaking") return void api.stop();
    holding.current = true;
    void api.talk(true);
  };
  const releaseTalk = () => {
    if (holding.current) void api.talk(false);
    holding.current = false;
  };
  const saveModel = async (harness: Provider, id: string) => {
    // Start from the saved settings so nothing changed elsewhere is overwritten.
    const key = ({ claude_code: "claude_model", antigravity: "antigravity_model", opencode: "opencode_model" } as const)[harness];
    const next = { ...(await api.getSettings()), harness, [key]: id };
    await api.saveSettings(next);
    setSettings(await api.getSettings());
  };
  const send = () => {
    const q = question.trim();
    if (!q) return;
    void api.askText(q);
    setQuestion("");
  };

  if (settingsOpen)
    return (
      <div className="ambient flex h-dvh flex-col text-foreground" data-state={state}>
        <SettingsPage
          settings={settings}
          status={status}
          onBack={() => {
            setSettingsOpen(false);
            setFocusProvider(null);
          }}
          onApplied={applied}
          onSaved={refresh}
          onStatus={refreshStatus}
          focusSection={focusProvider ? "ai" : undefined}
          focusProvider={focusProvider}
        />
        <HistoryDrawer open={historyOpen} onOpenChange={setHistoryOpen} keepHistory={settings.keep_history} version={historyVersion} />
        <Toaster position="top-center" theme="dark" />
      </div>
    );

  return (
    <div className="ambient flex h-dvh flex-col text-foreground" data-state={state}>
      <header className="flex items-center gap-2 px-4 pt-3 pb-2">
        <GameField game={settings.game} onSaved={setSettings} />
        <div className="ml-auto" />
        <ModelPicker settings={settings} status={status} onModel={(h, id) => void saveModel(h, id)} onNeedConnect={openProvider} />
        <Button variant="ghost" size="icon-sm" aria-label={t("history.title")} onClick={() => setHistoryOpen(true)}>
          <HistoryIcon strokeWidth={1.75} />
        </Button>
        <Button variant="ghost" size="icon-sm" aria-label={t("main.settings")} onClick={() => setSettingsOpen(true)}>
          <SettingsIcon strokeWidth={1.75} />
        </Button>
      </header>

      <main className="mx-auto flex min-h-0 w-full max-w-xl flex-1 flex-col px-4">
        {needsModels ? (
          <div className="m-auto flex w-full max-w-xs flex-col items-center gap-3 text-center">
            <p className="text-sm text-muted-foreground">
              {download ? t("banner.downloading", { model: download.model, pct: download.pct }) : t("banner.models")}
            </p>
            {download ? (
              <Progress value={download.pct} className="w-full" />
            ) : (
              <Button
                disabled={downloading}
                onClick={() => {
                  setDownloading(true);
                  void api.downloadModels();
                }}
              >
                {t("banner.download")}
              </Button>
            )}
          </div>
        ) : connectOpen ? (
          <ConnectScreen onDone={() => setConnectOpen(false)} onStatus={refreshStatus} />
        ) : (
          <>
            {last && (
              <div className="flex max-h-[34%] shrink-0 flex-col gap-1.5 overflow-y-auto pt-1 pb-2">
                <p className="border-l-2 border-[var(--ember-orange)] pl-2.5 text-sm text-muted-foreground">{last.question}</p>
                {last.answer ? (
                  <p className={cn("text-[0.95rem] leading-relaxed whitespace-pre-wrap", last.error && "text-destructive")}>{last.answer}</p>
                ) : (
                  <div className="h-4 w-24 animate-pulse rounded bg-muted" />
                )}
              </div>
            )}
            <div className="flex min-h-0 flex-1 flex-col items-center justify-center">
              <SpectrumButton
                state={state}
                level={level}
                label={state === "speaking" ? t("tray.stop") : t(hold ? "main.talk" : "main.talk_toggle")}
                disabled={state === "thinking"}
                onPress={pressTalk}
                onRelease={releaseTalk}
              />
              <p className="-mt-3 text-sm font-medium">
                {state === "idle" ? t(hold ? "main.talk" : "main.talk_toggle") : state === "speaking" ? t("tray.stop") : t(`state.${state}`)}
              </p>
              <div className="mt-1.5 h-5">
                {status.hotkey.active && (
                  <kbd
                    title={t(hold ? "hint.hold" : "hint.toggle", { key })}
                    className="rounded-md border bg-secondary/60 px-1.5 py-0.5 font-sans text-[0.7rem] tracking-wide text-muted-foreground"
                  >
                    {key}
                  </kbd>
                )}
              </div>
            </div>
          </>
        )}
      </main>

      <footer className="mx-auto w-full max-w-[54rem] px-3 pb-3">
        <div className="flex items-center gap-2 rounded-2xl border bg-card/70 p-1.5 pl-3 backdrop-blur-md focus-within:ring-3 focus-within:ring-ring/30">
          <input
            value={question}
            onChange={(e) => setQuestion(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && send()}
            placeholder={t("main.ask")}
            className="h-8 min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-muted-foreground"
          />
          {settings.harness !== "command" && <UsageRing settings={settings} status={status} />}
          <Button
            size="icon"
            className="rounded-full bg-ember text-white hover:opacity-90 disabled:bg-none disabled:bg-secondary disabled:text-muted-foreground"
            aria-label={t("main.send")}
            disabled={!question.trim()}
            onClick={send}
          >
            <ArrowUpIcon />
          </Button>
        </div>
      </footer>

      <HistoryDrawer open={historyOpen} onOpenChange={setHistoryOpen} keepHistory={settings.keep_history} version={historyVersion} />
      <Toaster position="top-center" theme="dark" />
    </div>
  );
}
