import type { HotkeyStatus } from "../../shared/bindings/HotkeyStatus";
import type { Settings } from "../../shared/bindings/Settings";
import { polishModels } from "../../shared/commands";
import type { ShortcutName } from "../../shared/events";
import { Help } from "../fields/Help";
import { ShortcutInput } from "../fields/ShortcutInput";
import { Toggle } from "../fields/Toggle";
import { clashingShortcuts } from "../state/shortcuts";
import type { SettingsForm } from "../state/useSettings";
import { CloudServices } from "./CloudServices";
import { LocalModel } from "./LocalModel";
import { useModelList } from "./useModelList";

/// Settings for the polishing mode: a model turns the transcript into an email-style
/// draft, and the faithful transcript can be kept below it.
export function PolishTab({ form, settings, saved, hotkeys, capture }: {
  form: SettingsForm;
  settings: Settings;
  saved: Settings;
  hotkeys: HotkeyStatus | null;
  capture: (name: ShortcutName) => (active: boolean) => void;
}) {
  const value = settings.polish;
  const onChange = (part: Partial<typeof value>) => form.changeIn("polish", part);
  const disabled = form.busy;
  const off = disabled || !value.enabled;
  const clashing = clashingShortcuts(settings);
  // Kept here: choosing another service and coming back shows the list again.
  const localModels = useModelList(() => polishModels(value.endpoint));
  // Whether Windows registered the saved keys; null while the mode is saved off.
  const registered = saved.polish.enabled ? hotkeys?.polish ?? null : null;
  const composeRegistered = saved.polish.enabled && saved.polish.compose_enabled ? hotkeys?.compose ?? null : null;
  // The other service can step in only when one was chosen.
  const oneService = value.provider === "openai" || value.provider === "anthropic";

  return <section className="panel" aria-labelledby="polish-title">
    <div className="tag">試験中</div>
    <Help as="h2" id="polish-title" title="整形モード（メール向けの下書き）"><p>別のショートカットで録音すると、書き起こした文をAIがメール向けの文章に整えてから入力します。いつものショートカットで録音したときは、これまでどおり話した言葉に忠実に入力します。</p>
      <p>整形できなかったときは、元の文をそのまま入力します。</p></Help>
    <p className="detail">整えた文は「下書き」として、送る前に必ず読み直してください。</p>

    <Toggle label="整形モードを使う" checked={value.enabled} disabled={disabled} onChange={(enabled) => onChange({ enabled })} />

    <fieldset className="shortcut-fields" disabled={!value.enabled}>
      <Help as="legend" title="整形モードで録音するショートカット">録音の止め方は通常の録音と同じで、どちらのショートカットでも止められます。</Help>
      <ShortcutInput label="録音の開始・停止（整形して入力）" value={value.shortcut} disabled={off}
        onCapture={capture("polish")} onChange={(shortcut) => onChange({ shortcut })} />
      {registered !== null && <p className="detail">いま登録中の {value.shortcut}: {registered ? "登録済み" : "登録競合・利用不可"}</p>}
      {clashing.has("polish") && <p className="field-error" role="alert">録音・再入力と同じキーは使えません。別のキーにしてください。</p>}
    </fieldset>

    <fieldset className="shortcut-fields" disabled={!value.enabled}>
      <Help as="legend" title="作文モード（話した依頼から文章を作る）"><p>書いてほしい内容を、順番や言い回しを気にせず話すと、AIがそのまま送れる文章（メール・チャット・お知らせなど）に書き上げます。「山田さんにメールで、会議を水曜に変えたいと、丁寧めに」のように、相手や文の種類も話の中で伝えられます。話していない日時・数字・約束は作らず、足りない情報は「【要確認：…】」と残します。使うAIは上の「整形に使うAI」と同じです。</p>
      <p>止めるときは、録音・整形のショートカット（F8・F9など）のどれを押しても止まり、作文が始まります。Escで取り消せます。</p>
      <p>作ってから10分以内にもう一度このキーで録音して「もう少し短く」「敬語を強めに」「〜も入れて」のように話すと、直前の文章を直します。前の文章を選択してから頼むと、直した文章で置き換わります（選択していないとカーソルの位置に追加されます）。</p></Help>
      <Toggle label="作文モードを使う" checked={value.compose_enabled} disabled={off}
        onChange={(compose_enabled) => onChange({ compose_enabled })} />
      <ShortcutInput label="作文モードの録音を始める" value={value.compose_shortcut} disabled={off || !value.compose_enabled}
        onCapture={capture("compose")} onChange={(compose_shortcut) => onChange({ compose_shortcut })} />
      {composeRegistered !== null && <p className="detail">いま登録中の {value.compose_shortcut}: {composeRegistered ? "登録済み" : "登録競合・利用不可"}</p>}
      {clashing.has("compose") && <p className="field-error" role="alert">録音・再入力・整形と同じキーは使えません。別のキーにしてください。</p>}
      <Toggle label="コピーした文章（返信したいメールなど）を参考にする" checked={value.compose_clipboard} disabled={off || !value.compose_enabled}
        onChange={(compose_clipboard) => onChange({ compose_clipboard })}>録音を始めたときにクリップボードの文章（6,000字まで）を読みます。前回このアプリが入力した文章、アプリを起動する前からクリップボードにあった文章（使うときはコピーし直します）、パスワード・キーのような短い英数字は使いません。この設定をオフにすると、直前の文章を直すときも参考の文章は送りません。</Toggle>
      {value.compose_clipboard && <p className="detail">コピー中の文章もAIへ一緒に送ります。秘密の情報をコピーしたままにしないでください。</p>}
    </fieldset>

    <div className="setup-item">
      <Help as="h3" title="整形に使うAI">いつものショートカットの録音は、この整形には送りません（ただし、認識を「クラウド（Groq）」にしている場合は、声がGroqへ送られます。辞書・画面の登録語は、設定でオンにしたときだけ送られます）。</Help>
      <select aria-label="整形に使うAI" value={value.provider} disabled={off}
        onChange={(event) => onChange({ provider: event.target.value as typeof value.provider })}>
        <option value="local">このPC内のAI（無料・文章はPCの外に出ない）</option>
        <option value="openai">OpenAI（外部・有料）</option>
        <option value="anthropic">Anthropic（外部・有料）</option>
        <option value="compare">比べる：OpenAI と Anthropic の両方で整形して並べる（試験用）</option>
      </select>
      {value.provider !== "local" && <p className="detail">外部のAIを選ぶと、整形・作文モードで録音した文章（文字だけ。音声は送りません）がそのサービスへ送られ、使った分だけ料金がかかります（1回あたり約0.06円、比べるときは2回分）。設定に応じて、話し手の分野・辞書の登録語と使う場面・分野の用語集・画面の文字（「画面の言葉を手がかりにする」がオンのとき。最大2000字で、画面に映っていればメールやPC内のAIで作った文も含みます）・作文の参考にするコピー中の文章と直前に作った文章も一緒に送ります。</p>}
      {oneService && <Toggle label="応答が遅いときやモデルを使えないときは、もう一方のAIにも頼む"
        checked={value.fallback} disabled={off} onChange={(fallback) => onChange({ fallback })}>選んだAIが一定時間（短い文で6秒、長い文ほど長く、最大20秒）答えないときと、選んだAIのモデルが提供終了などで使えないときだけ、もう一方のAIにも同じ文章を送ります（キーを保存している場合）。もう一方が書いたときは画面でお知らせします。</Toggle>}
      {oneService && value.fallback && <p className="detail">その回は料金が2回分かかることがあります。</p>}
    </div>

    {value.provider === "local"
      ? <LocalModel value={value} models={localModels} disabled={disabled} onChange={(model) => onChange({ model })} />
      : <CloudServices provider={value.provider} disabled={off} />}

    <div className="setup-item">
      <Help as="h3" title="話し手の分野">よく話す分野や、よく使う種類の言葉を書いておくと、整形のAIが専門用語を正しい字で書きやすくなります（例: 「衝」）。辞書の「使う場面」とあわせて、整形のたびにAIへ伝えます。</Help>
      <textarea aria-label="話し手の分野" rows={2} maxLength={300} disabled={off} value={value.profile}
        onChange={(event) => onChange({ profile: event.target.value })} />
    </div>

    <div className="setup-item">
      <Help as="h3" title="入力のしかた">見比べて確かめたあとで、元の文の部分（「――― 元の文 ―――」から下）を消してください。</Help>
      <Toggle label="整えた文の下に、元の文（話した言葉に忠実な書き起こし）も入力する" checked={value.append_original} disabled={off}
        onChange={(append_original) => onChange({ append_original })} />
    </div>
  </section>;
}
