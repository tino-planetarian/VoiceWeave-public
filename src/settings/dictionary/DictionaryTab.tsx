import type { Settings } from "../../shared/bindings/Settings";
import { glossaryWithDefaults } from "../../shared/commands";
import { Group } from "../fields/Group";
import { Toggle } from "../fields/Toggle";
import type { SettingsForm } from "../state/useSettings";
import { DictionaryEditor } from "./DictionaryEditor";
import { DictionarySuggestions, GLOSSARY_MAX_CHARS } from "./DictionarySuggestions";

/** The words the user registered, and the terms of their fields. */
export function DictionaryTab({ form, settings }: { form: SettingsForm; settings: Settings }) {
  const { entries, glossary } = settings.dictionary;
  const change = (part: Partial<Settings["dictionary"]>) => form.changeIn("dictionary", part);
  return <>
    <Group id="dictionary-title" title="辞書" help={<>「語」には、正しく入力してほしい表記（固有名詞など）を書きます。認識の手がかりとして使います（目安として合計200文字まで）。「よくある誤認識」には、登録しないと誤って出てしまう書き方を書くと、その語に置き換えます。1つの語にいくつでも登録できます。</>}>
      <DictionaryEditor entries={entries} disabled={form.busy} onChange={(entries) => change({ entries })} />
      <Toggle label="入力したあとに直した言葉を、辞書の候補に出す（試験中）" {...form.toggle("watch_corrections")} disabled={form.busy}
        note="入力したあと最長1分、入力した欄の文字を読みます（保存も送信もしません）。候補は、押したときだけ登録します。">「クロード」を「Claude」に直すと、下の候補に出ます。出すのは、カタカナ・英字・漢字の3文字以上の言葉を短く直したときです。漢字の言葉は、「回帰日食」と「皆既日食」のように読みが似ているときだけ出します（読みはWindowsの機能で調べ、外へは送りません）。1〜2文字の漢字（「賞」→「衝」など）は、読みが似ていて、同じ文に手がかりの言葉（「土星」など）があるときだけ、その言葉を条件に付けて出します。文の書き換えは出しません。別の欄に移る、送信する、次の録音を始めると、そこで読み終わります。欄の文字は、入力した文を探すために前後も読みます。パスワード欄は読みません。Meryのように、欄の文字を読めないアプリでは候補が出ません。F8とF9の入力が対象です。</Toggle>
      <DictionarySuggestions entries={entries} glossary={glossary} disabled={form.busy}
        onChange={(entries) => change({ entries })} onGlossaryChange={(glossary) => change({ glossary })} />
    </Group>
    <Group id="glossary-title" title="分野の用語集" help={<>よく話す分野の用語を、「、」か改行で区切って書きます。整形モードのAIには毎回この一覧を伝え、この分野の言葉はこの表記を優先させます。「画面の言葉を手がかりにする」をオンにすると、画面に出ている用語だけを聞き取りのヒントにも使います。</>}>
      <div className="row">
      <textarea aria-label="分野の用語集" rows={8} maxLength={GLOSSARY_MAX_CHARS} disabled={form.busy} value={glossary}
        onChange={(event) => change({ glossary: event.target.value })} />
      <div className="inline">
        <button type="button" disabled={form.busy}
          onClick={() => void glossaryWithDefaults(glossary).then((glossary) => change({ glossary }))}>初期の用語集から足りない語を追加</button>
        <p className="detail">{glossary.length} / {GLOSSARY_MAX_CHARS} 文字（追加したあと「保存して適用」で保存）</p>
      </div>
      </div>
    </Group>
  </>;
}
