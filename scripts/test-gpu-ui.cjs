// Render the real GPU panel with synthetic state. No browser/Tauri, network or GPU.
const assert = require('node:assert/strict');
const { test } = require('node:test');
const { load, render: html } = require('./ui.cjs');
const { GpuPanel } = load('settings/setup/GpuPanel.tsx');
const { afterReport, afterStart, notInstalling, outcomeOf, progressPercent } = load('settings/state/installation.ts');
const render = ({ installation, ...props }) => html(GpuPanel, {
  status: { installed: false, installing: false, supported: true },
  installation: { running: false, progress: null, outcome: null, ...installation },
  device: null, engineReady: false, cpuEngine: false, noNvidiaGpu: false, onInstall() {}, onCancel() {}, ...props,
});

test('progress percent is bounded and unknown without a total', () => {
  assert.equal(progressPercent(null), null);
  assert.equal(progressPercent({ phase: 'downloading', completed: 5, total: 0 }), null);
  assert.equal(progressPercent({ phase: 'downloading', completed: 50, total: 200 }), 25);
  assert.equal(progressPercent({ phase: 'downloading', completed: 999, total: 200 }), 100);
});

test('a report ends the install only with an outcome', () => {
  assert.equal(outcomeOf({ phase: 'verifying', completed: 1, total: 2 }), null);
  assert.deepEqual(['installed', 'cancelled', 'failed'].map((phase) => outcomeOf({ phase, completed: 0, total: 0 })),
    ['installed', 'cancelled', 'failed']);
});

test('an install that failed before the request was answered does not stay running', () => {
  const failed = { phase: 'failed', completed: 0, total: 0 };
  const reported = afterReport(notInstalling, failed);
  assert.deepEqual(afterStart(reported), { running: false, progress: null, outcome: 'failed' });
  // The usual order: accepted, progress, end.
  const accepted = afterStart(notInstalling);
  assert.equal(accepted.running, true);
  const report = { phase: 'downloading', completed: 5, total: 10 };
  assert.deepEqual(afterReport(accepted, report), { running: true, progress: report, outcome: null });
  assert.deepEqual(afterReport(accepted, failed), { running: true, progress: null, outcome: 'failed' });
});

test('not installed offers the install button; unsupported builds disable it', () => {
  assert.match(render({}), /GPU高速化を導入する/);
  assert.doesNotMatch(render({}), /disabled/);
  const html = render({ status: { installed: false, installing: false, supported: false } });
  assert.match(html, /disabled/);
  assert.match(html, /まだ導入に対応していません/);
});

test('installing shows the phase, percentage and a cancel button', () => {
  const html = render({
    status: { installed: false, installing: true, supported: true },
    installation: { running: true, progress: { phase: 'downloading', completed: 50, total: 200 } },
  });
  assert.match(html, /ダウンロード中（25%）/);
  assert.match(html, /導入を取り消す/);
  assert.doesNotMatch(html, /GPU高速化を導入する/);
});

test('active device, installed-but-cpu and outcomes are stated plainly', () => {
  const installed = { installed: true, installing: false, supported: true };
  assert.match(render({ status: installed, device: 'cuda' }), /GPUで音声認識しています/);
  assert.match(render({ status: installed, device: 'cpu' }), /導入済みです/);
  assert.match(render({ installation: { outcome: 'failed' } }), /導入できませんでした/);
  assert.match(render({ installation: { outcome: 'cancelled' } }), /何も変更していません/);
  assert.match(render({ status: null }), /確認中/);
});
