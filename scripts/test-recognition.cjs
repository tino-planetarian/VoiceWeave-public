// What the settings window says about recognition: whether a model is missing, and whether
// recognizing while speaking works on this PC.
const assert = require('node:assert/strict');
const { test } = require('node:test');
const { load } = require('./ui.cjs');
const { recognitionNow } = load('settings/state/recognition.ts');

const settings = (preset, mode = 'local') => ({ recognition: { mode, preset } });
const engine = { enabled: true, phase: 'ready', active_preset: 'standard', external_override: false, device: 'cuda' };
const model = (preset, files_present = true) => ({ preset, files_present, location: files_present ? 'managed' : null });
const now = (change = {}) => recognitionNow({
  screen: settings('standard'), saved: settings('standard'), engine, models: [model('standard')],
  installing: false, captureEnabled: true, gpuMissing: false, ...change,
});

test('the chosen model is asked for, not always the standard one (A5-05)', () => {
  assert.equal(now().needsModel, false);
  assert.equal(now({ models: [model('standard', false)] }).needsModel, true);
  const parakeet = { screen: settings('parakeet-ja'), models: [model('standard', false), model('parakeet-ja')] };
  assert.equal(now(parakeet).needsModel, false);
});

test('no model is asked for while it is not known, being installed, or not needed', () => {
  const missing = { models: [model('standard', false)] };
  assert.equal(now({ models: [] }).needsModel, false);
  assert.equal(now({ ...missing, installing: true }).needsModel, false);
  assert.equal(now({ ...missing, captureEnabled: false }).needsModel, false);
  assert.equal(now({ ...missing, saved: settings('standard', 'cloud') }).needsModel, false);
  assert.equal(now({ ...missing, engine: { ...engine, external_override: true } }).needsModel, false);
});

test('Whisper on the CPU is told apart from Parakeet, which belongs there (A5-04/C5-07)', () => {
  assert.equal(now().whisperOnCpu, false);
  assert.equal(now({ gpuMissing: true }).whisperOnCpu, true);
  assert.equal(now({ engine: { ...engine, device: 'cpu' } }).whisperOnCpu, true);
  // Still being prepared: where it will run is not known yet.
  assert.equal(now({ engine: { ...engine, phase: 'loading', device: 'cpu' } }).whisperOnCpu, false);
  assert.equal(now({ engine: { ...engine, active_preset: 'parakeet-ja', device: 'cpu' }, gpuMissing: true }).whisperOnCpu, false);
  assert.equal(now({ saved: settings('standard', 'cloud'), gpuMissing: true }).whisperOnCpu, false);
});

test('the engine is named by where it runs', () => {
  assert.equal(now().label, '利用可能（GPU）');
  assert.equal(now({ engine: { ...engine, device: 'cpu' } }).label, '利用可能（CPU）');
  assert.equal(now({ saved: settings('standard', 'cloud') }).label, '利用可能（クラウド・Groq）');
  assert.equal(now({ engine: { ...engine, phase: 'loading' } }).label, 'モデルを検査・準備中…');
  assert.match(now({ engine: { ...engine, phase: 'unavailable' } }).label, /利用できません/);
  assert.equal(now({ engine: { ...engine, enabled: false, phase: null } }).label, null);
});
