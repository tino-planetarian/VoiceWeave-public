import { useState } from "react";
import type { DictionaryEntry } from "../../shared/bindings/DictionaryEntry";
import type { DictionaryPreview } from "../../shared/bindings/DictionaryPreview";
import { previewDictionary } from "../../shared/commands";
import { Toggle } from "../fields/Toggle";

export const MAX_ENTRIES = 200;

/// Aliases typed in one go may be separated by 、 or commas.
export function splitAliases(text: string): string[] {
  return text.split(/[、,，]/).map((alias) => alias.trim()).filter((alias) => alias.length > 0);
}

/// Add aliases to a list, skipping blanks, duplicates and the term itself.
export function addAliases(current: string[], typed: string, term: string): string[] {
  const next = [...current];
  for (const alias of splitAliases(typed)) {
    if (alias !== term.trim() && !next.includes(alias)) next.push(alias);
  }
  return next;
}

type Draft = {
  id: string | null; term: string; aliases: string[]; aliasInput: string; note: string; hint: boolean;
  /// Misrecognitions replaced only near certain words, both as typed (split at 、).
  conditional: boolean; nearAliases: string; near: string;
};
const emptyDraft: Draft = { id: null, term: "", aliases: [], aliasInput: "", note: "", hint: true,
  conditional: false, nearAliases: "", near: "" };

