// Every event the app sends to its windows, with what it carries: the one place that knows
// their names.
import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type { DiagnosticsSnapshot } from "./bindings/DiagnosticsSnapshot";
import type { EngineStatus } from "./bindings/EngineStatus";
import type { InstallEvent } from "./bindings/InstallEvent";
import type { OllamaProgress } from "./bindings/OllamaProgress";
import type { UpdateStatus } from "./bindings/UpdateStatus";

/** The app's shortcuts, as "shortcut_captured" names them. */
export type ShortcutName = "record" | "repaste" | "polish" | "compose" | "english";

type Events = {
  // To the settings window.
  user_notice: string;
  update_status: UpdateStatus;
  /** Settings were changed outside the window (the memory question's answer); the new revision. */
  settings_reloaded: number;
  /** A registered shortcut was pressed while a shortcut field waits for keys. */
  shortcut_captured: ShortcutName;
  engine_status: EngineStatus;
  model_install: InstallEvent;
  cuda_install: InstallEvent;
  ollama_install: OllamaProgress;
  ollama_pull: OllamaProgress;
  /** The suggestions for the dictionary or the glossary changed. */
  dictionary_candidates: null;
  diagnostics: DiagnosticsSnapshot;
  // To the recording indicator. "hidden": blank (fully transparent), drawn just before the
  // window hides, so the next showing never starts with the previous picture.
  overlay_phase: "recording" | "transcribing" | "polishing" | "hidden";
  overlay_mode: "local" | "cloud" | "english" | "cloud_english";
  overlay_notice: string;
  overlay_text: string;
  overlay_guess: string;
  overlay_seconds_left: number | null;
  audio_level: number;
};

/**
 * Calls `onEvent` for every such event while the component is shown. `onListening` runs
 * once the events are listened to: ask for the present state there, so that no change
 * between the answer and the first event is lost.
 */
export function useAppEvent<Name extends keyof Events>(
  name: Name, onEvent: (payload: Events[Name]) => void, onListening?: () => void,
) {
  const latest = useRef({ onEvent, onListening });
  latest.current = { onEvent, onListening };
  useEffect(() => {
    let shown = true;
    let stop: (() => void) | undefined;
    void listen<Events[Name]>(name, (event) => {
      if (shown) latest.current.onEvent(event.payload);
    }).then((off) => {
      if (!shown) { off(); return; }
      stop = off;
      latest.current.onListening?.();
    });
    return () => { shown = false; stop?.(); };
  }, [name]);
}

/** What the app reports under an event's name: asked for once, then as it is reported. */
export function useReported<Name extends keyof Events>(name: Name, ask: () => Promise<Events[Name]>) {
  const [value, setValue] = useState<Events[Name] | null>(null);
  useAppEvent(name, setValue, () => void ask().then(setValue).catch(() => undefined));
  return value;
}
