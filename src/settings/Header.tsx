import { useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import appIcon from "../assets/voiceweave-icon.png";
import { openManual } from "../shared/commands";

/** The window's own title bar: it can be dragged, and says how to record. */
export function Header({ recordKey, captureEnabled, engineLabel, engineReady, notify }: {
  recordKey: string;
  captureEnabled: boolean;
  /** The recognizer's state in words; null without voice input. */
  engineLabel: string | null;
  engineReady: boolean;
  notify: (text: string) => void;
}) {
  return <header data-tauri-drag-region>
    <img className="mark" src={appIcon} alt="" width="44" height="44" draggable={false} data-tauri-drag-region />
    <div data-tauri-drag-region>
      <p className="eyebrow" data-tauri-drag-region>LOCAL VOICE INPUT</p>
      <h1 data-tauri-drag-region>VoiceWeave</h1>
    </div>
    <div className="header-status" role="status" data-tauri-drag-region>
      <p className="header-usage" data-tauri-drag-region>{captureEnabled
        ? `${recordKey}で録音、もう一度${recordKey}で貼り付け`
        : "この起動では音声入力を無効にしています"}</p>
      {engineLabel && <p className={engineReady ? "header-engine ready" : "header-engine"} data-tauri-drag-region>エンジン: {engineLabel}</p>}
    </div>
    <PinButton />
    <button type="button" className="subtle" title="使い方のマニュアルをブラウザーで開きます"
      onClick={() => void openManual().catch((error) => notify(String(error)))}>使い方</button>
    <button type="button" className="subtle" title="閉じてもトレイに残ります"
      onClick={() => void getCurrentWindow().close()}>閉じる</button>
  </header>;
}

/** Keeps this window above others (for example while testing); not saved between runs. */
function PinButton() {
  const [pinned, setPinned] = useState(false);
  const toggle = () => {
    void getCurrentWindow().setAlwaysOnTop(!pinned).then(() => setPinned(!pinned)).catch(() => undefined);
  };
  return <button type="button" className={pinned ? "subtle icon pinned" : "subtle icon"} aria-pressed={pinned}
    title={pinned ? "常に手前に表示しています（押すと戻す）" : "この画面を常に手前に表示する"}
    aria-label="この画面を常に手前に表示する" onClick={toggle}>
    <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M9 3h6l-1 6 4 4H6l4-4z" fill={pinned ? "currentColor" : "none"} /><path d="M12 13v8" />
    </svg>
  </button>;
}
