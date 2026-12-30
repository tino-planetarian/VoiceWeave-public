import type { EngineStatus } from "../../shared/bindings/EngineStatus";
import type { HotkeyStatus } from "../../shared/bindings/HotkeyStatus";
import type { ShortcutName } from "../../shared/events";
import { Group } from "../fields/Group";
import { Message } from "../fields/Message";
import { Toggle } from "../fields/Toggle";
import type { AppFacts } from "../state/useAppFacts";
import type { Gpu } from "../state/useGpu";
import type { useMicrophones } from "../state/useMicrophones";
import type { Models } from "../state/useModels";
import type { Recognition } from "../state/recognition";
import type { SettingsForm } from "../state/useSettings";
import { MicrophoneSelect } from "./MicrophoneSelect";
import { PunctuationFields } from "./PunctuationFields";
import { RecognitionMode } from "./RecognitionMode";
import { ShortcutFields } from "./ShortcutFields";

/** The settings of everyday use, below the main switch (where speech is recognized). */
export function BasicTab({ form, facts, engine, recognition, hotkeys, models, gpu, microphones, capture, onOpenSetup }: {
  form: SettingsForm;
  facts: AppFacts;
  engine: EngineStatus | null;
  recognition: Recognition;
  hotkeys: HotkeyStatus | null;
  models: Models;
  gpu: Gpu;
  microphones: ReturnType<typeof useMicrophones>;
  capture: (name: ShortcutName) => (active: boolean) => void;
  onOpenSetup: () => void;
}) {
  const { value: settings, saved } = form;
  return <>
    {saved && facts.captureEnabled && <RecognitionMode value={saved.recognition.mode}
      disabled={form.busy || engine?.phase === "loading"} onSwitch={form.switchMode} />}
    {settings && facts.captureEnabled && settings.recognition.mode === "cloud"
      && <Group id="cloud-hints-title" title="クラウド認識に添えるヒント">
        <Toggle label="辞書の言葉と、画面で見つけた登録語を、聞き取りのヒントとして声と一緒にGroqへ送る"
          checked={settings.recognition.cloud_hints} disabled={form.busy}
          onChange={(cloud_hints) => form.changeIn("recognition", { cloud_hints })}
          note="オンにすると、固有名詞を聞き取りやすくなります。ただし、話していない言葉（辞書に登録した人名など）もGroqへ送られます。初期はオフです。変更したら「保存して適用」を押してください。" />
      </Group>}
    {recognition.needsModel && <Message actions={
      <button type="button" className="primary" onClick={onOpenSetup}>初期設定を開く</button>
    }>
      <h2>はじめに</h2>
      {gpu.missing
        ? <p>音声入力には認識モデルが必要です。このPCにはNVIDIAのGPUが見つからないため、「初期設定」から、CPU向けの「Parakeet 日本語」（約0.6GB）を導入するか、「クラウドで認識（Groq）」を使うのがおすすめです（標準モデルは話し終えてから入力まで十数秒かかります）。</p>
        : <p>音声入力には認識モデル（約1.6GB）が必要です。「初期設定」から導入すると、話した言葉を入力できるようになります。NVIDIAのGPUがあるPCでは、続けて「GPU高速化」も導入すると、話し終えてから入力されるまでが大きく速くなります。</p>}
    </Message>}
    {facts.probeEnabled && <Message tone="warning" role="alert"><p>開発用入力試験が有効です。F8で固定文を現在の入力先へ貼り付け、Ctrl+Alt+Vで再貼り付けします。</p></Message>}
    {settings && saved && <>
      <ShortcutFields form={form} settings={settings} saved={saved} facts={facts} inCloud={recognition.inCloud}
        hotkeys={hotkeys} models={models} capture={capture} />
      {facts.captureEnabled && <Group id="microphone-title" title="マイク">
        <MicrophoneSelect value={settings.input_device} microphones={microphones.list}
          disabled={form.busy} onChange={(input_device) => form.change({ input_device })} onRefresh={microphones.refresh} />
      </Group>}
      <Group id="wording-title" title="話した言葉の整え方">
      <Toggle label="言いよどみ（「えーと、」「あのー、」など）を取り除く" {...form.toggle("remove_fillers")}>文の切れ目に単独で出たものだけを取り除き、「あの山」のような意味のある言葉は残します。</Toggle>
      <Toggle label="言い直し（「3時、いや4時」など）を、直した方だけにする" {...form.toggle("fix_restatements")}>数字と単位、今日・明日などの日、曜日が、同じ種類で言い直されたときだけ働きます。「いやな予感」のような言葉はそのままです。</Toggle>
      <Toggle label="漢数字＋単位を数字にする（「二千二十六年」→「2026年」）" {...form.toggle("tidy_numbers")}>年・月・日・時・分・円・個などの単位が後ろに付くときだけ変えます。「一緒」「十分」「三日月」のような言葉はそのままです。試験中の機能です。</Toggle>
      <Toggle label="長い文章を、話題の切れ目（「まず」「次に」「ところで」など）で段落に分ける" {...form.toggle("paragraphs")} />
      <PunctuationFields form={form} settings={settings} gpuMissing={gpu.missing} />
      </Group>
      <Group id="screen-title" title="画面の言葉">
      <Toggle label="画面の言葉を、聞き取りと整形の手がかりにする（試験中）" {...form.toggle("screen_context")}
        note="画面に見えている文字を読みます（保存しません）。整形で外部のAIを使うときは、画面の文字（最大2000字）もそのAIへ送られます。クラウド認識のヒントをオンにしたときは、画面に出ていた登録語がGroqへ送られます。">録音を始めたときに、入力先と、画面に見えているウィンドウ（最大3つ）の表示中の文字を読みます（メニュー・タブ・ボタン・パスワード欄は読みません）。ふだんの入力では、用語集と辞書の言葉のうち画面に出ているものだけを聞き取りのヒントにします（認識をPC内で行うときは、PC内だけで使います。認識を「クラウド（Groq）」にしているときは、「クラウド認識に添えるヒント」をオンにした場合だけ、Groqへ送られます）。整形モードでは、画面の文字の一部（最大2000字）を、整形に使うAIへ参考として渡します。整形に外部のAIを選んでいるときは、画面に映っているメール・Webページ・PC内のAIで作った文なども含めて、その文字がそのサービスへ送られます。読んだ文字は保存しません（拾った用語は診断タブで確認できます）。</Toggle>
      </Group>
    </>}
  </>;
}
