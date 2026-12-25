// The app and its windows name each command and event the same way: a wrong name or
// argument would only fail when the user clicks, and a wrong event would just never come.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { test } = require('node:test');
const { root: src } = require('./ui.cjs');

const files = (folder, ending) => fs.readdirSync(folder, { recursive: true })
  .filter((file) => file.endsWith(ending))
  .map((file) => ({ name: file.replaceAll('\\', '/'), text: fs.readFileSync(path.join(folder, file), 'utf8') }));
const rust = files(path.join(__dirname, '../src-tauri/src'), '.rs');
const ui = [...files(src, '.ts'), ...files(src, '.tsx')].filter(({ name }) => !name.startsWith('shared/bindings/'));
const uiFile = (name) => ui.find((file) => file.name === name).text;

const app = rust.find((file) => file.name === 'app/mod.rs').text;
const handlers = app.slice(app.indexOf('generate_handler!['));
const registered = [...handlers.slice(0, handlers.indexOf(']')).matchAll(/::(\w+),/g)].map((match) => match[1]);

/** Each command's arguments as the window must name them; what Tauri fills in is left out. */
const inRust = new Map();
for (const { text } of rust) {
  for (const [, name, list] of text.matchAll(/#\[tauri::command\]\s*(?:pub(?:\([^)]*\))? )?(?:async )?fn (\w+)\(([^)]*)\)/g)) {
    inRust.set(name, [...list.matchAll(/(\w+): ([^,]+(?:<[^>]*>)?)/g)]
      .filter(([, , type]) => !/^(tauri::)?(AppHandle|State|WebviewWindow|Window)\b/.test(type))
      .map(([, argument]) => argument.replace(/_(\w)/g, (_, letter) => letter.toUpperCase())));
  }
}
const inUi = new Map([...uiFile('shared/commands.ts').matchAll(/invoke<[^(]*>\("(\w+)"(?:, \{ ([^}]*) \})?\)/g)]
  .map(([, name, list]) => [name, list ? list.split(', ').map((argument) => argument.split(':')[0]) : []]));

test('the windows call every registered command, and no other', () => {
  assert.ok(registered.length > 20);
  assert.deepEqual([...inUi.keys()].sort(), [...registered].sort());
});

test('each command is called with the arguments it takes', () => {
  for (const name of registered) {
    assert.ok(inRust.has(name), `${name} is not found in the Rust sources`);
    assert.deepEqual([...inUi.get(name)].sort(), [...inRust.get(name)].sort(), name);
  }
});

test('commands and events are named in one file each', () => {
  const using = (what) => ui.filter(({ text }) => new RegExp(`from "@tauri-apps/api/${what}"`).test(text)).map(({ name }) => name);
  assert.deepEqual(using('core'), ['shared/commands.ts']);
  assert.deepEqual(using('event'), ['shared/events.ts']);
});

test('every event the windows wait for is sent by the app', () => {
  const events = uiFile('shared/events.ts');
  const list = events.slice(events.indexOf('type Events = {'), events.indexOf('\n};'));
  const names = [...list.matchAll(/^ {2}(\w+): /gm)].map((match) => match[1]);
  assert.ok(names.length > 15);
  assert.deepEqual(names.filter((name) => !rust.some(({ text }) => text.includes(`"${name}"`))), []);
});
