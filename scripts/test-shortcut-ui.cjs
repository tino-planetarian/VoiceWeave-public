// Key presses become the shortcut text the app parses. No keyboard hook is installed.
const assert = require('node:assert/strict');
const { test } = require('node:test');
const { load } = require('./ui.cjs');
const { heldModifiers, shortcutFromKey } = load('settings/fields/ShortcutInput.tsx');
const { activeShortcuts, clashingShortcuts, withShortcut } = load('settings/state/shortcuts.ts');
const press = (code, mods = {}) => shortcutFromKey({
  code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods,
});

test('modifiers and a key become the parsed form', () => {
  assert.equal(press('KeyR', { ctrlKey: true, altKey: true }), 'Ctrl+Alt+R');
  assert.equal(press('F8'), 'F8');
  assert.equal(press('Space', { ctrlKey: true, shiftKey: true }), 'Ctrl+Shift+Space');
  assert.equal(press('Digit1', { altKey: true }), 'Alt+1');
  assert.equal(press('F12', { metaKey: true }), 'Win+F12');
});

test('modifier-only presses and unsupported keys change nothing', () => {
  assert.equal(press('ControlLeft', { ctrlKey: true }), null);
  assert.equal(press('AltRight', { altKey: true, ctrlKey: true }), null);
  assert.equal(press('Enter'), null);
  assert.equal(press('BracketLeft', { ctrlKey: true }), null);
  assert.equal(press('F25'), null);
});

test('held modifiers are previewed before the key arrives', () => {
  const held = (mods) => heldModifiers({ ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods });
  assert.equal(held({ ctrlKey: true }), 'Ctrl+');
  assert.equal(held({ ctrlKey: true, altKey: true }), 'Ctrl+Alt+');
  assert.equal(held({}), '');
});

const settings = {
  shortcuts: { record: 'F8', repaste: 'Ctrl+Alt+V', english_enabled: false, english: 'Shift+F8' },
  polish: { enabled: false, shortcut: 'F9', compose_enabled: true, compose_shortcut: 'Shift+F9' },
};

test('a feature that is off holds no key', () => {
  assert.deepEqual(activeShortcuts(settings), { record: 'F8', repaste: 'Ctrl+Alt+V', polish: null, compose: null, english: null });
  const on = { ...settings, polish: { ...settings.polish, enabled: true, compose_enabled: false } };
  assert.equal(activeShortcuts(on).polish, 'F9');
  assert.equal(activeShortcuts(on).compose, null);
});

test('a shortcut is written where the settings keep it, and nowhere else', () => {
  assert.equal(withShortcut(settings, 'compose', 'F7').polish.compose_shortcut, 'F7');
  assert.equal(withShortcut(settings, 'polish', 'F7').polish.shortcut, 'F7');
  const english = withShortcut(settings, 'english', 'F7');
  assert.deepEqual(english, { ...settings, shortcuts: { ...settings.shortcuts, english: 'F7' } });
});

test('the later of two shortcuts with one key is flagged, once its feature is on', () => {
  const same = withShortcut(withShortcut(settings, 'polish', 'f8'), 'english', 'ctrl+alt+v');
  assert.deepEqual([...clashingShortcuts(same)], []);
  const on = { ...same, polish: { ...same.polish, enabled: true }, shortcuts: { ...same.shortcuts, english_enabled: true } };
  assert.deepEqual([...clashingShortcuts(on)], ['polish', 'english']);
  assert.deepEqual([...clashingShortcuts(withShortcut(settings, 'repaste', 'F8'))], ['repaste']);
});
