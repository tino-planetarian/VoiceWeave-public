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

  // Levels reflect available recognition options, not measured speed.
  const levels = [
    ['PC内で高速化・文章整形も選べる', 'NVIDIA GPU ＋ メモリ16GB以上。標準（turbo）のGPU高速化から。'],
    ['PC内で高速化できる', 'NVIDIA GPU ＋ メモリ8GB以上・16GB未満。書き起こしから試す。'],
    ['軽いPC内認識から試せる', 'NVIDIA GPUなし ＋ メモリ16GB以上。Parakeet 日本語を試せる。外部送信が可能ならGroqも選べる。'],
    ['クラウド認識が使える', 'NVIDIA GPUなし ＋ メモリ8GB以上・16GB未満。録音の外部送信が可能ならGroq。'],
    ['短い発話でPC内認識を試す', 'NVIDIA GPUなし ＋ メモリ8GB以上・16GB未満。録音は外部に送らず、Parakeet 日本語の動作を確認する。'],
    ['現在の配布版の動作条件外', 'Macなど対応外のOS、またはメモリ8GB未満。Windows 10 / 11（64ビット）とメモリ8GB以上が必要。'],
  ];

  function currentLevel() {
    const [os, audio, ram, gpu] = answers;
    if (os === 1 || ram === 2) return 5;
    if (os !== 0 || ram === 3 || gpu === 2) return null;
    if (gpu === 0) return ram;
    if (ram === 0) return 2;
    return audio === 0 ? 3 : 4;
  }

  function nextImprovement(level) {
    const [os, audio] = answers;
    if (level === null) return 'PCの種類、メモリ容量、NVIDIA GPUの有無を確認すると、該当する段階がわかります。';
    if (level === 0) return 'PC内で使える選択肢が最も多い構成です。まずはGPU高速化が有効になっているか確かめます。';
    if (level === 1) return 'メモリが16GB以上になると、ほかのアプリと併用しやすくなり、PC内で行うAI文章整形も選択肢に入ります。';
    if (level === 2) return '対応するNVIDIA GPUがあるPCなら、標準（turbo）のGPU高速化が選べます。今のPCでは、おすすめの設定を短い発話で試せます。';
    if (level === 3) return 'メモリが16GB以上あると、録音を外に出さずにParakeet 日本語を使う場合も余裕ができます。';
    if (level === 4) return audio === 2
      ? '外部送信の可否がわかるまではPC内認識を案内しています。PC内で使い続けるなら、メモリ16GB以上が目安です。'
      : 'メモリ16GB以上のPCなら、録音をPC内で処理するときの余裕が増えます。';
    return os === 1
      ? 'VoiceWeaveの配布版を使うには、条件を満たすWindows PCが必要です。'
      : 'まずメモリ8GB以上のWindows PCが必要です。PC内で使うなら16GB以上を目安にしてください。';
  }

  function showLevels() {
    const level = currentLevel();
    const section = add('section', '');
    section.className = 'pc-guide-levels';
    const title = add('h4', '使える設定の全体図', section);
    title.id = 'pc-guide-levels-title';
    section.setAttribute('aria-labelledby', title.id);
    const tentative = level === 4 && answers[1] === 2;
    add('p', level === null
      ? '現在地は確認待ちです。わかっている条件から、上の設定を案内しています。'
      : 'あなたは6段階のうち ' + (level + 1) + ' 段階目' + (tentative ? '（暫定）' : '') + 'です。', section);
    add('p', '1に近いほど、PC内で使える設定に余裕があります。録音を外に送るかは、使う場所のルールや希望に合わせて選べます。', section);
    const list = add('ol', '', section);
    levels.forEach(([name, condition], index) => {
      const item = add('li', '', list);
      add('strong', name, item);
      if (index === level) {
        item.setAttribute('aria-current', 'step');
        const marker = add('span', tentative ? '暫定の現在地' : 'あなたの現在地', item);
        marker.className = 'pc-guide-current';
      }
      add('p', condition, item);
    });
    const improvement = add('p', '', section);
    add('strong', '次に確認・改善するとしたら', improvement);
    add('span', nextImprovement(level), improvement);
  }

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
    const screen = add('div', '');
    screen.className = done ? 'pc-guide-screen pc-guide-result' : 'pc-guide-screen';
    const progress = add('progress', '', screen);
    progress.max = questions.length;
    progress.value = done ? questions.length : answers.length + 1;
    progress.setAttribute('aria-label', done ? '回答完了' : '質問の進み具合');
    let heading;
    if (done) {
      const [title, body, link] = recommendation();
      heading = add('h4', title, screen);
      add('p', body, screen);
      if (answers[0] === 0 && answers[2] !== 2) {
        add('p', 'まずは書き起こしだけで試せます。文章も外に送りたくない場合は、クラウドの文章整形・作文はオフのままにします。これらを使うと、認識した文章が外部のAIに送られます。', screen);
      }
      if (link) add('a', '設定・導入の説明を見る', add('p', '', screen)).href = link;
    } else {
      const [question, labels, hint] = questions[answers.length];
      heading = add('h4', (answers.length + 1) + ' / ' + questions.length + '　' + question, screen);
      if (hint) add('p', hint, screen);
      const choices = add('div', '', screen);
      choices.className = 'pc-guide-actions pc-guide-choices';
      labels.forEach((label, value) => button(label, () => { answers.push(value); render(); }, choices));
    }
    if (answers.length) {
      const controls = add('p', '');
      controls.className = 'pc-guide-actions pc-guide-navigation';
      button('一つ戻る', () => { answers.pop(); render(); }, controls);
      if (answers.length > 1) button('最初から', () => { answers.length = 0; render(); }, controls);
    }
    if (done) showLevels();
    heading.tabIndex = -1;
    if (moveFocus) heading.focus();
  }

  render(false);
  guide.hidden = false;
})();
