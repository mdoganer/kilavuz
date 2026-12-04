// Main window: status, game, AI, voice, last answer, Talk button, banners.
import * as api from "./api";
import { applyI18n, getLang, setLang, t } from "./i18n";
import { openSettings } from "./settings-view";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

let settings: api.Settings;
let status: api.StatusDto;
let state: api.State = "idle";

function errorText(e: api.UserError): string {
  return t(`error.${e.code}`, { detail: e.detail ?? "" });
}

function renderState(): void {
  $("dot").className = `dot ${state}`;
  $("state-text").textContent = t(`state.${state}`);
  const key = status.hotkey.accel || settings.hotkey;
  $("hint").textContent = status.hotkey.active ? t(settings.talk_mode === "hold" ? "hint.hold" : "hint.toggle", { key }) : "";
  const talk = $<HTMLButtonElement>("talk");
  talk.disabled = state === "thinking";
  if (state === "idle") talk.textContent = t(settings.talk_mode === "hold" ? "main.talk" : "main.talk_toggle");
  else if (state === "listening") talk.textContent = t(settings.talk_mode === "hold" ? "main.talk" : "main.send");
  else if (state === "thinking") talk.textContent = t("state.thinking");
  else talk.textContent = t("tray.stop");
}

function renderHotkey(): void {
  const h = status.hotkey;
  $("banner-hotkey").hidden = h.active || h.backend === "none";
  $("hotkey-reason").textContent = h.error ?? t("banner.hotkey_unknown");
}

function renderReadiness(): void {
  const r = status.readiness;
  $("banner-models").hidden = r.kind !== "models_missing";
  $("banner-failed").hidden = r.kind !== "failed";
  if (r.kind === "failed") $("failed-reason").textContent = r.detail;
}

function renderAi(): void {
  const h = status.harness;
  const el = $("ai-line");
  if (!h) el.textContent = t("ai.checking");
  else if (settings.harness === "command") el.textContent = t("ai.command");
  else if (!h.installed) el.textContent = t("ai.missing");
  else if (h.signed_in === false) el.textContent = t("ai.signed_out");
  else el.textContent = t("ai.ok", { name: "Claude Code", model: settings.claude_model });
  el.classList.toggle("bad", !!h && (!h.installed || h.signed_in === false));
}

function renderGames(): void {
  const list = $("games");
  list.replaceChildren(...settings.recent_games.map((g) => Object.assign(document.createElement("option"), { value: g })));
  $<HTMLInputElement>("game").value = settings.game;
}

async function renderVoices(): Promise<void> {
  const lang = getLang();
  const voices = await api.listVoices(lang);
  const chosen = lang === "tr" ? settings.voice_tr : settings.voice_en;
  $<HTMLSelectElement>("voice").replaceChildren(
    ...voices.map((v) => Object.assign(document.createElement("option"), { value: v, textContent: v, selected: v === chosen })),
  );
}

export async function refresh(): Promise<void> {
  [settings, status] = await Promise.all([api.getSettings(), api.getStatus()]);
  state = status.state;
  setLang(settings.ui_language ?? status.ui_lang);
  applyI18n();
  renderState();
  renderHotkey();
  renderReadiness();
  renderAi();
  renderGames();
  await renderVoices();
}

function onEvent(e: api.UiEvent): void {
  switch (e.kind) {
    case "state":
      state = e.state;
      renderState();
      break;
    case "heard":
      $("last-q").textContent = `“${e.text}”`;
      $("last-a").textContent = "";
      break;
    case "answer":
      $("last-q").textContent = `“${e.question}”`;
      $("last-a").textContent = e.answer;
      break;
    case "error":
      $("last-a").textContent = errorText(e.error);
      break;
    case "setup_needed":
      $("banner-models").hidden = false;
      $("models-text").textContent = t("banner.setup");
      break;
    case "download": {
      const p = $<HTMLProgressElement>("dl-progress");
      p.hidden = false;
      p.value = e.total ? e.done / e.total : 0;
      $("models-text").textContent = t("banner.downloading", { model: e.model, pct: Math.floor(p.value * 100) });
      break;
    }
    case "readiness":
      // The download finished (or failed): show the outcome and allow another try.
      status.readiness = e.readiness;
      $<HTMLButtonElement>("download").disabled = false;
      $("dl-progress").hidden = true;
      $("models-text").textContent = t("banner.models");
      renderReadiness();
      break;
    case "settings":
      settings = e.settings;
      renderGames();
      renderState();
      renderAi();
      break;
    case "hotkey":
      status.hotkey = e.status;
      renderHotkey();
      renderState();
      break;
    case "harness":
      status.harness = e.status;
      renderAi();
      break;
  }
}

async function saveField(change: Partial<api.Settings>): Promise<void> {
  settings = { ...(await api.getSettings()), ...change };
  await api.saveSettings(settings);
  settings = await api.getSettings();
  renderGames();
}

function wire(): void {
  const talk = $("talk");
  let holding = false;
  talk.addEventListener("pointerdown", () => {
    if (state === "speaking") {
      void api.stop();
      return;
    }
    holding = true;
    void api.talk(true);
  });
  const release = () => {
    if (holding) void api.talk(false);
    holding = false;
  };
  talk.addEventListener("pointerup", release);
  talk.addEventListener("pointerleave", release);

  $<HTMLInputElement>("game").addEventListener("change", (e) => void saveField({ game: (e.target as HTMLInputElement).value.trim() }));
  $<HTMLSelectElement>("voice").addEventListener("change", (e) => {
    const v = (e.target as HTMLSelectElement).value;
    void saveField(getLang() === "tr" ? { voice_tr: v } : { voice_en: v });
  });
  $("sample").addEventListener("click", () => void api.saySample(getLang()));
  $("download").addEventListener("click", () => {
    $<HTMLButtonElement>("download").disabled = true;
    void api.downloadModels();
  });
  $<HTMLInputElement>("ask").addEventListener("keydown", (e) => {
    const input = e.target as HTMLInputElement;
    if (e.key === "Enter" && input.value.trim()) {
      void api.askText(input.value.trim());
      input.value = "";
    }
  });
  $("open-settings").addEventListener("click", () => {
    $("main-view").hidden = true;
    void openSettings(settings, status, async () => {
      $("main-view").hidden = false;
      await refresh();
    });
  });
}

wire();
void api.onEvent(onEvent);
void refresh();
