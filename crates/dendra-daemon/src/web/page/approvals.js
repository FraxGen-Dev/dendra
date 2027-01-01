'use strict';

const CONFIRM_WORD = window.DENDRA_LANG === 'en' ? 'accept' : '수락';

function typedConfirm(onState) {
  const id = 'cf-' + Math.random().toString(36).slice(2, 9);
  const input = el('input', {
    id, type: 'text', autocomplete: 'off', spellcheck: 'false', autocapitalize: 'off', autocorrect: 'off',
    enterkeyhint: 'done', maxlength: '8', 'aria-describedby': id + '-m',
  });
  const msg = el('p', { id: id + '-m', class: 'msg', 'aria-live': 'polite' });
  let typed = '';
  const ok = () => input.value === typed && typed === CONFIRM_WORD;
  const refuse = why => {
    input.value = '';
    typed = '';
    setMsg(msg, why, true);
    onState(false);
  };
  const PASTE = t('붙여 넣은 글로는 수락하지 않습니다. 직접 치십시오.');
  const MANY = t('한 번에 들어온 여러 글자는 받지 않습니다. 한 글자씩 직접 치십시오.');
  const bad = e => {
    const ty = e.inputType || '';
    if (ty.startsWith('insertFrom') && ty !== 'insertFromComposition') return PASTE;
    if (ty === 'insertReplacementText' || ty === 'insertLink') return MANY;
    if (ty === 'insertText' && [...(e.data || '')].length > 1) return MANY;
    return null;
  };
  input.addEventListener('paste', e => { e.preventDefault(); refuse(PASTE); });
  input.addEventListener('drop', e => { e.preventDefault(); refuse(PASTE); });
  input.addEventListener('beforeinput', e => {
    const why = bad(e);
    if (why) { e.preventDefault(); refuse(why); }
  });
  input.addEventListener('input', e => {
    const why = !(e instanceof InputEvent) || !e.inputType ? MANY : bad(e);
    if (why) { refuse(why); return; }
    typed = input.value;
    if (msg.textContent) setMsg(msg, '');
    onState(ok());
  });
  return { input, msg, ok, clear: () => { input.value = ''; typed = ''; onState(false); } };
}


let appr = null;
let apprBusy = false;

const KIND_LABEL = { rule: t('규칙'), skill: 'skill', hook: t('훅'), mcp: 'MCP', permission: t('권한') };
const AGENT_LABEL = { claude: 'Claude Code', codex: 'Codex', dendra: t('회사') };
const PERSONA_FIELDS = ['책임', '좋은 결과', '받고 넘기기', '넘기기 전 확인'];
const ROLE_FIELDS = ['담당', ...PERSONA_FIELDS, '하지 않는 일', '권한', '구독 범위', '보고 대상(사람)', '쓰는 모델', '에이전트'];
const ROLE_FIELDS_EN = {
  'Responsible for': '책임', 'Good work': '좋은 결과', 'Hand-offs': '받고 넘기기', 'Checks before handing over': '넘기기 전 확인',
  'Duty': '담당', 'Does not do': '하지 않는 일', 'Permissions': '권한', 'Watches': '구독 범위',
  'Reports to (person)': '보고 대상(사람)', 'Model': '쓰는 모델', 'Agent': '에이전트',
};

function roleField(name) {
  const k = String(name).trim();
  return ROLE_FIELDS.includes(k) ? k : (ROLE_FIELDS_EN[k] || null);
}

function roleLabel(f) {
  const m = {
    '책임': t('책임'), '좋은 결과': t('좋은 결과'), '받고 넘기기': t('받고 넘기기'), '넘기기 전 확인': t('넘기기 전 확인'),
    '담당': t('담당'), '하지 않는 일': t('하지 않는 일'), '권한': t('권한'), '구독 범위': t('지켜보는 곳'),
    '보고 대상(사람)': t('보고 대상'), '쓰는 모델': t('쓰는 모델'),
    '에이전트': t('에이전트'),
  };
  return m[f] || f;
}

function roleFields(text) {
  const m = new Map();
  for (const line of String(text || '').split(/\r?\n/)) {
    const r = line.match(/^\s*-\s*([^:]+):\s*(.*)$/);
    const f = r && roleField(r[1]);
    if (f && !m.has(f)) m.set(f, r[2].trim());
  }
  return m;
}

function fieldShown(f, v) {
  const x = String(v || '').trim();
  if (f === '쓰는 모델' && x === '상위 모델') return t('더 좋은 모델');
  if (x && !/^<[^<>]*>$/.test(x)) return x;
  if (f === '에이전트') return t('회사 기본값');
  return f === '쓰는 모델' ? t('기본(간단한 분류는 작고 빠른 모델, 일은 더 좋은 모델)') : t('(없음)');
}

function unquote(s) {
  return String(s || '').replace(/^[「“]/, '').replace(/[」”]$/, '');
}

function shownQuotes(s) {
  const v = String(s || '');
  return window.DENDRA_LANG === 'en' ? v.replace(/「/g, '\u201c').replace(/」/g, '\u201d') : v;
}

