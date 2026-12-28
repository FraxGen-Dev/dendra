'use strict';

const Split = (() => {
  const views = new Map();
  const busy = new Set();
  const queued = new Set();
  const mine = new Set();
  let marks = { quiet: [], looks: [], running: [], labels: [] };

  async function refresh() {
    try { marks = (await api('/api/split/marks')).marks; } catch (e) {  }
  }
  const hidden = node => marks.quiet.includes(node);
  const label = id => marks.labels.find(x => x[0] === id)?.[1] || null;
  const lookNode = () => (marks.looks.length ? marks.looks[marks.looks.length - 1] : null);
  const quiet = node => hidden(node) || mine.has(node) || marks.running.includes(node) || (busy.size > 0 && !cardByNode.has(node));

  const STATE = { wait: t('대기'), run: t('하는 중'), done: t('끝남'), paused: t('멈춤') };

  function waiting(c) {
    const v = views.get(c.number);
    return v && ['ready', 'running', 'paused'].includes(v.status) && v.stages.some(s => s.state !== 'done') ? v.status : null;
  }

  const why = c => views.get(c.number)?.why || '';
  const resume = c => run(c, false);
  const asks = new Map();
  const checking = node => !!stageOf(node)?.check;
  function reviseBox(c) {
    const v = views.get(c.number);
    const list = v && v.status === 'done' ? v.stages.map((s, i) => ({ i, name: s.name, ok: !s.check && s.node != null })).filter(s => s.ok) : [];
    if (!list.length) return null;
    const a = asks.get(c.number) || { open: false, text: '', to: list[list.length - 1].i };
    asks.set(c.number, a);
    const text = el('textarea', { rows: '3', maxlength: '8000', 'aria-label': t('고칠 것'), placeholder: t('어디를 어떻게 고칠까요?') });
    text.value = a.text;
    text.addEventListener('input', () => { a.text = text.value; go.disabled = !a.text.trim(); });
    const who = el('select', { 'aria-label': t('고칠 사람') }, ...list.map(s => el('option', { value: String(s.i) }, s.name)));
    who.value = String(a.to);
    who.addEventListener('change', () => { a.to = Number(who.value); });
    const go = el('button', { type: 'button', class: 'primary' }, t('고쳐 달라고 보내기'));
    go.disabled = !a.text.trim();
    const box = el('div', { class: 'fin-revise', hidden: !a.open }, text,
      el('p', { class: 'fin-sub' }, t('만든 사람이 고치고, 확인하는 사람이 다시 봅니다.')),
      el('div', { class: 'fin-row' }, list.length > 1 ? el('label', { class: 'fin-who' }, t('고칠 사람'), ' ', who) : null, go));
    go.addEventListener('click', async () => {
      go.disabled = true;
      try {
        views.set(c.number, (await post('/api/split/revise', { number: c.number, to: a.to, text: a.text })).view);
      } catch (e) {
        toast(e.message, true);
        go.disabled = false;
        return;
      }
      asks.delete(c.number);
      run(c, false);
    });
    box.openWith = words => {
      a.open = true;
      box.hidden = false;
      if (words && !text.value.trim()) { a.text = text.value = words; go.disabled = false; }
      text.focus();
      box.scrollIntoView({ block: 'center' });
    };
    return box;
  }
  const stoppedAt = c => {
    const v = c && views.get(c.number);
    return v && v.status === 'paused' ? v.stages.find(s => s.state === 'paused')?.node ?? null : null;
  };

  const asksBack = text => /[?？]["')\]]*$/.test(text.trim());
  async function answered(node, text) {
    if (asksBack(text)) return;
    const hit = [...views].find(([, v]) => v.stages.some(s => s.node === node));
    const c = hit && cards.find(x => x.number === hit[0]);
    const v = c && await load(c.number);
    if (v && v.goes && stoppedAt(c) === node) run(c, false);
  }

  function stale(c, node) {
    return (views.get(c.number)?.stale || []).includes(node);
  }

  async function load(number) {
    try {
      const v = (await api('/api/split?n=' + number)).view;
      const before = views.get(number);
      views.set(number, v);
      if (!before || before.status !== v.status || before.why !== v.why) renderFinish();
      if (!before && currentCard === number && v.stages.some(x => x.node != null)) { drawChatPick(); redrawCard(number); }
      const c = cards.find(x => x.number === number), at = stoppedAt(c);
      if (!before && currentCard === number && at != null && chatNode === workNode(c) && chatNode !== at && nodeById.has(at)) openChat(at);
      return v;
    } catch (e) {
      return null;
    }
  }

  function nameOf(node) {
    for (const v of views.values()) {
      const s = v.stages.find(x => x.node === node);
      if (s) return t('{n}차례 {name}', { n: v.stages.indexOf(s) + 1, name: s.name });
    }
    return null;
  }

  const stageOf = node => {
    for (const v of views.values()) {
      const s = v.stages.find(x => x.node === node);
      if (s) return s;
    }
    return null;
  };
  const roleOf = node => stageOf(node)?.role || null;

  function chats(c, works, current) {
    return works.some(n => stageOf(n)) ? works.filter(n => n !== c.node_id || n === current) : works;
  }

  function askable(c, v) {
    return v.on && v.can_ask && v.status === 'none' && !CLOSED.has(c.state) && workNode(c) == null;
  }

  function section(c) {
    const box = el('section', { class: 'split', 'aria-label': t('차례') });
    const draw = v => { if (v) paint(box, c, v); };
    draw(views.get(c.number));
    load(c.number).then(draw);
    return box;
  }

  function paint(box, c, v) {
    const open = !CLOSED.has(c.state);
    const parts = [];
    if (busy.has(c.number) && v.status === 'none') {
      parts.push(el('h2', { class: 'gh' }, t('차례')), el('p', { class: 'muted', role: 'status' }, queued.has(c.number) ? t('앞의 일이 끝나면 시작합니다.') : t('두리가 일을 나누는 중입니다.')));
    } else if (askable(c, v)) {
      const go = el('button', { type: 'button' }, t('두리에게 나누게 하기'));
      go.disabled = busy.has(c.number);
      go.addEventListener('click', () => run(c, true));
      parts.push(el('div', { class: 'actions' }, go));
    } else if (v.status === 'solo' && workNode(c) == null) {
      parts.push(el('p', { class: 'muted' }, v.solo ? t('두리: 한 사람이 할 일입니다. {name}에게 맡깁니다.', { name: v.solo }) : t('두리: 한 사람이 할 일입니다.')));
    } else if (v.stages.length) {
      const head = el('h2', { class: 'gh' }, t('차례'), v.cost_usd ? el('span', { class: 'n' }, t('비용 ${cost}', { cost: v.cost_usd.toFixed(2) })) : null);
      parts.push(head, el('ol', { class: 'grp split-list' }, ...v.stages.map((s, i) => row(box, c, v, s, i))));
      if (v.why) parts.push(el('p', { class: v.status === 'paused' ? 'aask' : 'muted', dir: 'auto' }, v.why));
      const acts = [];
      if (open && (v.status === 'ready' || v.status === 'paused') && !busy.has(c.number)) {
        const go = el('button', { type: 'button', class: 'primary' }, v.status === 'ready' ? t('시작') : t('이어서'));
        go.addEventListener('click', () => run(c, false));
        acts.push(go);
      }
      if (v.status === 'running') {
        const halt = el('button', { type: 'button' }, t('멈춤'));
        halt.addEventListener('click', async () => {
          halt.disabled = true;
          try { await post('/api/split/stop', { number: c.number }); } catch (e) { toast(e.message, true); }
        });
        acts.push(halt);
      }
      if (acts.length) parts.push(el('div', { class: 'actions' }, ...acts));
    }
    if (v.plan_node != null) {
      const why = el('button', { type: 'button', class: 'link' }, t('두리와 나눈 대화 보기'));
      why.addEventListener('click', () => { openChat(v.plan_node); showCard(c.number); });
      parts.push(why);
    }
    box.replaceChildren(...parts);
    if (currentCard === c.number && chatNode == null) renderEmpty();
  }

  function plan(c) {
    const v = views.get(c.number);
    if (!v || v.status !== 'ready' || !v.stages.length) return null;
    if (busy.has(c.number)) return [el('p', { class: 'muted starting', role: 'status' }, el('span', { class: 'setup-spin', 'aria-hidden': 'true' }), t('시작하는 중'))];
    const go = el('button', { type: 'button', class: 'primary' }, t('시작'));
    go.addEventListener('click', () => run(c, false));
    return [el('h2', {}, t('두리가 맡을 사람을 정했습니다')),
      el('p', { class: 'muted', dir: 'auto' }, v.stages.map(s => s.name + ' (' + (s.check ? t('보는 사람') : t('만들기')) + ')').join(' → ')),
      el('p', { class: 'muted' }, t('무엇을 하는지는 오른쪽 차례에서 보고 고칠 수 있습니다.')),
      el('div', { class: 'actions' }, go)];
  }

  function row(box, c, v, s, i) {
    const back = s.returns ? ' · ' + t('돌려보냄 {n}번', { n: s.returns }) : '';
    const kind = s.check ? t('보는 사람') : t('만들기');
    const cls = { run: 'st-work', done: 'st-done', paused: 'st-bad' }[s.state] || 'st-wait';
    const title = el('span', { class: 'split-who' }, el('b', { dir: 'auto' }, (i + 1) + '. ' + s.name), el('span', { class: 'muted' }, kind + back), badge(STATE[s.state] || s.state, cls));
    const what = el('span', { class: 'split-what', dir: 'auto' }, s.what);
    let body;
    if (s.node != null) {
      body = el('button', { type: 'button', class: 'split-open', title: t('대화 보기') }, title, what);
      body.addEventListener('click', () => { openChat(s.node); showCard(c.number); });
    } else {
      body = el('div', { class: 'split-open' }, title, what);
    }
    const li = el('li', {}, body);
    if (v.status === 'ready' && !CLOSED.has(c.state) && !busy.has(c.number)) {
      const pick = el('select', { 'aria-label': t('{n}번째 차례의 역할', { n: i + 1 }) },
        ...v.roles.map(([dir, name]) => el('option', { value: dir }, name)));
      pick.value = s.role;
      const edit = async change => {
        try {
          views.set(c.number, (await post('/api/split/edit', { number: c.number, index: i, ...change })).view);
        } catch (e) {
          toast(e.message, true);
        }
        paint(box, c, views.get(c.number));
      };
      pick.addEventListener('change', () => edit({ role: pick.value }));
      const drop = el('button', { type: 'button', class: 'link' }, t('빼기'));
      drop.addEventListener('click', () => edit({ remove: true }));
      li.append(el('div', { class: 'split-edit' }, pick, drop));
    }
    return li;
  }

  const redraw = number => { if (currentCard === number) return showCard(number); };

  async function run(c, plan, told) {
    if (busy.has(c.number)) return views.get(c.number);
    busy.add(c.number);
    let node = null, live = null, failed = null, draft = null;
    const over = () => {
      if (node == null) return;
      draft.clear();
      live.remove();
      Work.end(node);
      running.delete(node);
      sending.delete(node);
      if (chatNode !== node) unseen.add(node);
    };
    await redraw(c.number);
    const free = await Slots.take('split-' + c.number, () => { queued.add(c.number); redraw(c.number); });
    try {
      if (queued.delete(c.number)) await redraw(c.number);
      const r = await check(await fetch('/api/split/run', {
        method: 'POST', credentials: 'same-origin', headers: headers(true),
        body: JSON.stringify({ number: c.number, plan, told }),
      }));
      await readEvents(r.body, (name, data) => {
        if (name === 'stage') {
          over();
          node = data.node_id;
          mine.add(node);
          running.add(node);
          live = logItem('note live', t('일하는 중'));
          sending.set(node, { node, live, items: [], text: '' });
          draft = drafts(node, live);
          loadTree();
          loadCards().then(async () => {
            if (currentCard !== c.number) return;
            await showCard(c.number);
            await openChat(node);
          });
        } else if (name === 'end') {
          if (data.type === 'split') {
            views.set(c.number, data.view);
            if (data.view.plan_node != null) mine.add(data.view.plan_node);
          }
          else failed = data.message || t('보내지 못했습니다.');
        } else if (node != null && data.node_id === node) {
          if (name === 'draft') {
            draft.show(data.text);
          } else if (name === 'assistant') {
            draft.clear();
            if (data.text) addLog(node, agentItem(node, data.text));
            if (data.steps && data.steps.length) Work.steps(node, data.steps, live);
            addLog(node, live);
          } else if (name === 'tool_done') {
            Work.toolDone(data);
          } else if (name === 'permission') {
            Work.permission(node, data, live);
          }
        }
      });
    } catch (e) {
      if (!(e instanceof Reopen)) failed = e.message;
    }
    busy.delete(c.number);
    free();
    marks.running = marks.running.filter(n => n !== node);
    if (node != null && views.get(c.number)?.status === 'done') mine.delete(node);
    over();
    renderAll();
    loadTree();
    await loadCards();
    await redraw(c.number);
    if (node != null && chatNode === node) await loadHistory(node);
    if (plan && views.get(c.number)?.status === 'ready' && currentCard === c.number && matchMedia('(max-width: 900px)').matches) {
      if ($('cols').classList.contains('right-closed')) $('toggle-right').click();
      document.querySelector('.split')?.scrollIntoView({ block: 'start' });
    }
    if (failed) toast(t('보내지 못했습니다: {why}', { why: failed }), true);
    const v = views.get(c.number);
    if (!plan && v && v.status === 'done') toast(t('끝났습니다. 마지막 차례의 대화에서 결과를 보고 끝내기 단추를 누르십시오.'), 'note');
    return v;
  }

  async function takes(number, text) {
    const c = cards.find(x => x.number === number);
    const v = c && await load(number);
    if (!c || !v || v.quick || !askable(c, v)) return false;
    if (currentCard === number) await showCard(number);
    const made = await run(c, true, text);
    if (!made || made.status === 'solo') {
      await loadCards();
      return false;
    }
    if (made.status === 'ready' && currentCard !== number) run(c, false);
    return made.status !== 'none';
  }

  return { section, plan, why, resume, answered, reviseBox, checking, stoppedAt, waiting, stale, takes, nameOf, roleOf, chats, refresh, hidden, label, lookNode, quiet };
})();
