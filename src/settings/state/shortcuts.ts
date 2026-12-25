// The five shortcuts, wherever the settings keep them.
import type { Settings } from "../../shared/bindings/Settings";
import type { ShortcutName } from "../../shared/events";

const names: ShortcutName[] = ["record", "repaste", "polish", "compose", "english"];

/** The key of each shortcut; null while its feature is off. */
export function activeShortcuts({ shortcuts, polish }: Settings): Record<ShortcutName, string | null> {
  return {
    record: shortcuts.record,
    repaste: shortcuts.repaste,
    polish: polish.enabled ? polish.shortcut : null,
    compose: polish.enabled && polish.compose_enabled ? polish.compose_shortcut : null,
    english: shortcuts.english_enabled ? shortcuts.english : null,
  };
}

export function withShortcut(settings: Settings, name: ShortcutName, key: string): Settings {
  switch (name) {
    case "polish": return { ...settings, polish: { ...settings.polish, shortcut: key } };
    case "compose": return { ...settings, polish: { ...settings.polish, compose_shortcut: key } };
    default: return { ...settings, shortcuts: { ...settings.shortcuts, [name]: key } };
  }
}

/** The shortcuts whose key an earlier one in the list already has. */
export function clashingShortcuts(settings: Settings): Set<ShortcutName> {
  const keys = activeShortcuts(settings);
  const taken = new Set<string>();
  const clashing = new Set<ShortcutName>();
  for (const name of names) {
    const key = keys[name]?.toLowerCase();
    if (!key) continue;
    if (taken.has(key)) clashing.add(name); else taken.add(key);
  }
  return clashing;
}
