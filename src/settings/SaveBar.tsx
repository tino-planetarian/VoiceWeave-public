import type { SettingsForm } from "./state/useSettings";

/** Whether the settings on screen are saved, and the buttons for that; always in view. */
export function SaveBar({ form, blocked, captureEnabled }: {
  form: SettingsForm;
  /** They cannot be saved now (a shortcut used twice, the recognizer being prepared). */
  blocked: boolean;
  captureEnabled: boolean;
}) {
  const { busy, unsaved, result } = form;
  return <div className={unsaved && !busy ? "save-bar unsaved" : "save-bar"}>
    <p role="status">{busy ? "保存・準備中…" : unsaved ? "未保存の変更があります" : result || "変更はすべて保存済みです"}</p>
    {unsaved && <button type="button" disabled={busy} onClick={form.undo}>変更を取り消す</button>}
    <button type="button" className="primary" disabled={busy || !unsaved || blocked} onClick={() => void form.save()}>
      {captureEnabled ? "保存して適用" : "設定を保存"}
    </button>
  </div>;
}
