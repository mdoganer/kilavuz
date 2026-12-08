// Typed wrappers around the Rust commands and the one event stream.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Lang = "tr" | "en";
export type State = "idle" | "listening" | "thinking" | "speaking";

export interface Settings {
  version: number;
  language: "auto" | Lang;
  ui_language: Lang | null;
  game: string;
  notes: string;
  harness: Harness;
  claude_model: string;
  antigravity_model: string;
  opencode_model: string;
  history_turns: number;
  command_template: string[];
  capture: "cursor_monitor" | "primary";
  max_image_side: number;
  whisper_model: "small" | "base";
  voice_tr: string;
  voice_en: string;
  silence_seconds: number;
  max_record_seconds: number;
  input_device: string | null;
  developer_mode: boolean;
  models_dir: string | null;
  prompt_base: string | null;
  prompt_per_game: Record<string, string>;
  hotkey: string;
  talk_mode: "hold" | "toggle";
  show_popup: boolean;
  start_with_computer: boolean;
  keep_history: boolean;
  recent_games: string[];
  connected: Record<string, number>;
}

export type Harness = "claude_code" | "antigravity" | "opencode" | "command";
export const harnessName = (h: Harness): string =>
  ({ claude_code: "Claude Code", antigravity: "Antigravity CLI", opencode: "OpenCode", command: "" })[h];
export const activeModel = (s: Settings): string =>
  ({ claude_code: s.claude_model, antigravity: s.antigravity_model, opencode: s.opencode_model, command: "" })[s.harness];
export interface HarnessStatus { installed: boolean; program: string | null; version: string | null; signed_in: boolean | null }
export interface HotkeyStatus { active: boolean; backend: string; accel: string; error: string | null }
export interface ModelChoice { id: string; label: string }
export interface HistoryEntry { id: number; at: number; game: string; question: string; answer: string; model: string }
export interface UsageWindow { kind: string; used: number; resets_at: number; limited: boolean; group?: string | null }
export interface Usage { harness: string; windows: UsageWindow[]; read_at: number }
export interface TokenCount { input: number; output: number }
export interface TokenRow { harness: string; model: string; today: TokenCount; week: TokenCount }
export interface UsageReport { usage: Record<string, Usage>; tokens: TokenRow[] }
export type Readiness =
  | { kind: "ready" }
  | { kind: "models_missing"; detail: string[] }
  | { kind: "failed"; detail: string };

export interface StatusDto {
  state: State;
  readiness: Readiness;
  harness: HarnessStatus | null;
  hotkey: HotkeyStatus;
  ui_lang: Lang;
  models: ModelChoice[];
  /** The last limit reading of each provider, keyed by harness id. */
  usages: Record<string, Usage>;
  antigravity_installed: boolean;
  claude_models: ModelChoice[];
  antigravity_models: ModelChoice[];
  opencode_installed: boolean;
  opencode_models: ModelChoice[];
}

export interface UserError { code: string; detail?: string }
export type UiEvent =
  | { kind: "state"; state: State }
  | { kind: "level"; level: number }
  | { kind: "heard"; text: string }
  | { kind: "answer"; question: string; answer: string }
  | { kind: "error"; error: UserError }
  | { kind: "setup_needed" }
  | { kind: "download"; model: string; done: number; total: number }
  | { kind: "hotkey"; status: HotkeyStatus }
  | { kind: "harness"; status: HarnessStatus }
  | { kind: "readiness"; readiness: Readiness }
  | { kind: "settings"; settings: Settings }
  | { kind: "usage"; usage: Usage }
  | ({ kind: "provider"; id: ProviderId } & ProviderStep);

export type ProviderId = "claude_code" | "antigravity" | "opencode";
export type ProviderStep =
  | { step: "waiting" | "need_code" | "signed_in" | "cancelled" | "testing" }
  | { step: "url"; detail: string }
  | { step: "failed"; detail: string }
  | { step: "connected"; detail: string }
  | { step: "installing"; detail?: string }
  | { step: "installed" };
export interface ProviderDto {
  id: ProviderId;
  name: string;
  installed: boolean;
  version: string | null;
  signed_in: boolean | null;
  /** Unix seconds of the last passed test; null if not connected. */
  connected_at: number | null;
  install_url: string;
  /** Kılavuz can run this provider's official installer on this machine. */
  can_install: boolean;
}

export const getSettings = () => invoke<Settings>("get_settings");
export const saveSettings = (settings: Settings) => invoke<void>("save_settings", { settings });
export const getStatus = () => invoke<StatusDto>("get_status");
export const usageReport = () => invoke<UsageReport>("usage_report");
export const listMics = () => invoke<string[]>("list_mics");
export const listVoices = (lang: Lang) => invoke<string[]>("list_voices", { lang });
export const talk = (pressed: boolean) => invoke<void>("talk", { pressed });
export const stop = () => invoke<void>("stop");
export const askText = (question: string) => invoke<void>("ask_text", { question });
export const downloadModels = () => invoke<void>("download_models");
/** `voice`: play this voice instead of the saved one (the drawer's unsaved pick). */
export const saySample = (lang: Lang, voice?: string) => invoke<void>("say_sample", { lang, voice: voice ?? null });
export const validateHotkey = (hotkey: string) => invoke<string>("validate_hotkey", { hotkey });
export const configureHotkey = () => invoke<void>("configure_hotkey");

export function onEvent(cb: (e: UiEvent) => void): Promise<UnlistenFn> {
  return listen<UiEvent>("kilavuz://event", (msg) => cb(msg.payload));
}

export const listHistory = () => invoke<HistoryEntry[]>("list_history");
export const deleteHistory = (id: number) => invoke<void>("delete_history", { id });
export const clearHistory = () => invoke<void>("clear_history");

export const providerStatuses = () => invoke<ProviderDto[]>("provider_statuses");
/** Rejects with "not installed" or "not needed" (OpenCode). Progress comes as `provider` events. */
export const providerSignIn = (id: ProviderId) => invoke<void>("provider_sign_in", { id });
export const providerSubmitCode = (code: string) => invoke<void>("provider_submit_code", { code });
export const providerCancel = () => invoke<void>("provider_cancel");
export const providerTest = (id: ProviderId) => invoke<void>("provider_test", { id });
export const providerUse = (id: ProviderId) => invoke<void>("provider_use", { id });
/** Rejects with "already installed" or "already installing". Progress comes as `provider` events. */
export const providerInstall = (id: ProviderId) => invoke<void>("provider_install", { id });
/** Null if a terminal opened; otherwise the command for the user to copy. */
export const opencodeConnectTerminal = () => invoke<string | null>("opencode_connect_terminal");
