// One card per AI provider (Claude Code, Antigravity, OpenCode): its state, and the one action
// that moves it forward. Shared by the Connect screen and the settings drawer.
import { useCallback, useEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { AsteriskIcon, CheckIcon, SparklesIcon, TerminalIcon } from "lucide-react";
import * as api from "@/api";
import { t } from "@/i18n";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

/** The latest step of a running sign-in or test, plus what the card needs to remember about it. */
export type Live = api.ProviderStep & { url?: string; during?: "signin" | "test" };

export type CardView =
  | { kind: "not_installed" }
  | { kind: "signed_out" }
  | { kind: "signing_in"; url?: string; needCode: boolean }
  | { kind: "signed_in" }
  | { kind: "testing" }
  | { kind: "connected"; answer?: string }
  | { kind: "failed"; detail: string; during: "signin" | "test" };

/** DTO + live step -> which line and buttons to show. A running step wins over the saved state. */
export function cardView(p: api.ProviderDto, live: Live | undefined): CardView {
  if (live) {
    switch (live.step) {
      case "waiting":
      case "url":
        return { kind: "signing_in", url: live.url, needCode: false };
      case "need_code":
        return { kind: "signing_in", url: live.url, needCode: true };
      case "testing":
        return { kind: "testing" };
      case "signed_in":
        return { kind: "signed_in" };
      case "connected":
        return { kind: "connected", answer: live.detail };
      case "failed":
        return { kind: "failed", detail: live.detail, during: live.during ?? "signin" };
      case "cancelled":
        break; // back to the saved state
    }
  }
  if (!p.installed) return { kind: "not_installed" };
  if (p.connected_at != null) return { kind: "connected" };
  // OpenCode has no sign-in of its own: unknown counts as ready.
  if (p.id === "opencode" ? p.signed_in !== false : p.signed_in === true) return { kind: "signed_in" };
  return { kind: "signed_out" };
}

export interface ProvidersState {
  statuses: api.ProviderDto[];
  live: Partial<Record<api.ProviderId, Live>>;
  refresh: () => Promise<void>;
}

/** Statuses and live steps for the cards. Re-fetches on window focus (also the main status, for
 *  OpenCode's model list) and after every terminal step. `onStatus` is that main-status refresh. */
export function useProviders(onStatus?: () => void): ProvidersState {
  const [statuses, setStatuses] = useState<api.ProviderDto[]>([]);
  const [live, setLive] = useState<Partial<Record<api.ProviderId, Live>>>({});
  const liveRef = useRef(live);
  liveRef.current = live;
  const statusRef = useRef(onStatus);
  statusRef.current = onStatus;

  const refresh = useCallback(async () => {
    try {
      setStatuses(await api.providerStatuses());
    } catch {
      /* keep the last list */
    }
  }, []);

  useEffect(() => {
    void refresh();
    const onFocus = () => {
      void refresh();
      statusRef.current?.();
    };
    window.addEventListener("focus", onFocus);
    const unlisten = api.onEvent((e) => {
      if (e.kind !== "provider") return;
      const { id, kind: _kind, ...step } = e;
      const s = step as api.ProviderStep;
      const prev = liveRef.current[id];
      // A cancel, or a sign-in timing out, is not an error: back to the saved state.
      const quiet = s.step === "cancelled" || (s.step === "failed" && s.detail === "timed out" && prev?.during !== "test");
      setLive((l) => {
        const next = { ...l };
        if (quiet) {
          delete next[id];
          return next;
        }
        const during = s.step === "testing" ? "test" : s.step === "waiting" || s.step === "url" || s.step === "need_code" ? "signin" : (prev?.during ?? "signin");
        const url = s.step === "url" ? s.detail : prev?.url;
        next[id] = { ...s, url, during } as Live;
        return next;
      });
      if (["signed_in", "connected", "failed", "cancelled"].includes(s.step)) {
        void refresh().then(() => {
          // A test that failed because the tool is signed out goes back to "Not signed in".
          if (s.step === "failed" && prev?.during === "test") {
            void api.providerStatuses().then((list) => {
              const p = list.find((x) => x.id === id);
              if (p && p.installed && p.signed_in === false) {
                setLive((l) => {
                  const next = { ...l };
                  delete next[id];
                  return next;
                });
              }
            });
          }
        });
        statusRef.current?.();
      }
    });
    return () => {
      window.removeEventListener("focus", onFocus);
      void unlisten.then((u) => u());
    };
  }, [refresh]);

  return { statuses, live, refresh };
}

const ICONS = { claude_code: AsteriskIcon, antigravity: SparklesIcon, opencode: TerminalIcon } as const;
const CODE_SECONDS = 60;

function Countdown({ seconds }: { seconds: number }) {
  return <span className="tabular-nums text-xs text-muted-foreground">{t("providers.seconds_left", { n: seconds })}</span>;
}

export function ProviderCard({
  p,
  live,
  inSettings,
  inUse,
  onRefresh,
}: {
  p: api.ProviderDto;
  live: Live | undefined;
  inSettings: boolean;
  inUse?: boolean;
  onRefresh?: () => void;
}) {
  const view = cardView(p, live);
  const Icon = ICONS[p.id];
  const [code, setCode] = useState("");
  const [left, setLeft] = useState(CODE_SECONDS);
  const [cmd, setCmd] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [busy, setBusy] = useState(false);
  const askingCode = view.kind === "signing_in" && view.needCode;

  // Antigravity's code is good for a minute from the moment it is asked for.
  useEffect(() => {
    if (!askingCode) return;
    setLeft(CODE_SECONDS);
    const id = setInterval(() => setLeft((n) => Math.max(0, n - 1)), 1000);
    return () => clearInterval(id);
  }, [askingCode]);
  useEffect(() => {
    if (view.kind !== "signing_in") setCode("");
  }, [view.kind]);

  const run = (f: () => Promise<unknown>) => {
    setBusy(true);
    f()
      .catch(() => undefined)
      .finally(() => setBusy(false));
  };
  const signIn = () => run(() => api.providerSignIn(p.id));
  const test = () => run(() => api.providerTest(p.id));
  const name = p.name;

  let line: string;
  let buttons: React.ReactNode = null;
  let extra: React.ReactNode = null;
  switch (view.kind) {
    case "not_installed":
      line = t("providers.not_installed");
      buttons = (
        <>
          <Button size="sm" onClick={() => void openUrl(p.install_url)}>{t("providers.install")}</Button>
          <Button size="sm" variant="ghost" onClick={() => onRefresh?.()}>{t("providers.check_again")}</Button>
        </>
      );
      break;
    case "signed_out":
      line = t("providers.signed_out");
      buttons = (
        <Button size="sm" disabled={busy} onClick={signIn}>
          {t(p.id === "antigravity" ? "providers.sign_in_google" : "providers.sign_in")}
        </Button>
      );
      break;
    case "signing_in": {
      const agy = p.id === "antigravity";
      line = agy ? t("providers.paste_code") : t("providers.waiting_browser");
      const expired = askingCode && left === 0;
      if (agy && !expired) {
        extra = (
          <div className="flex items-center gap-2">
            <Input
              className="h-7 flex-1 text-sm"
              value={code}
              placeholder={t("providers.code_placeholder")}
              onChange={(e) => setCode(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && code.trim() && run(() => api.providerSubmitCode(code.trim()))}
            />
            {askingCode && <Countdown seconds={left} />}
          </div>
        );
      }
      buttons = (
        <>
          {agy && !expired && (
            <Button size="sm" disabled={busy || !code.trim()} onClick={() => run(() => api.providerSubmitCode(code.trim()))}>
              {t("providers.continue")}
            </Button>
          )}
          {expired && <Button size="sm" onClick={signIn}>{t("providers.try_again")}</Button>}
          {view.url && !expired && (
            <Button size="sm" variant="ghost" onClick={() => void openUrl(view.url!)}>{t("providers.open_again")}</Button>
          )}
          <Button size="sm" variant="ghost" onClick={() => void api.providerCancel()}>{t("providers.cancel")}</Button>
        </>
      );
      break;
    }
    case "signed_in":
      line = p.id === "opencode" ? t("providers.ready") : t("providers.signed_in");
      buttons = <Button size="sm" disabled={busy} onClick={test}>{t("providers.test")}</Button>;
      break;
    case "testing":
      line = t("providers.testing");
      break;
    case "connected":
      line = t("providers.connected");
      extra = view.answer ? <p className="line-clamp-3 text-xs text-muted-foreground">{view.answer}</p> : null;
      buttons =
        inSettings && !inUse ? (
          <Button size="sm" variant="secondary" disabled={busy} onClick={() => run(() => api.providerUse(p.id))}>{t("providers.use")}</Button>
        ) : inSettings ? (
          <span className="text-xs text-[var(--ember-orange)]">{t("providers.in_use")}</span>
        ) : null;
      break;
    case "failed":
      line = t("providers.failed");
      extra = view.detail ? <p className="text-xs break-words text-muted-foreground">{view.detail}</p> : null;
      buttons = (
        <Button size="sm" disabled={busy} onClick={view.during === "test" ? test : signIn}>{t("providers.try_again")}</Button>
      );
      break;
  }

  return (
    <div id={`provider-card-${p.id}`} className="flex flex-col gap-2 rounded-xl border bg-card/50 p-3">
      <div className="flex items-center gap-2">
        <Icon className={cn("size-4 shrink-0", p.id === "claude_code" && "text-[var(--ember-orange)]")} strokeWidth={2} />
        <span className="text-sm font-medium">{name}</span>
        {p.version && p.installed && <span className="truncate text-xs text-muted-foreground">{p.version}</span>}
        {view.kind === "connected" && <CheckIcon className="ml-auto size-4 text-[var(--ember-orange)]" strokeWidth={3} />}
      </div>
      <p className="text-xs text-muted-foreground">{line}</p>
      {extra}
      {(buttons || (p.id === "opencode" && p.installed)) && (
        <div className="flex flex-wrap items-center gap-2">
          {buttons}
          {p.id === "opencode" && p.installed && (
            <Button
              size="sm"
              variant="link"
              className="px-1"
              onClick={() =>
                void api
                  .opencodeConnectTerminal()
                  .then(setCmd)
                  .catch(() => undefined)
              }
            >
              {t("providers.connect_provider")}
            </Button>
          )}
        </div>
      )}
      {cmd && (
        <div className="flex flex-col gap-1 text-xs text-muted-foreground">
          <span>{t("providers.copy_hint")}</span>
          <div className="flex items-center gap-2">
            <code className="min-w-0 flex-1 truncate rounded bg-secondary px-2 py-1 select-text">{cmd}</code>
            <Button
              size="sm"
              variant="ghost"
              onClick={() =>
                void navigator.clipboard.writeText(cmd).then(() => {
                  setCopied(true);
                  setTimeout(() => setCopied(false), 1500);
                })
              }
            >
              {copied ? t("providers.copied") : t("providers.copy")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
