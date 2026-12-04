// Simple settings: one form, saved as a whole.
import * as api from "./api";
import { applyI18n, setLang, t } from "./i18n";

const view = () => document.getElementById("settings-view")!;
const form = () => document.getElementById("settings-form") as HTMLFormElement;

function options(select: HTMLSelectElement, items: { value: string; label: string }[], chosen: string): void {
  select.replaceChildren(
    ...items.map((i) => Object.assign(document.createElement("option"), { value: i.value, textContent: i.label, selected: i.value === chosen })),
  );
}

/** Turns a keydown into "Ctrl+Shift+G" (or null for a lone modifier). */
function accelFrom(e: KeyboardEvent): string | null {
  const named: Record<string, string> = { " ": "Space", Tab: "Tab", Insert: "Insert", Delete: "Delete", Home: "Home", End: "End", PageUp: "PageUp", PageDown: "PageDown", Pause: "Pause" };
  let key: string | null = null;
  if (/^Key[A-Z]$/.test(e.code)) key = e.code.slice(3);
  else if (/^Digit\d$/.test(e.code)) key = e.code.slice(5);
  else if (/^F\d{1,2}$/.test(e.key)) key = e.key;
  else key = named[e.key] ?? null;
  if (!key) return null;
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Win"].filter(Boolean);
  return [...mods, key].join("+");
}

let back: () => Promise<void> = async () => {};

export async function openSettings(settings: api.Settings, status: api.StatusDto, onBack: () => Promise<void>): Promise<void> {
  back = onBack;
  const f = form();
  const el = <T extends Element>(name: string) => f.elements.namedItem(name) as unknown as T;
  const [mics, voicesTr, voicesEn] = await Promise.all([api.listMics(), api.listVoices("tr"), api.listVoices("en")]);

  el<HTMLInputElement>("game").value = settings.game;
  el<HTMLInputElement>("hotkey").value = settings.hotkey;
  el<HTMLSelectElement>("talk_mode").value = settings.talk_mode;
  options(el("claude_model"), status.models.map((m) => ({ value: m.id, label: m.label })), settings.claude_model);
  options(el("voice_tr"), voicesTr.map((v) => ({ value: v, label: v })), settings.voice_tr);
  options(el("voice_en"), voicesEn.map((v) => ({ value: v, label: v })), settings.voice_en);
  el<HTMLSelectElement>("language").value = settings.language;
  options(el("input_device"), [{ value: "", label: t("settings.mic_default") }, ...mics.map((m) => ({ value: m, label: m }))], settings.input_device ?? "");
  el<HTMLSelectElement>("ui_language").value = settings.ui_language ?? "";
  el<HTMLInputElement>("start_with_computer").checked = settings.start_with_computer;
  el<HTMLInputElement>("show_popup").checked = settings.show_popup;
  el<HTMLInputElement>("developer_mode").checked = settings.developer_mode;
  document.getElementById("settings-msg")!.textContent = "";
  applyI18n(view());
  // applyI18n refills option labels from data-i18n, so the select values set above survive.
  view().hidden = false;

  f.onsubmit = async (e) => {
    e.preventDefault();
    const msg = document.getElementById("settings-msg")!;
    try {
      const hotkey = await api.validateHotkey(el<HTMLInputElement>("hotkey").value);
      const uiLang = el<HTMLSelectElement>("ui_language").value;
      // Start from the saved settings, not the copy from when the view opened: the tray may
      // have changed the game since.
      const next: api.Settings = {
        ...(await api.getSettings()),
        game: el<HTMLInputElement>("game").value.trim(),
        hotkey,
        talk_mode: el<HTMLSelectElement>("talk_mode").value as api.Settings["talk_mode"],
        claude_model: el<HTMLSelectElement>("claude_model").value || settings.claude_model,
        voice_tr: el<HTMLSelectElement>("voice_tr").value || settings.voice_tr,
        voice_en: el<HTMLSelectElement>("voice_en").value || settings.voice_en,
        language: el<HTMLSelectElement>("language").value as api.Settings["language"],
        input_device: el<HTMLSelectElement>("input_device").value || null,
        ui_language: uiLang ? (uiLang as api.Lang) : null,
        start_with_computer: el<HTMLInputElement>("start_with_computer").checked,
        show_popup: el<HTMLInputElement>("show_popup").checked,
        developer_mode: el<HTMLInputElement>("developer_mode").checked,
      };
      await api.saveSettings(next);
      settings = next;
      if (next.ui_language) setLang(next.ui_language);
      applyI18n();
      msg.className = "msg ok";
      msg.textContent = t("settings.saved");
    } catch (err) {
      msg.className = "msg bad";
      msg.textContent = String(err);
    }
  };
}

const hotkeyInput = () => form().elements.namedItem("hotkey") as HTMLInputElement;
hotkeyInput().addEventListener("keydown", (e) => {
  e.preventDefault();
  const accel = accelFrom(e);
  if (accel) hotkeyInput().value = accel;
});

document.getElementById("settings-back")!.addEventListener("click", () => {
  view().hidden = true;
  void back();
});
