// Small pure helpers for the settings page.

interface KeyLike { key: string; shiftKey: boolean; ctrlKey: boolean; altKey: boolean; metaKey: boolean }

/** What a key press in the hotkey box does: Tab and Shift+Tab move focus (they must never become a
 *  global shortcut), Enter saves the captured combination, anything else is captured as a draft. */
export function hotkeyKey(e: KeyLike): "pass" | "commit" | "capture" {
  if (e.key === "Tab" && !e.ctrlKey && !e.altKey && !e.metaKey) return "pass";
  if (e.key === "Enter" && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey) return "commit";
  return "capture";
}

/** Wraps an async function so calls run one at a time, in call order (a failed call does not stop
 *  the next). Settings saves go through this so two quick changes can't overwrite each other. */
export function serialize<A extends unknown[], R>(f: (...a: A) => Promise<R>): (...a: A) => Promise<R> {
  let last: Promise<unknown> = Promise.resolve();
  return (...a: A) => {
    const run = last.then(
      () => f(...a),
      () => f(...a),
    );
    last = run.catch(() => undefined);
    return run;
  };
}

/** On Wayland the desktop (KDE, GNOME) owns the hotkey: it is chosen in its own dialog, and a key
 *  typed into Kılavuz would be ignored there. */
export function keySetBySystem(status: { backend: string }): boolean {
  return status.backend === "portal";
}