/// The registered words, a form for one of them, and a try-out before saving.
export function DictionaryEditor({ entries, disabled, onChange }: {
  entries: DictionaryEntry[]; disabled: boolean; onChange: (entries: DictionaryEntry[]) => void;
}) {
  const [draft, setDraft] = useState<Draft>(emptyDraft);
  const [sample, setSample] = useState("");
  const [result, setResult] = useState<DictionaryPreview | null>(null);
  const editing = draft.id !== null;
  const pendingAliases = addAliases(draft.aliases, draft.aliasInput, draft.term);
  const duplicateTerm = !editing && entries.some((entry) => entry.term === draft.term.trim());
  const nearAliases = draft.conditional ? addAliases([], draft.nearAliases, draft.term) : [];
  const near = draft.conditional ? addAliases([], draft.near, "") : [];
  const conditionOpen = nearAliases.length === 0 !== (near.length === 0);
  const canSave = draft.term.trim().length > 0 && !duplicateTerm && !conditionOpen
    && (editing || entries.length < MAX_ENTRIES);

  const commit = () => {
    if (!canSave) return;
    const entry = {
      id: draft.id ?? crypto.randomUUID(),
      term: draft.term.trim(),
      aliases: pendingAliases,
      enabled: editing ? entries.find((e) => e.id === draft.id)?.enabled ?? true : true,
      note: draft.note.trim(),
      hint: draft.hint,
      near_aliases: nearAliases,
      near,
    };
    onChange(editing ? entries.map((e) => e.id === entry.id ? entry : e) : [...entries, entry]);
    setDraft(emptyDraft);
  };

  return <>
    <div className="row dictionary-form" role="group" aria-label={editing ? "辞書の語を編集" : "辞書に語を登録"}>
      <label>
        語
        <input type="text" value={draft.term} disabled={disabled} maxLength={100} placeholder="例: Claude"
          onChange={(event) => setDraft({ ...draft, term: event.target.value })} />
      </label>
      <label>
        よくある誤認識
        <span className="inline">
          <input type="text" value={draft.aliasInput} disabled={disabled} maxLength={100} placeholder="例: クロード"
            onChange={(event) => setDraft({ ...draft, aliasInput: event.target.value })}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                setDraft({ ...draft, aliases: pendingAliases, aliasInput: "" });
              }
            }} />
          <button type="button" disabled={disabled || !draft.aliasInput.trim()}
            onClick={() => setDraft({ ...draft, aliases: pendingAliases, aliasInput: "" })}>追加</button>
        </span>
      </label>
      <label>
        使う場面（任意・整形モードのAIに伝えます）
        <input type="text" value={draft.note} disabled={disabled} maxLength={100}
          placeholder="例: AIの名前（Anthropic社）。AIやアプリの話をするときに使う"
          onChange={(event) => setDraft({ ...draft, note: event.target.value })} />
      </label>
      <Toggle label="聞き取りのヒントにも使う" checked={draft.hint} disabled={disabled}
        onChange={(hint) => setDraft({ ...draft, hint })}>オフにすると、聞き取りの前のヒントには使わず、置き換えと整形のAIへの説明だけに使います。話していないのに書かれる言葉（珍しい作品名など）や、ふつうの言葉と取り違えやすい言葉（Claude とクラウドなど）はオフがおすすめです。</Toggle>
      <Toggle label="ふつうの言葉と同じ書き方を、条件つきで直す" checked={draft.conditional} disabled={disabled}
        onChange={(conditional) => setDraft({ ...draft, conditional })}>「賞」を「衝」に直したいが、ふだんの「賞」はそのままにしたい、というときに使います。同じ文の中（前後40文字まで）に「近くにある言葉」のどれかがあるときだけ直します。「受賞」「賞金」「小さい」のような、ほかの言葉の一部は直しません。同じ文に「土星」とふだんの「賞」があると、それも直します。</Toggle>
      {draft.conditional && <>
        <label>
          直したい書き方（「、」で区切る）
          <input type="text" value={draft.nearAliases} disabled={disabled} maxLength={300} placeholder="例: 賞、章"
            onChange={(event) => setDraft({ ...draft, nearAliases: event.target.value })} />
        </label>
        <label>
          近くにある言葉（「、」で区切る）
          <input type="text" value={draft.near} disabled={disabled} maxLength={1000} placeholder="例: 土星、木星、火星、惑星"
            onChange={(event) => setDraft({ ...draft, near: event.target.value })} />
        </label>
        {conditionOpen && <p className="detail warning">「直したい書き方」と「近くにある言葉」の両方を入れてください。</p>}
      </>}
      {draft.aliases.length > 0 && <ul className="alias-chips" aria-label="追加した誤認識">
        {draft.aliases.map((alias) => <li key={alias}>
          {alias}
          <button type="button" aria-label={`${alias}を外す`} disabled={disabled}
            onClick={() => setDraft({ ...draft, aliases: draft.aliases.filter((a) => a !== alias) })}>×</button>
        </li>)}
      </ul>}
      {duplicateTerm && <p className="detail warning">この語はすでに登録されています。一覧の「編集」から誤認識を追加してください。</p>}
      <div className="inline">
        <button type="button" disabled={disabled || !canSave} onClick={commit}>{editing ? "変更を反映" : "登録"}</button>
        {editing && <button type="button" disabled={disabled} onClick={() => setDraft(emptyDraft)}>編集をやめる</button>}
      </div>
    </div>

    <div className="row">{entries.length === 0
      ? <p className="detail">登録はまだありません。</p>
      : <table className="dictionary-list">
        <thead><tr><th scope="col">語</th><th scope="col">よくある誤認識</th><th scope="col">ヒント</th><th scope="col">使う</th><th scope="col"><span className="visually-hidden">操作</span></th></tr></thead>
        <tbody>{entries.map((entry) => <tr key={entry.id} className={entry.enabled ? undefined : "disabled-entry"}>
          <td>{entry.term}{entry.note && <span className="detail entry-note">{entry.note}</span>}</td>
          <td>{entry.aliases.length || entry.near_aliases.length ? entry.aliases.join("、") : <span className="detail">（置き換えなし）</span>}
            {entry.near_aliases.length > 0 && <span className="entry-near">{entry.near_aliases.join("、")}<span className="detail entry-note">近くに {entry.near.join("、")}</span></span>}</td>
          <td><input type="checkbox" checked={entry.hint} disabled={disabled || !entry.enabled} aria-label={`${entry.term}を聞き取りのヒントにも使う`}
            onChange={(event) => onChange(entries.map((e) => e.id === entry.id ? { ...e, hint: event.target.checked } : e))} /></td>
          <td><input type="checkbox" checked={entry.enabled} disabled={disabled} aria-label={`${entry.term}を使う`}
            onChange={(event) => onChange(entries.map((e) => e.id === entry.id ? { ...e, enabled: event.target.checked } : e))} /></td>
          <td className="row-actions">
            <button type="button" disabled={disabled}
              onClick={() => setDraft({ id: entry.id, term: entry.term, aliases: entry.aliases, aliasInput: "", note: entry.note, hint: entry.hint,
                conditional: entry.near_aliases.length > 0, nearAliases: entry.near_aliases.join("、"), near: entry.near.join("、") })}>編集</button>
            <button type="button" disabled={disabled}
              onClick={() => onChange(entries.filter((e) => e.id !== entry.id))}>削除</button>
          </td>
        </tr>)}</tbody>
      </table>}
    <p className="detail">{entries.length} / {MAX_ENTRIES} 件</p></div>

    <div className="row">
      <label className="stacked">
        置き換えを試す（保存前の内容で確認できます。この文は保存しません）
        <span className="inline">
          <input type="text" value={sample} maxLength={500} onChange={(event) => setSample(event.target.value)} />
          <button type="button" disabled={!sample.trim()} onClick={() => {
            void previewDictionary(sample, entries).then(setResult).catch(() => setResult(null));
          }}>試す</button>
        </span>
      </label>
      {result && <p className="detail">結果: {result.text}（置き換え {result.replacements} か所） · ヒント: {result.hints.length ? result.hints.join("、") : "なし"}</p>}
    </div>
  </>;
}
