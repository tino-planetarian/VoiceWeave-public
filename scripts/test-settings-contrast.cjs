// The colour roles of the settings window are readable: text 4.5:1, lines
// and marks that carry meaning 3:1 (docs/design/settings-2026-12/DESIGN.md).
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { test } = require('node:test');
const { root } = require('./ui.cjs');

const css = fs.readFileSync(path.join(root, 'settings/SettingsWindow.css'), 'utf8');
const roles = (block) => Object.fromEntries([...block.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6});/g)].map(([, name, value]) => [name, value]));
const [set] = [...css.matchAll(/:root \{([^}]*)\}/g)].map(([, block]) => roles(block));

const rgb = (hex) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));
/** `share` of `top` laid over `bottom`: the state layer of a button. */
const over = (top, bottom, share) => rgb(top).map((value, i) => value * share + rgb(bottom)[i] * (1 - share));
const luminance = (color) => color.map((value) => value / 255)
  .map((value) => value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4)
  .reduce((sum, value, i) => sum + value * [0.2126, 0.7152, 0.0722][i], 0);
const ratio = (a, b) => {
  const [high, low] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (high + 0.05) / (low + 0.05);
};

const text = [
  ...['on-surface', 'on-surface-variant', 'success', 'warning', 'error'].flatMap((on) => ['surface', 'surface-panel', 'surface-main'].map((under) => [on, under])),
  ...['on-surface', 'on-surface-variant'].flatMap((on) => [[on, 'surface-inset'], [on, 'surface-field']]),
  ['warning', 'surface-inset'], ['error', 'surface-inset'], ['on-primary', 'primary'],
  ['on-surface', 'primary-container'], ['success', 'primary-container'],
  ['on-surface', 'warning-container'], ['on-surface-variant', 'warning-container'], ['warning', 'warning-container'],
  ['on-surface', 'error-container'], ['error', 'error-container'],
];
const marks = [
  ...['outline', 'outline-field', 'accent'].flatMap((on) => ['surface', 'surface-panel', 'surface-inset', 'surface-field', 'surface-main'].map((under) => [on, under])),
  ['accent', 'primary-container'], ['warning', 'surface'], ['success', 'surface'],
];
const buttons = [['on-surface', 'surface-panel'], ['on-surface', 'surface-inset'], ['on-surface-variant', 'surface-panel'],
  ['on-surface-variant', 'surface-inset'], ['error', 'surface-inset'], ['on-surface', 'primary-container']];

test('the colours are readable', () => {
  const check = (on, ground, least, label) => {
    const measured = ratio(rgb(set[on]), ground);
    assert.ok(measured >= least, `${on} on ${label}: ${measured.toFixed(2)}`);
  };
  text.forEach(([on, under]) => check(on, rgb(set[under]), 4.5, under));
  marks.forEach(([on, under]) => check(on, rgb(set[under]), 3, under));
  buttons.forEach(([on, under]) => check(on, over(set[on], set[under], 0.1), 4.5, `${under}, pressed`));
});

test('the window is dark whatever Windows is set to', () => {
  assert.doesNotMatch(css, /prefers-color-scheme/);
  assert.match(css, /color-scheme: dark;/);
});

test('the parts use the roles, not colours of their own', () => {
  assert.equal(css.replace(/:root \{[^}]*\}/g, '').match(/#[0-9a-f]{3,8}\b/g), null);
});
