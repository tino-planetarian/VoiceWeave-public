import type { HotkeyStatus } from "../../shared/bindings/HotkeyStatus";
import type { Settings } from "../../shared/bindings/Settings";
import type { ShortcutName } from "../../shared/events";
import { Help } from "../fields/Help";
import { ShortcutInput } from "../fields/ShortcutInput";
import { Toggle } from "../fields/Toggle";
import { ModelProgress } from "../setup/ModelProgress";
import { clashingShortcuts, withShortcut } from "../state/shortcuts";
import type { AppFacts } from "../state/useAppFacts";
import type { Models } from "../state/useModels";
import type { SettingsForm } from "../state/useSettings";

/** The shortcuts for recording, for entering the last result again and for English. */
export function ShortcutFields({ form, settings, saved, facts, inCloud, hotkeys, models, capture }: {
  form: SettingsForm;
  settings: Settings;
  saved: Settings;
  facts: AppFacts;
  inCloud: boolean;
  hotkeys: HotkeyStatus | null;
  models: Models;
  capture: (name: ShortcutName) => (active: boolean) => void;
}) {
  const clashing = clashingShortcuts(settings);
  const english = settings.shortcuts.english_enabled;
  const input = (name: "record" | "repaste" | "english", label: string) =>
    <ShortcutInput label={label} value={settings.shortcuts[name]} disabled={form.busy} onCapture={capture(name)}
      onChange={(key) => form.update((current) => withShortcut(current, name, key))} />;
  /** Whether Windows gave the saved key to this app, and what the key does now. */
  const registered = (name: "record" | "repaste" | "english", inProbe: string, noVoice: string) =>
    !hotkeys ? "確認中" : !hotkeys[name] ? "登録競合・利用不可"
      : facts.probeEnabled ? inProbe : facts.captureEnabled ? "登録済み" : noVoice;

  return <fieldset className="shortcut-fields">
    <Help as="legend" title="ショートカット">欄をクリックして、使いたいキーを押すと設定できます（例: Ctrl+5）。英字・数字・Spaceには Ctrl・Alt・Win を組み合わせます。ほかのアプリが使っていて登録できないときは以前のまま残します。録音中・認識中・整形中に Esc を押すと、取り消して何も入力しません。</Help>
    <div className="shortcut-grid">
      <div>
        {input("record", "録音の開始・停止")}
        <p className="detail">いま登録中の {saved.shortcuts.record}: {registered("record", "登録済み（固定文の入力試験）", "登録済み（録音は準備中）")}</p>
      </div>
      <div>
        {input("repaste", "直前の結果を再入力")}
        <p className="detail">いま登録中の {saved.shortcuts.repaste}: {registered("repaste", "登録済み（固定文の再貼り付け試験）", "登録済み（再貼り付けは準備中）")}</p>
      </div>
    </div>
    {clashing.has("repaste") && <p className="field-error" role="alert">録音と再入力に同じショートカットは使えません。どちらかを別のキーにしてください。</p>}
    <Toggle label="英語で話すときのショートカットを使う（試験中）" checked={english} disabled={form.busy}
      onChange={(english_enabled) => form.changeIn("shortcuts", { english_enabled })}>英語のときはこのキーで録音します。{inCloud ? "クラウドの方式なので、Groqへ英語として送ります。" : "標準（turbo）・高精度（large-v3）は、同じモデルで英語として聞きます（追加のモデルは要りません）。Parakeet 日本語は日本語専用のため、英語用のモデル（Parakeet 英語版・CPUで動作、準備に約15秒、メモリ約1GB）を一緒に使います。"}句読点と大文字は認識が付けます。日本語向けの整形（言いよどみの除去・段落分け・F9の整形）は使いません。</Toggle>
    {english && !inCloud && settings.recognition.preset === "parakeet-ja" && !models.installed("parakeet-en")
      && <EnglishModel models={models} />}
    {english && <div>
      {input("english", "英語で録音の開始・停止")}
      <p className="detail">いま登録中の {saved.shortcuts.english}: {saved.shortcuts.english_enabled ? registered("english", "登録済み", "登録済み（録音は準備中）") : "保存すると登録します"}</p>
    </div>}
    {clashing.has("english") && <p className="field-error" role="alert">英語のショートカットは、ほかのショートカットと別のキーにしてください。</p>}
    <button type="button" disabled={form.busy}
      onClick={() => form.changeIn("shortcuts", { record: "F8", repaste: "Ctrl+Alt+V" })}>
      既定（F8・Ctrl+Alt+V）に戻す
    </button>
  </fieldset>;
}

/** Parakeet hears Japanese only: English needs a model of its own. */
function EnglishModel({ models }: { models: Models }) {
  const { running, progress, outcome } = models.installation;
  const mine = models.installing === "parakeet-en";
  return <div className="alias-row">
    <p className="detail warning">Parakeet 日本語で英語を使うには、英語用のモデル（約0.7GB）の導入が必要です。</p>
    {running && mine
      ? <ModelProgress preset="parakeet-en" progress={progress} onCancel={models.cancel} />
      : <button type="button" disabled={running} onClick={() => models.install("parakeet-en")}>英語のモデルを導入（約0.7GB）</button>}
    {!running && mine && outcome === "failed"
      && <p role="alert" className="status">英語のモデルを導入できませんでした。通信状況と空き容量を確認して、もう一度お試しください。</p>}
  </div>;
}
