import type { Settings } from "../../shared/bindings/Settings";
import { glossaryWithDefaults } from "../../shared/commands";
import { Help } from "../fields/Help";
import type { SettingsForm } from "../state/useSettings";
import { DictionaryEditor } from "./DictionaryEditor";
import { DictionarySuggestions, GLOSSARY_MAX_CHARS } from "./DictionarySuggestions";

/** The words the user registered, and the terms of their fields. */
export function DictionaryTab({ form, settings }: { form: SettingsForm; settings: Settings }) {
  const { entries, glossary } = settings.dictionary;
  const change = (part: Partial<Settings["dictionary"]>) => form.changeIn("dictionary", part);
  return <>
    <section className="panel" aria-labelledby="dictionary-title">
      <Help as="h2" id="dictionary-title" title="辞書">「語」には、正しく入力してほしい表記（固有名詞など）を書きます。認識の手がかりとして使います（目安として合計200文字まで）。「よくある誤認識」には、登録しないと誤って出てしまう書き方を書くと、その語に置き換えます。1つの語にいくつでも登録できます。</Help>
      <DictionaryEditor entries={entries} disabled={form.busy} onChange={(entries) => change({ entries })} />
      <DictionarySuggestions entries={entries} glossary={glossary} disabled={form.busy}
        onChange={(entries) => change({ entries })} onGlossaryChange={(glossary) => change({ glossary })} />
    </section>
    <section className="panel setup-item" aria-labelledby="glossary-title">
      <Help as="h2" id="glossary-title" title="分野の用語集">よく話す分野の用語を、「、」か改行で区切って書きます。整形モードのAIには毎回この一覧を伝え、この分野の言葉はこの表記を優先させます。「画面の言葉を手がかりにする」をオンにすると、画面に出ている用語だけを聞き取りのヒントにも使います。</Help>
      <textarea aria-label="分野の用語集" rows={8} maxLength={GLOSSARY_MAX_CHARS} disabled={form.busy} value={glossary}
        onChange={(event) => change({ glossary: event.target.value })} />
      <div className="alias-row">
        <button type="button" disabled={form.busy}
          onClick={() => void glossaryWithDefaults(glossary).then((glossary) => change({ glossary }))}>初期の用語集から足りない語を追加</button>
        <p className="detail">{glossary.length} / {GLOSSARY_MAX_CHARS} 文字（追加したあと「保存して適用」で保存）</p>
      </div>
    </section>
  </>;
}
