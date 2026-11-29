(() => {
  const guide = document.querySelector('#pc-guide');
  const step = document.querySelector('#pc-guide-step');
  const answers = [];
  const questions = [
    ['お使いのパソコンは？', ['Windows 10 / 11', 'Mac', 'その他・わからない']],
    ['録音した声を外部サービスに送ってもよいですか？', ['送ってよい', '送らない', 'わからない']],
    ['パソコンのメモリはどれくらいですか？', ['16GB以上', '8GB以上・16GB未満', '8GB未満', 'わからない'], '「タスクマネージャー → パフォーマンス → メモリ」で確認できます。'],
    ['NVIDIAのGPUはありますか？', ['ある', 'ない', 'わからない'], '「タスクマネージャー → パフォーマンス → GPU」の名前に NVIDIA とあれば「ある」です。'],
  ];

  function recommendation() {
    const [os, audio, ram, gpu] = answers;
    if (os === 1) return ['Mac向けの配布版はありません', '現在の配布版はWindows用です。', null];
    if (os === 2) return ['まずWindowsのバージョンを確認', '動作対象はWindows 10 / 11（64ビット）です。', '#install'];
    if (ram === 2) return ['メモリ8GB以上のPCで試す', '8GB未満は配布版の動作条件を下回ります。', '#install'];
    if (gpu === 0 && ram <= 1) return ['PC内で認識「標準（turbo）」', 'NVIDIAのGPU高速化を有効にして試します。8GB台では、ほかのアプリを閉じると試しやすくなります。録音はPC内で処理します。', '#first'];
    if (audio === 0 && gpu === 1 && ram <= 1) return ['クラウドで認識「Groq」', '録音した音声をGroqに送って認識します。インターネット接続とGroqのAPIキーが必要です。話し終えて約1〜2秒はマニュアルの目安で、通信環境や発話の長さで変わります。', '#groq'];
    return ['PC内で認識「Parakeet 日本語」', '録音はPC内で処理します。まず短い発話で待ち時間を確認してください。メモリが少ないPCでは、ほかのアプリを閉じて試してください。メモリが不明なら、導入前に8GB以上あるか確認してください。', '#first'];
  }

  function add(tag, text, parent = step) {
    const element = document.createElement(tag);
    element.textContent = text;
    parent.append(element);
    return element;
  }

  function button(label, action, parent) {
    const control = add('button', label, parent);
    control.type = 'button';
    control.addEventListener('click', action);
  }

  function render(moveFocus = true) {
    step.replaceChildren();
    const done = answers.length === questions.length || (answers.length > 0 && answers[0] !== 0) || answers[2] === 2;
    let heading;
    if (done) {
      const [title, body, link] = recommendation();
      heading = add('h4', title);
      add('p', body);
      if (answers[0] === 0 && answers[2] !== 2) {
        add('p', 'まずは書き起こしだけで試せます。文章も外に送りたくない場合は、クラウドの文章整形・作文はオフのままにします。これらを使うと、認識した文章が外部のAIに送られます。');
      }
      if (link) add('a', '設定・導入の説明を見る', add('p', '')).href = link;
    } else {
      const [question, labels, hint] = questions[answers.length];
      heading = add('h4', (answers.length + 1) + ' / ' + questions.length + '　' + question);
      if (hint) add('p', hint);
      const choices = add('div', '');
      choices.className = 'pc-guide-actions';
      labels.forEach((label, value) => button(label, () => { answers.push(value); render(); }, choices));
    }
    if (answers.length) {
      const controls = add('p', '');
      controls.className = 'pc-guide-actions';
      button('一つ戻る', () => { answers.pop(); render(); }, controls);
      if (answers.length > 1) button('最初から', () => { answers.length = 0; render(); }, controls);
    }
    heading.tabIndex = -1;
    if (moveFocus) heading.focus();
  }

  render(false);
  guide.hidden = false;
})();
