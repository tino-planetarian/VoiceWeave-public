// The settings on screen: edited, saved, and kept together with changes made elsewhere.
import { useCallback, useRef, useState } from "react";
import type { Settings } from "../../shared/bindings/Settings";
import { getSettings, saveSettings } from "../../shared/commands";
import { useAppEvent } from "../../shared/events";
import { presetLabel } from "../../shared/modelPresets";
import { afterSave, bringIn, isRevisionConflict, sameValue, type Screen } from "./settingsMerge";
import { usePassingText } from "./useNotice";

export type RecognitionPlace = Settings["recognition"]["mode"];
/** The parts of the settings that hold several of them. */
type Section = "shortcuts" | "recognition" | "dictionary" | "polish" | "punctuation";
type OnOff = { [Name in keyof Settings]: Settings[Name] extends boolean ? Name : never }[keyof Settings];

export type SettingsForm = ReturnType<typeof useSettings>;

export function useSettings({ captureEnabled, notify, onSaved }: {
  captureEnabled: boolean;
  notify: (text: string) => void;
  onSaved: () => void;
}) {
  const [screen, setScreen] = useState<Screen<Settings>>({ value: null, saved: null });
  // The same, for code that goes on after waiting for the app.
  const now = useRef(screen);
  const show = useCallback((next: Screen<Settings>) => {
    now.current = next;
    setScreen(next);
  }, []);
  const [busy, setBusy] = useState(false);
  // The last save's result, in the save bar: the notice at the top of the page is out of
  // view when the page is scrolled down to the button (2026-10-22).
  const [result, setResult] = usePassingText();
  const reloads = useRef(0);

  const update = (change: (settings: Settings) => Settings) => {
    const { value } = now.current;
    if (value) show({ ...now.current, value: change(value) });
  };
  const change = (part: Partial<Settings>) => update((settings) => ({ ...settings, ...part }));
  const changeIn = <Name extends Section>(section: Name, part: Partial<Settings[Name]>) =>
    update((settings) => ({ ...settings, [section]: { ...settings[section], ...part } }));

  /** Takes settings saved elsewhere, keeping the edits on screen; how many of these clash. */
  function take(latest: Settings, adjust?: (settings: Settings) => Settings) {
    const taken = bringIn(now.current, latest, adjust);
    show(taken.screen);
    return taken;
  }

  /** The same after a refused save; a failure to read is reported by the next save. */
  async function takeLatest(): Promise<number> {
    try {
      return take(await getSettings()).conflicts;
    } catch {
      return 0;
    }
  }

  async function reload() {
    const ticket = ++reloads.current;
    try {
      const latest = await getSettings();
      // A slower answer to an earlier reload never replaces a newer one (review
      // 2026-12-09, C2-09).
      if (ticket !== reloads.current) return;
      const { edited, conflicts } = take(latest);
      if (edited) {
        notify(conflicts
          ? `別の操作で設定が変わりました。編集中の内容は残しています（同じ項目を変えていた ${conflicts} 件は画面の値のまま。保存すると画面の値になります）`
          : "別の操作で設定が変わりました。その変更を取り込み、編集中の内容も残しています");
      }
    } catch (error) {
      notify(`設定を読み込めません: ${String(error)}`);
    }
  }
  useAppEvent("settings_reloaded", () => void reload(), () => void reload());

  async function save() {
    const sent = now.current.value;
    if (!sent) return;
    const previousPreset = now.current.saved?.recognition.preset;
    // A reload still on its way is older than this save's answer.
    ++reloads.current;
    setBusy(true);
    setResult("");
    try {
      const saved = await saveSettings(sent);
      // Through the same version check as a reload: a newer version already on screen
      // stays, and edits made while saving are kept (review 2026-12-14, C4-10).
      show(afterSave(now.current, sent, saved));
      onSaved();
      const { mode, preset } = saved.recognition;
      const prepared = captureEnabled && mode !== "cloud" && preset !== previousPreset;
      const message = prepared ? `設定を保存しました。${presetLabel(preset)}の準備ができました` : "設定を保存しました";
      notify(message);
      setResult(message);
    } catch (error) {
      notify(`設定を保存できません: ${String(error)}`);
      // Keep what the user was editing (a long dictionary is not worth losing to a refused
      // save), and bring in what was saved elsewhere meanwhile, so saving again does not
      // undo it (review 2026-12, N-04/G-14: only the revision was taken over before).
      const conflicts = await takeLatest();
      setResult(`保存できませんでした: ${String(error)}。編集中の内容は残してあります。${conflicts
        ? `別の操作で同じ項目（${conflicts} 件）が変わっています。もう一度「保存して適用」を押すと、その項目も画面の値で保存します`
        : "もう一度「保存して適用」を押すと、その内容で保存します"}`);
    } finally {
      setBusy(false);
    }
  }

  /** Switches where speech is recognized: saved at once, apart from the edits on screen. */
  async function switchMode(mode: RecognitionPlace) {
    const { value, saved } = now.current;
    if (!value || !saved) return;
    const withMode = (settings: Settings): Settings => ({ ...settings, recognition: { ...settings.recognition, mode } });
    ++reloads.current;
    setBusy(true);
    try {
      let switched: Settings;
      try {
        switched = await saveSettings(withMode(saved));
      } catch (error) {
        // Saved elsewhere meanwhile (the memory question, say): switch the file as it is
        // now, once (review 2026-12-09, A2-06). Any other refusal is reported as it is
        // (review 2026-12-10, C3-06).
        if (!isRevisionConflict(error)) throw error;
        switched = await saveSettings(withMode(await getSettings()));
      }
      // Through the same merge as other saves: edits on screen stay, the mode switches.
      const { conflicts } = take(switched, withMode);
      const done = mode === "cloud" ? "「クラウドで認識」に切り替えました" : "「PC内で認識」に切り替えました";
      notify(conflicts
        ? `${done}。別の操作で同じ項目（${conflicts} 件）が変わっています。編集中の画面の値を残しています（保存すると画面の値になります）`
        : done);
    } catch (error) {
      const conflicts = await takeLatest();
      // The merge count is told here too (review 2026-12-14, C4-10).
      notify(`切り替えできません: ${String(error)}${conflicts
        ? `。別の操作で同じ項目（${conflicts} 件）が変わっています。編集中の画面の値を残しています`
        : ""}`);
    } finally {
      setBusy(false);
    }
  }

  return {
    ...screen,
    /** The settings differ from the saved ones. */
    unsaved: screen.value !== null && screen.saved !== null && !sameValue(screen.value, screen.saved),
    /** A save is on its way: nothing can be changed. */
    busy,
    result,
    update,
    change,
    changeIn,
    /** An on/off setting, as `Toggle` takes it. */
    toggle: (name: OnOff) => ({
      checked: screen.value?.[name] ?? false,
      disabled: busy,
      onChange: (on: boolean) => change({ [name]: on }),
    }),
    undo: () => show({ ...now.current, value: now.current.saved }),
    save,
    switchMode,
  };
}
