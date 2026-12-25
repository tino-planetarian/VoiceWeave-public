// The three-way merge that keeps unsaved edits when settings change elsewhere (N-04/G-14).
const assert = require('node:assert/strict');
const { test } = require('node:test');
const { load } = require('./ui.cjs');
const { afterSave, bringIn, isOlder, isRevisionConflict, mergeSettings } = load('settings/state/settingsMerge.ts');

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
  const { value, conflicts } = mergeSettings(base, mine, theirs);
  assert.deepEqual(conflicts, []);
  assert.equal(value.revision, 5);
  assert.equal(value.punctuation.mode, 'rule');
  assert.equal(value.dictionary.length, 3);
  assert.equal(value.polish.provider, 'local');
});

test('the same setting changed on both sides keeps the screen value and is reported', () => {
  const mine = { ...base, polish: { ...base.polish, provider: 'openai' } };
  const theirs = { ...base, revision: 6, polish: { ...base.polish, provider: 'anthropic', model: 'x' } };
  const { value, conflicts } = mergeSettings(base, mine, theirs);
  assert.deepEqual(conflicts, ['polish.provider']);
  assert.equal(value.polish.provider, 'openai');
  // The other part of the same group, changed only elsewhere, comes in.
  assert.equal(value.polish.model, 'x');
  assert.equal(value.revision, 6);
});

test('no edits on screen take the file as it is; equal changes are no conflict', () => {
  const theirs = { ...base, revision: 7, punctuation: { mode: 'rule' } };
  assert.deepEqual(mergeSettings(base, base, theirs).value, theirs);
  const both = { ...base, punctuation: { mode: 'rule' } };
  assert.deepEqual(mergeSettings(base, both, { ...both, revision: 8 }).conflicts, []);
});

test('an answer older than the settings on screen is not taken in (C3-06)', () => {
  assert.equal(isOlder({ revision: 4 }, { revision: 5 }), true);
  assert.equal(isOlder({ revision: 5 }, { revision: 5 }), false);
  assert.equal(isOlder({ revision: 6 }, { revision: 5 }), false);
  assert.equal(isOlder({ revision: 1 }, null), false);
});

test('only a save refused for a change elsewhere is retried (C3-06)', () => {
  assert.equal(isRevisionConflict('設定が別の操作で変更されました。再読み込みしてください'), true);
  assert.equal(isRevisionConflict(new Error('処理中です。音声入力が終わってから設定を保存してください')), false);
});

test('a save answer older than the screen is not taken, and edits made while saving stay', () => {
  // Review 2026-12-14, C4-10.
  const sent = { ...base, revision: 4 };
  const result = { ...base, revision: 5 };
  // A reload already brought revision 6.
  const newer = { value: { ...base, revision: 6 }, saved: { ...base, revision: 6 } };
  assert.equal(afterSave(newer, sent, result), newer);
  // Nothing edited meanwhile: the saved settings.
  assert.deepEqual(afterSave({ value: sent, saved: sent }, sent, result), { value: result, saved: result });
  // A word added while the save was on its way stays on screen, still unsaved.
  const mine = { ...sent, dictionary: [...base.dictionary, { from: 'c', to: 'C' }] };
  const taken = afterSave({ value: mine, saved: sent }, sent, result);
  assert.equal(taken.value.dictionary.length, 2);
  assert.equal(taken.value.revision, 5);
  assert.equal(taken.saved.dictionary.length, 1);
});

test('settings saved elsewhere are taken as they are when nothing was edited', () => {
  const latest = { ...base, revision: 5, punctuation: { mode: 'rule' } };
  const first = { screen: { value: latest, saved: latest }, edited: false, conflicts: 0 };
  assert.deepEqual(bringIn({ value: null, saved: null }, latest), first);
  assert.deepEqual(bringIn({ value: base, saved: base }, latest), first);
  // An answer that is older than the screen changes nothing.
  const screen = { value: latest, saved: latest };
  assert.equal(bringIn(screen, base).screen, screen);
});

test('edits on screen survive a change elsewhere, and clashes are counted', () => {
  const mine = { ...base, punctuation: { mode: 'rule' }, polish: { ...base.polish, model: 'gemma3:4b' } };
  const latest = { ...base, revision: 5, polish: { provider: 'openai', model: 'other' } };
  const { screen, edited, conflicts } = bringIn({ value: mine, saved: base }, latest);
  assert.equal(edited, true);
  assert.equal(conflicts, 1);
  assert.deepEqual(screen.saved, latest);
  assert.deepEqual(screen.value, { ...latest, punctuation: { mode: 'rule' }, polish: { provider: 'openai', model: 'gemma3:4b' } });
});

test('a switch made outside the form is not taken for an edit on screen', () => {
  const ai = (settings) => ({ ...settings, punctuation: { mode: 'local_ai' } });
  const latest = { ...ai(base), revision: 5 };
  assert.deepEqual(bringIn({ value: base, saved: base }, latest, ai), { screen: { value: latest, saved: latest }, edited: false, conflicts: 0 });
  // With an edit elsewhere on the screen: the switch comes in, the edit stays, no clash.
  const mine = { ...base, polish: { ...base.polish, provider: 'openai' } };
  const { screen, conflicts } = bringIn({ value: mine, saved: base }, latest, ai);
  assert.equal(screen.value.punctuation.mode, 'local_ai');
  assert.equal(screen.value.polish.provider, 'openai');
  assert.equal(conflicts, 0);
});