async function loadApprovals() {
  if (apprBusy || closedWindow || !KEY) return;
  apprBusy = true;
  try {
    appr = await api('/api/approvals');
    $('hr-nav').hidden = onboarding;
    renderMe();
    renderApprovals();
    if (window.Desk) window.Desk.changed();
  } catch (e) {
    if (!(e instanceof Reopen)) console.warn(t('승인 대기를 읽지 못했습니다'), e);
  } finally {
    apprBusy = false;
  }
}

function apprCount() {
  if (!appr) return 0;
  return ((appr.hr && appr.hr.items) || []).length + (appr.personal || []).length;
}

function renderApprovals() {
  const box = $('approvals');
  const n = apprCount();
  const nav = $('appr-nav');
  nav.hidden = !n || onboarding;
  $('appr-n').textContent = String(n);
  nav.title = t('승인 기다림 {n}건', { n });
  nav.setAttribute('aria-label', t('승인 기다림 {n}건', { n }));
  const sig = JSON.stringify([(appr && appr.hr && appr.hr.items || []).map(i => i.fp), (appr && appr.personal || []).map(r => r.key + r.no)]);
  if (box.dataset.sig === sig && !box.hidden === !!n) return;
  box.dataset.sig = sig;
  box.hidden = !n;
  if (!n) { box.replaceChildren(); return; }
  const items = [];
  for (const it of appr.hr.items || []) items.push(hrItem(it, appr.hr));
  for (const r of appr.personal || []) items.push(personalItem(r));
  box.replaceChildren(
    el('h2', { id: 'h-appr', class: 'gh' }, t('승인 기다림'), el('span', { class: 'n' }, String(n))),
    ...items,
    el('p', { class: 'appr-note' }, t('수락하거나 거절하면 결정 기록과 작업 대장에 남습니다.')));
}

const editDrafts = new Map();
function editBox(key, text, note, label, on = {}) {
  const toggle = el('button', { type: 'button', class: 'ghost editopen', 'aria-expanded': 'false' }, label || t('고쳐서 받기'));
  const area = el('textarea', { class: 'edittext', 'aria-label': t('고칠 글'), dir: 'auto', spellcheck: 'false' });
  area.rows = Math.min(12, Math.max(3, String(text).split('\n').length + 1));
  const panel = el('div', { class: 'editpanel' }, area, el('p', { class: 'muted' }, note));
  const original = String(text).replace(/\r\n/g, '\n');
  const open = yes => {
    panel.hidden = !yes;
    toggle.setAttribute('aria-expanded', String(yes));
    toggle.textContent = yes ? t('고치지 않기') : label || t('고쳐서 받기');
    if (yes) { area.value = editDrafts.has(key) ? editDrafts.get(key) : text; editDrafts.set(key, area.value); }
  };
  const close = () => { editDrafts.delete(key); open(false); };
  area.addEventListener('input', () => { editDrafts.set(key, area.value); if (on.input) on.input(); });
  toggle.addEventListener('click', () => {
    const yes = panel.hidden;
    if (yes) open(true); else close();
    if (on.toggle) on.toggle(yes);
    if (yes) area.focus();
  });
  open(editDrafts.has(key));
  return {
    el: el('div', { class: 'editbox' }, toggle, panel),
    toggle,
    panel,
    close,
    isOpen: () => !panel.hidden,
    value: () => (panel.hidden ? null : area.value),
    set: v => { if (panel.hidden) { open(true); if (on.toggle) on.toggle(true); } area.value = v; editDrafts.set(key, v); if (on.input) on.input(); },
    changed: () => !panel.hidden && area.value !== original,
    done: () => editDrafts.delete(key),
  };
}

function decideBox(onDecide) {
  const yes = el('button', { type: 'button', class: 'primary', disabled: true }, t('수락'));
  const no = el('button', { type: 'button' }, t('거절'));
  const tc = typedConfirm(on => { yes.disabled = !on; });
  const [before, after] = t('수락하려면 {word}을 직접 치십시오.').split('{word}');
  const label = el('label', { for: tc.input.id }, before, el('b', {}, CONFIRM_WORD), after || '');
  const run = async approve => {
    if (approve && !tc.ok()) return;
    yes.disabled = true;
    no.disabled = true;
    tc.input.disabled = true;
    try {
      await onDecide(approve, approve ? tc.input.value : null);
    } catch (e) {
      if (!(e instanceof Reopen)) toast(approve ? t('수락하지 못했습니다: {err}', { err: e.message }) : t('거절하지 못했습니다: {err}', { err: e.message }), true);
      tc.input.disabled = false;
      no.disabled = false;
      tc.clear();
      loadApprovals();
    }
  };
  yes.addEventListener('click', () => run(true));
  no.addEventListener('click', () => run(false));
  tc.input.addEventListener('keydown', e => {
    if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); if (tc.ok()) run(true); }
  });
  return el('div', { class: 'decide' }, label, tc.input, tc.msg, el('div', { class: 'actions' }, yes, no));
}

