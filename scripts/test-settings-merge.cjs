// The three-way merge that keeps unsaved edits when settings change elsewhere (N-04/G-14).
const assert = require('node:assert/strict');
const { test } = require('node:test');
const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');
const compiled = ts.transpileModule(
  fs.readFileSync(path.join(__dirname, '../src/settingsMerge.ts'), 'utf8'),
  { compilerOptions: { module: ts.ModuleKind.CommonJS } },
).outputText;
const merge = {};
new Function('require', 'exports', compiled)(require, merge);

const base = {
  revision: 4,
  polish: { provider: 'local', model: 'qwen2.5:7b' },
  punctuation: { mode: 'ai' },
  dictionary: [{ from: 'ぼいすうぃーぶ', to: 'VoiceWeave' }],
};

test('a change made elsewhere comes in and the edit on screen stays', () => {
  // On screen: two words added to the dictionary. Elsewhere: punctuation by rule.
  const mine = { ...base, dictionary: [...base.dictionary, { from: 'a', to: 'A' }, { from: 'b', to: 'B' }] };
  const theirs = { ...base, revision: 5, punctuation: { mode: 'rule' } };
  const { value, conflicts } = merge.mergeSettings(base, mine, theirs);
  assert.deepEqual(conflicts, []);
  assert.equal(value.revision, 5);
  assert.equal(value.punctuation.mode, 'rule');
  assert.equal(value.dictionary.length, 3);
  assert.equal(value.polish.provider, 'local');
});

test('the same setting changed on both sides keeps the screen value and is reported', () => {
  const mine = { ...base, polish: { ...base.polish, provider: 'openai' } };
  const theirs = { ...base, revision: 6, polish: { ...base.polish, provider: 'anthropic', model: 'x' } };
  const { value, conflicts } = merge.mergeSettings(base, mine, theirs);
  assert.deepEqual(conflicts, ['polish.provider']);
  assert.equal(value.polish.provider, 'openai');
  // The other part of the same group, changed only elsewhere, comes in.
  assert.equal(value.polish.model, 'x');
  assert.equal(value.revision, 6);
});

test('no edits on screen take the file as it is; equal changes are no conflict', () => {
  const theirs = { ...base, revision: 7, punctuation: { mode: 'rule' } };
  assert.deepEqual(merge.mergeSettings(base, base, theirs).value, theirs);
  const both = { ...base, punctuation: { mode: 'rule' } };
  assert.deepEqual(merge.mergeSettings(base, both, { ...both, revision: 8 }).conflicts, []);
});

test('an answer older than the settings on screen is not taken in (C3-06)', () => {
  assert.equal(merge.isOlder({ revision: 4 }, { revision: 5 }), true);
  assert.equal(merge.isOlder({ revision: 5 }, { revision: 5 }), false);
  assert.equal(merge.isOlder({ revision: 6 }, { revision: 5 }), false);
  assert.equal(merge.isOlder({ revision: 1 }, null), false);
});

test('only a save refused for a change elsewhere is retried (C3-06)', () => {
  assert.equal(merge.isRevisionConflict('設定が別の操作で変更されました。再読み込みしてください'), true);
  assert.equal(merge.isRevisionConflict(new Error('処理中です。音声入力が終わってから設定を保存してください')), false);
});
