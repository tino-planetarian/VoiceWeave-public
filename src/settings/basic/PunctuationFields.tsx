import type { Settings } from "../../shared/bindings/Settings";
import { Help } from "../fields/Help";
import { Toggle } from "../fields/Toggle";
import type { SettingsForm } from "../state/useSettings";
import { OllamaGuide } from "./OllamaGuide";

/** The models tried for punctuation; a model typed into the settings file stays offered. */
const testedModels = ["gemma3:4b", "qwen2.5:7b"];

/** How 、 and 。 are added where fast speech left none: by rules, or by an AI on this PC. */
export function PunctuationFields({ form, settings, gpuMissing }: {
  form: SettingsForm; settings: Settings; gpuMissing: boolean;
}) {
  const { mode, model, auto_rules_when_low_memory } = settings.punctuation;
  return <>
    <Help className="field-title" title="句読点の補い方">規則は、「です」「ました」「ください」などの文末に「。」を補い、文末に付いた「、」を「。」に直します。早口で句読点のない長い部分には、言葉のつながりから「、」も補います。PC内のAIは録音の後に1回だけ使い、規則の後で、句読点のない長い部分に「、」「。」を補い、「〜た、」「〜だ、」のような区切りが文の終わりかを判断して「。」にします。文字は変えません。</Help>
    <select className="field-select" aria-label="句読点の補い方" value={mode} disabled={form.busy}
      onChange={(event) => form.changeIn("punctuation", { mode: event.target.value as typeof mode })}>
      <option value="rules">規則（標準・速い）</option>
      <option value="local_ai">PC内のAI（試験中・Ollamaが必要{gpuMissing ? "・このPCではおすすめしません" : ""}）</option>
    </select>
    {mode === "local_ai" && <>
      <Help className="field-title" title="句読点に使うAIモデル">AIを使うと、入力が約0.5〜2.5秒遅くなります（句読点のない部分が長いほど長め）。2.5秒で打ち切り、それまでに届いた部分だけAIの句読点を使います（残りは規則で付けます）。おすすめは gemma3:4b（qwen2.5:7b はさらに遅くなります）。</Help>
      <select className="field-select" aria-label="句読点に使うAIモデル" value={model} disabled={form.busy}
        onChange={(event) => form.changeIn("punctuation", { model: event.target.value })}>
        {[...new Set([...testedModels, model])].map((name) => <option key={name} value={name}>{name}</option>)}
      </select>
      <Toggle label="パソコンのメモリが足りないときは、自動で「規則」にしてAIを止める"
        checked={auto_rules_when_low_memory} disabled={form.busy}
        onChange={(on) => form.changeIn("punctuation", { auto_rules_when_low_memory: on })}>メモリの空きが「AIモデルの大きさ＋約1.5GB」より少ない（モデルを読み込み済みなら約1.5GB未満）か、仮想メモリの残りが約2GB未満のとき、その間だけ規則で句読点を打ち、AIをメモリから降ろします。割合ではなく量で決めるので、メモリの多いPCで使用率が高く見えても、空きが十分なら止めません。そのような状態が続くと、録音の右下に、設定を「規則」に切り替えるかどうかの確認が1度だけ出ます。</Toggle>
      {settings.polish.endpoint && <OllamaGuide endpoint={settings.polish.endpoint} model={model} />}
      {gpuMissing && <p className="detail warning">このPCにはNVIDIAのGPUがないため、AIはCPUで動きます。句読点のたびに数秒かかり、録音が途切れやすくなるため、おすすめしません（「規則」で十分です）。</p>}
      {settings.recognition.preset === "accurate" && (model.startsWith("gemma3:4b")
        ? <p className="detail">高精度（large-v3）と gemma3:4b を一緒に使うと、GPUのメモリ（6GB）の空きは約0.3GBになります。GPUを使うほかのアプリ（動画など）を開くと、認識が遅くなることがあります。そのときは認識を標準（turbo）にしてください。</p>
        : <p className="detail warning">高精度（large-v3）と{model.startsWith("qwen2.5:7b") ? " qwen2.5:7b（約5GB）" : "このモデル"}を一緒に使うと、GPUのメモリ（6GB）に収まらず、句読点が数秒遅くなったり認識が止まったりします。モデルを gemma3:4b にするか、認識を標準（turbo）にしてください。</p>)}
    </>}
  </>;
}
