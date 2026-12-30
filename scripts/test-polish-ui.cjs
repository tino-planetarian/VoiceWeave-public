// Render the polishing-mode settings with synthetic values. Nothing is saved or sent.
const assert = require('node:assert/strict');
const { test } = require('node:test');
const { load, render: draw } = require('./ui.cjs');
const { PolishTab } = load('settings/polish/PolishTab.tsx');
const { hasModel } = load('settings/polish/CloudServices.tsx');
const { Help } = load('settings/fields/Help.tsx');

const polish = {
  enabled: true, shortcut: 'F9', provider: 'local', model: 'gemma3:4b', endpoint: 'http://127.0.0.1:11434',
  fallback: true, append_original: true, profile: '', compose_enabled: true, compose_shortcut: 'Shift+F9', compose_clipboard: true,
};
const shortcuts = { record: 'F8', repaste: 'Ctrl+Alt+V', english_enabled: false, english: 'Shift+F8' };
/** The tab with this polishing mode, saved as it is on screen, and every key registered. */
const render = (change = {}) => {
  const settings = { shortcuts, polish: { ...polish, ...change } };
  return draw(PolishTab, {
    form: { busy: false, changeIn() {} }, settings, saved: settings, capture: () => () => {},
    hotkeys: { record: true, repaste: true, polish: true, compose: true, english: true },
  });
};

test('the saved model is offered before Ollama is checked', () => {
  const html = render();
  assert.match(html, /<option value="gemma3:4b"[^>]*>gemma3:4b<\/option>/);
  assert.match(html, /いま登録中の F9: 登録済み/);
  assert.match(html, /元の文（話した言葉に忠実な書き起こし）も入力する/);
});

test('a key shared with recording or re-paste is flagged', () => {
  assert.match(render({ shortcut: 'F8' }), /録音・再入力と同じキーは使えません/);
  assert.doesNotMatch(render(), /録音・再入力と同じキーは使えません/);
});

test('when the mode is off, its fields are disabled and no registration is claimed', () => {
  const html = render({ enabled: false });
  const fields = html.match(/<(input|select|textarea)[^>]*>/g);
  assert.ok(fields.length >= 6);
  // All but the switch of the mode itself; the explanations can still be opened.
  assert.deepEqual(fields.slice(1).filter((field) => !field.includes('disabled=""')), []);
  assert.doesNotMatch(html, /class="help-toggle"[^>]*disabled/);
  assert.match(html, /「整形モードを使う」をオンにすると/);
  assert.doesNotMatch(render(), /「整形モードを使う」をオンにすると/);
  assert.doesNotMatch(html, /いま登録中/);
});

test('compose mode shows its key, clash and clipboard note', () => {
  const html = render();
  assert.match(html, /作文モード（話した依頼から文章を作る）/);
  assert.match(html, /value="Shift\+F9"/);
  assert.match(html, /いま登録中の Shift\+F9: 登録済み/);
  assert.match(html, /コピーした文章（返信したいメールなど）を参考にする/);
  assert.match(render({ compose_shortcut: 'F9' }), /録音・再入力・整形と同じキーは使えません/);
  const noClipboard = render({ compose_clipboard: false });
  assert.match(html, /コピー中の文章もAIへ一緒に送ります/);
  assert.doesNotMatch(noClipboard, /コピー中の文章もAIへ一緒に送ります/);
});

test('explanations are folded behind a button and stay in the page for reading aloud once opened', () => {
  const html = draw(Help, null, '説明の文');
  assert.match(html, /<button type="button" id="[^"]+" class="help-toggle" aria-expanded="false" aria-controls="([^"]+)">詳しく ▾<\/button>/);
  const id = html.match(/aria-controls="([^"]+)"/)[1];
  assert.match(html, new RegExp(`<div id="${id}" class="detail help-body" hidden="">説明の文</div>`));
  // What leaves the PC or must be read before sending is not folded.
  const panelHtml = render({ provider: 'openai' });
  assert.match(panelHtml, /<p class="detail"><span class="tag">試験中<\/span>整えた文は「下書き」として/);
  assert.match(panelHtml, /<p class="detail">外部のAIを選ぶと/);
  // With a title, the button sits on the title's line instead of a line of its own.
  const titled = draw(Help, { as: 'h3', title: '見出し' }, '説明');
  assert.match(titled, /^<h3 class="help-head"><span id="[^"]+" class="help-title">見出し<\/span><button type="button" id="[^"]+" class="help-toggle"[^>]*>詳しく ▾<\/button><\/h3><div [^>]*class="detail help-body" hidden="">説明<\/div>$/);
  assert.match(panelHtml, /<h2 class="help-head"><span id="[^"]+" class="help-title">作文モード（話した依頼から文章を作る）<\/span><button/);
  // The section's name is the title alone; the button is named after its title
  // (review 2026-12-14, A4-06/C4-13).
  const named = draw(Help, { as: 'h2', id: 'polish-title', title: '整形' }, '説明');
  assert.match(named, /<span id="polish-title" class="help-title">整形<\/span><button type="button" id="([^"]+)" class="help-toggle" aria-expanded="false" aria-controls="[^"]+" aria-labelledby="polish-title \1">/);
  assert.doesNotMatch(named, /<h2 id=/);
});

test('an outside AI shows its model without a choice', () => {
  const html = render({ provider: 'openai' });
  assert.match(html, /使うモデル: (<!-- -->)?gpt-6-luna/);
  assert.match(html, /接続を確認/);
  assert.doesNotMatch(html, /claude-haiku-5-5/);
  assert.doesNotMatch(html, /<option value="gpt-6-luna"/);
  assert.doesNotMatch(render(), /使うモデル: /);
  // A dated name is the same model; a name that only begins alike is not.
  assert.equal(hasModel(['gpt-6-luna-2026-09-01'], 'gpt-6-luna'), true);
  assert.equal(hasModel(['gpt-6', 'gpt-6-lunar'], 'gpt-6-luna'), false);
});
