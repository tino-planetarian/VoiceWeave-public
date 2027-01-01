// Render the real dictionary editor with synthetic entries. No settings are written.
const assert = require('node:assert/strict');
const { test } = require('node:test');
const { load, render: html } = require('./ui.cjs');
const { DictionaryEditor, addAliases, splitAliases } = load('settings/dictionary/DictionaryEditor.tsx');
const render = (props) => html(DictionaryEditor, { entries: [], disabled: false, onChange() {}, ...props });

test('aliases split on Japanese and ASCII commas and drop blanks', () => {
  assert.deepEqual(splitAliases('ぼいすうぃーぶ、 ボイス ウィーブ ,,VW，'), ['ぼいすうぃーぶ', 'ボイス ウィーブ', 'VW']);
  assert.deepEqual(splitAliases('   '), []);
});

test('adding aliases skips duplicates, blanks and the term itself', () => {
  assert.deepEqual(addAliases(['クロード'], 'クラウド、クロード', 'Claude'), ['クロード', 'クラウド']);
  assert.deepEqual(addAliases([], 'Claude、 ', 'Claude'), []);
});

test('registered words are compact table rows with their aliases', () => {
  const html = render({ entries: [
    { id: 'a', term: 'Claude', aliases: ['クロード', 'クラウド'], enabled: true, note: '', hint: true, near_aliases: [], near: [] },
    { id: 'b', term: 'VoiceWeave', aliases: [], enabled: false, note: '', hint: true, near_aliases: [], near: [] },
  ] });
  assert.match(html, /<table class="dictionary-list">/);
  assert.match(html, /<td>Claude<\/td><td>クロード、クラウド<\/td>/);
  assert.match(html, /（置き換えなし）/);
  assert.match(html, /class="disabled-entry"/);
  assert.match(html, /2 \/ 200 件/);
  assert.doesNotMatch(html, /登録はまだありません/);
});

test('an empty dictionary explains itself and the form starts empty with registration disabled', () => {
  const html = render({});
  assert.match(html, /登録はまだありません/);
  assert.match(html, /disabled=""[^>]*>登録<\/button>/);
});

test('a misrecognition with a condition is listed with the words it needs', () => {
  const html = render({ entries: [
    { id: 'a', term: '衝', aliases: [], enabled: true, note: '', hint: false, near_aliases: ['賞'], near: ['土星', '木星'] },
  ] });
  assert.match(html, /賞<span[^>]*>近くに 土星、木星</);
  assert.doesNotMatch(html, /（置き換えなし）/);
  assert.match(html, /条件つきで直す/);
});

test('a suggestion with a condition is registered with it, apart from the plain ones', () => {
  const { withCandidate, CandidateRow } = load('settings/dictionary/DictionarySuggestions.tsx');
  const id = () => 'new';
  const saturn = { term: '衝', alias: '賞', near: ['土星'] };
  const [entry, ...none] = withCandidate([], saturn, id);
  assert.equal(none.length, 0);
  assert.deepEqual([entry.aliases, entry.near_aliases, entry.near], [[], ['賞'], ['土星']]);
  // Another planet goes to the same entry.
  const more = withCandidate([entry], { ...saturn, near: ['土星', '木星'] }, id);
  assert.deepEqual(more.map((e) => [e.near_aliases, e.near]), [[['賞'], ['土星', '木星']]]);
  // One without a condition is an ordinary alias.
  const plain = withCandidate(more, { term: 'Claude', alias: 'クロード', near: [] }, id);
  assert.deepEqual([plain[1].aliases, plain[1].near_aliases], [['クロード'], []]);
  const row = (candidate) => html(CandidateRow, { candidate, disabled: false, onRegister() {}, onDismiss() {} });
  assert.match(row(saturn), /近くにあるときだけ直す.*value="土星"/);
  assert.doesNotMatch(row({ ...saturn, near: [] }), /近くにあるときだけ/);
});
