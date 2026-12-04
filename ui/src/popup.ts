// The answer popup: shows the last question and answer; a click hides it.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

interface PopupContent { question: string; answer: string; error: string | null }

const q = document.getElementById("q")!;
const a = document.getElementById("a")!;

void listen<PopupContent>("popup", ({ payload }) => {
  q.textContent = payload.question ? `“${payload.question}”` : "";
  a.textContent = payload.error ?? payload.answer;
  a.classList.toggle("error", payload.error !== null);
});

document.getElementById("popup")!.addEventListener("click", () => void invoke("hide_popup"));