function lineDiff(beforeText, afterText) {
  const split = s => (s == null ? [] : String(s).replace(/\r?\n$/, '').split(/\r?\n/));
  const a = split(beforeText);
  const b = split(afterText);
  let lo = 0;
  while (lo < a.length && lo < b.length && a[lo] === b[lo]) lo++;
  let ha = a.length;
  let hb = b.length;
  while (ha > lo && hb > lo && a[ha - 1] === b[hb - 1]) { ha--; hb--; }
  const out = a.slice(0, lo).map(l => ({ t: 'ctx', l }));
  const ma = a.slice(lo, ha);
  const mb = b.slice(lo, hb);
  if (ma.length * mb.length > 250000) {
    for (const l of ma) out.push({ t: 'del', l });
    for (const l of mb) out.push({ t: 'add', l });
  } else {
    const len = Array.from({ length: ma.length + 1 }, () => new Array(mb.length + 1).fill(0));
    for (let i = ma.length - 1; i >= 0; i--) {
      for (let j = mb.length - 1; j >= 0; j--) {
        len[i][j] = ma[i] === mb[j] ? len[i + 1][j + 1] + 1 : Math.max(len[i + 1][j], len[i][j + 1]);
      }
    }
    let i = 0;
    let j = 0;
    while (i < ma.length || j < mb.length) {
      if (i < ma.length && j < mb.length && ma[i] === mb[j]) { out.push({ t: 'ctx', l: ma[i] }); i++; j++; }
      else if (j < mb.length && (i === ma.length || len[i][j + 1] >= len[i + 1][j])) { out.push({ t: 'add', l: mb[j] }); j++; }
      else { out.push({ t: 'del', l: ma[i] }); i++; }
    }
  }
  for (const l of a.slice(ha)) out.push({ t: 'ctx', l });
  return out;
}

function hrItem(it) {
  const removal = it.class === 'Remove' || !it.after;
  const head = el('h3', { class: 'atitle' }, (it.kind || t('변경')) + ' · ' + (it.title || it.role));
  const parts = [el('p', { class: 'ameta' }, t('두리의 제안')), head];
  if (it.reason) parts.push(el('p', { class: 'areason' }, it.reason));
  const basis = (it.basis || []).map(b => ({ intro: t('회사 소개와 제품'), jobs: t('최근 맡긴 일'), search: t('찾아본 직군') })[b]).filter(Boolean);
  if (basis.length) parts.push(el('p', { class: 'muted' }, t('근거: {basis}', { basis: basis.join(', ') })));
  if (it.ask) parts.push(el('p', { class: 'aask' }, badge(t('확인 필요'), 'st-check dot'), el('span', {}, shownQuotes(it.ask))));
  const before = roleFields(it.shown_before || it.before);
  const after = roleFields(it.shown_after || it.after);
  const ops = lineDiff(it.before, it.after);
  const dl = el('dl', { class: 'afields' });
  if (removal) {
    dl.append(el('dt', {}, t('역할 파일')), el('dd', {}, t('지웁니다(되돌릴 수 있음, git)')));
  } else {
    for (const f of ROLE_FIELDS) {
      const v = after.get(f);
      const old = before.get(f);
      if ((f === '에이전트' || PERSONA_FIELDS.includes(f)) && !v && !old) continue;
      const changedField = !!it.before && fieldShown(f, old) !== fieldShown(f, v);
      const dt = el('dt', {}, roleLabel(f));
      const dd = el('dd', {}, fieldShown(f, v));
      if (changedField) {
        dt.classList.add('chg');
        dd.classList.add('chg');
        dd.title = t('바뀜');
        dd.append(el('s', { class: 'old', title: t('전') }, fieldShown(f, old)));
      } else if (it.before) {
        dd.classList.add('same');
      }
      dl.append(dt, dd);
    }
  }
  if (dl.children.length) parts.push(dl);
  const fieldLine = l => { const m = l.match(/^\s*-\s*([^:]+):/); return !!(m && roleField(m[1])); };
  if (!removal && it.before && ops.some(o => o.t !== 'ctx' && o.l.trim() && !fieldLine(o.l))) {
    parts.push(el('p', { class: 'aother' }, t('여섯 칸 밖의 줄도 바뀝니다 · 자세히')));
  }
  if (it.opinion) parts.push(el('div', { class: 'op' }, el('b', {}, t('AI 의견 (참고만)')), el('p', {}, unquote(it.opinion))));
  const det = el('details', { class: 'adet' }, el('summary', {}, t('자세히')));
  const diff = el('ol', { class: 'diff', 'aria-label': it.place });
  const SIGN = { del: ['−', t('지움')], add: ['+', t('더함')], ctx: [' ', t('그대로')] };
  for (const o of ops) {
    diff.append(el('li', { class: o.t }, el('span', { class: 'sg', 'aria-label': SIGN[o.t][1] }, SIGN[o.t][0]), el('span', {}, o.l)));
  }
  det.append(el('p', { class: 'side-h' }, it.place), diff);
  parts.push(keepOpen(det, 'hr:' + it.fp));
  const edit = it.after ? editBox('hr:' + it.fp, it.after, t('권한, 급, 구독 범위, 보고 대상, 쓰는 모델 칸은 여기서 바꿀 수 없습니다.')) : null;
  if (edit) parts.push(edit.el);
  parts.push(decideBox(async (approve, confirm) => {
    const body = { approve, items: [{ no: it.no, fp: it.fp }] };
    if (approve) body.confirm = confirm;
    if (approve && edit && edit.value() != null) body.text = edit.value();
    await post('/api/hr/decide', body);
    if (edit) edit.done();
    toast(approve ? t('수락해 반영했습니다 · {what}', { what: head.textContent }) : t('거절했습니다 · {what}', { what: head.textContent }));
    await loadApprovals();
    if (typeof loadCards === 'function') loadCards();
    if (approve && typeof refreshRolePickers === 'function') refreshRolePickers();
  }));
  return el('article', { class: 'grp aitem', 'aria-label': head.textContent }, ...parts);
}

