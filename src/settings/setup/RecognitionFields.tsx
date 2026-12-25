import type { EngineStatus } from "../../shared/bindings/EngineStatus";
import type { Settings } from "../../shared/bindings/Settings";
import { isTrialPreset, presetLabel, trialPresets } from "../../shared/modelPresets";
import { Help } from "../fields/Help";
import { Toggle } from "../fields/Toggle";
import type { Recognition } from "../state/recognition";
import type { AppFacts } from "../state/useAppFacts";
import type { Models } from "../state/useModels";
import type { SettingsForm } from "../state/useSettings";

/** The recognition model, and recognizing while the user speaks. */
export function RecognitionFields({ form, settings, facts, engine, recognition, models, gpuMissing }: {
  form: SettingsForm;
  settings: Settings;
  facts: AppFacts;
  engine: EngineStatus | null;
  recognition: Recognition;
  models: Models;
  gpuMissing: boolean;
}) {
  const { preset } = settings.recognition;
  const { inCloud, whisperOnCpu } = recognition;
  // Models on trial (Parakeet) are listed once their files are present.
  const trials = trialPresets().filter((trial) => trial === preset || models.installed(trial));
  const known = ["standard", "accurate", "dev-tiny", ...trialPresets()].includes(preset);
  // The model for development and the English recognizer are not choices here.
  const listed = models.list.filter((model) => (facts.development || model.preset !== "dev-tiny")
    && model.preset !== "parakeet-en"
    && (!isTrialPreset(model.preset) || model.files_present));

  return <div className="setup-item">
    <Help as="h3" title="認識プリセット"><p>{facts.captureEnabled
      ? "待機中に保存すると、モデルを検査・準備して認識プリセットを切り替えます。準備に時間がかかる場合があります。"
      : "音声入力が無効のため、設定の保存だけを行います。"}</p>
      <p>高精度（large-v3）は標準より誤りが少なめで、認識に約2倍の時間がかかります（約0.4秒 → 約1.0秒）。</p></Help>
    {engine?.external_override && <p className="detail">開発用のモデル指定が有効です。プリセット変更には指定を解除してアプリを再起動してください。</p>}
    <select aria-label="認識プリセット" value={preset}
      disabled={form.busy || recognition.loading || engine?.external_override}
      onChange={(event) => form.changeIn("recognition", { preset: event.target.value })}>
      <option value="standard">標準（turbo）</option>
      <option value="accurate">高精度（large-v3・試験中）</option>
      {(facts.development || preset === "dev-tiny") && <option value="dev-tiny">検証用（tiny）</option>}
      {trials.map((trial) => <option key={trial} value={trial}>{presetLabel(trial)}</option>)}
      {!known && <option value={preset}>未対応の保存済みプリセット</option>}
    </select>
    {listed.map((model) => <p className="detail" key={model.preset}>
      {presetLabel(model.preset)}: {model.files_present ? "必要ファイルあり（準備時に検査）" : "未導入または必要ファイル不足"}
      {model.files_present && (model.location === "managed" ? " · アプリ専用保存先" : " · 開発用保存先")}
    </p>)}
    {inCloud && <p className="detail">「クラウドで認識」の間は、次の2つ（話しながらの認識・録音中の文字）は使いません。</p>}
    <Toggle label="話しながら裏で認識しておく（長く話しても、話し終えてからの待ち時間が増えない）"
      {...form.toggle("streaming")} disabled={form.busy || inCloud}>
      <p>話している間に少しずつ先に認識しておくので、長く話しても、話し終えてから入力されるまでの待ちが増えません。入力は話し終えたときに1回だけ。不審な点があれば録音全体を処理し直します。</p>
      <p>NVIDIAのGPUがあるPCでは、オンのままがおすすめです。GPUのないPC（認識がCPUで動くとき）で標準・高精度のモデルを使うときは、認識が話す速さに追いつかず、待ちが縮まらないうえに、話している間PCの力を使い切って録音が途切れやすくなるため、オンのままでも自動で使いません（Parakeet 日本語はCPU向けなので使います）。録音が途切れる・認識がおかしいときに、オフにして変わるかを試す使い方もできます。</p>
    </Toggle>
    <Toggle label="話している途中の文字を、録音中の表示に出す（試験中）"
      {...form.toggle("live_preview")} disabled={form.busy || inCloud || !settings.streaming || whisperOnCpu}>話しかけの部分も約1秒ごとに仮に認識して薄い色で表示し、話の切れ目で確定した文字に置き換えます。表示のためだけで、入力される文章は変わりません（句読点・整形は入力時に付きます）。話している間のGPUの負担が増えます。</Toggle>
    {whisperOnCpu && settings.streaming && <p className="detail">{gpuMissing
      ? "このPCにはNVIDIAのGPUがないため、標準・高精度のモデルでは話しながらの認識と録音中の文字を自動で使いません（話し終えてからまとめて認識します）。"
      : "いま認識がCPUで動いているため、話しながらの認識と録音中の文字を自動で使いません（話し終えてからまとめて認識します）。「初期設定」の「GPU高速化」を導入するか、GPUのメモリを空けてエンジンを再準備すると使えます。"}</p>}
    {preset === "parakeet-ja" && <p className="detail warning">試験中のモデルです。CPUで動き（GPUは使いません）、画面の言葉による2回目の認識などWhisper向けの工夫は使いません。辞書の手がかりも使いません（置き換えは効きます）。</p>}
    {!models.installed("accurate") && <div className="alias-row">
      <button type="button" disabled={models.installation.running} onClick={() => models.install("accurate")}>高精度モデルを導入（約3GB）</button>
    </div>}
    {!models.installed("parakeet-ja") && <div className="alias-row">
      <p className="detail">Parakeet 日本語（試験中）を使うには、モデル（約0.6GB）の導入が必要です。導入すると、上の一覧に出ます。CPUで動くので、GPUのないPCでも使えます。</p>
      <button type="button" disabled={models.installation.running} onClick={() => models.install("parakeet-ja")}>Parakeet 日本語のモデルを導入（約0.6GB）</button>
    </div>}
  </div>;
}
