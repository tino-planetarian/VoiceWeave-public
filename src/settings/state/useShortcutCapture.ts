import { useRef } from "react";
import { captureShortcut } from "../../shared/commands";
import { useAppEvent, type ShortcutName } from "../../shared/events";
import { activeShortcuts, withShortcut } from "./shortcuts";
import type { SettingsForm } from "./useSettings";

/**
 * Lets a shortcut field take keys that are registered now: Windows gives those to the app,
 * never to the field, so the app reports the shortcut and its saved key is filled in.
 * The result makes the `onCapture` of the field for one shortcut.
 */
export function useShortcutCapture(form: SettingsForm) {
  const waiting = useRef<ShortcutName | null>(null);
  useAppEvent("shortcut_captured", (pressed) => {
    const name = waiting.current;
    const key = form.saved && activeShortcuts(form.saved)[pressed];
    if (name && key) form.update((settings) => withShortcut(settings, name, key));
  });
  return (name: ShortcutName) => (active: boolean) => {
    waiting.current = active ? name : null;
    void captureShortcut(active).catch(() => undefined);
  };
}
