(() => {
  const launch = document.querySelector('#pc-guide');
  const step = document.querySelector('#pc-guide-step');
  const dialog = step.closest('dialog');
  const questions = {
    os: ['OS', 'お使いのパソコンは？', '配布版は64ビットのWindows 10 / 11に対応しています。', [
      ['Windows 10 / 11（64ビット）', 'Windows', 'ram'], ['Mac', 'Mac', 'outside'], ['その他・わからない', 'その他・不明', 'check']]],
    ram: ['メモリ', 'メモリはどれくらいですか？', 'タスクマネージャーの「パフォーマンス」→「メモリ」で確認できます。', [
      ['16GB以上', '16GB以上', 'gpu'], ['8GB以上・16GB未満', '8〜16GB未満', 'gpu'], ['8GB未満', '8GB未満', 'outside'], ['わからない', '不明', 'check']]],
    gpu: ['GPU', 'NVIDIAのGPUはありますか？', 'タスクマネージャーの「パフォーマンス」→「GPU」で、名前にNVIDIAとあるか確認します。', [
      ['ある', 'NVIDIAあり', 'turbo'], ['ない', 'なし', 'send'], ['わからない', '不明', 'check']]],
    send: ['録音の送信', '録音した声を外部サービスに送ってもよいですか？', 'Groqを使う場合、録音をインターネット経由で送ります。', [
      ['送ってよい', '送信OK', 'groq'], ['送らない', '送らない', 'parakeet'], ['まだ決めていない', '未定', 'parakeet']]]
  };
  const outcomes = {
    turbo: ['標準（turbo）', 'PC内・GPU高速化', '◈', '#first'],
    groq: ['Groq', 'クラウドで認識', '☁', '#groq'],
    parakeet: ['Parakeet 日本語', 'PC内・CPUで認識', '≋', '#first'],
    outside: ['動作条件外', '', '⊘', '#install'],
    check: ['条件を確認', '', '⌕', '#install']
  };
  const trail = [];
  let observer;
  function add(tag, label, parent, cls) {
    const el = document.createElement(tag);
    el.textContent = label;
    if (cls) el.className = cls;
    parent.append(el);
    return el;
  }
  function control(label, parent, action) {
    const el = add('button', label, parent);
    el.type = 'button';
    el.onclick = action;
    return el;
  }
  function advice(id) {
    const memory = trail.find(s => s.id === 'ram')?.index;
    const last = trail.at(-1);
    switch (id) {
      case 'turbo': return ['「PC内で認識」で「標準（turbo）」を選び、GPU高速化を有効にします。録音はPC内で処理します。',
        memory === 0 ? '文章も整えたいときは、PC内で行うAI整形も選べます。' : 'まずは書き起こしから。ほかのアプリを閉じると、使えるメモリに余裕ができます。'];
      case 'groq': return ['「クラウドで認識」を選び、GroqのAPIキーを登録します。録音はGroqに送信されるため、インターネット接続が必要です。',
        ''];
      case 'parakeet': return [last.index === 2 ? '送信するか決めるまでは、録音をPC内で処理できます。「PC内で認識」の「Parakeet 日本語」を選びます。' : '「PC内で認識」の「Parakeet 日本語」を選ぶと、録音を外に送らずに書き起こせます。',
        memory === 1 ? 'このメモリ容量では待ち時間が長くなる場合があります。短い発話で試してください。' : '文章もPC内に留めたい場合は、クラウドの文章整形・作文をオフにします。'];
      case 'outside': return [last.id === 'os' ? '現在の配布版はWindows用です。Mac向けの配布版はありません。' : '配布版には8GB以上のメモリが必要です。', ''];
      case 'check': return [questions[last.id][2], '確認できたら「一つ戻る」で回答を選び直せます。'];
    }
  }
  function drawMap(panel, current, moving) {
    const map = add('section', '', panel, 'pc-route');
    add('h4', 'PC設定の分岐マップ', map);
    add('p', '光る線があなたのルートです。枝の合流先で、使う設定が決まります。', map);
    const field = add('div', '', map, 'route-field');
    const points = {};
    const edges = [];
    for (const [id, [short, , , options]] of Object.entries(questions)) {
      const col = add('div', '', field, 'route-column');
      points[id] = add('strong', short, col, 'route-junction');
      if (id === current) points[id].classList.add('here');
      const pick = trail.find(s => s.id === id);
      options.forEach(([,caption,target], index) => {
        const chip = add('span', caption, col, 'route-option');
        const selected = pick?.index === index;
        if (selected) chip.classList.add('chosen');
        edges.push({id,index,chip,target,selected,latest:selected && pick === trail.at(-1)});
      });
    }
    const goals = add('div', '', field, 'route-column route-goals');
    add('strong', '使う設定', goals, 'route-caption');
    for (const [id, [name, mode, icon]] of Object.entries(outcomes)) {
      if (id === 'outside') add('strong', '導入の前に', goals, 'route-caption');
      const goal = add('div', '', goals, 'route-goal');
      goal.dataset.goal = id;
      add('span', icon, goal, 'route-icon').setAttribute('aria-hidden','true');
      const label = add('div', '', goal);
      add('b', name, label);
      if (mode) add('small', mode, label);
      if (id === current) {
        goal.classList.add('here');
        goal.setAttribute('aria-current','step');
        add('small','◆ あなたの到達点',label);
      }
      points[id] = goal;
    }
    const ns = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(ns,'svg');
    svg.setAttribute('aria-hidden','true');
    field.prepend(svg);
    function plot() {
      const base = field.getBoundingClientRect();
      if (!base.width) return;
      svg.replaceChildren();
      for (const edge of edges) {
        const {chip,target,selected,latest} = edge;
        const a = chip.getBoundingClientRect(), b = points[target].getBoundingClientRect();
        const x = a.right-base.left, y = a.top+a.height/2-base.top;
        const tx = b.left-base.left, ty = b.top+b.height/2-base.top;
        const path = document.createElementNS(ns,'path');
        const mobile = matchMedia('(max-width:760px)').matches;
        const viaSide = mobile && !!questions[target];
        const bend = viaSide ? x+9 : x+(tx-x)*.52;
        const d = viaSide ? 'M '+x+' '+y+' H '+bend+' V '+(b.top-base.top-6)+' H '+(tx+10)+' V '+(b.top-base.top)
          : 'M '+x+' '+y+' C '+bend+' '+y+' '+bend+' '+ty+' '+tx+' '+ty;
        path.setAttribute('d',d);
        edge.path = path;
        if (!selected) { svg.prepend(path); continue; }
        path.classList.add('active');
        svg.append(path);
        if (!moving || !latest || matchMedia('(prefers-reduced-motion:reduce)').matches) continue;
        path.setAttribute('pathLength','1');
        path.classList.add('travel');
        const spark = document.createElementNS(ns,'circle');
        spark.setAttribute('r','4');
        const motion = document.createElementNS(ns,'animateMotion');
        motion.setAttribute('path',d);
        motion.setAttribute('dur','.65s');
        motion.setAttribute('begin','indefinite');
        motion.addEventListener('endEvent',()=>spark.remove(),{once:true});
        spark.append(motion); svg.append(spark); motion.beginElement();
      }
      moving = false;
    }
    const choices = panel.querySelectorAll('.pc-guide-choices button');
    choices.forEach((button,index) => {
      const edge = edges.find(e => e.id === current && e.index === index);
      function preview(on) {
        edge.path?.classList.toggle('preview',on);
        edge.chip.classList.toggle('preview',on);
        points[edge.target].classList.toggle('preview',on);
      }
      for (const event of ['pointerenter','focus']) button.addEventListener(event,()=>preview(true));
      for (const event of ['pointerleave','blur']) button.addEventListener(event,()=>preview(false));
    });
    observer = new ResizeObserver(plot);
    observer.observe(field);
  }
  function render(moving = false) {
    observer?.disconnect();
    step.replaceChildren();
    const current = trail.at(-1)?.target ?? 'os';
    const panel = add('div','',step,'pc-controls');
    const screen = add('div','',panel,'pc-guide-screen');
    let title;
    if (questions[current]) {
      const [,question,hint,options] = questions[current];
      add('small', '質問 '+(trail.length+1), screen, 'pc-guide-position');
      title = add('h4',question,screen);
      add('p',hint,screen);
      const choices = add('div','',screen,'pc-guide-actions pc-guide-choices');
      options.forEach(([label,,target],index) => control(label,choices,()=>{
        trail.push({id:current,index,target}); render(true);
      }));
    } else {
      const [name,mode,,link] = outcomes[current];
      screen.classList.add('pc-guide-result');
      add('small',mode || '導入の前に',screen,'pc-guide-position');
      title = add('h4',name,screen);
      for (const line of advice(current)) if (line) add('p',line,screen);
      add('a','設定・導入の説明を見る',screen).href = link;
    }
    if (trail.length) {
      const nav = add('div','',panel,'pc-guide-navigation pc-guide-actions');
      control('一つ戻る',nav,()=>{ trail.pop(); render(); });
      if (trail.length>1) control('最初から',nav,()=>{ trail.length=0; render(); });
    }
    drawMap(step,current,moving);
    title.tabIndex=-1;
    title.focus();
  }
  launch.onclick=()=>{dialog.showModal(); render();};
  document.querySelector('#pc-guide-close').onclick=()=>dialog.close();
  step.addEventListener('click',e=>{if(e.target.closest('a[href^="#"]')) dialog.close();});
  launch.hidden=false;
})();