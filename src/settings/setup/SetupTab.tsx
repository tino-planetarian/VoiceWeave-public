import type { AutostartStatus } from "../../shared/bindings/AutostartStatus";
import type { EngineStatus } from "../../shared/bindings/EngineStatus";
import { isTrialPreset } from "../../shared/modelPresets";
import { Toggle } from "../fields/Toggle";
import type { Recognition } from "../state/recognition";
import type { AppFacts } from "../state/useAppFacts";
import type { Gpu } from "../state/useGpu";
import type { Models } from "../state/useModels";
import type { SettingsForm } from "../state/useSettings";
import { GpuPanel } from "./GpuPanel";
import { ModelPanel } from "./ModelPanel";
import { RecognitionFields } from "./RecognitionFields";

/** What is set once per PC: the models, the GPU, how recognition works, start and updates. */
export function SetupTab({ form, facts, engine, recognition, models, gpu, autostart }: {
  form: SettingsForm;
  facts: AppFacts;
  engine: EngineStatus | null;
  recognition: Recognition;
  models: Models;
  gpu: Gpu;
  autostart: AutostartStatus | null;
}) {
  const { value: settings } = form;
  return <section className="panel setup-group" aria-labelledby="setup-title">
    <h2 id="setup-title">初期設定</h2>
    <p className="detail">最初に一度行えば、ふだんは変更しない項目です。</p>
    {recognition.inCloud && <p className="detail warning">いまは「クラウドで認識」です（切り替えは「基本」タブのいちばん上）。ここのモデルは、ネットが使えないときの予備としてだけ使います。</p>}
    <ModelPanel standard={models.list.find((model) => model.preset === "standard")} installation={models.installation}
      installing={models.installing} onDownload={() => models.install("standard")}
      onImport={(folder) => models.install("standard", folder)} onCancel={models.cancel} noNvidiaGpu={gpu.missing} />
    <GpuPanel status={gpu.runtime} installation={gpu.installation} device={engine?.device ?? null}
      engineReady={recognition.ready} cpuEngine={isTrialPreset(engine?.active_preset ?? "")}
      onInstall={gpu.install} onCancel={gpu.cancel} noNvidiaGpu={gpu.missing} />
    {settings && <>
      <RecognitionFields form={form} settings={settings} facts={facts} engine={engine} recognition={recognition}
        models={models} gpuMissing={gpu.missing} />
      <div className="setup-item">
        <h3>Windows起動時</h3>
        <Toggle label="Windows起動時に開始" {...form.toggle("autostart")} />
        {autostart && <p className="detail">{!autostart.supported
          ? "開発版はWindowsに登録しません（インストールした版で有効になります）"
          : autostart.registered ? "Windowsに登録済みです" : "Windowsには登録していません"}</p>}
      </div>
      <div className="setup-item">
        <h3>更新のお知らせ</h3>
        <Toggle label="VoiceWeaveの新しい版が出たら知らせる" {...form.toggle("check_updates")} />
        <p className="detail">1日1回、公開ページ（GitHub）に最新の版の番号を問い合わせます。声や文章、設定の内容は送りません。自動で更新することはありません。</p>
      </div>
    </>}
  </section>;
}
