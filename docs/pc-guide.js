(() => {
  const launch = document.querySelector('#pc-guide');
  const step = document.querySelector('#pc-guide-step');
  const dialog = step.closest('dialog');
  const motionSwitch = dialog.querySelector('#pc-guide-motion');
  motionSwitch.checked = !matchMedia('(prefers-reduced-motion: reduce)').matches;
  const questions = {
    os: ['OS', 'お使いのパソコンは？', '配布版は64ビットのWindows 10 / 11に対応しています。', [
      ['Windows 10 / 11（64ビット）', 'Windows', 'ram'], ['Mac', 'Mac', 'outside'], ['その他・わからない', 'その他・不明', 'check']]],
    ram: ['メモリ', 'メモリはどれくらいですか？', 'タスクマネージャーの「パフォーマンス」→「メモリ」で確認できます。', [
      ['16GB以上', '16GB以上', 'gpu'], ['8GB以上・16GB未満', '8〜16GB未満', 'gpu'], ['8GB未満', '8GB未満', 'outside'], ['わからない', '不明', 'check']]],
    gpu: ['GPU', 'NVIDIAのGPUはありますか？', 'タスクマネージャーの「パフォーマンス」→「GPU」で、名前にNVIDIAとあるか確認します。', [
      ['ある', 'NVIDIAあり', 'send'], ['ない', 'なし', 'send'], ['わからない', '不明', 'check']]],
    send: ['録音の送信', '録音した声を外部サービスに送ってもよいですか？', 'Groqを使う場合、録音をインターネット経由で送ります。', [
      ['送ってよい', '送信OK', 'groq'], ['送らない', '送らない', 'parakeet'], ['まだ決めていない', '未定', 'parakeet']]]
  };
  const outcomes = {
    turbo: ['標準（turbo）', 'PC内・GPU高速化', '◈', '#first'],
    groq: ['Groq', 'クラウドで認識', '☁', '#groq'],
    parakeet: ['Parakeet 日本語', 'PC内・CPUで認識', '≋', '#first'],
    accuracy: ['高精度（large-v3）', 'PC内・精度重視', '◎', '#first'],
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
  function nextTarget(question, target) {
    const hasNvidia = trail.some(answer => answer.id === 'gpu' && answer.index === 0);
    return question === 'send' && hasNvidia ? 'turbo' : target;
  }
  function recommendations(primary) {
    if (!outcomes[primary]?.[1]) return {best: [], others: []};
    const hasMemory = trail.some(answer => answer.id === 'ram' && answer.index === 0);
    const canSend = trail.some(answer => answer.id === 'send' && answer.index === 0);
    if (primary === 'turbo') {
      const best = hasMemory ? ['turbo', 'accuracy'] : ['turbo'];
      const options = ['parakeet'];
      if (canSend) options.push('groq');
      return {best, others: options};
    }
    return {best: [primary], others: primary === 'groq' ? ['parakeet'] : []};
  }
  function advice(id) {
    const memory = trail.find(s => s.id === 'ram')?.index;
    const last = trail.at(-1);
    switch (id) {
      case 'turbo': return ['「PC内で認識」で「標準（turbo）」を選び、GPU高速化を有効にします。録音はPC内で処理します。',
        memory === 0 ? '文章も整えたいときは、PC内で行うAI整形も選べます。' : 'まずは書き起こしから。ほかのアプリを閉じると、使えるメモリに余裕ができます。'];
      case 'accuracy': return ['文字起こしの精度を優先するときの候補です。標準より処理に時間がかかり、メモリ消費も増えます。約3GBの追加モデルが必要です。'];
      case 'groq': return ['「クラウドで認識」を選び、GroqのAPIキーを登録します。録音はGroqに送信されるため、インターネット接続が必要です。',
        ''];
      case 'parakeet': return [last.index === 2 ? '送信するか決めるまでは、録音をPC内で処理できます。「PC内で認識」の「Parakeet 日本語」を選びます。' : '「PC内で認識」の「Parakeet 日本語」を選ぶと、録音を外に送らずに書き起こせます。',
        memory === 1 ? 'このメモリ容量では待ち時間が長くなる場合があります。短い発話で試してください。' : '文章もPC内に留めたい場合は、クラウドの文章整形・作文をオフにします。'];
      case 'outside': return [last.id === 'os' ? '現在の配布版はWindows用です。Mac向けの配布版はありません。' : '配布版には8GB以上のメモリが必要です。', ''];
      case 'check': return [questions[last.id][2], '確認できたら「一つ戻る」で回答を選び直せます。'];
    }
  }
  const priorities = {turbo: '速さ重視', accuracy: '精度重視'};
  function drawMap(panel, current, best, alternatives, moving) {
    const map = add('section', '', panel, 'pc-route');
    add('h4', 'PC設定の分岐マップ', map);
    add('p', '光る線の先が、回答に合うおすすめです。ほかに選べる設定も表示します。', map);
    const scroller = add('div', '', map, 'route-scroll');
    const field = add('div', '', scroller, 'route-field');
    const points = {};
    const chips = {};
    for (const [id, [short, , , options]] of Object.entries(questions)) {
      const col = add('div', '', field, 'route-column');
      const heading = add('strong', short, col, 'route-junction');
      if (id === current) heading.classList.add('here');
      chips[id] = [];
      const pick = trail.find(s => s.id === id);
      options.forEach(([,caption], index) => {
        const chip = add('span', caption, col, 'route-option');
        const selected = pick?.index === index;
        if (selected) chip.classList.add('chosen');
        chips[id].push(chip);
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
      if (mode) add('small', best.length > 1 && best.includes(id) ? priorities[id] : mode, label);
      if (id === current || best.includes(id)) {
        goal.classList.add('here');
        if (best.length < 2) goal.setAttribute('aria-current','step');
        add('small', mode ? '★ 一番おすすめ' : '◆ あなたの到達点', label, 'goal-status');
      } else if (alternatives.includes(id)) {
        goal.classList.add('available');
        add('small', '✓ 利用できます', label, 'goal-status');
      }
      points[id] = goal;
    }
    const ns = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(ns,'svg');
    svg.setAttribute('aria-hidden','true');
    field.prepend(svg);
    const activeEdges = [];
    let frame;
    let inFlight = false;
    let rewinding = false;
    let hovered = null;
    const previous = trail.map(s => chips[s.id][s.index]);
    function plot() {
      if (inFlight) return;
      const base = field.getBoundingClientRect();
      if (!base.width) return;
      svg.replaceChildren();
      activeEdges.length = 0;
      const first = chips.os[0].getBoundingClientRect();
      const origin = document.createElementNS(ns,'circle');
      origin.setAttribute('cx',first.left-base.left-12);
      origin.setAttribute('cy',first.top+first.height/2-base.top);
      origin.setAttribute('r','2.5');
      svg.append(origin);
      const bottom = Math.max(...Object.values(chips).flat().map(el=>el.getBoundingClientRect().bottom))-base.top+18;
      function connect(from,to,kind) {
        const a = (from || origin).getBoundingClientRect();
        const b = to.getBoundingClientRect();
        const x = a.right-base.left, y = a.top+a.height/2-base.top;
        const tx = b.left-base.left, ty = b.top+b.height/2-base.top;
        const mid = (x+tx)/2;
        // Route past skipped questions in the clear strip below the choices.
        const skip = from && from.parentElement.nextElementSibling !== to.parentElement;
        const d = skip ? 'M '+x+' '+y+' h 9 V '+bottom+' H '+(tx-10)+' V '+ty+' H '+tx
          : 'M '+x+' '+y+' C '+mid+' '+y+' '+mid+' '+ty+' '+tx+' '+ty;
        const path = document.createElementNS(ns,'path');
        path.setAttribute('d',d);
        path.setAttribute('class',kind);
        path.dataset.from = from?.textContent ?? '開始';
        path.dataset.to = to.dataset.goal || to.textContent;
        if (kind === 'active') { svg.append(path); activeEdges.push(path); }
        else svg.prepend(path);
      }
      if (questions[current]) {
        chips[current].forEach((chip,index)=>{
          connect(previous.at(-1),chip,index===hovered?'preview':'possible');
          const next = nextTarget(current, questions[current][3][index][2]);
          if (index===hovered && points[next]) connect(chip,points[next],'preview');
        });
      }
      previous.forEach((chip,i)=>connect(previous[i-1],chip,'active'));
      for (const id of alternatives) connect(previous.at(-1), points[id], 'alternative-route');
      for (const id of best) {
        if (id !== current) connect(previous.at(-1), points[id], 'best-route');
      }
      if (points[current]) connect(previous.at(-1),points[current],'active');
      if (moving && !rewinding) {
        moving = false;
        play(false);
      }
    }
    function play(reverse, finished) {
      cancelAnimationFrame(frame);
      svg.querySelector('.traveler')?.remove();
      const lastEdges = activeEdges.slice(points[current] ? -2 : -1);
      if (!lastEdges.length || !motionSwitch.checked) {
        finished?.(); return;
      }
      inFlight = true;
      const lengths = lastEdges.map(p=>p.getTotalLength());
      const total = lengths.reduce((a,b)=>a+b,0);
      const spark = document.createElementNS(ns,'circle');
      spark.setAttribute('class','traveler');
      spark.setAttribute('r','5');
      spark.dataset.direction = reverse?'back':'forward';
      svg.append(spark);
      const start = performance.now();
      function tick(now) {
        if (!field.isConnected) return;
        const t = Math.min(1,Math.max(0,(now-start)/(reverse?550:780)));
        let distance = total*(reverse?1-t:t);
        let point;
        lastEdges.forEach((path,i)=>{
          const visible = Math.min(lengths[i],Math.max(0,distance));
          path.style.strokeDasharray = visible+' '+(lengths[i]+1);
          if (!point && distance<=lengths[i]) point=path.getPointAtLength(visible);
          distance -= lengths[i];
        });
        point ??= lastEdges.at(-1).getPointAtLength(lengths.at(-1));
        spark.setAttribute('cx',point.x); spark.setAttribute('cy',point.y);
        if (t<1) frame=requestAnimationFrame(tick);
        else {
          spark.remove();
          inFlight = false;
          if (finished) finished();
          else {
            const arrival = points[current] || previous.at(-1);
            arrival?.animate([{boxShadow:'0 0 0 4px #77f5d9, 0 0 22px #77f5d9'}, {boxShadow:getComputedStyle(arrival).boxShadow}], {duration:440});
            plot();
          }
        }
      }
      tick(start);
    }
    const buttons = panel.querySelectorAll('.pc-guide-choices button');
    buttons.forEach((button,index)=>{
      function preview(value) {
        if (rewinding || hovered===value) return;
        hovered=value;
        moving=false;
        plot();
      }
      for (const event of ['pointerenter','focus']) button.addEventListener(event,()=>preview(index));
      for (const event of ['pointerleave','blur']) button.addEventListener(event,()=>preview(null));
    });
    plot();
    let size = field.clientWidth+'x'+field.clientHeight;
    observer = new ResizeObserver(()=>{
      const next = field.clientWidth+'x'+field.clientHeight;
      if (size!==next && !rewinding) { size=next; plot(); }
    });
    observer.observe(field);
    const focusNode = points[current] || (previous.at(-1) ?? chips.os[0]);
    if (scroller.scrollWidth>scroller.clientWidth) {
      scroller.scrollLeft = Math.max(0,focusNode.offsetLeft - scroller.clientWidth/2 + focusNode.offsetWidth/2);
    }
    return () => {
      if (rewinding) return;
      rewinding = true;
      panel.querySelector('.pc-controls').inert = true;
      play(true,()=>{ trail.pop(); render(); });
    };
  }
  function render(moving = false) {
    observer?.disconnect();
    step.replaceChildren();
    const current = trail.at(-1)?.target ?? 'os';
    const {best, others: alternatives} = recommendations(current);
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
        trail.push({id: current, index, target: nextTarget(current, target)});
        render(true);
      }));
    } else {
      const [name,mode,,link] = outcomes[current];
      screen.classList.add('pc-guide-result');
      if (best.length > 1) {
        title = add('h4', '一番おすすめの2つ', screen);
        for (const id of best) {
          const card = add('section', '', screen, 'pc-guide-alternative');
          add('small', priorities[id], card);
          add('a', outcomes[id][0], card).href = outcomes[id][3];
          for (const line of advice(id)) if (line) add('p', line, card);
        }
      } else {
        add('small', mode ? '一番おすすめ' : '導入の前に', screen, 'pc-guide-position');
        title = add('h4',name,screen);
        if (mode) add('strong', mode, screen);
        for (const line of advice(current)) if (line) add('p',line,screen);
        add('a','設定・導入の説明を見る',screen).href = link;
      }
      if (alternatives.length) {
        const group = add('section', '', screen, 'pc-guide-alternatives');
        add('h5', 'ほかに選べる設定', group);
        for (const id of alternatives) {
          const [option, location, , guideLink] = outcomes[id];
          const card = add('div', '', group, 'pc-guide-alternative');
          add('a', option, card).href = guideLink;
          add('small', location, card);
          for (const line of advice(id)) if (line) add('p', line, card);
        }
      }
    }
    if (trail.length) {
      const nav = add('div','',panel,'pc-guide-navigation pc-guide-actions');
      control('一つ戻る',nav,()=>rewind());
      if (trail.length>1) control('最初から',nav,()=>{ trail.length=0; render(); });
    }
    const rewind = drawMap(step,current,best,alternatives,moving);
    title.tabIndex=-1;
    title.focus();
  }
  launch.onclick=()=>{dialog.showModal(); render();};
  document.querySelector('#pc-guide-close').onclick=()=>dialog.close();
  step.addEventListener('click',e=>{if(e.target.closest('a[href^="#"]')) dialog.close();});
  launch.hidden=false;
})();