function personalItem(r) {
  const head = el('h3', { class: 'atitle' }, r.title);
  const parts = [
    el('p', { class: 'ameta' }, t('개인 설정') + ' · ' + (KIND_LABEL[r.kind] || r.kind) + ' · ' + (AGENT_LABEL[r.agent] || r.agent)),
    head,
    el('p', { class: 'aask' }, badge(t('확인 필요'), 'st-check dot'), el('span', {}, r.kind === 'mcp' ? t('바깥과 통신할 수 있어 회사 승인을 받습니다') : t('명령을 실행할 수 있어 회사 승인을 받습니다'))),
  ];
  for (const w of r.warn || []) parts.push(el('p', { class: 'awarn' }, w));
  parts.push(showDetails(r, t('내용 보기')));
  parts.push(decideBox(async (approve, confirm) => {
    const body = { approve, items: [{ no: r.no, key: r.key }] };
    if (approve) body.confirm = confirm;
    const v = await post('/api/personal/decide', body);
    toast(approve ? t('수락했습니다 · {what}', { what: r.title }) : t('거절했습니다 · {what}', { what: r.title }));
    await loadApprovals();
    if (personalOpen) setPersonal(v.view);
  }));
  return el('article', { class: 'grp aitem', 'aria-label': r.title }, ...parts);
}

function showDetails(r, label) {
  const pre = el('pre', { class: 'ptext' }, t('읽는 중'));
  const det = el('details', { class: 'adet' }, el('summary', {}, label), el('p', { class: 'apath' }, r.source), pre);
  let loaded = false;
  det.addEventListener('toggle', async () => {
    if (!det.open || loaded) return;
    loaded = true;
    try {
      const v = await api('/api/personal/item?key=' + encodeURIComponent(r.key));
      pre.textContent = (v.view && v.view.detail && v.view.detail.text) || t('(비어 있음)');
    } catch (e) {
      loaded = false;
      pre.textContent = t('읽지 못했습니다: {err}', { err: e.message });
    }
  });
  return keepOpen(det, 'personal:' + r.key);
}

function openApprovals() {
  if (window.Desk) window.Desk.open();
}


let hrRunning = false;
let hrLast = null;

