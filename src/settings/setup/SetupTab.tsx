import type { AutostartStatus } from "../../shared/bindings/AutostartStatus";
import type { EngineStatus } from "../../shared/bindings/EngineStatus";
import { isTrialPreset } from "../../shared/modelPresets";
import { Group } from "../fields/Group";
import { Message } from "../fields/Message";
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
  return <>
    <p className="page-note">最初に一度行えば、ふだんは変更しない項目です。</p>
    {recognition.inCloud && <Message><p>いまは「クラウドで認識」です（切り替えは「基本」タブのいちばん上）。ここのモデルは、ネットが使えないときの予備としてだけ使います。</p></Message>}
    <ModelPanel standard={models.list.find((model) => model.preset === "standard")} installation={models.installation}
      installing={models.installing} onDownload={() => models.install("standard")}
      onImport={(folder) => models.install("standard", folder)} onCancel={models.cancel} noNvidiaGpu={gpu.missing} />
    <GpuPanel status={gpu.runtime} installation={gpu.installation} device={engine?.device ?? null}
      engineReady={recognition.ready} cpuEngine={isTrialPreset(engine?.active_preset ?? "")}
      onInstall={gpu.install} onCancel={gpu.cancel} noNvidiaGpu={gpu.missing} />
    {settings && <>
      <RecognitionFields form={form} settings={settings} facts={facts} engine={engine} recognition={recognition}
        models={models} gpuMissing={gpu.missing} />
      <Group id="start-title" title="起動と更新">
        <Toggle label="Windows起動時に開始" {...form.toggle("autostart")} note={autostart && (!autostart.supported
          ? "開発版はWindowsに登録しません（インストールした版で有効になります）"
          : autostart.registered ? "Windowsに登録済みです" : "Windowsには登録していません")} />
        <Toggle label="VoiceWeaveの新しい版が出たら知らせる" {...form.toggle("check_updates")}
          note="1日1回、公開ページ（GitHub）に最新の版の番号を問い合わせます。声や文章、設定の内容は送りません。自動で更新することはありません。" />
      </Group>
    </>}
  </>;
}
