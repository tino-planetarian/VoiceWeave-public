// Render the polishing-mode settings with synthetic values. Nothing is saved or sent.
const assert = require('node:assert/strict');
const { test } = require('node:test');
const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');
const React = require('react');
const { renderToStaticMarkup } = require('react-dom/server');

const load = (file, localRequire) => {
  const compiled = ts.transpileModule(fs.readFileSync(path.join(__dirname, '../src', file), 'utf8'), {
    compilerOptions: { jsx: ts.JsxEmit.ReactJSX, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const exports = {};
  new Function('require', 'exports', compiled)(localRequire, exports);
  return exports;
};
const shortcut = load('ShortcutInput.tsx', require);
const help = load('Help.tsx', require);
const panel = load('PolishPanel.tsx', (name) => (name === './ShortcutInput' ? shortcut : name === './Help' ? help : require(name)));
const value = { enabled: true, shortcut: 'F9', model: 'gemma3:4b', endpoint: 'http://127.0.0.1:11434', append_original: true };
const render = (props) => renderToStaticMarkup(React.createElement(panel.PolishPanel, {
  value, disabled: false, clash: false, registered: true, onChange() {}, onCapture() {},
  listModels: async () => [], ...props,
}));

test('the saved model is offered before Ollama is checked', () => {
  const html = render({});
  assert.match(html, /<option value="gemma3:4b"[^>]*>gemma3:4b<\/option>/);
  assert.match(html, /いま登録中の F9: 登録済み/);
  assert.match(html, /元の文（話した言葉に忠実な書き起こし）も入力する/);
});

test('a key shared with recording or re-paste is flagged', () => {
  assert.match(render({ clash: true }), /録音・再入力と同じキーは使えません/);
  assert.doesNotMatch(render({}), /録音・再入力と同じキーは使えません/);
});

test('when the mode is off, its fields are disabled and no registration is claimed', () => {
  const html = render({ value: { ...value, enabled: false }, registered: null });
  assert.match(html, /<fieldset class="shortcut-fields" disabled="">/);
  assert.doesNotMatch(html, /いま登録中/);
});

test('compose mode shows its key, clash and clipboard note', () => {
  const html = render({ composeRegistered: true });
  assert.match(html, /作文モード（話した依頼から文章を作る）/);
  assert.match(html, /value="Shift\+F9"/);
  assert.match(html, /いま登録中の Shift\+F9: 登録済み/);
  assert.match(html, /コピーした文章（返信したいメールなど）を参考にする/);
  assert.match(render({ composeClash: true }), /録音・再入力・整形と同じキーは使えません/);
  const noClipboard = render({ value: { ...value, compose_clipboard: false } });
  assert.match(html, /コピー中の文章もAIへ一緒に送ります/);
  assert.doesNotMatch(noClipboard, /コピー中の文章もAIへ一緒に送ります/);
});

test('explanations are folded behind a button and stay in the page for reading aloud once opened', () => {
  const html = renderToStaticMarkup(React.createElement(help.Help, null, '説明の文'));
  assert.match(html, /<button type="button" id="[^"]+" class="help-toggle" aria-expanded="false" aria-controls="([^"]+)">詳しく ▾<\/button>/);
  const id = html.match(/aria-controls="([^"]+)"/)[1];
  assert.match(html, new RegExp(`<div id="${id}" class="detail help-body" hidden="">説明の文</div>`));
  // What leaves the PC or must be read before sending is not folded.
  const panelHtml = render({ value: { ...value, provider: 'openai' } });
  assert.match(panelHtml, /<p class="detail">整えた文は「下書き」として/);
  assert.match(panelHtml, /<p class="detail">外部のAIを選ぶと/);
  // With a title, the button sits on the title's line instead of a line of its own.
  const titled = renderToStaticMarkup(React.createElement(help.Help, { as: 'h3', title: '見出し' }, '説明'));
  assert.match(titled, /^<h3 class="help-head"><span id="[^"]+" class="help-title">見出し<\/span><button type="button" id="[^"]+" class="help-toggle"[^>]*>詳しく ▾<\/button><\/h3><div [^>]*class="detail help-body" hidden="">説明<\/div>$/);
  assert.match(panelHtml, /<legend class="help-head"><span id="[^"]+" class="help-title">整形モードで録音するショートカット<\/span><button/);
  // The section's name is the title alone; the button is named after its title
  // (review 2026-12-14, A4-06/C4-13).
  const named = renderToStaticMarkup(React.createElement(help.Help, { as: 'h2', id: 'polish-title', title: '整形' }, '説明'));
  assert.match(named, /<span id="polish-title" class="help-title">整形<\/span><button type="button" id="([^"]+)" class="help-toggle" aria-expanded="false" aria-controls="[^"]+" aria-labelledby="polish-title \1">/);
  assert.doesNotMatch(named, /<h2 id=/);
});

test('an outside AI shows its model without a choice', () => {
  const cloud = { keyStatus: async () => ({ openai: true, anthropic: false }), saveKey: async () => {}, deleteKey: async () => {}, listModels: async () => [] };
  const html = render({ value: { ...value, provider: 'openai' }, cloud });
  assert.match(html, /使うモデル: (<!-- -->)?gpt-6-luna/);
  assert.match(html, /接続を確認/);
  assert.doesNotMatch(html, /claude-haiku-5-5/);
  assert.doesNotMatch(html, /<option value="gpt-6-luna"/);
  assert.doesNotMatch(render({ cloud }), /使うモデル: /);
  // A dated name is the same model; a name that only begins alike is not.
  assert.equal(panel.hasModel(['gpt-6-luna-2026-09-01'], 'gpt-6-luna'), true);
  assert.equal(panel.hasModel(['gpt-6', 'gpt-6-lunar'], 'gpt-6-luna'), false);
});