function openHrPlan() {
  if ($('cols').classList.contains('right-closed')) $('toggle-right').click();
  const box = $('hr-box');
  if (box.hidden) renderHrPlan();
  box.hidden = false;
  box.scrollIntoView({ block: 'start', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
}

function renderHrPlan() {
  const box = $('hr-box');
  const close = el('button', { type: 'button', class: 'ghost ico', 'aria-label': t('닫기'), title: t('닫기') }, icon('i-x'));
  close.addEventListener('click', () => { box.hidden = true; });
  const note = el('textarea', { id: 'hr-note', rows: '2', maxlength: '2000', placeholder: t('예: 사용자 제보를 버그 글로 정리해 줄 역할이 있으면 좋겠어요') });
  const go = el('button', { type: 'button', class: 'primary' }, hrRunning ? t('계획하는 중') : t('계획 세우기'));
  go.disabled = hrRunning;
  const status = el('p', { class: 'msg', 'aria-live': 'polite' });
  const report = el('div', { class: 'hr-report' });
  if (hrLast) showHrLast(status, report);
  go.addEventListener('click', () => runHrPlan(note.value.trim(), go, status, report));
  box.replaceChildren(
    el('div', { class: 'head-row' }, el('h2', { id: 'h-hr', class: 'gh' }, t('두리와 함께 인력계획 세우기')), close),
    el('div', { class: 'grp pad' },
      el('p', {}, t('두리가 회사가 하는 일과 함께하는 분들을 살펴보고, 어떤 역할이 있으면 좋을지 추천해 드려요. 추천은 승인 기다림에 모아 둘게요. 천천히 보시고 마음에 드는 것만 받아 주세요.')),
      el('p', { class: 'muted' }, t('AI 사용량이 조금 들고, 몇 분 걸릴 수 있어요. 창을 닫아도 끝까지 하고, 결과는 "우리 팀"에 남겨 둘게요.')),
      el('label', { for: 'hr-note' }, t('두리에게 귀띔해 주세요'), ' ', el('span', { class: 'muted' }, t('(없으면 비워 둠)'))),
      note,
      el('div', { class: 'actions' }, go),
      status,
      report));
}

function showHrLast(status, report) {
  setMsg(status, hrLast.text, hrLast.bad);
  report.replaceChildren();
  if (hrLast.refused && hrLast.refused.length) {
    report.append(el('div', { class: 'grp' },
      el('p', {}, t('받지 않은 제안과 까닭')),
      el('ul', {}, ...hrLast.refused.map(r => el('li', {}, shownQuotes(webText(r.what) + ': ' + webText(r.why)))))));
  }
  if (hrLast.report) {
    report.append(keepOpen(el('details', { class: 'logs' },
      el('summary', { class: 'gh' }, t('두리가 남긴 이야기 보기')),
      el('p', { class: 'muted' }, hrLast.report)), 'hr:report'));
  }
}

async function runHrPlan(note, go, status, report) {
  if (hrRunning) return;
  hrRunning = true;
  go.disabled = true;
  go.textContent = t('계획하는 중');
  setMsg(status, t('두리가 회사 이야기를 읽으며 계획하고 있어요.'));
  report.replaceChildren();
  const teamNo = async () => { try { return (await api('/api/team')).view.change_no || 0; } catch (e) { return 0; } };
  try {
    const before = await teamNo();
    const r = await check(await fetch('/api/hr/plan', {
      method: 'POST', credentials: 'same-origin', headers: headers(true), body: JSON.stringify(note ? { note } : {}),
    }));
    let end = null;
    await readEvents(r.body, (name, v) => { if (name === 'end') end = v; });
    if (!end) throw new Error(t('계획이 끝났는지 알 수 없습니다.'));
    if (end.type === 'error') throw new Error(end.message);
    await loadApprovals();
    const changed = (await teamNo()) !== before;
    if (changed && typeof Team !== 'undefined') Team.load();
    const n = apprCount();
    const refused = (appr && appr.hr && appr.hr.refused) || [];
    hrLast = {
      text: changed && !n ? t('계획을 마쳤습니다. 팀이 바뀌었습니다. "우리 팀"에서 보고 되돌릴 수 있습니다.')
        : n ? t('계획을 마쳤습니다. 승인 기다림에 {n}건이 있습니다.', { n })
        : refused.length ? t('계획을 마쳤습니다. 두리의 제안 {n}건을 받지 않았습니다. 까닭은 아래에 있습니다.', { n: refused.length })
          : t('계획을 마쳤습니다. 바꿀 역할이 없습니다.'),
      bad: false,
      refused,
      report: webText(end.hr || ''),
    };
    if (n) openApprovals();
  } catch (e) {
    if (e instanceof Reopen) return;
    hrLast = { text: t('계획하지 못했습니다: {why}', { why: webText(e.message) }), bad: true, report: null };
  } finally {
    hrRunning = false;
    go.disabled = false;
    go.textContent = t('계획 세우기');
    if (hrLast) showHrLast(status, report);
  }
}


function renderMe() {
  const name = (appr && appr.by) || '';
  if (name && $('me-name').textContent !== name && currentCard == null && !$('empty').hidden) queueMicrotask(renderEmpty);
  $('me-name').textContent = name || t('나');
  $('me-ava').textContent = name ? [...name.trim()][0] : '';
  $('me-row').title = t('개인 설정') + (name ? ' · ' + t('승인과 기록에 남는 이름: {name}', { name }) : '');
}


let personalOpen = false;
let personalData = null;

function personalHead() {
  if (!personalOpen) return false;
  $('page-title').textContent = t('개인 설정');
  $('page-title').title = t('개인 설정');
  $('page-meta').replaceChildren(t('Dendra 세션에 싣는 규칙과 도구'));
  document.title = t('개인 설정') + ' · Dendra';
  return true;
}

function openPersonal() {
  personalOpen = true;
  document.body.classList.add('v-personal');
  $('personal').hidden = false;
  $('me-row').setAttribute('aria-current', 'true');
  renderHead();
  if (!personalData) $('personal').replaceChildren(el('p', { class: 'muted' }, t('읽는 중')));
  loadPersonal();
}

let wantModel = false;
function openModelSetting() {
  wantModel = true;
  openPersonal();
}

function closePersonal() {
  if (!personalOpen) return;
  personalOpen = false;
  document.body.classList.remove('v-personal');
  $('personal').hidden = true;
  $('me-row').removeAttribute('aria-current');
  renderHead();
  renderEmpty();
}

let alwaysItems = [];

async function loadAlways() {
  try {
    alwaysItems = (await api('/api/always')).items || [];
  } catch (e) {
    alwaysItems = [];
  }
}

let myWork = null;
let myWorkDraft = null;

async function loadMyWork() {
  try {
    const v = await api('/api/my-work');
    myWork = v.type === 'my_work' ? v : null;
  } catch (e) {
    myWork = null;
  }
}

function workSection() {
  if (!myWork || !myWork.editable) return null;
  const head = el('h2', { class: 'gh' }, el('label', { for: 'me-work' }, t('하는 일')));
  const note = el('p', { class: 'muted pempty' }, t('말하는 깊이를 맞추는 데만 씁니다. 권한과는 상관없습니다.'), myWork.own ? ' ' + t('이 PC에만 적어 둡니다.') : '');
  const input = el('input', { id: 'me-work', type: 'text', maxlength: '40', placeholder: t('예: 백엔드 개발') });
  input.value = myWorkDraft == null ? myWork.work : myWorkDraft;
  input.addEventListener('input', () => { myWorkDraft = input.value; });
  const save = el('button', { type: 'submit' }, t('저장'));
  const form = el('form', { class: 'svcrow' }, input, save);
  form.addEventListener('submit', async ev => {
    ev.preventDefault();
    save.disabled = true;
    try {
      const v = await post('/api/my-work', { work: input.value });
      myWorkDraft = null;
      myWork.work = v.work;
      input.value = v.work;
      toast(v.work ? t('저장했습니다. 다음 일부터 맞춰 말합니다.') : t('비웠습니다.'));
    } catch (e) {
      if (!(e instanceof Reopen)) toast(t('저장하지 못했습니다: {why}', { why: e.message }), true);
    } finally {
      save.disabled = false;
    }
  });
  return el('section', { class: 'pgrp' }, head, form, workPicks(input), note);
}

function alwaysSection() {
  const rows = alwaysItems.map(x => {
    const b = el('button', { type: 'button' }, t('지우기'));
    b.addEventListener('click', async () => {
      b.disabled = true;
      try {
        await post('/api/always/remove', x);
      } catch (e) {  }
      await loadAlways();
      if (personalData) renderPersonal();
    });
    return el('li', { class: 'prow' },
      el('div', { class: 'pmain' },
        el('code', { class: 'title', translate: 'no' }, x.command),
        el('span', { class: 'psub', translate: 'no' }, x.service)),
      el('div', { class: 'pact' }, b));
  });
  return el('section', { class: 'pgrp' },
    el('h2', { class: 'gh' }, t('묻지 않고 실행하는 명령'), el('span', { class: 'n' }, String(rows.length))),
    rows.length ? el('ul', { class: 'grp plist' }, ...rows)
      : el('p', { class: 'muted pempty' }, t('없습니다. 허락 창에서 "앞으로 묻지 않기"를 누르면 여기에 남습니다.')));
}

async function loadPersonal() {
  try {
    await Promise.all([loadAlways(), loadMyWork()]);
    setPersonal((await api('/api/personal')).view);
  } catch (e) {
    if (!(e instanceof Reopen)) $('personal').replaceChildren(el('p', { class: 'warn' }, t('읽지 못했습니다: {err}', { err: e.message })));
  }
}

function setPersonal(view) {
  if (!view) return;
  personalData = view;
  if (personalOpen) renderPersonal();
}

async function personalAct(path, keys, ctl) {
  if (ctl) ctl.disabled = true;
  try {
    const v = await post(path, { keys });
    setPersonal(v.view);
    const done = (v.view && v.view.done) || [];
    if (done.length) toast(done.join('\n'));
    loadApprovals();
  } catch (e) {
    if (!(e instanceof Reopen)) toast(t('바꾸지 못했습니다: {err}', { err: e.message }), true);
    loadPersonal();
  }
}

function personalRow(r, action) {
  const sub = [KIND_LABEL[r.kind] || r.kind];
  if (r.where !== 'company') sub.push(AGENT_LABEL[r.agent] || r.agent);
  const notes = [];
  if (r.masked) notes.push(el('span', { class: 'chip', title: t('비밀처럼 보이는 값은 가렸습니다. 가린 값은 Dendra에 들어오지 않습니다.') }, t('가림')));
  if (r.changed) notes.push(el('span', { class: 'chip warnchip', title: t('옮긴 뒤 전역 원본이 바뀌었습니다. 다시 옮기면 새 원본을 복사합니다.') }, t('원본이 바뀜')));
  if (r.gone) notes.push(el('span', { class: 'chip', title: t('전역 원본이 이제 없습니다. 옮긴 복사본은 그대로 있습니다.') }, t('원본 없음')));
  if (r.always) notes.push(el('span', { class: 'chip warnchip' }, t('Codex 세션에 늘 실림, 뺄 수 없음')));
  const eye = el('button', { type: 'button', class: 'ghost ico', 'aria-label': t('내용 보기'), title: t('내용 보기'), 'aria-expanded': 'false' }, icon('i-eye'));
  const pre = el('pre', { class: 'ptext', hidden: true });
  eye.addEventListener('click', async () => {
    const open = pre.hidden;
    pre.hidden = !open;
    eye.setAttribute('aria-expanded', String(open));
    if (!open || pre.dataset.loaded) return;
    pre.textContent = t('읽는 중');
    try {
      const v = await api('/api/personal/item?key=' + encodeURIComponent(r.key));
      pre.textContent = (v.view && v.view.detail && v.view.detail.text) || t('(비어 있음)');
      pre.dataset.loaded = '1';
    } catch (e) {
      pre.textContent = t('읽지 못했습니다: {err}', { err: e.message });
    }
  });
  const li = el('li', { class: 'prow' + (r.off ? ' off' : '') },
    el('div', { class: 'pmain' },
      el('span', { class: 'title', title: r.source }, r.title),
      el('span', { class: 'psub' }, sub.join(' · '), ...notes),
      ...(r.warn || []).map(w => el('span', { class: 'pwarn' }, w))),
    el('div', { class: 'pact' }, eye, action || null),
    pre);
  return li;
}

function switchFor(r, label) {
  const sw = el('input', { type: 'checkbox', class: 'switch', 'aria-label': t('{label} 싣기: {title}', { label, title: r.title }), title: r.off ? t('빠져 있음') : t('실림') });
  sw.checked = !r.off;
  sw.addEventListener('change', () => personalAct(sw.checked ? '/api/personal/on' : '/api/personal/off', [r.key], sw));
  return sw;
}

function renderPersonal() {
  const v = personalData;
  const rows = v.rows || [];
  const company = rows.filter(r => r.where === 'company');
  const mine = rows.filter(r => r.where === 'dendra' && r.status !== 'rejected');
  const rejected = rows.filter(r => r.where === 'dendra' && r.status === 'rejected');
  const global = rows.filter(r => r.where === 'global');
  const group = (title, count, list, empty) => el('section', { class: 'pgrp' },
    el('h2', { class: 'gh' }, title, el('span', { class: 'n' }, String(count))),
    list.length ? el('ul', { class: 'grp plist' }, ...list) : el('p', { class: 'muted pempty' }, empty));

  const companyRows = company.map(r => personalRow(r, r.required
    ? el('span', { class: 'req', title: t('회사 필수 규칙(required: true)이라 끌 수 없습니다') }, icon('i-lock'), t('필수'))
    : switchFor(r, t('회사 규칙'))));
  const mineRows = mine.map(r => {
    if (r.status === 'pending') {
      const b = el('button', { type: 'button', class: 'link' }, badge(t('승인 기다림'), 'st-check'));
      b.title = t('오른쪽 칸에서 정합니다');
      b.addEventListener('click', openApprovals);
      return personalRow(r, b);
    }
    return personalRow(r, switchFor(r, t('옮긴 항목')));
  });
  const globalRows = global.map(r => {
    let action;
    if (r.kind === 'permission' || r.movable === 'never') {
      action = el('span', { class: 'pnote', title: t('권한은 Dendra로 옮기지 않습니다. 필요하면 회사 세션 설정에 승인을 받아 넣습니다.') }, t('옮기지 않음'));
    } else if (r.copied && !r.changed) {
      action = badge(t('옮김'), 'st-done');
    } else {
      const label = r.changed ? t('다시 옮기기') : r.movable === 'approval' ? t('승인 요청') : t('옮기기');
      action = el('button', { type: 'button' }, label);
      action.title = r.movable === 'approval' ? t('복사해 회사 승인 대기에 넣습니다') : t('Dendra 안으로 복사합니다. 복사한 뒤에는 전역을 따라가지 않습니다');
      action.addEventListener('click', () => personalAct('/api/personal/copy', [r.key], action));
    }
    return personalRow(r, action);
  });
  const out = [
    el('p', { class: 'plead' }, t('전역 설정은 읽기만 하고, 고른 항목만 복사합니다. 로그인 정보 파일은 열지 않습니다.')),
    workSection(),
    el('section', { class: 'pgrp plang' }, el('h2', { class: 'gh', id: 'p-lang-l' }, t('화면 말')), langPicker('p-lang-l')),
    el('section', { class: 'pgrp plang' }, el('h2', { class: 'gh', id: 'p-bots-l' }, t('먼지 친구들')), Bots.picker('p-bots-l'),
      keepOpen(el('details', { class: 'adet' }, el('summary', {}, t('누가 무슨 일을 하나요?')), Bots.intro()), 'me:bots')),
    modelSection(),
    alwaysSection(),
    group(t('회사 규칙'), company.length, companyRows, t('회사 규칙이 없습니다.')),
    group(t('옮긴 항목'), mine.length, mineRows, t('아직 옮긴 항목이 없습니다.')),
    group(t('이 PC의 전역 설정'), global.length, globalRows, t('전역 설정에 항목이 없습니다.')),
  ];
  if (rejected.length) {
    out.push(keepOpen(el('details', { class: 'adet prej' }, el('summary', {}, t('거절된 항목 {n}', { n: rejected.length })),
      el('ul', { class: 'grp plist' }, ...rejected.map(r => personalRow(r, el('span', { class: 'pnote' }, t('거절됨')))))), 'me:rejected'));
  }
  if ((v.notes || []).length) out.push(el('ul', { class: 'pnotes' }, ...v.notes.map(n => el('li', {}, n))));
  $('personal').replaceChildren(...out.filter(Boolean));
}


document.addEventListener('DOMContentLoaded', () => {
  $('appr-nav').addEventListener('click', openApprovals);
  $('hr-nav').addEventListener('click', () => ($('hr-box').hidden ? openHrPlan() : ($('hr-box').hidden = true)));
  $('me-row').addEventListener('click', () => (personalOpen ? closePersonal() : openPersonal()));
  document.querySelector('nav.left').addEventListener('click', e => {
    const b = e.target.closest('button');
    if (b && b.id !== 'me-row' && b.id !== 'appr-nav' && b.id !== 'hr-nav') closePersonal();
  }, true);
  if (!KEY) return;
  renderEmpty();
  loadApprovals();
  window.addEventListener('focus', () => { loadApprovals(); if (personalOpen) loadPersonal(); });
  setInterval(() => { if (document.visibilityState === 'visible' && !onboarding) loadApprovals(); }, 20000);
});

function modelSection() {
  const box = el('div', {});
  const out = el('section', { class: 'pgrp plang', hidden: true }, el('h2', { class: 'gh' }, t('뜻으로 찾기')), box);
  const draw = v => {
    const now = v.now.state;
    out.hidden = now === 'unsupported';
    if (out.hidden) return;
    const msg = el('p', { class: 'msg', role: 'status' });
    const btn = el('button', { type: 'button' }, now === 'getting' ? t('그만두기') : v.on ? t('끄기') : v.got ? t('켜기') : t('조건에 동의하고 받기'));
    btn.addEventListener('click', async () => {
      btn.disabled = true;
      try { draw(await post('/api/model', { on: !v.on })); } catch (e) { btn.disabled = false; setMsg(msg, e.message, true); }
    });
    const parts = [el('p', {}, t('회사 지식을 찾을 때 말이 달라도 뜻이 가까운 글을 함께 찾습니다. 모델은 이 PC에서만 돌고, 회사 글은 밖으로 나가지 않습니다.'))];
    if (!v.on) {
      const cost = v.got ? t('켜 두면 메모리를 200MB쯤 더 씁니다.')
        : t('{n}MB를 받습니다. 켜 두면 메모리를 200MB쯤 더 쓰고, 처음 한 번은 글을 읽어 두느라 몇 분 걸립니다.', { n: v.download_mb });
      parts.push(el('p', { class: 'muted' }, cost));
      if (!v.got) parts.push(el('p', { class: 'muted' }, el('a', { href: v.terms, target: '_blank', rel: 'noopener noreferrer' }, t('구글의 모델 사용 조건(Gemma) 보기'))));
    }
    if (now === 'getting') {
      const mb = n => Math.floor(n / 1e6);
      parts.push(el('progress', { max: v.now.total, value: v.now.done, 'aria-label': t('받는 중') }),
        el('p', { class: 'muted' }, t('받는 중: {done}MB / {total}MB', { done: mb(v.now.done), total: mb(v.now.total) })));
    }
    if (now === 'preparing') parts.push(el('p', { class: 'muted' }, t('회사 글을 읽어 두는 중입니다. 그동안은 전처럼 찾습니다.')));
    if (now === 'ready') parts.push(el('p', { class: 'muted' }, t('켜져 있습니다.')));
    if (now === 'failed') setMsg(msg, t('켜지 못했습니다. 끄고 다시 켜 보십시오. 그동안은 전처럼 찾습니다. ({why})', { why: v.now.why }), true);
    box.replaceChildren(...parts, el('div', { class: 'actions' }, btn), msg);
    if (wantModel && box.isConnected) {
      wantModel = false;
      out.scrollIntoView({ block: 'center' });
      btn.focus({ preventScroll: true });
    }
    if (now === 'getting' || now === 'preparing') setTimeout(() => { if (box.isConnected) load(); }, 2000);
  };
  const load = () => api('/api/model').then(draw, () => { out.hidden = true; });
  load();
  return out;
}

const KEY_MODEL_OFFER = 'dendra.meaning.offer';
let offerWatch = false;
function modelOffer() {
  const box = el('section', { class: 'offer', hidden: true, 'aria-label': t('뜻으로 찾기') });
  const later = () => { try { return localStorage.getItem(KEY_MODEL_OFFER); } catch (e) { return null; } };
  const load = () => api('/api/model').then(draw, () => { box.hidden = true; });
  const draw = v => {
    const now = v.now.state;
    box.hidden = now === 'unsupported' || now === 'ready' || (v.on ? !offerWatch : !!later());
    if (box.hidden) return;
    const msg = el('p', { class: 'msg', role: 'status' });
    const see = el('button', { type: 'button' }, t('내 설정에서 보기'));
    see.addEventListener('click', openModelSetting);
    if (v.on) {
      const mb = n => Math.floor(n / 1e6);
      const said = now === 'getting' ? t('받는 중: {done}MB / {total}MB', { done: mb(v.now.done), total: mb(v.now.total) })
        : now === 'failed' ? t('켜지 못했습니다. 끄고 다시 켜 보십시오. 그동안은 전처럼 찾습니다. ({why})', { why: v.now.why })
          : t('회사 글을 읽어 두는 중입니다. 그동안은 전처럼 찾습니다.');
      box.replaceChildren(el('h3', {}, t('뜻으로 찾기')), el('p', {}, said), el('div', { class: 'actions' }, see));
      if (now !== 'failed') setTimeout(() => { if (box.isConnected) load(); }, 3000);
      return;
    }
    const on = el('button', { type: 'button', class: 'primary' }, v.got ? t('켜기') : t('조건에 동의하고 받기'));
    on.addEventListener('click', async () => {
      on.disabled = true;
      try { const w = await post('/api/model', { on: true }); offerWatch = true; draw(w); } catch (e) { on.disabled = false; setMsg(msg, e.message, true); }
    });
    const no = el('button', { type: 'button' }, t('나중에'));
    no.addEventListener('click', () => {
      try { localStorage.setItem(KEY_MODEL_OFFER, 'no'); } catch (e) {  }
      box.hidden = true;
    });
    const cost = v.got ? t('켜 두면 메모리를 200MB쯤 더 씁니다.')
      : t('{n}MB를 받습니다. 켜 두면 메모리를 200MB쯤 더 쓰고, 처음 한 번은 글을 읽어 두느라 몇 분 걸립니다.', { n: v.download_mb });
    box.replaceChildren(
      el('h3', {}, t('뜻으로 찾기를 켜 두십시오(권장)')),
      el('p', {}, t('켜지 않으면 기록에 적힌 것과 다르게 물었을 때 자주 놓치고, 다른 나라 말로 물으면 거의 찾지 못합니다. 켜면 말이 달라도 뜻이 가까운 글을 찾습니다. 모델은 이 PC에서만 돌고, 회사 글은 밖으로 나가지 않습니다.')),
      el('p', { class: 'muted' }, cost, ' ', v.got ? null : el('a', { href: v.terms, target: '_blank', rel: 'noopener noreferrer' }, t('구글의 모델 사용 조건(Gemma) 보기'))),
      el('div', { class: 'actions' }, on, no), msg);
  };
  load();
  return box;
}
