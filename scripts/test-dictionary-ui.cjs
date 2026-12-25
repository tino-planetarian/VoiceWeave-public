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
    { id: 'a', term: 'Claude', aliases: ['クロード', 'クラウド'], enabled: true, note: '', hint: true },
    { id: 'b', term: 'VoiceWeave', aliases: [], enabled: false, note: '', hint: true },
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
