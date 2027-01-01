import { useState } from "react";
import type { Candidate } from "../../shared/bindings/Candidate";
import type { DictionaryEntry } from "../../shared/bindings/DictionaryEntry";
import {
  dictionaryCandidates, removeDictionaryCandidate, removeScreenWordCandidate, screenWordCandidates,
} from "../../shared/commands";
import { useAppEvent } from "../../shared/events";
import { Help } from "../fields/Help";
import { addAliases } from "./DictionaryEditor";

/// The glossary's limit (characters), as in the settings and `glossary::MAX_CHARS`.
export const GLOSSARY_MAX_CHARS = 4000;

/// The entries list with `candidate` registered: its spelling becomes an alias of the
/// term (a new entry when the dictionary lacks the term, not used as a recognition hint,
/// since the alias already fixes it and the field glossary covers hints).
export function withCandidate(entries: DictionaryEntry[], candidate: Candidate, newId: () => string): DictionaryEntry[] {
  const existing = entries.find((entry) => entry.term === candidate.term);
  if (candidate.near.length > 0) {
    const both = (known: string[], added: string[]) => [...new Set([...known, ...added])];
    if (existing) {
      return entries.map((entry) => entry === existing
        ? { ...entry, near_aliases: both(entry.near_aliases, [candidate.alias]), near: both(entry.near, candidate.near) } : entry);
    }
    return [...entries, { id: newId(), term: candidate.term, aliases: [], enabled: true, note: "", hint: false,
      near_aliases: [candidate.alias], near: candidate.near }];
  }
  if (existing) {
    if (existing.aliases.includes(candidate.alias)) return entries;
    return entries.map((entry) => entry === existing ? { ...entry, aliases: [...entry.aliases, candidate.alias] } : entry);
  }
  return [...entries, { id: newId(), term: candidate.term, aliases: [candidate.alias], enabled: true, note: "", hint: false,
    near_aliases: [], near: [] }];
}

/// The glossary text with `word` added at the end (unchanged when it already holds it).
export function withGlossaryWord(glossary: string, word: string): string {
  const terms = glossary.split(/[\n\r、,，　 ]/).map((term) => term.trim());
  if (terms.includes(word)) return glossary;
  const trimmed = glossary.trimEnd();
  return trimmed ? `${trimmed}\n${word}` : word;
}

/// One suggestion with its buttons. One with a condition shows the words it was found
/// near, to be changed before it is registered.
export function CandidateRow({ candidate, disabled, onRegister, onDismiss }: {
  candidate: Candidate; disabled: boolean; onRegister: (candidate: Candidate) => void; onDismiss: () => void;
}) {
  const conditional = candidate.near.length > 0;
  const [typed, setTyped] = useState(candidate.near.join("、"));
  const near = addAliases([], typed, "");
  return <li>
    <span>「{candidate.alias}」→「{candidate.term}」</span>
    <button type="button" disabled={disabled || (conditional && near.length === 0)}
      onClick={() => onRegister({ ...candidate, near })}>登録</button>
    <button type="button" disabled={disabled} onClick={onDismiss}>いらない</button>
    {conditional && <label className="candidate-near">
      次の言葉が近くにあるときだけ直す（「、」で区切って足せます）
      <input type="text" value={typed} disabled={disabled} maxLength={1000} onChange={(event) => setTyped(event.target.value)} />
    </label>}
  </li>;
}

type Props = {
  entries: DictionaryEntry[];
  glossary: string;
  disabled: boolean;
  onChange: (entries: DictionaryEntry[]) => void;
  onGlossaryChange: (glossary: string) => void;
};

/// Corrections by the drafting AI (glossary or dictionary terms) and by the user in the
/// text box, offered as entries,
/// and names often on the screen, offered for the glossary.
/// Kept by the app only while it runs; nothing is registered without a press.
export function DictionarySuggestions({ entries, glossary, disabled, onChange, onGlossaryChange }: Props) {
  const [candidates, setCandidates] = useState<Candidate[]>([]);
  const [screenWords, setScreenWords] = useState<string[]>([]);

  const refresh = () => {
    void dictionaryCandidates().then(setCandidates).catch(() => undefined);
    void screenWordCandidates().then(setScreenWords).catch(() => undefined);
  };
  useAppEvent("dictionary_candidates", refresh, refresh);

  const remove = (candidate: Candidate, dismissed: boolean) => {
    setCandidates((list) => list.filter((c) => c.term !== candidate.term || c.alias !== candidate.alias));
    void removeDictionaryCandidate(candidate, dismissed).catch(() => undefined);
  };

  const removeWord = (word: string, dismissed: boolean) => {
    setScreenWords((list) => list.filter((w) => w !== word));
    void removeScreenWordCandidate(word, dismissed).catch(() => undefined);
  };

  if (candidates.length === 0 && screenWords.length === 0) return null;
  return <div className="row dictionary-suggestions" role="group" aria-label="辞書の候補">
    {candidates.length > 0 && <>
    <Help as="h3" title="辞書の候補">整形モードのAIが用語を直した箇所と、入力したあとに自分で直した言葉（上の設定がオンのとき）です。登録すると、次からふだんの入力でもこの書き方を用語に置き換えます。左側がふだんの言葉（例:「設計」→「赤経」）のときは、どの話でも置き換わるので登録しないでください（条件の言葉が付いた候補は、その言葉が近くにあるときだけ置き換えます）。登録したあと「保存して適用」で保存します。候補はアプリを閉じると消えます。</Help>
    <ul>
      {candidates.map((candidate) => <CandidateRow key={[candidate.term, candidate.alias, ...candidate.near].join("\u0000")}
        candidate={candidate} disabled={disabled}
        onRegister={(chosen) => {
          onChange(withCandidate(entries, chosen, () => crypto.randomUUID()));
          remove(candidate, false);
        }}
        onDismiss={() => remove(candidate, true)} />)}
    </ul>
    </>}
    {screenWords.length > 0 && <>
    <Help as="h3" title="画面によく出る言葉">録音中に画面に何度も出ていて、用語集にも辞書にもない言葉です。用語集に追加すると、画面に出ているときに聞き取りの手がかりになり、整形のAIもこの表記を使います。追加したあと「保存して適用」で保存します。候補はアプリを閉じると消えます。</Help>
    <ul>
      {screenWords.map((word) => <li key={word}>
        <span>「{word}」</span>
        <button type="button" disabled={disabled || withGlossaryWord(glossary, word).length > GLOSSARY_MAX_CHARS} onClick={() => {
          onGlossaryChange(withGlossaryWord(glossary, word));
          removeWord(word, false);
        }}>用語集に追加</button>
        <button type="button" disabled={disabled} onClick={() => removeWord(word, true)}>いらない</button>
      </li>)}
    </ul>
    </>}
  </div>;
}
