//
'use strict';

const BoardSync = (() => {
  const COMMENT_MAX = 2000;
  const SEEN_KEY = 'dendra.boardSeen';
  let view = null;
  let busy = false;
  let loading = null;
  let lastAssignees = null;
  let commentsAt = 0;
  const commentDrafts = new Map();

  function seen() {
    try {
      const v = JSON.parse(localStorage.getItem(SEEN_KEY) || 'null');
      if (v && typeof v === 'object') return v;
    } catch (e) {  }
    return null;
  }
  function saveSeen(v) {
    try { localStorage.setItem(SEEN_KEY, JSON.stringify(v)); } catch (e) {  }
  }

  const NAME_MAX = 100;
  function plain(s) {
    return Array.from(String(s == null ? '' : s)
      .replace(/[\u202a-\u202e\u2066-\u2069\u200e\u200f\u061c]/g, '')
      .replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/g, ' ')
      .trim()).slice(0, NAME_MAX).join('');
  }

  function cap(s) {
    return s ? s.charAt(0).toUpperCase() + s.slice(1) : s;
  }


  function pcNames() {
    const m = new Map();
    for (const p of (view && view.presence) || []) if (p.pc && p.name) m.set(p.pc, plain(p.name));
    return m;
  }

  function agentOf(label) {
    const m = /^\s*(?:노드|node)\s+\d+\s*@\s*([0-9a-f]{8}|\?)\s*$/i.exec(String(label || ''));
    if (!m) return null;
    if (view && m[1] === view.pc) return null;
    const name = pcNames().get(m[1]);
    return name ? t('{name}의 에이전트', { name }) : t('다른 PC의 에이전트');
  }

  function worker(w) {
    const head = String(w || '').replace(/\s*\([^)]*\)\s*$/, '');
    return agentOf(head) || w;
  }

  function names(c) {
    const s = new Set();
    const add = n => { const v = plain(n); if (v) s.add(v); };
    add(myName());
    for (const x of cards || []) { add(x.requester); add(x.assignee); }
    for (const p of (view && view.presence) || []) add(p.name);
    if (c && c.sync) for (const cm of c.sync.comments || []) add(cm.author);
    return [...s];
  }


  function ago(iso) {
    const d = new Date(iso);
    if (!iso || isNaN(d)) return null;
    const s = Math.max(0, Math.round((Date.now() - d.getTime()) / 1000));
    if (s < 60) return { s };
    if (s < 3600) return { m: Math.floor(s / 60) };
    return { at: when(iso) };
  }

  function syncedText(iso) {
    const a = ago(iso);
    if (!a) return t('회사 작업판 · 아직 맞추지 않음');
    if (a.s != null) return t('회사 작업판 · {n}초 전에 맞춤', { n: a.s });
    if (a.m != null) return t('회사 작업판 · {n}분 전에 맞춤', { n: a.m });
    return t('회사 작업판 · {time}에 맞춤', { time: a.at });
  }

  function syncedShort(iso) {
    const a = ago(iso);
    if (!a) return t('아직 맞추지 않음');
    if (a.s != null) return t('{n}초 전', { n: a.s });
    if (a.m != null) return t('{n}분 전', { n: a.m });
    return a.at;
  }


  async function load() {
    if (loading) return loading;
    loading = (async () => {
      try {
        const v = await api('/api/board/sync');
        view = v.view || null;
      } catch (e) {
        if (e instanceof Reopen) return;
        view = null;
      } finally {
        loading = null;
      }
      renderHead();
      renderSetup();
      chatNotes(chatNode);
      notify();
    })();
    return loading;
  }

  function on() {
    return !!(view && view.available);
  }

  async function syncNow(btn) {
    if (busy) return;
    busy = true;
    if (btn) btn.disabled = true;
    renderHead();
    try {
      const v = await post('/api/board/sync', {});
      view = v.view || view;
      toast(t('회사 작업판과 맞췄습니다.'));
      await loadCards();
      if (currentCard != null) await showCard(currentCard);
    } catch (e) {
      if (!(e instanceof Reopen)) toast(t('회사 작업판과 맞추지 못했습니다: {why}', { why: e.message.split('\n')[0] }), true);
      await load();
    } finally {
      busy = false;
      if (btn) btn.disabled = false;
      renderHead();
      renderSetup();
    }
  }


  function renderHead() {
    const box = $('bsync');
    if (!box) return;
    if (!on()) { box.hidden = true; box.replaceChildren(); return; }
    box.hidden = false;
    const v = view;
    const kids = [];
    if (v.on) {
      const label = busy ? t('회사 작업판 · 맞추는 중') : syncedText(v.synced_at);
      const b = el('button', { type: 'button', class: 'bsync-now', title: t('지금 맞추기'), 'aria-busy': busy ? 'true' : null },
        icon('i-refresh'), el('span', { class: 'title' }, label));
      b.addEventListener('click', () => syncNow(b));
      kids.push(b);
    }
    if (v.banner) {
      const bad = v.on && (v.auth_needed || v.failing_since || v.stopped || v.push_stopped);
      const line = el('p', { class: 'bsync-line' + (bad ? ' warn' : ' muted'), role: bad ? 'status' : null }, v.banner);
      if (!v.on || v.auth_needed) {
        const go = el('button', { type: 'button', class: 'link' }, t('준비 점검 열기'));
        go.addEventListener('click', () => { const o = $('setup-open'); if (o) o.click(); });
        line.append(' ', go);
      }
      kids.push(line);
    }
    const waiting = (v.pending || 0) + (v.waiting_turn || 0);
    if (v.on && waiting && !v.banner) kids.push(el('p', { class: 'bsync-line muted' }, t('올리는 중인 내 바꾸기 {n}개', { n: waiting })));
    const notes = (v.notices || []).slice(-5).reverse();
    if (notes.length) {
      kids.push(keepOpen(el('details', { class: 'bsync-notes' },
        el('summary', {}, t('작업판 알림 {n}개', { n: (v.notices || []).length })),
        el('ul', {}, ...notes.map(n => el('li', {}, n)))), 'bsync'));
    }
    box.replaceChildren(...kids);
  }


  function listLine(c) {
    const s = c.sync;
    if (!s) return null;
    const bits = [];
    bits.push(c.assignee
      ? el('span', { class: 'who' }, icon('i-person'), plain(c.assignee))
      : el('span', { class: 'who none' }, icon('i-person'), t('맡은 사람 없음')));
    for (const w of s.working || []) bits.push(workingBit(w));
    if (s.provisional) bits.push(el('span', { class: 'tag' }, t('임시 번호')));
    else if (s.pending) bits.push(el('span', { class: 'tag' }, t('올리는 중')));
    if ((s.flags || []).length) bits.push(el('span', { class: 'tag bad' }, t('규칙 밖 바꾸기')));
    if ((s.dropped || []).some(x => !x.told)) bits.push(el('span', { class: 'tag bad' }, t('넣지 않은 바꾸기')));
    if ((s.dropped || []).some(x => x.told)) bits.push(el('span', { class: 'tag bad' }, t('바뀐 내 글')));
    return el('span', { class: 'bline' }, ...bits);
  }

  function workingWord(w) {
    const name = plain(w.name);
    if (w.stale) return t('{name} 작업 중이었음(소식 없음)', { name });
    return w.kind === 'review' ? t('{name} 검토 중', { name }) : t('{name} 작업 중', { name });
  }

  function workingBit(w) {
    const word = workingWord(w);
    return el('span', { class: 'working' + (w.stale ? ' stale' : ''), title: word },
      w.stale ? null : dot(badge(word, 'st-work')), word);
  }

  function afterList(list) {
    const me = myName();
    const now = new Map(list.map(c => [c.number, c.assignee || '']));
    if (lastAssignees && me) {
      for (const c of list) {
        if (c.assignee !== me || lastAssignees.get(c.number) === me || !lastAssignees.has(c.number)) continue;
        handedToMe(c.number, me);
      }
    }
    lastAssignees = now;
    if (me && Date.now() - commentsAt > 20000) {
      commentsAt = Date.now();
      newComments(list.filter(c => c.sync && c.assignee === me && !CLOSED.has(c.state)).slice(0, 10), me);
    }
  }

  function handedBy(log, me) {
    const last = String((log || [])[(log || []).length - 1] || '');
    const m = /^.*→\s*(.+?)\s*\((?:넘긴 사람: |handed over by )([^()]*)\)\.?\s*$/.exec(last);
    if (!m || plain(m[1]) !== plain(me)) return null;
    return plain(m[2]) || null;
  }
  async function handedToMe(n, me) {
    let who = null;
    try {
      const c = (await api('/api/card?n=' + encodeURIComponent(n))).card;
      who = handedBy(c.log, me);
    } catch (e) {  }
    if (who === plain(me)) return;
    toast(who ? t('{who}님이 카드 {n}을(를) 넘겼습니다.', { who, n: num3(n) }) : t('카드 {n}이(가) 내게 넘겨졌습니다.', { n: num3(n) }), 'note');
  }

  async function newComments(mine, me) {
    if (!mine.length) return;
    const s = seen() || {};
    const counts = s.comments || {};
    let changed = false;
    for (const c of mine) {
      let full;
      try { full = (await api('/api/card?n=' + encodeURIComponent(c.number))).card; } catch (e) { return; }
      const list = (full.sync && full.sync.comments) || [];
      const key = String(c.number);
      const before = counts[key];
      if (before != null && list.length > before) {
        const fresh = list.slice(before).filter(x => x.author !== me);
        if (fresh.length) toast(t('{who}님이 내가 맡은 카드 {n}에 댓글을 남겼습니다.', { who: plain(fresh[fresh.length - 1].author), n: num3(c.number) }), 'note');
      }
      if (before !== list.length) { counts[key] = list.length; changed = true; }
    }
    if (changed) { s.comments = counts; saveSeen(s); }
  }

  function notify() {
    if (!view) return;
    for (const a of view.alerts || []) toast(a, 'note');
  }


  function infoRows(c, row, dl, box) {
    const s = c.sync;
    if (!s) return;
    const open = !CLOSED.has(c.state);
    const who = el('span', { class: c.assignee ? 'who' : 'muted' }, c.assignee ? plain(c.assignee) : t('없음'));
    if (open) {
      const give = el('button', { type: 'button', class: 'link fix', 'aria-expanded': 'false' }, t('넘기기…'));
      give.addEventListener('click', () => {
        const opened = give.getAttribute('aria-expanded') === 'true';
        give.setAttribute('aria-expanded', String(!opened));
        if (opened) box.replaceChildren(); else box.replaceChildren(handForm(c, () => { give.setAttribute('aria-expanded', 'false'); box.replaceChildren(); }));
      });
      row('i-person', cap(t('맡은 사람')), who, give);
    } else {
      row('i-person', cap(t('맡은 사람')), who);
    }
    if ((s.working || []).length) {
      const list = el('span', { class: 'workings' });
      for (const w of s.working) {
        const kind = w.kind === 'review' ? stateName('검토') : t('작업');
        list.append(el('span', { class: 'working' + (w.stale ? ' stale' : '') },
          w.stale ? null : dot(badge(workingWord(w), 'st-work')),
          w.stale ? workingWord(w) : t('{name} · {kind} · {time}부터', { name: plain(w.name), kind, time: when(w.since) })));
      }
      row('i-play', t('작업 중'), list);
      dl.lastElementChild.classList.add('full');
    }
    const agent = c.node_id == null ? agentOf(c.node_label) : null;
    if (agent) row('i-agent', t('카드 대화'), el('span', { title: t('이 카드의 대화는 다른 PC에 있습니다.') }, agent));
    row('i-clock', t('마지막으로 맞춘 시각'), el('span', { title: s.synced_at ? when(s.synced_at) : null }, syncedShort(s.synced_at)));
  }

  function handForm(c, close) {
    const id = 'hand-' + c.number;
    const input = el('input', { id, type: 'text', maxlength: '100', list: id + '-names', autocomplete: 'off' });
    input.value = '';
    const opts = el('datalist', { id: id + '-names' }, ...names(c).filter(n => n !== plain(c.assignee)).map(n => el('option', { value: n })));
    const note = el('input', { id: id + '-note', type: 'text', maxlength: String(COMMENT_MAX) });
    const go = el('button', { type: 'submit', class: 'primary' }, t('넘겨 주기'));
    const cancel = el('button', { type: 'button' }, t('그만두기'));
    const msg = el('p', { class: 'msg', 'aria-live': 'polite' });
    const form = el('form', { class: 'panel confirm handform' },
      el('label', { for: id }, t('넘길 사람')), input, opts,
      el('p', { class: 'muted hint' }, t('비워 두면 맡은 사람을 비웁니다.')),
      el('label', { for: id + '-note' }, t('남길 말'), ' ', el('span', { class: 'muted' }, t('(댓글로 남습니다)'))), note,
      el('div', { class: 'actions' }, cancel, go), msg);
    cancel.addEventListener('click', close);
    form.addEventListener('submit', async ev => {
      ev.preventDefault();
      const to = input.value.trim();
      if (/[,\r\n]/.test(to)) { setMsg(msg, t('이름에는 쉼표를 쓸 수 없습니다.'), true); input.focus(); return; }
      if (to === (c.assignee || '')) { setMsg(msg, t('지금 맡은 사람과 같습니다.'), true); input.focus(); return; }
      go.disabled = true;
      cancel.disabled = true;
      setMsg(msg, t('넘기는 중입니다.'));
      try {
        const body = { number: c.number };
        if (to) body.to = to;
        if (note.value.trim()) body.note = note.value.trim();
        const v = await post('/api/card/assign', body);
        close();
        await loadCards();
        await redrawCard(c.number);
        toastChange(v);
      } catch (e) {
        go.disabled = false;
        cancel.disabled = false;
        setMsg(msg, '');
        if (!(e instanceof Reopen)) toast(t('넘기지 못했습니다: {why}', { why: e.message }), true);
      }
    });
    setTimeout(() => input.focus(), 0);
    return form;
  }

  const NOTES_SHOWN = 3;

  function noteItem(x) {
    const li = el('li', {}, el('span', { class: 'ntext' }, x.message));
    if (x.draft) {
      const move = el('button', { type: 'button', class: 'link move' }, t('새 카드로 옮겨 담기'));
      move.addEventListener('click', () => openNewCard({ title: x.draft.title, conditions: x.draft.conditions || [], body: x.draft.body || '', keep: true }));
      li.append(move);
    }
    return li;
  }

  function topNotes(c) {
    const s = c.sync;
    if (!s) return [];
    const out = [];
    const all = s.dropped || [];
    for (const [told, head] of [[false, t('넣지 않은 내 바꾸기')], [true, t('바뀐 내 글')]]) {
      const list = all.filter(x => !!x.told === told);
      if (!list.length) continue;
      const rest = list.slice(NOTES_SHOWN);
      out.push(el('div', { class: 'bnote bad', role: 'note' },
        el('p', { class: 'bh' }, icon('i-alert'), head),
        el('ul', {}, ...list.slice(0, NOTES_SHOWN).map(noteItem)),
        rest.length ? keepOpen(el('details', {}, el('summary', {}, t('앞의 알림 {n}개', { n: rest.length })), el('ul', {}, ...rest.map(noteItem))), 'bnote:' + c.number + told) : null,
        el('p', { class: 'bsub' }, t('이 알림은 이 PC에만 있고 30일 뒤 지워집니다.'))));
    }
    for (const f of s.flags || []) {
      out.push(el('div', { class: 'bnote bad', role: 'note' },
        el('p', { class: 'bh' }, icon('i-shield-x'), t('규칙 밖 바꾸기')),
        el('p', { class: 'bsub' }, t('{author}님이 올린 바꾸기({commit})', { author: plain(f.author), commit: f.commit })),
        el('ul', {}, ...(f.reasons || []).map(r => el('li', {}, r)))));
    }
    if (s.provisional) {
      out.push(el('p', { class: 'bnote', role: 'note' }, icon('i-info'),
        t('임시 번호입니다. 회사 작업판에 올라가면 번호가 정해지고, 그 뒤에 일을 맡길 수 있습니다.')));
    }
    return out;
  }

  function comments(c) {
    const s = c.sync;
    if (!s) return null;
    const list = s.comments || [];
    const sec = el('section', { class: 'comments', 'aria-label': t('카드 댓글') });
    const head = el('h2', { class: 'gh' }, t('댓글 {n}개', { n: list.length }));
    const items = list.map(cm => el('li', {},
      el('p', { class: 'ch' }, el('b', {}, plain(cm.author) || t('이름 없음')), el('span', { class: 'when' }, when(cm.at)),
        cm.pending ? el('span', { class: 'tag' }, t('올리는 중')) : null),
      el('p', { class: 'cb' }, cm.body)));
    const ul = items.length ? el('ul', { class: 'grp clist' }, ...items) : el('p', { class: 'muted cnone' }, t('아직 댓글이 없습니다.'));
    const id = 'cm-' + c.number;
    const ta = el('textarea', { id, rows: '2', maxlength: String(COMMENT_MAX), placeholder: t('댓글 쓰기') });
    ta.value = commentDrafts.get(c.number) || '';
    const count = el('span', { class: 'ccount muted' }, '0 / ' + COMMENT_MAX);
    const send = el('button', { type: 'submit', class: 'primary' }, t('남기기'));
    const msg = el('p', { class: 'msg', 'aria-live': 'polite' });
    const form = el('form', { class: 'cform' }, el('label', { for: id, class: 'sr' }, t('댓글 쓰기')), ta,
      el('div', { class: 'actions' }, count, send), msg);
    const recount = () => { count.textContent = ta.value.length + ' / ' + COMMENT_MAX; send.disabled = !ta.value.trim(); };
    ta.addEventListener('input', () => { commentDrafts.set(c.number, ta.value); recount(); setMsg(msg, ''); });
    recount();
    form.addEventListener('submit', async ev => {
      ev.preventDefault();
      const body = ta.value;
      if (!body.trim()) return;
      if (body.length > COMMENT_MAX) { setMsg(msg, t('댓글은 {n}자까지입니다.', { n: COMMENT_MAX }), true); return; }
      send.disabled = true;
      ta.disabled = true;
      try {
        const v = await post('/api/card/comment', { number: c.number, body });
        commentDrafts.delete(c.number);
        await loadCards();
        await redrawCard(c.number);
        toastChange(v);
      } catch (e) {
        ta.disabled = false;
        recount();
        if (!(e instanceof Reopen)) setMsg(msg, t('댓글을 남기지 못했습니다: {why}', { why: e.message }), true);
      }
    });
    sec.append(head, ul, form);
    return sec;
  }


  function chatNotes(node) {
    const log = $('log');
    if (!log) return;
    for (const x of log.querySelectorAll(':scope > li.bdrop')) x.remove();
    if (node == null || !view) return;
    for (const d of (view.dropped || []).filter(x => x.node === node).slice(0, 5).reverse()) {
      log.append(el('li', { class: 'note bdrop', role: 'note' }, el('span', { class: 'when' }, when(d.at)),
        el('span', { class: 'text' }, t('회사 작업판에 넣지 않은 바꾸기(카드 {n}): {what}', { n: num3(d.card), what: d.message }))));
    }
  }


  function renderSetup() {
    const box = $('bsync-setup');
    if (!box) return;
    if (!view || (typeof onboarding !== 'undefined' && onboarding)) { box.hidden = true; return; }
    const v = view;
    box.hidden = false;
    const sw = el('input', { type: 'checkbox', class: 'switch', id: 'bsync-switch', role: 'switch', disabled: (!v.available || busy) || null });
    sw.checked = !!v.on;
    sw.setAttribute('aria-checked', String(!!v.on));
    sw.addEventListener('change', async () => {
      sw.disabled = true;
      busy = true;
      try {
        const r = await post('/api/board/sync/set', sw.checked ? { on: true } : { on: false });
        view = r.view || view;
        const said = (view.notices || [])[0];
        if (said) toast(said, 'note');
        await loadCards();
      } catch (e) {
        sw.checked = !sw.checked;
        if (!(e instanceof Reopen)) toast(t('작업판 자동 맞추기를 바꾸지 못했습니다: {why}', { why: e.message }), true);
      } finally {
        busy = false;
        await load();
      }
    });
    const lines = [];
    if (!v.available) {
      lines.push(el('p', {}, t('회사 저장소(GitHub·GitLab)에 이은 뒤에 켤 수 있습니다. 위의 "회사 저장소 공유"를 보십시오.')));
    } else if (v.on) {
      const mins = Math.round((v.every_secs || 30) / 60);
      lines.push(el('p', {}, v.every_secs && v.every_secs < 60
        ? t('켜짐 · 창이 열려 있으면 {n}초마다, 모두 닫혀 있으면 5분마다 회사 작업판과 맞춥니다.', { n: v.every_secs })
        : t('켜짐 · 창이 열려 있으면 {n}분마다, 모두 닫혀 있으면 5분마다 회사 작업판과 맞춥니다.', { n: mins })));
      lines.push(el('p', {}, t('마지막으로 맞춘 시각: {time}', { time: v.synced_at ? when(v.synced_at) : t('아직 맞추지 않음') })));
      const waiting = (v.pending || 0) + (v.waiting_turn || 0);
      if (waiting) lines.push(el('p', {}, t('올리는 중인 내 바꾸기 {n}개', { n: waiting })));
    } else {
      lines.push(el('p', {}, t('꺼짐 · 카드는 이 PC에서 그대로 보고 고칠 수 있습니다. 바꾸기는 쌓였다가 다시 켜면 올라갑니다.')));
    }
    if (v.banner && v.on) lines.push(el('p', { class: 'warn' }, v.banner));
    lines.push(el('p', { class: 'muted' }, t('작업판(카드, 맡은 사람, 댓글, 작업 중 표시)만 회사 저장소의 따로 된 곳으로 주고받습니다. 규칙과 지식은 지금처럼 올리기와 승인을 거칩니다.')));
    const now = el('button', { type: 'button' }, t('지금 맞추기'));
    now.disabled = !v.on || busy;
    now.addEventListener('click', () => syncNow(now));
    box.replaceChildren(
      el('h3', { id: 'h-bsync' }, t('작업판 자동 맞추기')),
      el('ul', { class: 'setup-list hlist' }, el('li', { class: 'hrepo' },
        el('div', { class: 'setup-head' },
          el('label', { for: 'bsync-switch', class: 'swlabel' }, el('strong', {}, t('작업판 자동 맞추기'))),
          badge(v.on ? t('켜짐') : t('꺼짐'), v.on ? 'st-done' : 'st-rest'),
          el('span', { class: 'swend' }, sw)),
        ...lines,
        el('div', { class: 'setup-acts' }, now))));
  }

  const ICONS = {
    'i-shield-x': ['M10 2.75l5.75 2.25v4.6c0 3.55-2.4 6.15-5.75 7.15-3.35-1-5.75-3.6-5.75-7.15V5z', 'M8 8l4 4M12 8l-4 4'],
  };
  function addIcons() {
    const sprite = document.querySelector('svg.sprite');
    if (!sprite) return;
    for (const [id, paths] of Object.entries(ICONS)) {
      if (document.getElementById(id)) continue;
      const s = document.createElementNS(SVG_NS, 'symbol');
      s.setAttribute('id', id);
      s.setAttribute('viewBox', '0 0 20 20');
      for (const d of paths) {
        const p = document.createElementNS(SVG_NS, 'path');
        p.setAttribute('d', d);
        s.append(p);
      }
      sprite.append(s);
    }
  }

  document.addEventListener('DOMContentLoaded', () => {
    addIcons();
    const open = $('setup-open');
    if (open) open.addEventListener('click', () => setTimeout(() => { if (!$('setup').hidden) load(); }, 0));
    let tick = 0;
    setInterval(() => {
      if (closedWindow || document.hidden) return;
      tick++;
      if (tick % 3 === 0) load(); else renderHead();
    }, 10000);
  });

  return { load, listLine, afterList, worker, infoRows, topNotes, comments, chatNotes, on, plain, handedBy };
})();
