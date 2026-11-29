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

  // Each branch uses the same choices for the question and the live route map.
  const leaf = (rank, label) => ({rank, label});
  const branch = (question, children) => ({question, children});
  const pending = leaf(null, '確認待ち');
  const audioChoice = (localRank, cloudRank) => branch(1, [
    leaf(cloudRank, 'Groqで認識'), leaf(localRank, 'PC内で認識'), leaf(localRank, 'PC内で試す（暫定）'),
  ]);
  const tree = branch(0, [
    branch(2, [
      branch(3, [leaf(0, 'GPU高速化・PC内整形'), audioChoice(2, 2), pending]),
      branch(3, [leaf(1, 'GPU高速化'), audioChoice(4, 3), pending]),
      leaf(5, '必要メモリ未満'), pending,
    ]),
    leaf(5, 'Windows版のみ'), pending,
  ]);
  const trail = [];
  const mapLabels = [
    ['Windows', 'Mac', 'その他・不明'],
    ['送信OK', '送らない', '未定'],
    ['16GB以上', '8〜16GB未満', '8GB未満', '不明'],
    ['NVIDIAあり', 'なし', '不明'],
  ];

  function currentNode() {
    return trail.reduce((node, value) => node.children[value], tree);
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

  let mapObserver;
  function connectMap(field, animate) {
    const svgNS = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(svgNS, 'svg');
    svg.setAttribute('aria-hidden', 'true');
    field.prepend(svg);
    function plot() {
      const base = field.getBoundingClientRect();
      if (!base.width) return;
      svg.replaceChildren();
      for (const item of field.querySelectorAll('li')) {
        const parent = item.parentElement.closest('li');
        const start = (parent ? parent.firstElementChild : field.querySelector('.route-root')).getBoundingClientRect();
        const end = item.firstElementChild.getBoundingClientRect();
        const horizontal = parent && matchMedia('(min-width:1020px)').matches;
        const x = (horizontal ? start.right : start.left + 7) - base.left;
        const y = (horizontal ? start.top + start.height / 2 : start.bottom) - base.top;
        const tx = end.left - base.left;
        const ty = end.top + end.height / 2 - base.top;
        const path = document.createElementNS(svgNS, 'path');
        const turn = horizontal ? tx - 9 : x;
        path.setAttribute('d', 'M '+x+' '+y+' H '+turn+' V '+ty+' H '+tx);
        if (item.classList.contains('chosen')) {
          path.classList.add('active');
          if (animate && item.classList.contains('arrived')) {
            path.classList.add('travel');
            path.setAttribute('pathLength','1');
            if (!matchMedia('(prefers-reduced-motion: reduce)').matches) {
              const spark = document.createElementNS(svgNS, 'circle');
              spark.setAttribute('r', '3.5');
              spark.setAttribute('fill', '#caffed');
              spark.style.filter = 'drop-shadow(0 0 4px #47ffe1)';
              const motion = document.createElementNS(svgNS, 'animateMotion');
              motion.setAttribute('path', path.getAttribute('d'));
              motion.setAttribute('dur', '0.56s');
              motion.setAttribute('begin', 'indefinite');
              motion.addEventListener('endEvent', () => spark.remove(), {once:true});
              spark.append(motion);
              svg.append(spark);
              motion.beginElement();
            }
          }
          svg.insertBefore(path, svg.querySelector('circle'));
        } else svg.prepend(path);
      }
      animate = false;
    }
    mapObserver = new ResizeObserver(plot);
    mapObserver.observe(field);
  }

  function drawMap(active, screen, animate) {
    const section = add('section', '');
    section.className = 'pc-route';
    add('h4', 'PC設定の分岐マップ', section);
    const ranks = new Set();
    function collect(node) {
      if (node.children) node.children.forEach(collect);
      else if (node.rank !== null) ranks.add(node.rank + 1);
    }
    collect(active);
    const numbers = [...ranks].sort().join('・');
    const status = active.children ? '現在の候補：段階 ' + numbers :
      active.rank === null ? '現在地：条件の確認待ち' :
      '到達：段階 ' + (active.rank + 1) + ' / 6' + (answers[1] === 2 ? '（暫定）' : '');
    const position = add('strong', status, screen);
    position.className = 'pc-guide-position';
    screen.insertBefore(position, screen.querySelector('h4'));
    add('p', '段階1に近いほどPC内で使える設定に余裕があります。色の付いた線が選んだルートです。', section);
    function draw(node, parent, depth, onRoute) {
      const list = add('ul', '', parent);
      node.children.forEach((child, value) => {
        const item = add('li', '', list);
        const selected = onRoute && trail[depth] === value;
        if (selected) item.className = 'chosen';
        if (selected && depth + 1 === trail.length) item.classList.add('arrived');
        const line = add('span', mapLabels[node.question][value], item);
        if (child.children) {
          if (selected && depth + 1 === trail.length) add('em', 'ここまで回答', line);
          draw(child, item, depth + 1, selected);
        }
        else {
          const label = child.rank === null ? child.label : '段階' + (child.rank + 1) + '　' + child.label;
          add('b', label, line);
          if (selected) {
            item.setAttribute('aria-current', 'step');
            add('em', 'あなたの現在地', line);
          }
        }
      });
    }
    const field = add('div', '', section);
    field.className = 'route-field';
    add('span', 'スタート', field).className = 'route-root';
    draw(tree, field, 0, true);
    connectMap(field, animate);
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

  function render(moveFocus = true, animate = true) {
    mapObserver?.disconnect();
    step.replaceChildren();
    const node = currentNode();
    const done = !node.children;
    const panel = add('div', '');
    panel.className = 'pc-controls';
    const screen = add('div', '', panel);
    screen.className = done ? 'pc-guide-screen pc-guide-result' : 'pc-guide-screen';
    const progress = add('progress', '', screen);
    progress.max = questions.length;
    progress.value = done ? questions.length : trail.length + 1;
    progress.setAttribute('aria-label', done ? '回答完了' : '質問の進み具合');
    let heading;
    if (done) {
      const [title, body, link] = recommendation();
      heading = add('h4', title, screen);
      add('p', body, screen);
      if (answers[0] === 0 && answers[2] !== 2) {
        add('p', 'まずは書き起こしだけで試せます。文章も外に送りたくない場合は、クラウドの文章整形・作文はオフのままにします。これらを使うと、認識した文章が外部のAIに送られます。', screen);
      }
      if (node.rank !== null) add('p', levels[node.rank][0] + '（段階' + (node.rank + 1) + '）', screen);
      add('p', nextImprovement(node.rank), screen);
      if (link) add('a', '設定・導入の説明を見る', add('p', '', screen)).href = link;
    } else {
      const [question, labels, hint] = questions[node.question];
      heading = add('h4', (trail.length + 1) + '問目　' + question, screen);
      if (hint) add('p', hint, screen);
      const choices = add('div', '', screen);
      choices.className = 'pc-guide-actions pc-guide-choices';
      labels.forEach((label, value) => button(label, () => { answers[node.question] = value; trail.push(value); render(); }, choices));
    }
    if (trail.length) {
      const controls = add('p', '', panel);
      controls.className = 'pc-guide-actions pc-guide-navigation';
      button('一つ戻る', () => { trail.pop(); delete answers[currentNode().question]; render(); }, controls);
      if (trail.length > 1) button('最初から', () => { trail.length = 0; answers.length = 0; render(); }, controls);
    }
    drawMap(node, screen, animate);
    heading.tabIndex = -1;
    if (moveFocus) heading.focus();
  }

  const dialog = step.closest('dialog');
  guide.addEventListener('click', () => {
    dialog.showModal();
    render(true, false);
  });
  document.querySelector('#pc-guide-close').addEventListener('click', () => dialog.close());
  step.addEventListener('click', event => {
    if (event.target.closest('a[href^="#"]')) dialog.close();
  });
  guide.hidden = false;
})();
