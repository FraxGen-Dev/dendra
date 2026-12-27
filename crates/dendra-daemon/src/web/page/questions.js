//

(() => {
  let qv = null;
  let tab = 'open';
  let editing = null;
  let showAll = false;
  const FIRST = 5;

  const KIND = { approver: t('승인자'), permission: t('권한'), money: t('돈'), outbound: t('밖으로 보내는 일'), delete: t('지우는 일') };
  const IRREVERSIBLE = new Set(['outbound', 'delete', 'money']);

  function answerBox(q, onSave, extra) {
    const box = el('div', { class: 'qa' });
    const msg = el('p', { class: 'msg', 'aria-live': 'polite' });
    const save = async (value, btn) => {
      if (btn) btn.disabled = true;
      try {
        await onSave(value);
      } catch (e) {
        if (btn) btn.disabled = false;
        if (!(e instanceof Reopen)) setMsg(msg, e.message, true);
      }
    };
    const opts = q.options || [];
    if (q.form === 'multi') {
      const cur = q.value && q.value !== '미정' && q.value !== 'TBD'
        ? q.value.replace(/ \((추정|estimated)\)$/, '').split(', ').map(x => x.trim()).filter(Boolean) : [];
      const labels = new Set(opts.map(([, label]) => label));
      const boxes = opts.map(([id, label], i) => {
        const c = el('input', { type: 'checkbox', id: 'qm-' + q.id + '-' + i });
        c.checked = cur.includes(label);
        box.append(el('label', { class: 'check', for: c.id }, c, el('span', {}, label)));
        return [c, id];
      });
      const own = q.custom ? el('input', { type: 'text', maxlength: '200', id: 'qo-' + q.id, 'aria-label': q.custom, placeholder: t('{what}(쉼표로 여러 개)', { what: q.custom }) }) : null;
      if (own) {
        own.value = cur.filter(x => !labels.has(x)).join(', ');
        box.append(el('div', { class: 'qtext' }, own));
      }
      const go = el('button', { type: 'button', class: 'primary' }, t('저장'));
      go.addEventListener('click', () => {
        const picked = boxes.filter(([c]) => c.checked).map(([, id]) => id)
          .concat(own ? own.value.split(/[,、]/).map(x => x.trim()).filter(Boolean) : []);
        if (!picked.length) { setMsg(msg, t('하나 이상 고르십시오.'), true); return; }
        save(picked.join(','), go);
      });
      box.append(el('div', { class: 'actions' }, go));
    } else if (opts.length) {
      const list = el('div', { class: 'qopts' });
      for (const [id, label] of opts) {
        const b = el('button', { type: 'button', class: 'choice' }, label);
        b.addEventListener('click', () => save(id, b));
        list.append(b);
      }
      box.append(list);
    }
    if (q.form === 'text' || q.form === 'group' || (q.form === 'choice' && (!opts.length || q.custom))) {
      const input = el('input', { type: 'text', maxlength: '300', id: 'qt-' + q.id, 'aria-label': q.custom || q.title });
      if (q.custom) input.placeholder = q.custom;
      const go = el('button', { type: 'button', class: 'primary' }, q.form === 'group' ? t('더하기') : t('저장'));
      go.addEventListener('click', () => {
        if (!input.value.trim()) { setMsg(msg, t('적으십시오.'), true); return; }
        save(input.value, go);
      });
      enterTo(input, go);
      box.append(el('div', { class: 'qtext' }, input, go));
    }
    const tail = el('div', { class: 'actions' });
    if (q.undecided_ok) {
      const u = el('button', { type: 'button', class: 'ghost' }, t('미정'));
      u.title = t('아직 정하지 않았다고 적습니다. 그 칸에 기대는 일만 멈춥니다.');
      u.addEventListener('click', () => save('미정', u));
      tail.append(u);
    }
    if (extra) tail.append(extra);
    if (tail.childNodes.length) box.append(tail);
    box.append(msg);
    return box;
  }

  async function answer(id, value) {
    const v = await post('/api/questions', { op: 'answer', id, value });
    if (v.type === 'error') throw new Error(v.message);
    editing = null;
    setView(v.view);
    if (v.view.done) toast(v.view.done + '.');
    for (const n of v.view.notices || []) toast(n, true);
    loadChain();
  }

  function meta(q) {
    const bits = [];
    if (q.sensitive) bits.push(badge(t('확인 필요 · {kind}', { kind: KIND[q.sensitive] || q.sensitive }), 'st-check'));
    if (q.by) bits.push(el('span', { class: 'qby' }, q.by + (q.at ? ' · ' + when(q.at) : '')));
    return bits.length ? el('p', { class: 'qmeta' }, ...bits) : null;
  }

  function valueLine(q) {
    if (q.value == null) return el('p', { class: 'qval muted' }, t('아직 없음'));
    return el('p', { class: 'qval' + (q.estimated ? ' est' : '') }, q.value);
  }

  function row(q) {
    const li = el('li', { class: 'qrow', 'data-id': q.id });
    const head = el('div', { class: 'qhead' }, el('h3', {}, q.title), valueLine(q));
    const edit = el('button', { type: 'button', class: 'ghost' }, tab === 'open' ? t('답하기') : t('고치기'));
    head.append(edit);
    li.append(head);
    const m = meta(q);
    if (m) li.append(m);
    const body = el('div', { class: 'qbody', hidden: editing !== q.id });
    body.append(el('p', { class: 'qask' }, q.ask));
    body.append(answerBox(q, value => answer(q.id, value)));
    li.append(body);
    edit.addEventListener('click', () => {
      editing = body.hidden ? q.id : null;
      body.hidden = !body.hidden;
      if (!body.hidden) { const f = body.querySelector('input, button.choice'); if (f) f.focus(); }
    });
    return li;
  }

  function quickFirst(list) {
    const quick = q => q.estimated || (q.form === 'choice' && (q.options || []).length > 0);
    return list.filter(quick).concat(list.filter(q => !quick(q)));
  }


  let desk = { starts: [], jobs: [], stopped: [] };
  let startMsg = '';
  let running = false;
  let sig = '';

  function todo() {
    const out = [];
    const jobs = desk.jobs || [];
    const of = test => (jobs.find(test) || {}).no || 0;
    const asking = typeof Work !== 'undefined' && Work.asking ? Work.asking() : [];
    for (const node of asking) out.push({ key: 'perm:' + node, job: 0, make: () => askingItem(node) });
    for (const s of desk.stopped || []) out.push({ key: 'stop:' + s.number + s.why, job: 0, make: () => stoppedItem(s) });
    for (const x of window.Answered ? window.Answered.old() : []) out.push({ key: 'old:' + x.old + ':' + x.new, job: 0, make: () => window.Answered.oldItem(x) });
    for (const x of desk.turned || []) out.push({ key: 'turned:' + x.line, job: 0, make: () => turnedItem(x) });
    if (desk.suggest) out.push({ key: 'team:suggest', job: 0, make: () => suggestItem(desk.suggest) });
    for (const s of desk.starts || []) out.push({ key: 'start:' + s.scope + s.lines.join('|') + running, job: s.job, make: () => startItem(s) });
    for (const p of (qv && qv.pending) || []) out.push({ key: 'ask:' + p.no + p.value, job: 0, make: () => confirmItem(p) });
    const hr = (typeof appr !== 'undefined' && appr && appr.hr && appr.hr.items) || [];
    for (const it of hr) {
      out.push({ key: 'hr:' + it.fp, job: of(j => (j.roles || []).includes(it.role)), make: () => hrItem(it, appr.hr) });
    }
    const own = (typeof appr !== 'undefined' && appr && appr.personal) || [];
    for (const r of own) out.push({ key: 'me:' + r.key + r.no, job: 0, make: () => personalItem(r) });
    if (window.Curator && window.Curator.todo) {
      for (const c of window.Curator.todo()) {
        out.push({ key: 'cur:' + c.key, job: of(j => (j.curator || []).includes(c.id)), make: c.make });
      }
    }
    if (window.Ready) {
      for (const r of window.Ready.list()) out.push({ key: 'ready:' + r.id, job: 0, make: () => window.Ready.item(r) });
    }
    return out;
  }

  function startItem(s) {
    const go = el('button', { type: 'button', class: 'primary' }, running ? t('보는 중') : t('다시 보게 하기'));
    go.disabled = running;
    go.addEventListener('click', () => startReview(s));
    return el('article', { class: 'grp aitem', 'aria-label': t('{who}의 다시 보기', { who: s.who }) },
      el('p', { class: 'ameta' }, t('시작 기다림')),
      el('h3', { class: 'atitle' }, t('{who}의 다시 보기', { who: s.who })),
      el('ul', { class: 'desk-why' }, ...s.lines.map(l => el('li', {}, l))),
      el('p', { class: 'muted' }, t('누르면 AI 사용량이 들고 몇 분 걸릴 수 있습니다. 창을 닫아도 끝까지 합니다.')),
      el('div', { class: 'actions' }, go));
  }

  function turnedItem(x) {
    const go = el('button', { type: 'button', class: 'primary' }, t('새 값으로 바꾸기'));
    const no = el('button', { type: 'button' }, t('그대로 두기'));
    const press = (send, said) => async () => {
      go.disabled = no.disabled = true;
      try {
        await send();
        desk.turned = (desk.turned || []).filter(y => y.line !== x.line);
        toast(said, 'note');
        deskChanged();
        if (window.loadCurator) window.loadCurator();
      } catch (e) {
        go.disabled = no.disabled = false;
        toast(e.message, true);
      }
    };
    go.addEventListener('click', press(() => post('/api/facts/edit', { old: x.line, name: x.name, value: x.value }), t('수첩에 적었습니다.')));
    no.addEventListener('click', press(() => post('/api/team/keepline', { line: x.line }), t('알겠습니다. 다시 묻지 않겠습니다.')));
    return el('article', { class: 'grp aitem', 'aria-label': t('{name}: 바꿀 때가 되었습니다', { name: x.name }) },
      el('p', { class: 'ameta' }, t('회사 수첩')),
      el('h3', { class: 'atitle', dir: 'auto' }, t('{name}: 바꿀 때가 되었습니다', { name: x.name })),
      el('div', { class: 'rpair' },
        el('p', { class: 'side-h' }, t('지금 값')),
        el('p', { class: 'rline old', dir: 'auto' }, x.now),
        el('p', { class: 'side-h' }, t('{when}부터의 값', { when: x.when })),
        el('p', { class: 'rline', dir: 'auto' }, x.value)),
      el('p', { class: 'muted' }, t('바꾸면 이 값을 적은 다른 곳도 찾아 보여 드립니다.')),
      el('div', { class: 'actions' }, go, no));
  }

  function suggestItem(done) {
    const go = el('button', { type: 'button', class: 'primary' }, t('두리에게 팀 짜 달라고 하기'));
    go.addEventListener('click', () => { closeBox(); openHrPlan(); });
    const no = el('button', { type: 'button' }, t('괜찮아요'));
    no.addEventListener('click', async () => {
      no.disabled = true;
      try {
        await post('/api/team/nosuggest', {});
        desk.suggest = null;
        toast(t('알겠습니다. 다시 묻지 않겠습니다.'), 'note');
        deskChanged();
      } catch (e) {
        no.disabled = false;
        toast(e.message, true);
      }
    });
    return el('article', { class: 'grp aitem', 'aria-label': t('팀을 짜 볼까요') },
      el('h3', { class: 'atitle' }, t('팀을 짜 볼까요')),
      el('p', { class: 'areason' }, t('일을 {n}개 끝냈는데 아직 팀원이 없습니다. 팀을 짜면 각자 맡은 일에 맞는 규칙을 받습니다.', { n: done })),
      el('div', { class: 'actions' }, go, no));
  }

  async function startReview(s) {
    if (running) return;
    running = true;
    startMsg = t('{who}이(가) 다시 보고 있습니다.', { who: s.who });
    renderBox(true);
    try {
      const r = await check(await fetch('/api/hr/plan', {
        method: 'POST', credentials: 'same-origin', headers: headers(true), body: JSON.stringify({ scope: s.scope }),
      }));
      let end = null;
      await readEvents(r.body, (name, v) => { if (name === 'end') end = v; });
      if (!end) throw new Error(t('계획이 끝났는지 알 수 없습니다.'));
      if (end.type === 'error') throw new Error(end.message);
      startMsg = t('{who}의 다시 보기를 마쳤습니다.', { who: s.who });
    } catch (e) {
      if (e instanceof Reopen) return;
      startMsg = t('다시 보지 못했습니다: {why}', { why: webText(e.message) });
    } finally {
      running = false;
    }
    await loadDesk();
    if (typeof loadApprovals === 'function') await loadApprovals();
    if (window.loadCurator) window.loadCurator();
    if (typeof refreshRolePickers === 'function') refreshRolePickers();
    renderBox(true);
  }

  function openCardButton(number, label) {
    const b = el('button', { type: 'button' }, label);
    b.addEventListener('click', () => { closeBox(); showCard(number); });
    return b;
  }

  function stoppedItem(s) {
    return el('article', { class: 'grp aitem', 'aria-label': s.title },
      el('p', { class: 'ameta' }, t('멈춘 차례') + ' · ' + num3(s.number)),
      el('h3', { class: 'atitle', dir: 'auto' }, s.title),
      s.why ? el('p', { class: 'areason', dir: 'auto' }, s.why) : null,
      el('div', { class: 'actions' }, openCardButton(s.number, t('카드 보기'))));
  }

  function askingItem(node) {
    const c = cardByNode.get(node);
    const go = el('button', { type: 'button', class: 'primary' }, t('대화로 가기'));
    go.addEventListener('click', () => { closeBox(); if (c) showCard(c.number); openChat(node); });
    return el('article', { class: 'grp aitem', 'aria-label': t('허락을 기다립니다') },
      el('p', { class: 'ameta' }, t('허락을 기다립니다')),
      el('h3', { class: 'atitle', dir: 'auto' }, c ? num3(c.number) + ' ' + c.title : t('대화 {n}', { n: node })),
      el('p', { class: 'muted' }, t('무엇을 허락할지는 그 대화에 원래 글 그대로 보입니다.')),
      el('div', { class: 'actions' }, go));
  }

  function renderCount() {
    const n = todo().length;
    const nav = $('q-nav');
    $('q-p').textContent = String(n);
    $('q-p').hidden = !n;
    nav.title = n ? t('몽글의 보고: 정해 주실 것 {n}개', { n }) : t('몽글의 보고');
    nav.setAttribute('aria-label', nav.title);
  }

  function decideSection(items) {
    const jobs = desk.jobs || [];
    const parts = [el('h3', { class: 'desk-h' }, t('정해 주실 것'), items.length ? el('span', { class: 'n' }, String(items.length)) : null)];
    if (startMsg) parts.push(el('p', { class: 'msg', 'aria-live': 'polite' }, startMsg));
    if (!items.length) parts.push(el('p', { class: 'muted' }, t('지금 정하실 것이 없습니다.')));
    const seen = new Set();
    for (const it of items) {
      if (seen.has(it.key)) continue;
      const j = it.job ? jobs.find(x => x.no === it.job) : null;
      if (!j) {
        seen.add(it.key);
        parts.push(it.make());
        continue;
      }
      const same = items.filter(x => x.job === it.job);
      for (const x of same) seen.add(x.key);
      parts.push(el('div', { class: 'desk-job', role: 'group', 'aria-label': j.cause },
        el('p', { class: 'desk-cause', dir: 'auto' }, same.length > 1 ? t('같은 일 · {why}', { why: j.cause }) : j.cause),
        ...same.map(x => x.make())));
    }
    return parts;
  }

  function doneRows() {
    const jobs = (desk.jobs || []).filter(j => j.closed);
    const review = (typeof cards !== 'undefined' ? cards : []).filter(c => c.state === '검토');
    const out = [];
    for (const c of review) {
      out.push(el('li', { class: 'qrow' },
        el('div', { class: 'qhead' }, el('h3', { dir: 'auto' }, num3(c.number) + ' ' + c.title), openCardButton(c.number, t('결과 보기'))),
        el('p', { class: 'qmeta muted' }, t('일을 마치고 검토를 기다립니다'))));
    }
    for (const j of jobs.slice(0, 8)) {
      out.push(el('li', { class: 'qrow' },
        el('div', { class: 'qhead' }, el('h3', { dir: 'auto' }, j.cause)),
        el('p', { class: 'qmeta muted', dir: 'auto' }, j.date + ' · ' + t('본 쪽: {who}', { who: j.seen_by.join(', ') })),
        el('p', { class: 'qval', dir: 'auto' }, j.changed)));
    }
    return out;
  }

  function doneSection() {
    const rows = doneRows();
    return [el('h3', { class: 'desk-h' }, t('끝난 것')),
      rows.length ? el('ul', { class: 'grp qlist' }, ...rows) : el('p', { class: 'muted' }, t('아직 끝난 것이 없습니다.'))];
  }

  async function loadDesk() {
    if (onboarding || closedWindow || !KEY) return;
    if (window.Answered && !$('questions').hidden) window.Answered.load();
    if (window.Answered) window.Answered.loadOld();
    try {
      const v = await api('/api/desk');
      if (v.view && v.view.desk) desk = v.view.desk;
    } catch (e) {  }
    deskChanged();
  }

  function deskChanged() {
    if (onboarding) return;
    renderCount();
    renderBox();
  }

  function renderBox(force) {
    const box = $('questions');
    if (!box || box.hidden || !qv) return;
    const items = todo();
    const now = JSON.stringify([items.map(i => [i.key, i.job]), window.Answered && window.Answered.mark(), (desk.jobs || []).map(j => [j.no, j.closed, j.changed]), tab, showAll, editing, startMsg,
      qv.open.map(q => q.id + q.value), qv.answered.map(q => q.id + q.value), (typeof cards !== 'undefined' ? cards : []).filter(c => c.state === '검토').map(c => c.number)]);
    if (!force && now === sig && box.childElementCount) return;
    const at = document.activeElement;
    if (!force && at && box.contains(at) && /^(INPUT|TEXTAREA)$/.test(at.tagName) && at.type !== 'checkbox' && at.value) return;
    sig = now;
    const tabs = el('div', { class: 'seg qtabs', role: 'tablist', 'aria-label': t('회사 설정 질문') });
    for (const [k, label, n] of [['open', t('답하지 않은 질문'), null], ['answered', t('답한 질문'), qv.answered.length]]) {
      const b = el('button', { type: 'button', role: 'tab', 'aria-selected': String(tab === k), 'aria-pressed': String(tab === k) },
        label, n == null ? null : el('span', { class: 'n' }, String(n)));
      b.addEventListener('click', () => { tab = k; editing = null; renderBox(); });
      tabs.append(b);
    }
    const list = (tab === 'open' ? qv.open : qv.answered);
    const close = el('button', { type: 'button', class: 'ghost ico', 'aria-label': t('닫기'), title: t('닫기') }, icon('i-x'));
    close.addEventListener('click', closeBox);
    const parts = [
      el('div', { class: 'head-row' }, el('h2', {}, t('몽글의 보고')), close),
      ...decideSection(items),
      ...(window.Answered ? window.Answered.section() : []),
      ...doneSection(),
      el('h3', { class: 'desk-h' }, t('회사 설정 질문')),
      el('p', { class: 'muted' }, t('답은 회사 지식 저장소에 적히고 기록으로 되돌릴 수 있습니다. 에이전트도 일하다 관련 있으면 묻습니다.')),
      tabs,
    ];
    if (!list.length) {
      parts.push(el('p', { class: 'muted qempty' }, tab === 'open' ? t('답하지 않은 질문이 없습니다.') : t('아직 답한 질문이 없습니다.')));
    } else if (tab === 'open' && !showAll && list.length > FIRST + 2) {
      const first = quickFirst(list);
      const shown = first.slice(0, FIRST);
      const held = first.find(q => q.id === editing);
      if (held && !shown.includes(held)) shown.push(held);
      const more = el('button', { type: 'button', class: 'link qmore' }, t('나머지 {n}개 보기', { n: list.length - shown.length }));
      more.addEventListener('click', () => { showAll = true; renderBox(); });
      parts.push(el('ul', { class: 'grp qlist' }, ...shown.map(row)),
        el('p', { class: 'muted qrest' }, t('나머지는 급하지 않습니다. 일하다 필요하면 에이전트가 그때 묻습니다.'), ' ', more));
    } else {
      parts.push(el('ul', { class: 'grp qlist' }, ...list.map(row)));
    }
    box.replaceChildren(...parts);
  }

  function openBox() {
    if (typeof closePersonal === 'function') closePersonal();
    pageTop();
    document.body.classList.add('v-questions');
    $('questions').hidden = false;
    $('q-nav').setAttribute('aria-current', 'true');
    $('page-title').textContent = t('몽글의 보고');
    $('page-meta').replaceChildren(t('정해 주실 것과 끝난 것'));
    document.title = t('몽글의 보고') + ' · Dendra';
    renderBox(true);
    loadQuestions();
  }

  if (window.Answered) {
    window.Answered.leave = () => closeBox();
    window.Answered.redraw = () => renderBox();
    window.Answered.changed = () => deskChanged();
  }

  function closeBox() {
    if ($('questions').hidden) return;
    document.body.classList.remove('v-questions');
    $('questions').hidden = true;
    pageBack();
    $('q-nav').removeAttribute('aria-current');
    editing = null;
    showAll = false;
    renderHead();
    renderEmpty();
  }

  function confirmItem(p) {
    const yes = el('button', { type: 'button', class: 'primary' }, t('확인'));
    const no = el('button', { type: 'button' }, t('버리기'));
    const act = async (op, btn) => {
      yes.disabled = true;
      no.disabled = true;
      try {
        const v = await post('/api/questions', { op, no: p.no });
        if (v.type === 'error') throw new Error(v.message);
        setView(v.view);
        if (v.view.done) toast(v.view.done + '.');
      } catch (e) {
        yes.disabled = false;
        no.disabled = false;
        if (!(e instanceof Reopen)) toast(e.message, true);
      }
    };
    yes.addEventListener('click', () => act('confirm', yes));
    no.addEventListener('click', () => act('reject', no));
    const parts = [
      el('p', { class: 'ameta' }, t('{kind} · {who} 올림', { kind: KIND[p.sensitive] || t('확인'), who: p.by })),
      el('h3', { class: 'atitle' }, p.title),
    ];
    if (p.ask) parts.push(el('p', { class: 'areason' }, p.ask));
    const dl = el('dl', { class: 'afields' },
      el('dt', {}, t('지금')), el('dd', { class: 'same' }, p.current || t('없음')),
      el('dt', { class: 'chg' }, t('올린 답')), el('dd', { class: 'chg' }, p.value));
    parts.push(dl);
    if (IRREVERSIBLE.has(p.sensitive)) {
      parts.push(el('p', { class: 'aask' }, badge(t('되돌릴 수 없음'), 'st-check dot'),
        el('span', {}, t('이 답을 따라 에이전트가 한 일(밖으로 보내기, 지우기, 돈 쓰기)은 되돌릴 수 없습니다.'))));
    }
    parts.push(el('div', { class: 'actions' }, yes, no));
    return el('article', { class: 'grp aitem', 'aria-label': p.title }, ...parts);
  }

  function setView(v) {
    qv = v;
    const nav = $('q-nav');
    nav.hidden = onboarding || !v;
    $('q-n').textContent = String(v ? v.open.length : 0);
    $('q-n').hidden = true;
    renderCount();
    renderBox();
  }

  async function loadQuestions() {
    if (onboarding) return;
    try {
      const v = await api('/api/questions');
      if (v.type === 'questions') setView(v.view);
      else setView(null);
    } catch (e) {
      setView(null);
    }
    loadChain();
    loadDesk();
  }


  async function chainAct(op, id) {
    try {
      const v = await post('/api/chain', { op, id });
      if (v.type === 'error') throw new Error(v.message);
      renderChain(v);
    } catch (e) {
      if (!(e instanceof Reopen)) toast(e.message, true);
    }
  }

  const ACTION = {
    new_card: [t('새 카드'), () => openNewCard(FIRST_CARD)],
    open_questions: [t('몽글의 보고 열기'), () => openBox()],
  };

  function renderChain(v) {
    const box = $('chain');
    const parts = [];
    if (v && v.step && v.step.question) {
      const s = v.step;
      const q = s.question;
      const later = el('button', { type: 'button', class: 'ghost' }, t('나중에'));
      later.title = t('이 묶음을 다음에 묻습니다. 몽글의 보고에는 남습니다.');
      later.addEventListener('click', () => chainAct('later', s.id));
      parts.push(el('section', { class: 'grp aitem chainq', 'aria-labelledby': 'h-chainq' },
        el('p', { class: 'ameta' }, s.title),
        el('h3', { id: 'h-chainq', class: 'atitle' }, q.ask || q.title),
        s.why ? el('p', { class: 'muted' }, s.why) : null,
        answerBox(q, value => answer(q.id, value), later)));
    }
    if (v && v.howto) {
      const h = v.howto;
      const ok = el('button', { type: 'button', class: 'ghost' }, t('알아요'));
      ok.addEventListener('click', () => chainAct('seen', h.id));
      const btns = el('div', { class: 'actions' });
      const a = ACTION[h.action];
      if (a) {
        const b = el('button', { type: 'button' }, a[0]);
        b.addEventListener('click', a[1]);
        btns.append(b);
      }
      btns.append(ok);
      const terms = (h.terms || []).filter(w => !w.seen);
      const tl = terms.length ? el('dl', { class: 'terms' }, ...terms.flatMap(w => {
        const dd = el('dd', {}, w.say);
        const got = el('button', { type: 'button', class: 'link' }, t('알아요'));
        got.addEventListener('click', () => chainAct('term', w.id));
        dd.append(' ', got);
        return [el('dt', {}, w.word), dd];
      })) : null;
      parts.push(el('section', { class: 'grp aitem howto', 'aria-labelledby': 'h-howto' },
        el('h3', { id: 'h-howto', class: 'atitle' }, h.title), el('p', {}, h.body), tl, btns));
    }
    box.hidden = !parts.length || onboarding;
    box.replaceChildren(...parts);
  }

  async function loadChain() {
    if (onboarding) return;
    const box = $('chain');
    if (box && box.contains(document.activeElement) && document.activeElement.tagName === 'INPUT') return;
    try {
      renderChain(await api('/api/chain'));
    } catch (e) {
      renderChain(null);
    }
  }

  window.loadQuestions = loadQuestions;
  window.Desk = {
    changed: deskChanged,
    open() {
      if ($('questions').hidden) openBox();
    },
  };
  window.loadChain = loadChain;

  document.addEventListener('DOMContentLoaded', () => {
    $('q-nav').addEventListener('click', () => ($('questions').hidden ? openBox() : closeBox()));
    setInterval(() => { if (document.visibilityState === 'visible') loadDesk(); }, 30000);
    document.addEventListener('dendra:newcard', closeBox);
    for (const id of ['cards', 'tree', 'new-card', 'me-row']) {
      const x = $(id);
      if (x) x.addEventListener('click', closeBox, true);
    }
  });
})();
