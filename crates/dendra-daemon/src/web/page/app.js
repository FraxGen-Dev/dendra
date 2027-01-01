//
'use strict';

const KEY = (() => {
  const m = document.querySelector('meta[name="dndr-key"]');
  if (m && m.content) sessionStorage.setItem('dendra.key', m.content);
  if (m) m.remove();
  if (location.search) history.replaceState(null, '', '/');
  return sessionStorage.getItem('dendra.key') || '';
})();

const STATES = ['대기', '진행', '검토', '막힘', '완료', '취소', '종료'];
const CLOSED = new Set(['완료', '취소', '종료']);
const NEXT = {
  '대기': ['진행', '막힘', '취소'],
  '진행': ['대기', '검토', '막힘', '취소'],
  '검토': ['진행', '완료', '막힘', '취소'],
  '막힘': ['대기', '진행', '검토', '취소'],
};
const KIND = { company: t('회사'), service: t('서비스'), feature: t('기능'), card: t('카드'), request: t('요청') };
const STATE_NAME = { '대기': t('대기'), '진행': t('진행'), '검토': t('검토'), '막힘': t('막힘'), '완료': t('완료'), '취소': t('취소'), '종료': t('종료') };
function stateName(s) {
  const v = STATE_NAME[s] || s || '';
  return window.DENDRA_LANG === 'en' ? v.charAt(0).toUpperCase() + v.slice(1) : v;
}
const PROVIDER = { claude: 'Claude Code', codex: 'Codex' };

let nodes = [];
let nodeById = new Map();
let running = new Set();
let activity = [];
let lastByNode = new Map();
let cards = [];
let cardByNode = new Map();
let reviewOf = new Map();
let currentCard = null;
let cardData = null;
let chatNode = null;
const sending = new Map();
const unseen = new Set();
let delegations = [];
let closedWindow = false;


function el(tag, attrs, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v == null || v === false) continue;
    if (k === 'class') e.className = v;
    else e.setAttribute(k, v === true ? '' : v);
  }
  for (const k of kids) {
    if (k == null) continue;
    e.append(k instanceof Node ? k : String(k));
  }
  return e;
}

const $ = id => document.getElementById(id);

document.addEventListener('beforeinput', e => {
  const x = e.target;
  if (!x || !(x.maxLength > 0) || !e.data || e.data.length < 2) return;
  const lost = x.value.length - (x.selectionEnd - x.selectionStart) + e.data.length - x.maxLength;
  if (lost > 0) toast(t('이 칸에는 {max}자까지 들어갑니다. 뒤의 {n}자는 빠졌습니다.', { max: x.maxLength, n: lost }), true);
});

function badge(text, cls) {
  return el('span', { class: 'badge ' + cls, title: text }, text);
}

function dot(b) {
  if (b) b.classList.add('dot');
  return b;
}

const openDetails = new Set();
function keepOpen(det, key) {
  det.open = openDetails.has(key);
  det.addEventListener('toggle', () => { if (det.open) openDetails.add(key); else openDetails.delete(key); });
  return det;
}

const SVG_NS = 'http://www.w3.org/2000/svg';
function icon(id) {
  const s = document.createElementNS(SVG_NS, 'svg');
  s.setAttribute('class', 'i');
  s.setAttribute('aria-hidden', 'true');
  const u = document.createElementNS(SVG_NS, 'use');
  u.setAttribute('href', '#' + id);
  s.append(u);
  return s;
}

const TIME = new Intl.DateTimeFormat(LOCALE, {
  month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hour12: false,
});

function when(iso) {
  const d = new Date(iso);
  return isNaN(d) ? String(iso || '') : TIME.format(d);
}

function num3(n) {
  return '#' + String(n).padStart(3, '0');
}

class Reopen extends Error {}

function reopen() {
  if (closedWindow) return;
  closedWindow = true;
  $('reopen').hidden = false;
  $('cols').inert = true;
  $('onboard').inert = true;
  $('setup').inert = true;
  $('composer').hidden = true;
  setConn(false, t('이 창은 끝남'));
  showUnsent();
}

let unsentLeft = false;
function unsentTexts() {
  const out = [];
  const add = s => { const v = String(s || '').trim(); if (v && !out.includes(v)) out.push(v); };
  for (const a of document.querySelectorAll('textarea')) if (!a.closest('.cedit')) add(a.value);
  for (const s of typed.values()) add(s);
  for (const d of cardDrafts.values()) if (cardDraftDirty(d)) add(d.title + '\n\n' + d.conds);
  for (const s of sending.values()) if (s.wait) add(s.text);
  return out;
}
function showUnsent() {
  const all = unsentTexts();
  if (!all.length) return;
  unsentLeft = true;
  const said = el('span', { role: 'status' });
  const copy = el('button', { type: 'button' }, t('쓰던 글 복사'));
  copy.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(all.join('\n\n'));
      unsentLeft = false;
      said.textContent = t('복사했습니다');
    } catch (e) {
      said.textContent = t('복사하지 못했습니다. 글을 골라 직접 복사하십시오.');
    }
  });
  $('reopen').after(el('section', { id: 'unsent', class: 'unsent', 'aria-label': t('보내지 않은 글') },
    el('p', {}, t('보내지 않은 글이 있습니다. 복사해 새 창에 붙이십시오.')),
    ...all.map(s => { const a = el('textarea', { readonly: true, rows: '3' }); a.value = s; return a; }),
    el('div', {}, copy, said)));
}

function gone() {
  if (closedWindow) return;
  reopen();
  $('reopen').querySelector('strong').textContent = t('이 창은 끝났습니다.');
  $('reopen').querySelector('span').textContent = t('Dendra가 꺼졌거나 다시 켜졌습니다. 바탕 화면이나 시작 메뉴의 Dendra 아이콘에서 다시 여십시오. 하던 카드와 대화는 그대로 있습니다. 이 창은 닫아도 됩니다.');
}

function headers(json) {
  const h = { 'X-Dendra-Key': KEY, Accept: 'application/json' };
  if (json) h['Content-Type'] = 'application/json';
  return h;
}

async function check(r) {
  if (r.status === 401) {
    reopen();
    throw new Reopen(t('이 창의 연결이 끝났습니다. Dendra 아이콘을 다시 누르십시오.'));
  }
  if (!r.ok) {
    if (r.headers.get('X-Dendra-Browser')) $('badbrowser').hidden = false;
    const said = (await r.text()).trim();
    throw new Error(said || t('데몬이 거절했습니다({status}).', { status: r.status }));
  }
  return r;
}

async function api(path) {
  const r = await check(await fetch(path, { credentials: 'same-origin', headers: headers(false) }));
  const v = await r.json();
  if (v.type === 'error') throw new Error(v.message);
  return v;
}

async function post(path, body) {
  const r = await check(await fetch(path, {
    method: 'POST', credentials: 'same-origin', headers: headers(true), body: JSON.stringify(body),
  }));
  const v = await r.json();
  if (v.type === 'error') throw new Error(v.message);
  return v;
}

async function readEvents(body, on) {
  const reader = body.getReader();
  const dec = new TextDecoder();
  let buf = '';
  for (;;) {
    const { value, done } = await reader.read();
    if (done) return;
    buf += dec.decode(value, { stream: true });
    let i;
    while ((i = buf.indexOf('\n\n')) >= 0) {
      const chunk = buf.slice(0, i);
      buf = buf.slice(i + 2);
      let name = 'message';
      let data = '';
      for (const line of chunk.split('\n')) {
        if (line.startsWith('event: ')) name = line.slice(7);
        else if (line.startsWith('data: ')) data += line.slice(6);
      }
      if (!data) continue;
      let v;
      try { v = JSON.parse(data); } catch (e) { continue; }
      on(name, v);
    }
  }
}

function setMsg(box, text, bad) {
  box.textContent = text || '';
  box.className = 'msg' + (bad ? ' warn' : '');
}

function webText(text) {
  return String(text).replace(/[^.\n]*`dndr [^`]*`[^.\n]*\.\s*/g, ' ').replace(/ {2,}/g, ' ').trim();
}

const NOTE_MS = 9000;

const TOAST_KEEP = 3;

function toast(text, kind, why) {
  if (!text) return;
  const note = kind === 'note';
  const bad = !!kind && !note;
  const stays = bad || note;
  if (stays) text = webText(text) || text;
  const box = $('toasts');
  box.setAttribute('aria-live', bad ? 'assertive' : 'polite');
  if (stays && !why && text.length > 140) {
    const cut = text.search(/(?<=\.)\s/);
    if (cut > 0) [text, why] = [text.slice(0, cut), text.slice(cut + 1)];
  }
  const item = el('div', { class: 'toast' + (bad ? ' bad' : note ? ' note' : ''), role: bad ? 'alert' : null }, icon(bad ? 'i-alert' : note ? 'i-info' : 'i-done'), el('span', { class: 'text' }, text));
  if (why) item.querySelector('.text').append(whyDetails(why));
  const close = () => {
    item.classList.add('out');
    setTimeout(() => item.remove(), matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 160);
  };
  if (stays) {
    const x = el('button', { type: 'button', class: 'ghost ico', 'aria-label': t('알림 닫기'), title: t('닫기') }, icon('i-x'));
    x.addEventListener('click', close);
    item.append(x);
  }
  if (!bad) {
    let left = note ? NOTE_MS : 3200;
    let since = Date.now();
    let timer = setTimeout(close, left);
    const hold = () => { if (!timer) return; clearTimeout(timer); timer = null; left = Math.max(1500, left - (Date.now() - since)); };
    const go = () => { if (timer || item.matches(':hover') || item.contains(document.activeElement) || item.querySelector('details[open]')) return; since = Date.now(); timer = setTimeout(close, left); };
    item.addEventListener('pointerenter', hold);
    item.addEventListener('focusin', hold);
    item.addEventListener('pointerleave', go);
    item.addEventListener('focusout', () => setTimeout(go, 0));
    const more = item.querySelector('details');
    if (more) more.addEventListener('toggle', () => (more.open ? hold() : go()));
  }
  for (const old of [...box.children].filter(c => !c.classList.contains('bad') && !c.classList.contains('note'))) old.remove();
  if (stays) {
    for (const old of [...box.children]) {
      const said = old.querySelector('.text');
      if (said && said.firstChild && said.firstChild.textContent === text) old.remove();
    }
    const kept = [...box.children].filter(c => c.classList.contains('bad') || c.classList.contains('note'));
    for (const old of kept.slice(0, Math.max(0, kept.length - (TOAST_KEEP - 1)))) old.remove();
  }
  box.append(item);
}

function clearToasts() {
  for (const old of [...$('toasts').children]) old.remove();
}

const COMMIT_FAIL = /(?:커밋|기록)하지 못|could not (?:commit|record)/i;

function toastChange(v, made) {
  const c = (v && v.change) || {};
  const why = [c.commit_error, ...(c.notices || []).filter(n => COMMIT_FAIL.test(n))].filter(Boolean);
  toast(changeText(v, made), why.length || (c.notices && c.notices.length) ? 'note' : false, why.join('\n'));
}

function commitSentence(made) {
  return made
    ? t('카드는 만들었고, 기록(커밋)은 Dendra가 곧 다시 시도합니다.')
    : t('바꾼 것은 저장했고, 기록(커밋)은 Dendra가 곧 다시 시도합니다.');
}

function whyDetails(why) {
  return el('details', { class: 'why' }, el('summary', {}, t('자세히')), el('span', { translate: 'no' }, why));
}

function changeText(v, made) {
  const c = v.change || {};
  const lines = [];
  const rest = (c.notices || []).filter(n => !COMMIT_FAIL.test(n));
  const failed = c.commit_error || rest.length !== (c.notices || []).length;
  if (failed) lines.push(commitSentence(made));
  else if (c.action) lines.push(t('기록했습니다 · {what}', { what: c.action }));
  for (const n of rest) lines.push(t('알림: {text}', { text: n }));
  return lines.join('\n');
}


function cutKind(outcome) {
  const o = String(outcome || '');
  if (o === 'daemon_stopped') return 'restart';
  return o === 'stopped' || o === 'interrupted' || o.startsWith('aborted') ? 'stopped' : null;
}

function cutText(kind) {
  return kind === 'restart'
    ? t('Dendra가 다시 켜져서 하던 일이 끊겼습니다. 이어서 하려면 다시 보내 주세요.')
    : t('멈췄습니다');
}

function attnReason(nodeId, card) {
  if (card && CLOSED.has(card.state)) return null;
  const last = nodeId != null ? lastByNode.get(nodeId) : null;
  if (nodeId != null && unseen.has(nodeId)) return t('새 답이 왔습니다');
  if (last && last.is_error && !cutKind(last.outcome)) return t('마지막 실행이 오류로 끝났습니다');
  if (card && card.state === '검토') return t('검토를 기다립니다');
  if (card && card.state === '막힘') return t('막혀 있습니다');
  if (card && !STATES.includes(card.state)) return t('상태를 읽지 못했습니다');
  return null;
}

function status(nodeId, card) {
  if (nodeId != null && running.has(nodeId)) return badge(t('작업 중'), 'st-work');
  if (card && CLOSED.has(card.state)) return badge(stateName(card.state), card.state === '완료' ? 'st-done' : 'st-off');
  const why = attnReason(nodeId, card);
  if (why) {
    const b = badge(t('확인 필요'), 'st-check');
    b.title = t('확인 필요: {why}', { why });
    return b;
  }
  if (card && STATES.includes(card.state)) {
    if (card.state === '대기' && lastByNode.has(nodeId) && !(card.conditions || []).length) {
      const b = badge(t('{state} · 답 옴', { state: stateName('대기') }), 'st-rest');
      b.title = t('답은 왔습니다. 결과가 괜찮으면 답 아래에서 끝내십시오.');
      return b;
    }
    return badge(stateName(card.state), 'st-rest');
  }
  return badge(t('쉼'), 'st-rest');
}

function nodeStatus(n) {
  const card = cardByNode.get(n.id);
  if (!n.native_session_id && !card && !running.has(n.id)) return null;
  return status(n.id, card);
}

function cardStatus(c) {
  return status(workNode(c), c);
}

function workNodes(c) {
  if (c == null || c.node_id == null) return [];
  const mine = new Set(c.worker_nodes || []);
  const more = nodes.filter(n => n.parent_id === c.node_id && n.kind === 'card' && !n.fork_point && n.native_session_id
    && mine.has(n.id) && !(c.reviewers || []).includes(n.id)).map(n => n.id);
  return [c.node_id, ...more.sort((a, b) => a - b)];
}

function workNode(c) {
  const all = workNodes(c);
  return all.length ? all[all.length - 1] : null;
}

function indexCards() {
  cardByNode = new Map();
  reviewOf = new Map();
  for (const c of cards) {
    for (const n of workNodes(c)) cardByNode.set(n, c);
    for (const r of c.reviewers || []) reviewOf.set(r, c);
  }
}


let cardNodeWait = null;

function waitCardNode() {
  cardNodeWait = { after: nodes.reduce((m, n) => Math.max(m, n.id), 0) };
}

function treeShows(n) {
  if (cardByNode.has(n.id) || reviewOf.has(n.id)) return false;
  if (Split.hidden(n.id) && chatNode !== n.id) return false;
  if (running.has(n.id)) return true;
  if (cardNodeWait && n.kind === 'card' && n.id > cardNodeWait.after && !n.last_used_at) return false;
  return !!n.native_session_id;
}

function renderTree() {
  const box = $('tree');
  const shown = nodes.filter(treeShows);
  $('tree-sec').hidden = !shown.length;
  const ids = new Set(shown.map(n => n.id));
  const up = n => {
    let p = n.parent_id;
    const seen = new Set();
    while (p != null && !ids.has(p) && !seen.has(p)) { seen.add(p); const q = nodeById.get(p); p = q ? q.parent_id : null; }
    return p != null && ids.has(p) ? p : null;
  };
  const kids = new Map();
  for (const n of shown) {
    const p = up(n);
    if (!kids.has(p)) kids.set(p, []);
    kids.get(p).push(n);
  }
  const list = (parent, depth) => {
    const ul = el('ul', depth === 0 ? { role: 'tree', 'aria-label': t('카드 밖 대화') } : { role: 'group' });
    for (const n of kids.get(parent) || []) {
      const row = el('button', { type: 'button', class: 'row', 'aria-current': chatNode === n.id ? 'true' : null },
        dot(nodeStatus(n)) || el('span', { class: 'kind', title: KIND[n.kind] || n.kind }, icon('i-chat')),
        el('span', { class: 'title', title: nodeName(n) }, nodeName(n)));
      row.addEventListener('click', () => { clearCard(); openChat(n.id); });
      const li = el('li', { role: 'treeitem', 'aria-label': nodeName(n) }, row);
      const dl = delegLines(n.id);
      if (dl) li.append(dl);
      if (kids.has(n.id)) li.append(list(n.id, depth + 1));
      ul.append(li);
    }
    return ul;
  };
  box.replaceChildren(list(null, 0));
}


const DELEG_WORD = { running: t('진행 중'), done: t('끝남'), error: t('오류'), stopped: t('중단'), blocked: stateName('막힘') };
const DELEG_CLASS = { running: 'st-work', done: 'st-done', error: 'st-bad', stopped: 'st-check', blocked: 'st-check' };
const DELEG_MAX = 3;

function setDelegations(v) {
  if (v && Array.isArray(v.items)) delegations = v.items;
}

function delegationsFrom(from) {
  const byTo = new Map();
  for (const d of delegations) if (d.from_node === from) byTo.set(d.to_node, d);
  return [...byTo.values()].reverse().slice(0, DELEG_MAX);
}

function delegLines(from) {
  const list = delegationsFrom(from);
  if (!list.length) return null;
  const ul = el('ul', { class: 'deleg', 'aria-label': t('맡긴 일') });
  for (const d of list) {
    const to = nodeById.get(d.to_node);
    const name = to ? to.title : t('노드 {n}', { n: d.to_node });
    let word = DELEG_WORD[d.state] || d.state;
    if (d.seen_how === 'cancel') word = t('중단(사람이 멈춤)');
    else if (d.state === 'blocked' && d.denied && d.denied.length) word += t('(허락 필요: {list})', { list: d.denied.join(', ') });
    const tip = [t('맡긴 일 {id}번: {name} · {word}', { id: d.id, name, word }), t('일: {task}', { task: d.task })];
    let mark = null;
    if (d.state !== 'running' && d.seen_how === 'person') {
      mark = t('맡긴 일 끝남');
      tip.push(t('맡긴 턴이 먼저 끝나 결과를 사람이 받습니다.'));
    } else if (d.state !== 'running' && !d.seen_at) {
      mark = t('안 알림');
      tip.push(t('결과를 받을 노드 {n}에 아직 닿지 않았습니다. 그 노드의 다음 턴 앞에 붙습니다.', { n: d.report_to }));
    } else if (d.state === 'running' && d.report_to !== d.from_node) {
      tip.push(d.report_to == null ? t('맡긴 턴이 끝나 결과는 사람이 받습니다.') : t('맡긴 턴이 끝나 결과는 노드 {n}이(가) 받습니다.', { n: d.report_to }));
    }
    if (d.result_preview) tip.push(d.result_preview);
    ul.append(el('li', { title: tip.join('\n') },
      el('span', { class: 'arrow', 'aria-hidden': 'true' }, '→'),
      el('span', { class: 'title' }, name),
      badge(word, DELEG_CLASS[d.state] || 'st-rest'),
      mark ? el('span', { class: 'new' }, mark) : null));
  }
  return ul;
}

function setNodes(list) {
  nodes = list;
  nodeById = new Map(nodes.map(n => [n.id, n]));
  indexCards();
}

function setActivity(entries) {
  activity = entries;
  lastByNode = new Map();
  for (const e of entries) lastByNode.set(e.node_id, e);
}

async function loadTree() {
  try {
    const [nv, rv, av, dv] = await Promise.all([
      api('/api/nodes'), api('/api/running'), api('/api/ledger?limit=30'), api('/api/delegations'), Split.refresh(),
    ]);
    setNodes(nv.nodes);
    running = new Set(rv.node_ids);
    setActivity(av.entries);
    setDelegations(dv);
    renderAll();
  } catch (e) {
    if (!(e instanceof Reopen)) $('tree').replaceChildren(el('p', { class: 'warn' }, t('읽지 못했습니다: {why}', { why: e.message })));
  }
}


const HR_TITLES = ['두리 인력계획', 'Tuft staffing plan', 'HR팀장 인력계획', 'HR lead staffing plan'];
function nodeName(n) {
  if (!isHrPlan(n.id)) return isCurator(n.id) ? t('폴폴') : n.title;
  const plans = [...nodeById.values()].filter(x => isHrPlan(x.id)).sort((a, b) => a.id - b.id);
  const name = t('두리와 함께 인력계획 세우기');
  if (plans.length < 2) return name;
  const day = x => (x.title.match(/\d{4}-\d{2}-\d{2}/) || [''])[0];
  const same = plans.filter(x => day(x) === day(n));
  return name + ' · ' + day(n).slice(5) + (same.length > 1 ? ' (' + (same.findIndex(x => x.id === n.id) + 1) + ')' : '');
}
function isHrPlan(nodeId) {
  const n = nodeById.get(nodeId);
  return !!n && n.parent_id == null && HR_TITLES.some(h => n.title.startsWith(h));
}
function isLeadReview(nodeId) {
  const n = nodeById.get(nodeId);
  return !!n && n.parent_id == null && n.kind === 'request' && / (아래 다시 보기|team review) \d{4}-\d{2}-\d{2}$/.test(n.title);
}
const CURATOR_TITLES = ['큐레이터', 'Curator'];
function isCurator(nodeId) {
  const n = nodeById.get(nodeId);
  return !!n && n.parent_id == null && CURATOR_TITLES.includes(n.title);
}

function modelShort(m) {
  return String(m).replace(/^claude-/, '');
}

function requestText(e, full) {
  if (isHrPlan(e.node_id) && !String(e.outcome || '').startsWith('hr_')) return t('두리에게 인력계획을 부탁했습니다');
  if (isCurator(e.node_id)) return t('폴폴의 정리');
  if (isLeadReview(e.node_id) && !String(e.outcome || '').startsWith('hr_')) return nodeName(nodeById.get(e.node_id));
  const said = full ? e.request : e.request_preview;
  return isHrPlan(e.node_id) ? String(said).replace(/^HR plan /, 'Staffing plan ') : said;
}

function requesterName(e) {
  return isCurator(e.node_id) && CURATOR_TITLES.includes(e.requester) ? t('폴폴') : e.requester;
}

function outcomeBadge(e) {
  if (e.outcome === 'completed' && !e.is_error) return badge(t('끝남'), 'st-done');
  if (e.outcome === 'not_started') return badge(t('시작 못 함'), 'st-bad');
  if (cutKind(e.outcome)) return badge(t('멈춤'), 'st-rest');
  return e.is_error ? badge(t('오류'), 'st-bad') : badge(t('끝남'), 'st-done');
}

function openActivity(nodeId) {
  const card = cardByNode.get(nodeId);
  const rv = reviewOf.get(nodeId);
  if (card) showCard(card.number);
  else if (rv) { openChat(nodeId); showCard(rv.number); }
  else { clearCard(); openChat(nodeId); }
}

function runningRow(id) {
  const n = nodeById.get(id);
  const name = n ? nodeName(n) : t('대화 {n}', { n: id });
  const sent = sending.has(id) ? sending.get(id).text : null;
  const said = isHrPlan(id) ? t('두리에게 인력계획을 부탁했습니다') : isCurator(id) ? t('폴폴의 정리') : isLeadReview(id) ? name : sent || name;
  const b = el('button', { type: 'button', title: said + '\n' + name + ' · ' + t('작업 중') },
    dot(badge(t('작업 중'), 'st-work')),
    el('span', { class: 'what' }, said),
    el('span', { class: 'where' }, el('span', { class: 'at' }, sending.has(id) && sending.get(id).wait ? t('앞의 일이 끝나면 시작합니다.') : t('작업 중')), el('span', { class: 'rest' }, said === name ? '' : name)));
  b.addEventListener('click', () => openActivity(id));
  return el('li', { class: 'live' }, b);
}

function renderActivity() {
  const box = $('activity');
  const live = [...running].sort((a, b) => b - a).map(runningRow);
  if (!activity.length) {
    box.replaceChildren(...live, ...(live.length ? [] : [el('li', { class: 'muted' }, t('아직 보낸 일이 없습니다.'))]));
    return;
  }
  const items = activity.slice().reverse().map(e => {
    const n = nodeById.get(e.node_id);
    const said = Split.label(e.id) || requestText(e, false);
    const where = el('span', { class: 'where' },
      el('span', { class: 'at' }, when(e.requested_at)),
      e.model ? el('span', { class: 'mdl', translate: 'no' }, modelShort(e.model)) : null,
      el('span', { class: 'rest' }, (n ? nodeName(n) : t('대화 {n}', { n: e.node_id })) + ' · ' + requesterName(e)));
    const tip = said + '\n' + when(e.requested_at) + ' · ' + (n ? nodeName(n) : t('대화 {n}', { n: e.node_id })) + ' · ' + requesterName(e) + (e.model ? '\n' + t('모델: {model}', { model: e.model }) : '');
    const b = el('button', { type: 'button', title: tip },
      dot(outcomeBadge(e)),
      el('span', { class: 'what' }, said),
      where);
    b.addEventListener('click', () => openActivity(e.node_id));
    return el('li', {}, b);
  });
  box.replaceChildren(...live, ...items);
}


const LIST_ORDER = ['검토', '막힘', '진행', '대기', '완료', '취소', '종료', null];
const GROUP_SHOWN = 5;
const FIND_FROM = 10;
const openGroups = new Set();

function findKey(s) {
  return String(s || '').normalize('NFC').toLowerCase().replace(/\s+/g, '');
}

function cardMatches(c, q) {
  const no = /^#0*(\d+)$/.exec(q);
  if (no) return c.number === Number(no[1]);
  const role = c.role ? [c.role, typeof roleName === 'function' ? roleName(c.role) : null] : [];
  return [c.title, '#' + num3(c.number), String(c.number), c.assignee, ...role].some(v => findKey(v).includes(q));
}

function cardGroups(list, q) {
  return LIST_ORDER.map(st => {
    const waits = c => (!running.has(workNode(c)) && attnReason(workNode(c), c) ? 0 : 1);
    const all = list.filter(c => (st === null ? !STATES.includes(c.state) : c.state === st) && (!q || cardMatches(c, q)))
      .sort((a, b) => waits(a) - waits(b) || b.number - a.number);
    let shown = all;
    if (!q && !openGroups.has(st) && all.length > GROUP_SHOWN + 1) {
      shown = all.filter((c, i) => i < GROUP_SHOWN || c.number === currentCard);
    }
    return { st, all, shown };
  }).filter(g => g.all.length);
}

function renderCards(problems) {
  const box = $('cards');
  const out = [];
  const attn = cards.filter(c => !running.has(workNode(c)) && attnReason(workNode(c), c)).length;
  const pill = $('attn-n');
  pill.hidden = !attn;
  pill.textContent = String(attn);
  pill.title = t('확인 필요 {n}건', { n: attn });
  pill.setAttribute('aria-label', t('확인 필요 {n}건', { n: attn }));
  if (!cards.length) {
    const b = el('button', { type: 'button', class: 'suggest' }, t('첫 카드 제안 보기'));
    b.addEventListener('click', () => openNewCard(FIRST_CARD));
    out.push(el('p', { class: 'muted' }, t('카드가 없습니다. "새 카드"로 만들거나 첫 카드 제안을 보십시오.')), b);
  }
  const find = $('card-find');
  find.hidden = cards.length < FIND_FROM;
  const q = find.hidden ? '' : findKey(find.value);
  const groups = cardGroups(cards, q);
  if (q && !groups.length) out.push(el('p', { class: 'muted' }, t('맞는 카드가 없습니다.')));
  for (const { st, all, shown } of groups) {
    out.push(el('h3', {}, st ? stateName(st) : t('상태를 모름'), el('span', { class: 'n' }, String(all.length))));
    const ul = el('ul');
    for (const c of shown) {
      const title = el('span', { class: 'title', title: c.title }, c.title);
      const line = typeof BoardSync !== 'undefined' ? BoardSync.listLine(c) : null;
      const b = el('button', { type: 'button', class: line ? 'synced' : null, 'data-n': String(c.number), 'aria-current': c.number === currentCard ? 'true' : null },
        dot(cardStatus(c)),
        line ? el('span', { class: 'tcol' }, title, line) : title,
        el('span', { class: 'num' }, num3(c.number)));
      b.addEventListener('click', () => showCard(c.number));
      ul.append(el('li', {}, b, ...workNodes(c).map(delegLines)));
    }
    out.push(ul);
    if (!q && all.length > GROUP_SHOWN + 1) {
      const open = openGroups.has(st);
      const more = el('button', { type: 'button', class: 'fold', 'data-g': st || '', 'aria-expanded': String(open) },
        open ? t('접기') : t('모두 보기 ({n})', { n: all.length }));
      more.addEventListener('click', () => {
        if (open) openGroups.delete(st); else openGroups.add(st);
        renderCards(cardProblems);
        const again = $('cards').querySelector('button.fold[data-g="' + (st || '') + '"]');
        if (again) again.focus();
      });
      out.push(more);
    }
  }
  if (putWaiting.length) out.push(putWaitingBox());
  if (unrecorded) out.push(el('p', { class: 'warn' }, t('카드 {n}개의 바뀜을 아직 기록(커밋)하지 못했습니다. 파일은 바뀌었고, 곧 다시 시도합니다.', { n: unrecorded })));
  for (const p of problems || []) out.push(el('p', { class: 'warn' }, t('읽지 못한 카드: {what}', { what: p })));
  box.replaceChildren(...out);
  if (currentCard == null) renderEmpty();
}

let cardProblems = [];
let unrecorded = 0;

async function loadCards() {
  const box = $('cards');
  try {
    const k = await api('/api/knowledge');
    const repo = $('repo');
    repo.textContent = k.path ? (k.company || k.path.replace(/[\\/]+$/, '').split(/[\\/]/).pop()) : t('회사 지식 저장소 없음');
    repo.title = k.path ? t('회사 지식 저장소: {path}', { path: k.path }) : '';
    companyNow = k.company || '';
    if ($('company-form').hidden) $('company-edit').hidden = !k.path || !k.company_edit;
    if (!k.path) {
      cards = [];
      cardByNode = new Map();
      reviewOf = new Map();
      $('new-card').disabled = true;
      if (!onboarding && !(await openOnboard())) {
        box.replaceChildren(el('p', { class: 'muted' },
          t('지식 저장소가 연결되지 않았습니다. 처음 설정 화면을 열지 못했습니다. 새로 고치거나 명령줄의 dndr init으로 하십시오.')));
      }
      return;
    }
    if (onboarding) leaveOnboard();
    $('new-card').disabled = false;
    const v = await api('/api/cards');
    const shape = c => c.map(x => x.number + ':' + x.state).join(',');
    const changed = shape(cards) !== shape(v.cards);
    cards = v.cards;
    loadPutWaiting();
    if (changed && window.loadChain) window.loadChain();
    cardProblems = v.problems || [];
    unrecorded = v.unrecorded || 0;
    indexCards();
    renderAll();
    if (typeof BoardSync !== 'undefined') { BoardSync.afterList(cards); BoardSync.load(); }
  } catch (e) {
    if (!(e instanceof Reopen)) box.replaceChildren(el('p', { class: 'warn' }, t('읽지 못했습니다: {why}', { why: e.message })));
  }
}

function renderAll() {
  renderTree();
  renderCards(cardProblems);
  renderActivity();
  renderChatState();
}


function providerOf(nodeId) {
  const n = nodeId != null ? nodeById.get(nodeId) : null;
  return n && n.provider ? (PROVIDER[n.provider] || n.provider) : null;
}

function renderHead() {
  if (onboarding) return;
  if (typeof personalHead === 'function' && personalHead()) return;
  if (!$('questions').hidden) return;
  let head;
  let bits;
  let st = null;
  if (cardData) {
    const c = cards.find(x => x.number === cardData.number) || cardData;
    head = cardData.title;
    const inReview = chatNode != null && (cardData.reviewers || []).includes(chatNode);
    bits = [num3(cardData.number), inReview ? t('검토 대화') : (cardData.role ? roleBit(cardData.role) : null), providerOf(cardOwns(cardData, chatNode) ? chatNode : workNode(cardData))];
    st = cardStatus(c);
  } else if (chatNode != null) {
    const n = nodeById.get(chatNode);
    head = n ? nodeName(n) : t('대화 {n}', { n: chatNode });
    bits = [n ? KIND[n.kind] || n.kind : null, providerOf(chatNode)];
    st = status(chatNode, null);
  } else if (!$('new-form').hidden) {
    head = t('새 카드');
    bits = [];
  } else {
    head = t('오늘 한눈에');
    bits = [];
  }
  if (typeof drawChatPick === 'function') drawChatPick();
  if (document.body.classList.contains('v-book')) return;
  const h = $('page-title');
  h.textContent = head;
  h.title = head;
  const line = el('span', { class: 'mbits' });
  bits.filter(Boolean).forEach((b, i) => { if (i) line.append(' · '); line.append(b); });
  const meta = line.childNodes.length ? [line] : [];
  if (st) meta.push(st);
  $('page-meta').replaceChildren(...meta);
  document.title = (cardData || chatNode != null ? head + ' · ' : '') + 'Dendra';
}

function renderEmpty() {
  const box = $('empty');
  if (chatNode != null || !$('new-form').hidden) {
    box.hidden = true;
    return;
  }
  box.hidden = false;
  const mark = el('span', { class: 'mark' }, icon(cardData ? 'i-chat' : 'i-board'));
  if (cardData && starting.has(cardData.number)) {
    box.replaceChildren(mark, el('p', { class: 'muted starting', role: 'status' }, el('span', { class: 'setup-spin', 'aria-hidden': 'true' }), t('시작하는 중')));
  } else if (cardData && !CLOSED.has(cardData.state) && Split.plan(cardData)) {
    box.replaceChildren(mark, ...Split.plan(cardData));
  } else if (cardData && !CLOSED.has(cardData.state)) {
    const c = cardData;
    const work = el('button', { type: 'button', class: 'primary' }, t('이 카드로 일하기'));
    work.addEventListener('click', async () => {
      work.disabled = true;
      const made = await openCardChat(c.number);
      if (made != null && chatNode === made) {
        const input = $('chat-input');
        if (c.todo && !input.value.trim()) input.value = c.todo.startsWith(c.title.replace(/…$/, '')) ? c.todo : c.title + '\n' + c.todo;
        input.focus();
      } else work.disabled = false;
    });
    work.title = t('에이전트와 대화할 자리를 만듭니다. 아직 일을 시키지는 않습니다.');
    box.replaceChildren(mark, el('h2', {}, t('아직 대화가 없습니다')), el('div', { class: 'actions' }, work));
  } else if (cardData) {
    box.replaceChildren(mark, el('h2', {}, t('닫힌 카드입니다')));
  } else if (currentCard == null) {
    renderToday(box);
    return;
  } else box.replaceChildren(mark);
  box.classList.remove('dash');
  todayMark = '';
}

let todayMark = '';
let todayOpen = null;
const TODAY_IDEAS = [
  () => t('사용자 제보를 재현 순서가 있는 버그 글로 정리해 줘'),
  () => t('이번 업데이트 릴리스 노트를 써 줘'),
  () => t('이번 주 할 일을 표로 정리해 줘'),
  () => t('고객에게 보낼 답장 초안을 써 줘'),
];

function renderToday(box) {
  const name = cleanName(myName());
  const look = cards.filter(c => !running.has(workNode(c)) && attnReason(workNode(c), c));
  const doing = cards.filter(c => c.state === '진행');
  const waiting = cards.filter(c => c.state === '대기');
  const live = cards.filter(c => running.has(workNode(c))).length;
  const all = { hot: look, doing, wait: waiting };
  if (todayOpen && !all[todayOpen].length) todayOpen = null;
  const why = c => (running.has(workNode(c)) ? t('작업 중') : attnReason(workNode(c), c) || stateName(c.state));
  const mark = JSON.stringify([name, live, todayOpen, look.map(c => [c.number, c.title, why(c)]), doing.map(c => [c.number, c.title, why(c)]), waiting.map(c => [c.number, c.title, why(c)])]);
  if (mark === todayMark && box.classList.contains('dash')) return;
  todayMark = mark;
  const sub = look.length ? t('봐 주실 카드가 {n}장 있습니다요.', { n: look.length })
    : live ? t('지금 {n}장이 열심히 돌아가고 있습니다요.', { n: live })
      : cards.length ? t('지금은 급한 일이 없습니다요. 무엇이든 맡겨 주십시오요.') : t('첫 일을 맡겨 주시면 바로 달려가겠습니다요.');
  const tile = (cls, ic, list, label) => {
    const b = el('button', { type: 'button', class: 'tile ' + cls }, icon(ic), el('b', {}, String(list.length)), el('span', {}, label));
    b.disabled = !list.length;
    b.setAttribute('aria-expanded', String(todayOpen === cls));
    if (list.length) b.addEventListener('click', () => {
      todayOpen = todayOpen === cls ? null : cls;
      renderToday(box);
      const again = box.querySelector('.tile.' + cls);
      if (again) again.focus();
    });
    return b;
  };
  const next = (todayOpen ? all[todayOpen] : look.slice(0, 3)).map(c => {
    const b = el('button', { type: 'button', class: 'todo' }, el('span', { class: 'num' }, num3(c.number)), el('span', { class: 'title', dir: 'auto' }, c.title), el('span', { class: 'why' }, why(c)), icon('i-chev'));
    b.addEventListener('click', () => showCard(c.number));
    return b;
  });
  const chips = TODAY_IDEAS.map(f => {
    const b = el('button', { type: 'button' }, f());
    b.addEventListener('click', () => openNewCard({ title: f(), conditions: [] }));
    return b;
  });
  const nb = el('button', { type: 'button', class: 'primary' }, icon('i-plus'), t('새 카드'));
  nb.addEventListener('click', () => openNewCard(null));
  box.classList.add('dash');
  box.replaceChildren(...[
    el('div', { class: 'hello' }, Bots.face('secretary'), el('div', {},
      el('h2', { dir: 'auto' }, name ? t('{name} 님, 오셨습니까요!', { name }) : t('오셨습니까요!')), el('p', {}, sub))),
    cards.length ? el('div', { class: 'tiles' },
      tile('hot', 'i-eye', look, t('봐 주세요')), tile('doing', 'i-play', doing, t('진행')), tile('wait', 'i-clock', waiting, t('대기'))) : null,
    next.length ? el('div', { class: 'todos' }, ...next) : null,
    el('h3', {}, t('이런 일을 맡겨 보세요')),
    el('div', { class: 'chips' }, nb, ...chips)].filter(Boolean));
  box.append(modelOffer());
  if (!cards.length) box.append(fillLink());
  if (typeof Bots !== 'undefined') Bots.settle();
}

function fillLink() {
  const b = el('button', { type: 'button', class: 'link fill-link' }, t('가지고 있는 문서가 있으면 올려서 회사 지식을 먼저 채우세요'));
  b.addEventListener('click', () => window.Fill.open());
  b.hidden = !!(window.Curator && window.Curator.staff());
  return b;
}

const starting = new Set();
function doneStarting(number) {
  if (starting.delete(number)) renderEmpty();
}

async function openCardChat(number) {
  starting.add(number);
  renderEmpty();
  waitCardNode();
  try {
    const v = await post('/api/card/session', { number });
    await loadTree();
    await loadCards();
    cardNodeWait = null;
    if (currentCard !== number) { toastChange(v); return v.node.id; }
    await showCard(number);
    toastChange(v);
    openChat(v.node.id);
    return v.node.id;
  } catch (e) {
    cardNodeWait = null;
    renderTree();
    if (!(e instanceof Reopen)) toast(t('대화를 열지 못했습니다: {why}', { why: e.message }), true);
    return null;
  } finally {
    doneStarting(number);
  }
}

async function begin(number, text, picked) {
  try {
    if (picked || !(await Split.takes(number, text))) await startCard(number, text);
  } catch (e) {
    if (!(e instanceof Reopen)) toast(t('보내지 못했습니다: {why}', { why: e.message }), true);
  } finally {
    doneStarting(number);
  }
}

async function startCard(number, text) {
  const node = await openCardChat(number);
  if (node != null) sendTo(node, text);
}


const FIRST_CARD = {
  title: t('이번 주 할 일이 뒤죽박죽이야. 급한 것부터 정리해 줘'),
  conditions: [],
  ask: t('이번 주에 해야 할 일들'),
  note: t('예시입니다. 내 일에 맞게 고쳐서 만들면 됩니다.'),
};

let askFor = '';
function setAsk(ask) {
  askFor = ask || '';
  $('nc-ask-box').hidden = !askFor;
  $('nc-ask-what').textContent = askFor ? t('알려 주면 바로 쓸 수 있게 나옵니다: {ask}', { ask: askFor }) : '';
  $('nc-ask').value = '';
}

let beforeNew = null;

function growArea(ta) {
  ta.style.height = 'auto';
  const max = parseFloat(getComputedStyle(ta).maxHeight);
  const h = ta.scrollHeight + (ta.offsetHeight - ta.clientHeight);
  ta.style.height = (max > 0 ? Math.min(h, max) : h) + 'px';
}

let newFillSeq = 0;
let newFrom = null;
function openNewCard(fill) {
  if (typeof closePersonal === 'function') closePersonal();
  document.dispatchEvent(new Event('dendra:newcard'));
  const form = $('new-form');
  if (form.hidden) beforeNew = currentCard;
  clearCard();
  closeChat();
  form.hidden = false;
  let note = fill && fill.note ? fill.note : '';
  const keptTitle = fill && (fill.body ? fill.title + '\n' + fill.body : fill.title);
  const typed = $('nc-title').value.trim() || $('nc-cond').value.trim();
  const busy = fill && fill.keep && typed && ($('nc-title').value !== keptTitle || $('nc-cond').value !== fill.conditions.join('\n'));
  if (busy) note = t('새 카드 칸에 쓰던 글이 있어 덮지 않았습니다. 그 글을 만들거나 지운 뒤 다시 누르십시오.');
  else if (fill) {
    $('nc-title').value = keptTitle;
    $('nc-cond').value = fill.conditions.join('\n');
    $('nc-svc').value = fill.service || '';
  }
  if (!busy) setAsk(fill && fill.ask);
  if (!busy && fill) newFrom = fill.from || null;
  growArea($('nc-title'));
  growArea($('nc-cond'));
  setMsg($('nc-msg'), note);
  const carry = fill && !busy ? fill : {};
  const seq = ++newFillSeq;
  fillRoles($('nc-role'), carry.role || '');
  const gone = why => {
    if (seq !== newFillSeq) return;
    const msg = $('nc-msg');
    setMsg(msg, (msg.textContent ? msg.textContent + ' ' : '') + why);
  };
  if (carry.role) loadRoles().then(list => {
    if (seq !== newFillSeq || !list.length || list.some(v => v.role === carry.role)) return;
    fillRoleOptions($('nc-role'), list, '');
    gone(t('앞 카드의 담당 역할 "{role}"은(는) 지금 없어 비웠습니다.', { role: carry.role }));
  });
  loadServices().then(names => {
    if (seq !== newFillSeq || !carry.service || !names || names.includes(carry.service) || $('nc-svc').value !== carry.service) return;
    $('nc-svc').value = '';
    gone(t('앞 카드의 서비스 "{service}"은(는) 지금 없어 비웠습니다.', { service: carry.service }));
  });
  renderHead();
  renderEmpty();
  if (fill && fill.keep && matchMedia('(max-width: 900px)').matches && !$('cols').classList.contains('right-closed')) $('toggle-right').click();
  $('nc-title').focus();
}

const TITLE_MAX = 200;
function cardTitleOf(text) {
  const first = (String(text).split(/[\r\n\u2028\u2029]/).find(l => l.trim()) || '').trim();
  const chars = [...first];
  return chars.length > TITLE_MAX ? chars.slice(0, TITLE_MAX - 1).join('').trimEnd() + '…' : first;
}

function cardBodyOf(text) {
  const lines = String(text).split(/\r\n|[\r\n\u2028\u2029]/);
  const first = lines.findIndex(l => l.trim());
  if (first < 0) return '';
  if ([...lines[first].trim()].length > TITLE_MAX) return lines.join('\n').trim();
  return lines.slice(first + 1).join('\n').replace(/^\s*\n/, '').trimEnd();
}

function newCardForm() {
  const form = $('new-form');
  const msg = $('nc-msg');
  $('new-card').addEventListener('click', () => openNewCard(null));
  $('card-find').addEventListener('input', () => renderCards(cardProblems));
  $('card-find').addEventListener('keydown', e => {
    if (e.isComposing) return;
    if (e.key === 'Enter') {
      const first = $('cards').querySelector('button[data-n]');
      if (first) { e.preventDefault(); first.click(); }
    } else if (e.key === 'Escape' && e.target.value) {
      e.stopPropagation();
      e.target.value = '';
      renderCards(cardProblems);
    }
  });
  $('nc-cond').addEventListener('input', () => growArea($('nc-cond')));
  const titleBox = $('nc-title');
  titleBox.addEventListener('input', () => growArea(titleBox));
  let takerWait = null;
  const takerLater = () => {
    clearTimeout(takerWait);
    takerWait = setTimeout(async () => {
      const title = cardTitleOf(titleBox.value.trim());
      let said = null, service = null;
      if (title && (!$('nc-role').value || Svc.wants())) {
        try { ({ taker: said = null, service = null } = (await post('/api/team/taker', { title })).view); } catch (e) {  }
      }
      if (cardTitleOf(titleBox.value.trim()) !== title) return;
      if ($('nc-role').value) said = null;
      Svc.guess(service);
      $('nc-taker').textContent = said || '';
      $('nc-taker').hidden = !said;
    }, 400);
  };
  titleBox.addEventListener('input', takerLater);
  $('nc-role').addEventListener('change', takerLater);
  titleBox.addEventListener('keydown', ev => {
    if (ev.key !== 'Enter' || ev.shiftKey || ev.isComposing || ev.keyCode === 229) return;
    ev.preventDefault();
    $('nc-go').click();
  });
  document.addEventListener('keydown', ev => {
    if (ev.key !== 'Escape' || ev.isComposing || ev.defaultPrevented) return;
    if (!form.hidden && !$('nc-title').value.trim() && !$('nc-cond').value.trim()) $('nc-cancel').click();
  });
  $('nc-cancel').addEventListener('click', () => {
    newFrom = null;
    form.hidden = true;
    const back = beforeNew;
    beforeNew = null;
    if (back != null) showCard(back);
    else renderEmpty();
  });
  serviceForm();
  form.addEventListener('submit', async ev => {
    ev.preventDefault();
    const go = !(ev.submitter && ev.submitter.id === 'nc-only');
    let text = $('nc-title').value.trim();
    const typed = text;
    const told = askFor ? $('nc-ask').value.trim() : '';
    if (text && told) text += '\n\n' + t('알려 둘 것({ask}): {answer}', { ask: askFor, answer: told });
    const title = cardTitleOf(text);
    const conditions = $('nc-cond').value.split('\n').map(s => s.trim()).filter(Boolean);
    if (!title) { setMsg(msg, t('할 일(제목)을 쓰십시오.'), true); return; }
    const at = ev.submitter;
    if (Svc.mustPick(text, () => form.requestSubmit(at || undefined))) return;
    const btns = [...form.querySelectorAll('button[type=submit]')];
    const boxes = [...form.querySelectorAll('textarea, input')].filter(x => !x.readOnly);
    for (const b of btns) b.disabled = true;
    for (const x of boxes) x.readOnly = true;
    try {
      const picked = !!$('nc-role').value;
      const v = await post('/api/card/new', { title, body: cardBodyOf(text), conditions, service: $('nc-svc').value, role: $('nc-role').value });
      beforeNew = null;
      const c = (v.change.cards || [])[0];
      const from = newFrom;
      newFrom = null;
      if (from && c && $('nc-svc').value === from.service) window.Curator.carded(from, c.number);
      if (go && c) starting.add(c.number);
      await loadCards();
      const stayed = !form.hidden;
      const shown = c && stayed ? showCard(c.number) : null;
      if (!c) { form.hidden = true; renderEmpty(); }
      if (stayed || $('nc-title').value.trim() === typed) {
        $('nc-title').value = '';
        $('nc-cond').value = '';
        $('nc-role').value = '';
        $('nc-svc').value = '';
        setAsk('');
        growArea($('nc-title'));
      }
      await shown;
      toastChange(v, true);
      if (go && c) begin(c.number, text, picked);
    } catch (e) {
      setMsg(msg, t('만들지 못했습니다: {why}', { why: e.message }), true);
    } finally {
      for (const b of btns) b.disabled = false;
      for (const x of boxes) x.readOnly = false;
    }
  });
}


function myName() {
  return (typeof appr !== 'undefined' && appr && appr.by) || '';
}

const NAME_BAD = /[,，\r\n]/;
function cleanName(s) {
  return String(s || '').split(NAME_BAD)[0].split(/\s+/).filter(Boolean).join(' ');
}

function nameField(id, label, required, mine) {
  const input = el('input', { id, type: 'text', maxlength: '100', required: required || null });
  input.value = mine ? cleanName(localStorage.getItem('dendra.name') || myName()) : '';
  return [el('label', { for: id }, label), input];
}

function moveFields(to) {
  switch (to) {
    case '막힘': return [el('label', { for: 'mv-wait' }, t('무엇을 기다리나요(누구의 무엇)')), el('input', { id: 'mv-wait', type: 'text', maxlength: '200', required: true })];
    case '취소': return [el('label', { for: 'mv-why' }, t('취소하는 까닭')), el('input', { id: 'mv-why', type: 'text', maxlength: '200', required: true }), ...nameField('mv-by', t('승인한 사람'), true, true)];
    case '완료': return nameField('mv-by', t('확인한 사람(이 카드를 일한 사람이 아닌 사람)'), true, true);
    case '검토': return nameField('mv-by', t('일한 사람(카드 세션에서 일했으면 비워 둠)'), false, false);
    default: return [];
  }
}

function ro(word) {
  const c = word.charCodeAt(word.length - 1) - 0xAC00;
  const jong = c >= 0 && c < 11172 ? c % 28 : 0;
  return word + (jong === 0 || jong === 8 ? '로' : '으로');
}

function moveTo(to) {
  return window.DENDRA_LANG === 'en' ? t('{state}(으)로 옮기기', { state: stateName(to) }) : ro(to) + ' 옮기기';
}

function moveLabel(from, to) {
  switch (to) {
    case '대기': return t('대기로 돌리기');
    case '진행': return from === '대기' ? t('진행 시작') : t('다시 진행');
    case '검토': return t('검토 요청');
    case '완료': return moveTo(to);
    case '막힘': return t('막힘으로 표시');
    case '취소': return t('카드 취소');
    default: return moveTo(to);
  }
}

const MOVE_ICON = { '대기': 'i-clock', '진행': 'i-play', '검토': 'i-eye', '완료': 'i-done', '막힘': 'i-block', '취소': 'i-x' };

const STATE_ICON = Object.assign({ '종료': 'i-x' }, MOVE_ICON);

function noConditionText(card) {
  const proposed = (card.proposed || []).some(x => typeof x === 'string' && x.trim());
  return proposed
    ? t('완료 조건이 있어야 진행으로 옮길 수 있습니다. 위의 완료 조건 칸에서 에이전트가 제안한 조건을 "이 조건으로 진행"으로 받으십시오.')
    : t('완료 조건이 있어야 진행으로 옮길 수 있습니다. 위의 완료 조건 칸에서 "완료 조건 적기"로 먼저 적으십시오.');
}

function statusControl(card, confirmBox) {
  const next = NEXT[card.state];
  const label = card.state ? stateName(card.state) : (card.state_text || t('상태를 모름'));
  const btn = el('button', {
    type: 'button', class: 'statebtn', 'aria-haspopup': 'menu', 'aria-expanded': 'false',
    title: next ? t('상태 바꾸기') : (CLOSED.has(card.state) ? t('닫힌 카드는 다시 열지 않습니다') : t('상태를 읽지 못해 옮길 수 없습니다')),
    disabled: next ? null : true,
  }, icon(STATE_ICON[card.state] || 'i-status'), el('span', {}, label), next ? el('span', { class: 'chev', 'aria-hidden': 'true' }) : null);
  const wrap = el('div', { class: 'statewrap' }, btn);
  if (!next) return wrap;
  let menu = null;
  const onDoc = e => { if (menu && !wrap.contains(e.target)) close(false); };
  const close = (focus) => {
    if (!menu) return;
    menu.remove();
    menu = null;
    btn.setAttribute('aria-expanded', 'false');
    document.removeEventListener('pointerdown', onDoc, true);
    if (focus) btn.focus();
  };
  const choose = to => {
    close(true);
    if (to === '진행' && !card.conditions.length) {
      const cancel = el('button', { type: 'button' }, t('그만두기'));
      cancel.addEventListener('click', () => { confirmBox.replaceChildren(); btn.focus(); });
      const goCond = el('button', { type: 'button', class: 'primary' }, t('완료 조건 칸으로'));
      goCond.addEventListener('click', () => {
        const target = $('cond-take') || $('cond-write');
        const sec = $('cond-sec');
        if (sec) sec.scrollIntoView({ block: 'start', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
        if (target) target.focus({ preventScroll: true });
      });
      confirmBox.replaceChildren(el('div', { class: 'grp pad confirm' },
        el('p', { class: 'route' }, icon(STATE_ICON[card.state] || 'i-status'), label, el('span', { class: 'arrow', 'aria-hidden': 'true' }, '→'), icon(STATE_ICON[to] || 'i-play'), stateName(to)),
        el('p', { class: 'msg', role: 'status' }, noConditionText(card)),
        el('div', { class: 'actions' }, cancel, goCond)));
      goCond.focus();
      return;
    }
    confirmBox.leftPick = null;
    const extra = moveFields(to);
    const go = el('button', { type: 'button', class: 'primary' }, moveTo(to));
    const cancel = el('button', { type: 'button' }, t('그만두기'));
    cancel.addEventListener('click', () => { confirmBox.replaceChildren(); btn.focus(); });
    const cmsg = el('p', { class: 'msg', 'aria-live': 'polite' });
    confirmBox.replaceChildren(el('div', { class: 'grp pad confirm' },
      el('p', { class: 'route' }, icon(STATE_ICON[card.state] || 'i-status'), label, el('span', { class: 'arrow', 'aria-hidden': 'true' }, '→'), icon(STATE_ICON[to] || 'i-play'), stateName(to)),
      ...extra, el('div', { class: 'actions' }, cancel, go), cmsg));
    for (const x of confirmBox.querySelectorAll('input')) x.addEventListener('input', () => setMsg(cmsg, ''));
    (extra.find(x => x.tagName === 'INPUT' && !x.value) || go).focus();
    go.addEventListener('click', async () => {
      const val = id => { const x = confirmBox.querySelector('#' + id); return x ? x.value.trim() : ''; };
      for (const x of confirmBox.querySelectorAll('input[required]')) {
        if (!x.value.trim()) { setMsg(cmsg, t('빈 칸을 채우십시오.'), true); x.focus(); return; }
      }
      if (val('mv-by')) localStorage.setItem('dendra.name', val('mv-by'));
      go.disabled = true;
      const goText = go.textContent;
      go.replaceChildren(el('span', { class: 'setup-spin', 'aria-hidden': 'true' }), t('옮기는 중'));
      go.setAttribute('aria-busy', 'true');
      cancel.disabled = true;
      if (CLOSED.has(to)) setMsg(cmsg, t('옮기는 중입니다. 마무리하는 데 몇 초 걸릴 수 있습니다.'));
      cmsg.scrollIntoView({ block: 'nearest' });
      try {
        let pick = confirmBox.leftPick || null;
        if (to === '완료' && !pick) {
          const found = (await api('/api/card/uncommitted?number=' + encodeURIComponent(card.number))).files || [];
          if (found.length) {
            const choose = commit => { confirmBox.leftPick = commit ? { commit, files: found } : { commit }; go.hidden = false; go.disabled = false; go.click(); };
            const a = el('button', { type: 'button', class: 'primary' }, t('저장하고 끝내기'));
            const b = el('button', { type: 'button' }, t('저장 없이 끝내기'));
            a.addEventListener('click', () => choose(true));
            b.addEventListener('click', () => choose(false));
            go.textContent = goText;
            go.removeAttribute('aria-busy');
            go.hidden = true;
            cancel.disabled = false;
            setMsg(cmsg, '');
            cmsg.before(...leftNote({ files: found }).filter(Boolean), el('div', { class: 'actions' }, a, b));
            a.focus();
            return;
          }
        }
        confirmBox.leftPick = null;
        const v = await post('/api/card/move', {
          number: card.number, to, by: val('mv-by'), reason: val('mv-why'), waiting: val('mv-wait'), ...(pick ? { left: pick } : {}),
        });
        await loadCards();
        await redrawCard(card.number);
        toastChange(v);
      } catch (e) {
        go.disabled = false;
        go.textContent = goText;
        go.removeAttribute('aria-busy');
        cancel.disabled = false;
        setMsg(cmsg, '');
        const why = to === '진행' && /`## /.test(e.message) ? noConditionText(card) : e.message;
        toast(t('옮기지 못했습니다: {why}', { why }), true);
      }
    });
  };
  const open = () => {
    const opts = STATES.filter(st => st === card.state || next.includes(st));
    menu = el('ul', { class: 'menu', role: 'menu', 'aria-label': t('상태 바꾸기') });
    for (const st of opts) {
      const cur = st === card.state;
      const it = el('li', { role: 'menuitemradio', 'aria-checked': String(cur), tabindex: '-1', 'data-to': st, title: cur ? t('지금 상태') : moveLabel(card.state, st) },
        icon(STATE_ICON[st] || 'i-status'), el('span', { class: 'lbl' }, stateName(st)), cur ? icon('i-check') : null);
      it.addEventListener('click', () => (cur ? close(true) : choose(st)));
      menu.append(it);
    }
    menu.addEventListener('keydown', e => {
      const items = [...menu.children];
      const i = items.indexOf(document.activeElement);
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        items[(i + (e.key === 'ArrowDown' ? 1 : items.length - 1)) % items.length].focus();
      } else if (e.key === 'Home' || e.key === 'End') {
        e.preventDefault();
        items[e.key === 'Home' ? 0 : items.length - 1].focus();
      } else if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        if (i >= 0) items[i].click();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        close(true);
      } else if (e.key === 'Tab') {
        close(false);
      }
    });
    wrap.append(menu);
    btn.setAttribute('aria-expanded', 'true');
    document.addEventListener('pointerdown', onDoc, true);
    const first = menu.querySelector('[aria-checked="false"]') || menu.firstChild;
    first.focus();
  };
  btn.addEventListener('click', () => (menu ? close(true) : open()));
  btn.addEventListener('keydown', e => {
    if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && !menu) { e.preventDefault(); open(); }
  });
  return wrap;
}

function logLine(raw, short) {
  const split = line => {
    const s = line.replace(/^\s*-\s+/, '');
    const m = s.match(/^(\d{4}-\d{2}-\d{2})(?:\s*\(([^)]*)\))?:\s*/);
    return m ? [m[1] + (m[2] ? ' · ' + m[2] : ''), s.slice(m[0].length)] : [null, s];
  };
  const plainText = s => s.replace(/`([^`\n]+)`/g, '$1');
  const [d, fullRaw] = split(raw);
  const full = plainText(fullRaw);
  const text = el('span', { class: 'text' }, short ? plainText(split(short)[1]) : full);
  const li = el('li', {}, d ? el('span', { class: 'd' }, d) : null, text);
  if (short) {
    const more = el('button', { type: 'button', class: 'link more' }, t('더 보기'));
    more.addEventListener('click', () => { text.textContent = full; more.remove(); });
    li.append(more);
  }
  return li;
}

function personKey(s) {
  return String(s || '')
    .replace(/[\uFF01-\uFF5E]/g, c => String.fromCharCode(c.charCodeAt(0) - 0xFEE0))
    .replace(/[\u1100-\u1112][\u1161-\u1175][\u11A8-\u11C2]?|[\uAC00-\uD7A3][\u11A8-\u11C2]/g, m => m.normalize('NFC'))
    .toLowerCase()
    .replace(/[^\p{Alphabetic}\p{N}]/gu, '');
}

function personRefusal(name, workers) {
  const key = personKey(name);
  if (!/\p{Alphabetic}/u.test(key)) return t('확인한 사람의 이름에는 글자가 있어야 합니다: {name}', { name });
  if (key === 'claude' || key === 'claudecode' || key === 'codex') return t('{who}은(는) 에이전트 이름이라 확인한 사람이 될 수 없습니다. 확인한 사람의 이름을 적으십시오.', { who: name });
  if ((workers || []).some(w => personKey(w) === key)) return t('{who}은(는) 이 카드를 일한 쪽이라 확인한 사람이 될 수 없습니다.', { who: name });
  return null;
}

function clearCard() {
  if (location.hash) history.replaceState(null, '', location.pathname);
  if (currentCard != null) clearToasts();
  showSeq++;
  currentCard = null;
  cardData = null;
  $('card').replaceChildren();
  for (const b of document.querySelectorAll('#cards button[aria-current]')) b.removeAttribute('aria-current');
}

let showSeq = 0;

function cardOwns(c, node) {
  return node != null && c != null && (workNodes(c).includes(node) || (c.reviewers || []).includes(node));
}

async function noRoleNote(number, box) {
  let kind = null;
  try { kind = (await api('/api/card/norole?number=' + encodeURIComponent(number))).kind; } catch (e) { return; }
  if (!kind) return;
  const ask = el('button', { type: 'button', class: 'primary' }, t('두리에게 추천받기'));
  const keep = el('button', { type: 'button' }, t('그대로 하기'));
  const seen = async () => {
    ask.disabled = keep.disabled = true;
    try {
      await post('/api/card/norole/seen', { number });
      box.replaceChildren();
      return true;
    } catch (e) {
      ask.disabled = keep.disabled = false;
      toast(e.message, true);
      return false;
    }
  };
  ask.addEventListener('click', async () => {
    if (!await seen()) return;
    openHrPlan();
    const go = $('hr-box').querySelector('button.primary');
    if (go) go.click();
  });
  keep.addEventListener('click', seen);
  box.replaceChildren(el('p', { class: 'attn', role: 'note' }, badge(t('확인 필요'), 'st-check'),
    el('span', {}, t('이 일을 맡을 역할이 없습니다: {kind}', { kind }))),
    el('div', { class: 'actions' }, ask, keep));
}

async function showCard(n, note) {
  const seq = ++showSeq;
  if (currentCard !== n) { $('right').scrollTop = 0; clearToasts(); }
  currentCard = n;
  history.replaceState(null, '', '#' + n);
  if (!$('new-form').hidden) { $('new-form').hidden = true; beforeNew = null; }
  if (cards.some(x => x.number === n) && !$('cards').querySelector('button[data-n="' + n + '"]') && !$('card-find').value) renderCards(cardProblems);
  for (const b of document.querySelectorAll('#cards button')) {
    if (b.dataset.n === String(n)) b.setAttribute('aria-current', 'true');
    else b.removeAttribute('aria-current');
  }
  const known = cards.find(x => x.number === n);
  if (chatNode != null && !cardOwns(known, chatNode)) closeChat();
  const box = $('card');
  let c;
  try {
    c = (await api('/api/card?n=' + encodeURIComponent(n))).card;
    if (seq !== showSeq) return;
  } catch (e) {
    if (seq !== showSeq) return;
    if (e instanceof Reopen) return;
    cardData = null;
    box.replaceChildren(el('p', { class: 'warn' }, t('카드 {n}을 읽지 못했습니다: {why}', { n: num3(n), why: e.message })));
    renderHead();
    renderEmpty();
    return;
  }
  cardData = c;
  if (note) toast(note);
  const total = c.conditions.length;
  const done = c.conditions.filter(x => x.checked).length;
  const open = !CLOSED.has(c.state);
  const bar = el('progress', { max: String(total || 1), value: String(done), 'aria-label': t('완료 조건 {done} / {total}', { done, total }) });
  const cond = el('ul', { class: 'grp cond' });
  const countBox = el('span', { class: 'n' }, done + ' / ' + total);
  const recount = () => {
    const now = [...cond.querySelectorAll('input[type=checkbox]')].filter(x => x.checked).length;
    bar.value = now;
    bar.setAttribute('aria-label', t('완료 조건 {done} / {total}', { done: now, total }));
    countBox.textContent = now + ' / ' + total;
  };
  const checker = () => {
    const me = cleanName(localStorage.getItem('dendra.name') || myName());
    return me && !personRefusal(me, c.workers) ? me : null;
  };
  c.conditions.forEach((x, i) => {
    const box2 = el('input', { type: 'checkbox', disabled: !open || null });
    box2.checked = x.checked;
    box2.addEventListener('change', async () => {
      recount();
      box2.closest('li').setAttribute('aria-busy', 'true');
      try {
        const body = { number: c.number, index: i + 1, undo: !box2.checked, text: x.text };
        const by = box2.checked ? checker() : null;
        if (by) body.by = by;
        const v = await post('/api/card/check', body);
        toastChange(v);
        loadCards();
        redrawCard(c.number);
      } catch (e) {
        box2.checked = !box2.checked;
        recount();
        box2.closest('li').removeAttribute('aria-busy');
        toast(t('체크하지 못했습니다: {why}', { why: e.message }), true);
        loadCards().then(() => redrawCard(c.number));
      }
    });
    const long = x.text.length > COND_LONG;
    const li = el('li', { class: long ? 'long' : null }, el('label', {}, box2, el('span', { class: 'ct' }, x.text)));
    if (long) {
      const more = el('button', { type: 'button', class: 'link more' }, t('더 보기'));
      more.addEventListener('click', () => { li.classList.remove('long'); more.remove(); });
      li.append(more);
    }
    cond.append(li);
  });

  const dl = el('dl', { class: 'grp info' });
  const row = (ic, k, ...v) => {
    if (v.length === 1 && (v[0] == null || v[0] === '')) return;
    dl.append(el('dt', {}, icon(ic), k), el('dd', {}, ...v));
  };
  const confirmBox = el('div', { class: 'confirmbox' });
  const handBox = el('div', { class: 'confirmbox' });
  row('i-status', t('상태'), statusControl(c, confirmBox));
  if (typeof BoardSync !== 'undefined') BoardSync.infoRows(c, row, dl, handBox);
  Svc.cardRow(c, row, dl);
  row('i-tag', t('기능'), c.feature);
  if (open) {
    const sel = rolePicker(c.role || '');
    sel.setAttribute('aria-label', t('담당 역할'));
    sel.title = t('역할마다 할 수 있는 일이 다릅니다. 다음 메시지부터 고른 역할의 권한으로 일합니다.');
    sel.addEventListener('change', async () => {
      sel.disabled = true;
      try {
        const v = await post('/api/card/role', { number: c.number, role: sel.value });
        await loadCards();
        await redrawCard(c.number);
        toastChange(v);
      } catch (e) {
        sel.value = c.role || '';
        sel.disabled = false;
        toast(t('역할을 바꾸지 못했습니다: {why}', { why: e.message }), true);
      }
    });
    row('i-team', t('담당'), sel);
    dl.lastElementChild.classList.add('full');
  } else {
    row('i-team', t('담당'), c.role ? roleName(c.role) : c.role);
  }
  const agentBox = el('div', { class: 'confirmbox' });
  Agents.cardRow(c, dl, agentBox);
  if (c.role) {
    const law = el('span', {}, t('읽는 중'));
    row('i-team', open ? t('실제 권한') : t('담당 역할의 권한'), law);
    dl.lastElementChild.classList.add('full');
    const rank = el('span', { title: t('카드 담당 역할의 급입니다. 검토 세션이 완료 조건을 체크하는지는 검토 세션이 맡은 역할로 정합니다.') }, t('읽는 중'));
    row('i-team', t('담당 역할의 급'), rank);
    dl.lastElementChild.classList.add('full');
    api('/api/roles?role=' + encodeURIComponent(c.role)).then(r => {
      const v = r.roles && r.roles[0];
      if (!v) return;
      rank.textContent = v.rank || t('팀원(역할 파일 없음)');
      const gaps = (v.codex_gaps || []).length;
      law.textContent = lawText(v) + (gaps ? ' · ' + t('Codex에서는 일부만(한계 {n}개)', { n: gaps }) : '');
      law.title = lawTitle(v, r.gaps);
    }).catch(() => { law.textContent = t('읽지 못했습니다'); rank.textContent = t('읽지 못했습니다'); });
  }
  row('i-person', t('요청한 사람'), c.requester);
  const workers = c.workers || [];
  if (workers.length) {
    const other = w => (typeof BoardSync !== 'undefined' ? BoardSync.worker(w) : w);
    const names = [...new Set(workers.map(w => (other(w) !== w ? other(w) : /^(에이전트|Agent\b)/.test(w) ? providerOf(workNode(c)) || t('에이전트') : w.replace(/\s*\([^)]*\)\s*$/, ''))))];
    row('i-agent', t('작업자'), el('span', { title: workers.join(', ') }, names.join(', ')));
  }

  const reviewers = c.reviewers || [];
  const works = workNodes(c);
  if (works.length && (reviewers.length || works.length > 1)) {
    const rv = reviewers[reviewers.length - 1];
    const seg = el('div', { class: 'seg chatpick', role: 'group', 'aria-label': t('대화 고르기') });
    const pick = (label, id, tip) => {
      const b = el('button', { type: 'button', 'aria-pressed': String(chatNode === id), title: tip }, label);
      b.addEventListener('click', () => { if (chatNode !== id) { openChat(id); showCard(c.number); } });
      return b;
    };
    const work = Split.chats(c, works, chatNode).map(n => pick(Split.nameOf(n) || (works.length > 1 ? t('작업') + ' · ' + (providerOf(n) || n) : t('작업')), n, t('이 카드를 작업한 대화')));
    seg.append(...work);
    if (rv != null) seg.append(pick(stateName('검토'), rv, t('작업 대화와 따로 새로 시작한 검토 대화')));
    row('i-chat', t('대화'), seg);
    dl.lastElementChild.classList.add('full');
    if (rv != null) {
      const shownRv = reviewers.includes(chatNode) ? chatNode : rv;
      const rvInfo = el('span', { title: t('검토 대화는 맡은 역할이 팀장급이거나 기본 세 역할일 때만, 검토 중인 카드에, 사람이 시작한 턴에서 완료 조건을 체크합니다. 역할은 검토 대화를 열 때 고릅니다.') }, t('읽는 중'));
      row('i-eye', stateName('검토'), rvInfo);
      dl.lastElementChild.classList.add('full');
      api('/api/roles?card=' + encodeURIComponent(c.number)).then(r => {
        const list = r.reviews || [];
        const many = list.filter(v => v.latest).length > 1;
        const keep = list.filter(v => v.latest || v.node === chatNode);
        if (keep.length) {
          seg.replaceChildren(...work, ...keep.map(v => pick(many ? stateName('검토') + ' · ' + clashName(v.dir, reviewRoleName(v.role)) : stateName('검토'), v.node, t('검토 대화({role})', { role: v.role }) + (v.latest ? '' : ' · ' + t('같은 역할의 앞 검토 대화')))));
        }
        const v = list.find(x => x.node === shownRv);
        rvInfo.textContent = v ? reviewLine(v, CLOSED.has(c.state)) : t('노드 {n} · 지금 완료 조건 체크 불가(읽지 못함)', { n: shownRv });
        if (v) rvInfo.title = reviewTip(v);
      }).catch(() => { rvInfo.textContent = t('노드 {n} · 지금 완료 조건 체크 불가(읽지 못함)', { n: shownRv }); });
    }
  }

  const parts = [];
  const work = workNode(c);
  const why = running.has(work) ? null : attnReason(work, c);
  const canReview = c.state === '검토' && work != null && !reviewers.length && !running.has(work);
  const hasAttn = Boolean(why || canReview);
  if (hasAttn) {
    const line = el('p', { class: 'attn', role: 'note' }, badge(t('확인 필요'), 'st-check'), el('span', {}, why || t('검토를 기다립니다')));
    if (canReview) line.append(reviewButton(c));
    parts.push(line);
  }
  if (c.state === '막힘' && c.waiting) {
    const came = el('button', { type: 'button' }, t('기다리던 것이 왔습니다'));
    came.addEventListener('click', async () => {
      came.disabled = true;
      try {
        const v = await post('/api/card/move', { number: c.number, to: '대기' });
        await loadCards();
        await redrawCard(c.number);
        toastChange(v);
      } catch (e) {
        came.disabled = false;
        toast(t('옮기지 못했습니다: {why}', { why: e.message }), true);
      }
    });
    parts.push(el('div', { class: 'attn waits' }, el('span', { dir: 'auto' }, t('기다리는 것: {what}', { what: c.waiting })), came));
  }
  const condSec = el('section', { class: 'condsec', id: 'cond-sec' });
  const condView = () => {
    const head = el('h2', { class: 'gh' }, t('완료 조건'), countBox);
    if (open) {
      const fix = el('button', { type: 'button', class: 'link fix', title: t('제목과 완료 조건을 고칩니다') }, t('고치기'));
      fix.addEventListener('click', () => cardEditor(c, condSec, null));
      head.append(fix);
    }
    const who = open && total ? checker() : null;
    const whoNote = who ? [el('p', { class: 'muted cond-who' }, t('체크하면 기록에 "확인: {who}"로 남습니다.', { who }))] : [];
    condSec.replaceChildren(head, ...(total ? [bar, cond, ...whoNote] : emptyConditions(c, open, condSec)));
  };
  const editing = box.querySelector('.cedit[data-n="' + c.number + '"]');
  const draft = cardDrafts.get(c.number);
  if (draft && !open && !cardDraftDirty(draft)) cardDrafts.delete(c.number);
  if (!cardDrafts.has(c.number)) condView();
  else if (editing && open && !editing.classList.contains('closed')) condSec.replaceChildren(editing);
  else cardEditor(c, condSec, null, true);
  if (typeof BoardSync !== 'undefined') parts.push(...BoardSync.topNotes(c));
  if (c.todo) parts.push(el('section', { class: 'todosec', 'aria-label': t('할 일') }, el('h2', { class: 'gh' }, t('할 일')), el('p', { class: 'grp pad todo' }, c.todo)));
  if (c.notes) parts.push(el('section', { class: 'todosec', 'aria-label': t('그 밖에 적힌 글') }, el('h2', { class: 'gh' }, t('그 밖에 적힌 글')), el('p', { class: 'grp pad todo' }, c.notes)));
  if (open && c.role) {
    const noRole = el('div', { class: 'norole' });
    parts.push(noRole);
    noRoleNote(c.number, noRole);
  }
  parts.push(Split.section(c));
  parts.push(putInSection(c), seenSection(c), condSec, el('section', { 'aria-label': t('카드 정보') }, dl, agentBox, confirmBox, handBox));
  if (c.log && c.log.length) {
    parts.push(keepOpen(el('details', { class: 'logs' },
      el('summary', { class: 'gh' }, t('기록'), el('span', { class: 'n' }, String(c.log.length))),
      el('ul', { class: 'grp cardlog' }, ...c.log.map((l, i) => logLine(l, (c.log_short || [])[i])))), 'cardlog:' + c.number));
  }
  if (typeof BoardSync !== 'undefined') { const cm = BoardSync.comments(c); if (cm) parts.push(cm); }
  for (const w of c.warnings || []) parts.push(el('p', { class: 'warn' }, t('주의: {what}', { what: w })));
  if (work != null && typeof Work !== 'undefined') parts.splice(parts.indexOf(condSec) + 1, 0, Work.changes(work));
  box.replaceChildren(...parts.filter(Boolean));
  if (work != null && nodeById.has(work)) {
    if (!cardOwns(c, chatNode)) openChat(work);
  } else if (!cardOwns(c, chatNode)) {
    closeChat();
  }
  renderHead();
  renderEmpty();
  renderFinish();
}

const PUT_SHOWN = 8;

function putFiles(files) {
  const mark = { remove: t('지움'), change: t('바뀜'), add: t('더함') };
  const li = f => el('li', { class: 'put-' + f.kind }, el('span', { class: 'put-mark' }, mark[f.kind] || ''), el('span', { translate: 'no' }, f.path));
  const rest = files.slice(PUT_SHOWN);
  return [el('ul', { class: 'put-files' }, ...files.slice(0, PUT_SHOWN).map(li)),
    rest.length ? el('details', {}, el('summary', {}, t('파일 {n}개 더 보기', { n: rest.length })),
      el('ul', { class: 'put-files' }, ...rest.map(li))) : null];
}

function putInSection(c) {
  const body = el('div', { class: 'grp pad putin' });
  const sec = el('section', { id: 'putin-sec', 'aria-label': t('회사 자료에 넣기'), hidden: true },
    el('h2', { class: 'gh' }, t('회사 자료에 넣기')), body);
  if (c.state === '완료' && c.service) {
    const seen = putSeen.get(c.number);
    if (seen) drawPutIn(c.number, sec, body, seen);
    fillPutIn(c.number, sec, body);
  }
  return sec;
}

const putSeen = new Map();

async function fillPutIn(number, sec, body) {
  let v;
  try {
    v = await api('/api/card/putin?number=' + encodeURIComponent(number));
  } catch (e) {
    if (e instanceof Reopen) return;
    v = { state: 'refused', why: e.message };
  }
  if (currentCard !== number) return;
  putSeen.set(number, v);
  drawPutIn(number, sec, body, v);
}

function drawPutIn(number, sec, body, v) {
  if (v.state === 'none') { sec.hidden = true; return; }
  const msg = el('p', { class: 'msg', 'aria-live': 'polite' });
  const again = () => {
    const b = el('button', { type: 'button' }, t('다시 확인'));
    b.addEventListener('click', () => { b.disabled = true; fillPutIn(number, sec, body); });
    return b;
  };
  const press = (button, path, send, failed) => button.addEventListener('click', async () => {
    button.disabled = true;
    setMsg(msg, t('하는 중입니다. 몇 초 걸릴 수 있습니다.'));
    try {
      const r = await post(path, send);
      toastChange(r);
      lefts.clear();
      await loadCards();
      await redrawCard(number);
    } catch (e) {
      button.disabled = false;
      setMsg(msg, failed(webText(e.message)), true);
      if (!(e instanceof Reopen)) fillPutIn(number, sec, body).then(() => body.append(el('p', { class: 'warn' }, webText(e.message))));
    }
  });
  const out = [];
  if (v.state === 'ready') {
    out.push(el('p', {}, t('{service} 폴더의 파일 {n}개가 이렇게 바뀝니다.', { service: v.service, n: v.files.length })),
      ...putFiles(v.files));
    if (v.remote) out.push(el('p', { class: 'muted' }, t('이 PC의 폴더에만 넣습니다. 원격에는 올리지 않습니다.')));
    if (v.runs.length) out.push(el('p', { class: 'put-note' }, t('실행되는 설정이 바뀝니다: {files}', { files: v.runs.join(', ') })));
    if (v.by_agent) out.push(el('p', { class: 'put-note' }, t('이 일은 검토 에이전트가 완료로 옮겼습니다. 내용을 확인한 뒤 넣으십시오.')));
    if (v.left.length) out.push(el('p', { class: 'put-note' }, t('작업 폴더에 저장하지 않은 파일 {n}개는 들어가지 않습니다: {files}', { n: v.left.length, files: v.left.map(Work.named).join(', ') })));
    if (v.blocked) {
      out.push(el('p', { class: 'warn', role: 'alert' }, webText(v.blocked)), el('div', { class: 'actions' }, again()));
    } else {
      const go = el('button', { type: 'button', id: 'putin-go', class: v.remote ? null : 'primary' }, t('회사 자료에 넣기'));
      press(go, '/api/card/putin', { number, base: v.base_id, tip: v.tip, left: v.left }, why => t('넣지 못했습니다: {why}', { why }));
      out.push(el('div', { class: 'actions' }, go));
    }
  } else if (v.state === 'in') {
    out.push(el('p', {}, icon('i-done'), ' ', t('회사 자료에 넣었습니다 · {who} · {at}', { who: v.who, at: v.at })),
      ...putFiles(v.files));
    if (v.why) {
      out.push(el('p', { class: 'muted' }, webText(v.why)), el('div', { class: 'actions' }, again()));
    } else {
      const back = el('button', { type: 'button', id: 'putin-undo' }, t('되돌리기'));
      press(back, '/api/card/putin/undo', { number, merge: v.merge }, why => t('되돌리지 못했습니다: {why}', { why }));
      out.push(el('div', { class: 'actions' }, back));
    }
  } else if (v.state === 'conflict') {
    const next = el('button', { type: 'button', id: 'putin-follow' }, t('이어서 새 카드로'));
    next.addEventListener('click', () => followCard(cardData, null, conflictBody(cardData, v)));
    out.push(el('p', { class: 'warn', role: 'alert' }, t('원본과 같은 곳을 다르게 고쳐 넣지 않았습니다. 원본은 그대로입니다.')),
      el('ul', { class: 'put-files' }, ...v.conflicts.map(f => el('li', { translate: 'no' }, f))),
      ...(v.overlap || []).map(o => el('p', { class: 'put-note' }, t('겹친 파일을 바꿔 원본에 먼저 넣은 일: {n} {title}', { n: num3(o.number), title: o.title }))),
      el('p', { class: 'muted' }, t('새 카드는 지금 원본에서 시작합니다. 거기서 같은 일을 다시 부탁하십시오.')),
      el('div', { class: 'actions' }, next));
  } else {
    out.push(el('p', { class: 'warn', role: 'alert' }, webText(v.why || '')), el('div', { class: 'actions' }, again()));
  }
  body.replaceChildren(...out.filter(Boolean), msg);
  sec.hidden = false;
}

function showPutIn(number) {
  if ($('cols').classList.contains('right-closed')) $('toggle-right').click();
  const go = tries => {
    const sec = currentCard === number ? $('putin-sec') : null;
    if (!sec || sec.hidden) {
      if (tries > 0) setTimeout(() => go(tries - 1), 300);
      return;
    }
    sec.scrollIntoView({ block: 'start' });
    const b = sec.querySelector('button');
    if (b) b.focus({ preventScroll: true });
  };
  if (currentCard === number) go(30);
  else showCard(number).then(() => go(30));
}

let putWaiting = [];
let putAsking = false;
function loadPutWaiting() {
  if (putAsking) return;
  putAsking = true;
  api('/api/card/putin/waiting').then(v => {
    const next = v.cards || [];
    const changed = JSON.stringify(next) !== JSON.stringify(putWaiting);
    putWaiting = next;
    if (changed) renderCards(cardProblems);
  }).catch(() => {}).finally(() => { putAsking = false; });
}

function putWaitingBox() {
  return keepOpen(el('details', { id: 'putin-waiting', class: 'put-waiting' },
    el('summary', {}, t('아직 안 넣은 끝낸 일 {n}건', { n: putWaiting.length })),
    el('ul', {}, ...putWaiting.map(w => {
      const b = el('button', { type: 'button', class: 'link' }, num3(w.number) + ' ' + w.title);
      b.addEventListener('click', () => showPutIn(w.number));
      return el('li', {}, b);
    }))), 'putin-waiting');
}

const COND_LONG = 160;

function emptyConditions(c, open, sec) {
  const out = [];
  const proposed = (c.proposed || []).filter(x => typeof x === 'string' && x.trim());
  if (!open) return [el('p', { class: 'muted' }, t('완료 조건이 없습니다.'))];
  if (proposed.length) {
    out.push(el('p', { class: 'muted' }, t('에이전트가 완료 조건을 제안했습니다. 누르면 이 카드의 완료 조건이 됩니다.')));
    out.push(el('ul', { class: 'grp cond proposed' }, ...proposed.map(x => el('li', {}, el('span', { class: 'ct' }, x)))));
    const take = el('button', { type: 'button', class: finishKind(c, chatNode) === 'finish' ? null : 'primary', id: 'cond-take' }, t('이 조건으로 진행'));
    const fix = el('button', { type: 'button', id: 'cond-fix' }, t('고쳐서 받기'));
    take.addEventListener('click', () => takeConditions(c, proposed, [take, fix], null));
    fix.addEventListener('click', () => cardEditor(c, sec, proposed));
    out.push(el('div', { class: 'actions' }, fix, take));
  } else {
    out.push(el('p', { class: 'muted' }, t('완료 조건이 없습니다. 만들거나 고치는 일이면 에이전트가 제안합니다. 묻기만 한 일은 조건 없이 끝내면 됩니다. 직접 적어도 됩니다.')));
    const write = el('button', { type: 'button', id: 'cond-write' }, t('완료 조건 적기'));
    write.addEventListener('click', () => cardEditor(c, sec, []));
    out.push(el('div', { class: 'actions' }, write));
  }
  return out;
}

const cardDrafts = new Map();

function cardDraftDirty(d) {
  return d.title !== d.start.title || d.conds !== d.start.conds;
}

function cardEditor(c, sec, fillConditions, quiet) {
  let d = cardDrafts.get(c.number);
  if (!d) {
    const seen = { title: c.title || '', conditions: c.conditions.map(x => x.text) };
    const conds0 = (fillConditions != null ? fillConditions : seen.conditions).join('\n');
    d = { seen, start: { title: seen.title, conds: conds0 }, title: seen.title, conds: conds0, clash: null };
    cardDrafts.set(c.number, d);
  }
  const closed = CLOSED.has(c.state);
  const title = el('input', { id: 'ce-title', type: 'text', maxlength: '500' });
  title.value = d.title;
  const conds = el('textarea', { id: 'ce-cond', rows: '3' });
  conds.value = d.conds;
  title.addEventListener('input', () => { d.title = title.value; });
  conds.addEventListener('input', () => { d.conds = conds.value; growArea(conds); });
  const clashBox = el('div', { class: 'clash', role: 'alert', hidden: '' });
  const msg = el('p', { class: 'msg', 'aria-live': 'polite' });
  const save = el('button', { type: 'button', class: 'primary' }, t('저장'));
  const cancel = el('button', { type: 'button' }, t('그만두기'));
  const box = el('div', { class: 'grp pad cedit' + (closed ? ' closed' : ''), 'data-n': String(c.number) });
  const close = () => { cardDrafts.delete(c.number); box.remove(); return showCard(c.number); };
  const keepOn = el('button', { type: 'button' }, t('계속 쓰기'));
  const drop = el('button', { type: 'button' }, t('버리기'));
  const ask = el('div', { class: 'discard', role: 'alertdialog', 'aria-label': t('쓴 글을 버릴까요?'), hidden: '' },
    el('span', {}, t('쓴 글을 버릴까요?')), el('span', { class: 'actions' }, keepOn, drop));
  const resume = () => { ask.hidden = true; title.focus(); };
  keepOn.addEventListener('click', resume);
  drop.addEventListener('click', close);
  const tryClose = () => {
    if (!cardDraftDirty(d)) { close(); return; }
    ask.hidden = false;
    keepOn.focus();
    ask.scrollIntoView({ block: 'nearest' });
  };
  cancel.addEventListener('click', tryClose);
  box._esc = () => { if (ask.hidden) tryClose(); else resume(); };
  box.addEventListener('keydown', e => {
    if (e.key !== 'Escape' || e.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    e.stopPropagation();
    box._esc();
  });
  const showClash = v => {
    clashBox.replaceChildren(
      el('p', { class: 'clash-h' }, t('그사이 바뀌었습니다. 아직 저장하지 않았습니다.')),
      el('p', { class: 'muted' }, t('창을 연 뒤 바뀐 줄')),
      el('ul', { class: 'changes' }, ...(v.changes || []).map(changeLine)),
      el('details', {}, el('summary', {}, t('지금 글 전체')),
        el('p', { class: 'clash-title' }, plainText(v.now_title)),
        el('ul', {}, ...v.now_conditions.map(x => el('li', {}, plainText(x))))),
      el('p', { class: 'muted' }, t('위 칸에는 내가 쓴 글이 그대로 있고, 겹치지 않는 남의 고침은 함께 넣었습니다. 다시 저장하면 위 칸의 글로 바뀌고, 덮인 글은 기록에 남습니다.')));
    clashBox.hidden = false;
  };
  if (d.clash) showClash(d.clash);
  save.addEventListener('click', async () => {
    const body = {};
    const seen = d.seen;
    const nt = title.value.trim();
    if (!nt) { setMsg(msg, t('할 일(제목)을 쓰십시오.'), true); title.focus(); return; }
    if (nt !== seen.title) Object.assign(body, { title: nt, seen_title: seen.title });
    const list = conds.value.split('\n').map(s => s.trim()).filter(Boolean);
    const before = seen.conditions;
    if (list.length !== before.length || list.some((x, i) => x !== before[i])) Object.assign(body, { conditions: list, seen_conditions: before });
    if (!Object.keys(body).length) { close(); return; }
    setMsg(msg, '');
    ask.hidden = true;
    save.disabled = true;
    try {
      const v = await post('/api/card/edit', Object.assign({ number: c.number }, body));
      if (v.type === 'card_clash') {
        const k = v.clash;
        d.seen = { title: k.now_title, conditions: k.now_conditions };
        d.title = title.value = k.title;
        d.conds = conds.value = k.conditions.join('\n');
        d.clash = k;
        showClash(k);
        save.disabled = false;
        growArea(conds);
        await loadCards();
        await redrawCard(c.number);
        const shown = document.querySelector('#card .cedit .clash');
        if (shown) shown.scrollIntoView({ block: 'nearest' });
        return;
      }
      cardDrafts.delete(c.number);
      box.remove();
      await loadCards();
      await redrawCard(c.number);
      toastChange(v);
    } catch (e) {
      save.disabled = false;
      if (e instanceof Reopen) return;
      setMsg(msg, t('고치지 못했습니다: {why}', { why: e.message }), true);
      await loadCards();
      await redrawCard(c.number);
    }
  });
  const actions = el('div', { class: 'actions' }, cancel, save);
  let shut = null;
  if (closed) {
    const move = el('button', { type: 'button', class: 'primary' }, t('새 카드로 옮겨 담기'));
    move.addEventListener('click', () => {
      const list = conds.value.split('\n').map(s => s.trim()).filter(Boolean);
      const fill = { title: title.value.trim(), conditions: list, keep: true };
      openNewCard(fill);
      if ($('nc-title').value === fill.title) cardDrafts.delete(c.number);
    });
    actions.replaceChildren(cancel, move);
    shut = el('p', { class: 'shut', role: 'note' }, t('이 카드는 {state} 상태가 되어 저장할 수 없습니다. 쓴 글은 여기 남아 있습니다.', { state: stateName(c.state) }));
  }
  box.append(...[shut,
    el('label', { for: 'ce-title' }, t('할 일(제목)')), title,
    el('label', { for: 'ce-cond' }, t('완료 조건'), ' ', el('span', { class: 'muted' }, t('(한 줄에 하나. 글이 같은 조건은 체크가 그대로입니다)'))), conds,
    clashBox, ask, actions, msg].filter(Boolean));
  sec.replaceChildren(box);
  requestAnimationFrame(() => growArea(conds));
  if (!quiet) (fillConditions != null ? conds : title).focus();
}

function plainText(s) {
  return String(s == null ? '' : s)
    .replace(/[\u202a-\u202e\u2066-\u2069\u200e\u200f\u061c]/g, '')
    .replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/g, ' ');
}

function changeLine(ch) {
  const word = ch.kind === 'added' ? t('더함') : ch.kind === 'removed' ? t('지움') : t('고침');
  const name = ch.who ? BoardSync.plain(ch.who) : '';
  const who = !name ? t('누군지 모름') : name === BoardSync.plain(myName()) ? t('나') : name;
  return el('li', {},
    el('p', { class: 'ch-h' }, el('span', { class: 'tag' }, word), ' ', ch.title ? t('제목') : t('완료 조건'), ' · ', el('b', { class: 'who' }, who)),
    ch.before != null ? el('p', { class: 'ch-old' }, t('전: {text}', { text: plainText(ch.before) })) : null,
    ch.after != null ? el('p', { class: 'ch-new' }, t('지금: {text}', { text: plainText(ch.after) })) : null);
}

function replyExtras(node, anchor) {
  const log = $('log');
  for (const x of log.querySelectorAll(':scope > li.rfiles')) x.remove();
  if (chatNode !== node) return;
  const m = $('midscroll');
  const near = m.scrollHeight - m.scrollTop - m.clientHeight < 240;
  if (anchor && anchor.isConnected && typeof Work !== 'undefined') {
    const a = answer && answer.li === anchor ? answer : null;
    if (a) a.reading = true;
    Work.replyFiles(node, anchor).finally(() => {
      if (!a) return;
      a.reading = false;
      renderChatRules();
      renderFinish();
    });
  }
  renderChatRules();
  renderFinish();
  if (near) toEnd();
}

function renderChatRules() {
  if (typeof OutCheck !== 'undefined') OutCheck.render();
  const log = $('log');
  const old = log.querySelector(':scope > li.chatrules');
  const node = chatNode;
  const list = node != null && !running.has(node) && !sending.has(node) && window.Curator
    ? window.Curator.pendingRules(node) : [];
  if (!list.length) { if (old) old.remove(); return; }
  const key = node + ':' + list.map(i => window.Curator.ruleKey(i)).join(',');
  const rules = list.some(i => (i.change || {}).type === 'add');
  if (old && old.dataset.key === key) return;
  if (old) old.remove();
  const li = el('li', { class: 'chatrules', 'data-key': key },
    rules ? el('p', { class: 'fin-h' }, t('이 대화에서 올라온 회사 규칙 제안입니다. 여기서 바로 넣을 수 있습니다(폴폴 칸에도 있습니다).')) : null,
    ...list.map(it => window.Curator.ruleBox(it)));
  showFinish(li, log.querySelector(':scope > li.finish'));
}
window.chatRules = renderChatRules;

let answer = null;

function finishKind(c, node) {
  if (!c || node == null || !cardOwns(c, node) || running.has(node) || sending.has(node)) return null;
  const has = answer != null && answer.node === node && answer.li.isConnected && answer.ledger != null;
  if (reviewOf.has(node)) return c.state === '검토' ? 'done' : null;
  if (CLOSED.has(c.state)) return c.state === '완료' && has ? 'closed' : null;
  if (Split.waiting(c)) return has ? 'wait' : null;
  const conds = c.conditions || [];
  const left = conds.some(x => !x.checked);
  if (has && !left && ['대기', '진행', '검토'].includes(c.state) && Split.stale(c, node)) return 'stale';
  if (has && !left && ['대기', '진행', '검토'].includes(c.state)) return 'finish';
  if (c.state === '검토') return 'done';
  if (c.state === '진행' && left && (has || conds.some(x => x.checked))) return 'confirm';
  const proposed = (c.proposed || []).filter(x => typeof x === 'string' && x.trim());
  if (c.state === '대기' && !conds.length && proposed.length) return 'take';
  return null;
}

function answerDrafts(a) {
  return answerPick(a).drafts;
}

function answerPick(a) {
  for (let i = a.texts.length - 1; i >= 0; i--) {
    const d = Work.drafts(a.texts[i]);
    if (d.length) return { drafts: d, whole: false };
  }
  const read = [...$('log').querySelectorAll(':scope > li.rfiles .rfread')].flatMap(x => x._send || []);
  if (read.length) return { drafts: read, whole: false };
  if ($('log').querySelector(':scope > li.rfiles')) return { drafts: [], whole: false };
  const all = Work.plainOf(a.texts[a.texts.length - 1] || '');
  return { drafts: all.trim() ? [all] : [], whole: true };
}

const lefts = new Map();

function leftKey(c) {
  return c.number + ':' + (answer ? answer.ledger : '');
}

function leftOf(c) {
  const k = leftKey(c);
  if (!lefts.has(k)) {
    lefts.set(k, null);
    api('/api/card/uncommitted?number=' + encodeURIComponent(c.number))
      .then(v => lefts.set(k, { files: v.files || [], code: v.code || null, late: v.late || [] }))
      .catch(e => lefts.set(k, { files: [], why: e.message }))
      .finally(() => renderFinish());
  }
  return lefts.get(k);
}

const LEFT_SHOWN = 8;

function leftNote(left) {
  if (left.why) return [el('p', { class: 'fin-sub' }, t('작업 폴더에 남은 파일을 확인하지 못했습니다: {why}', { why: webText(left.why) }))];
  const li = f => el('li', { translate: 'no', title: f }, Work.named(f));
  const rest = left.files.slice(LEFT_SHOWN);
  return [el('p', { class: 'fin-h fin-left-h' }, t('저장하지 않은 파일 {n}개가 작업 폴더에 있습니다. 어느 쪽을 골라도 지우지 않습니다.', { n: left.files.length })),
    el('ul', { class: 'fin-cond fin-files' }, ...left.files.slice(0, LEFT_SHOWN).map(li)),
    rest.length ? el('details', { class: 'fin-more' }, el('summary', {}, t('파일 {n}개 더 보기', { n: rest.length })),
      el('ul', { class: 'fin-cond fin-files' }, ...rest.map(li))) : null].filter(Boolean);
}

function lateBox(c, files) {
  const key = leftKey(c), msg = el('p', { class: 'msg', 'aria-live': 'polite' });
  const save = el('button', { type: 'button', class: 'primary', id: 'late-save' }, t('회사 자료로 저장하기'));
  save.addEventListener('click', async () => {
    save.disabled = true;
    try {
      const v = await post('/api/card/save', { number: c.number, files });
      lefts.delete(key);
      toastChange(v);
      await loadCards();
      await redrawCard(c.number);
      renderFinish();
    } catch (e) {
      save.disabled = false;
      if (!(e instanceof Reopen)) setMsg(msg, t('저장하지 못했습니다: {why}', { why: webText(e.message) }), true);
    }
  });
  const rest = files.slice(LEFT_SHOWN), one = f => el('li', { translate: 'no', title: f }, Work.named(f));
  return el('div', { class: 'fin-late' },
    el('p', { class: 'fin-h fin-left-h' }, t('이 대화가 쓴 파일 {n}개를 아직 저장하지 않았습니다.', { n: files.length })),
    el('ul', { class: 'fin-cond fin-files' }, ...files.slice(0, LEFT_SHOWN).map(one)),
    rest.length ? el('details', { class: 'fin-more' }, el('summary', {}, t('파일 {n}개 더 보기', { n: rest.length })),
      el('ul', { class: 'fin-cond fin-files' }, ...rest.map(one))) : null,
    el('div', { class: 'fin-row' }, save), msg);
}

function codeWaits(left) {
  return !!(left && left.code && (left.code.ahead > 0 || left.files.length));
}

function choiceRow(button, line) {
  return el('div', { class: 'fin-choice' }, button, el('span', { class: 'fin-sub' }, line));
}

function handInBox(c, left) {
  const k = left.code;
  const n = String(c.number).padStart(3, '0');
  const text = () => [
    t('카드 {n} "{title}"에서 바꾼 것을 회사 자료에 넣어 주세요.', { n, title: c.title }),
    t('저장소: {repo}', { repo: k.repo }),
    t('갈래: {branch} (넣을 곳: {base})', { branch: k.branch, base: k.base }),
    t('작업 폴더: {folder}', { folder: k.folder }),
    ...(left.files.length ? [t('저장하지 않은 파일 {n}개는 작업 폴더에만 있습니다: {files}', { n: left.files.length, files: left.files.join(', ') })] : []),
  ].join('\n');
  const go = el('button', { type: 'button' }, t('회사 자료에 넣기'));
  go.addEventListener('click', () => showPutIn(c.number));
  return el('div', { class: 'fin-handin' },
    el('p', { class: 'fin-h' }, t('바꾼 것은 아직 회사 자료에 들어가지 않았습니다. 다음은 넣는 일입니다.')),
    el('p', { class: 'fin-sub' }, t('무엇이 바뀌는지 보고 직접 넣거나, 코드를 맡은 사람에게 글을 보내 주세요.')),
    el('div', { class: 'fin-row' }, go, Work.copyButton(t('넣어 달라고 할 글 복사'), text)));
}

function looksUnfinished(a) {
  if (a.texts.some(x => Work.drafts(x).length)) return false;
  const plain = Work.plainOf(a.texts[a.texts.length - 1] || '').trim();
  if (!plain || plain.length > 200 || plain.includes('\t')) return false;
  const lines = plain.split('\n').map(s => s.trim()).filter(s => s && !/복사하고 끝내기|Copy and finish|끝내시면 됩니다|finish it below this answer/i.test(s));
  if (!lines.length || lines.length > 3) return false;
  const end = lines[lines.length - 1];
  if (/(면|\bif)\s|[?？]\s*$/i.test(end)) return false;
  return /(하고 있습니다|하는 중입니다|하는 중이에요|[^니] 중입니다|하겠습니다|드리겠습니다|할게요|볼게요)\s*[.…]*$/.test(end)
    || /^(I'?ll\b|I will\b|Let me\b|I'?m (now )?\w+ing\b|Now \w+ing\b)/i.test(end);
}

const ANNOUNCE = /이제[^.]*(정리|답|보고|알려)|(정리|답|보고)(해\s?)?(합니다|하겠습니다|드립니다|드리겠습니다)\s*[.…]*$|(마쳤고|끝냈고|마쳤습니다\s*[.…]*$)|(?:\bI(?:['’]m| am)|^|[.,;]\s)\s*(?:now )?(?:writing|putting|pulling|summing|summari[sz]ing|preparing|compiling|wrapping)\b|\bI(?:['’]ll| will) (?:now\b|(?:write|put|sum|summari[sz]e|report)\b)/i;
const TELLS = /(?:지금|이제|이어서|바로|곧)\s[^.]*(?:결과|답|알려)[^.]*(?:합니다|드립니다|있습니다|중입니다|하겠습니다|드리겠습니다|참입니다)$|드리려던 참입니다$/;
function onlyAnnounced(a) {
  if (!a.tools || a.texts.some(x => Work.drafts(x).length || /```|<!--\s*(result|ask|no-role|done|needs-run)/.test(x))) return false;
  if (a.texts.join('').length > 600) return false;
  const lines = Work.plainOf(a.texts[a.texts.length - 1] || '').split('\n').map(s => s.trim())
    .filter(s => s && !/복사하고 끝내기|Copy and finish|끝내시면 됩니다|finish it below this answer/i.test(s));
  const body = lines.join(' ');
  if (body && body.length <= 200 && lines.length === 1 && !/[?？]/.test(body) && TELLS.test(body.replace(/[.…\s]+$/, '').split(/[.!]\s+/).pop())) return true;
  if (!body || body.length > 120 || lines.length > 2) return false;
  if (/[?？]|\d|[\w가-힣]\.[A-Za-z]{1,5}\b|[\\/`]|(알려|말씀해|붙여|보내|적어|골라|확인해)\s*주(세요|십시오)|\b(please|if|when|once|unless)\b/i.test(body)) return false;
  return ANNOUNCE.test(body);
}

function shortAnswer(a) {
  if (onlyAnnounced(a)) return { say: t('답이 결과를 적기 전에 끝났습니다.'), label: t('이어서 받기'), send: t('앞의 일은 다시 하지 말고 결과를 끝까지 답해 주세요.') };
  if (waitsReply(a) || !looksUnfinished(a)) return null;
  return { say: t('답이 하겠다는 말로 끝나 아직 결과가 보이지 않습니다.'), label: t('마저 해 달라고 하기'), send: t('방금 하겠다고 한 것을 마저 하고 결과를 알려 주세요.') };
}

function runMark(text) {
  const hidden = [];
  mdNoComments(String(text || '').replace(/\r\n?/g, '\n'), hidden);
  const mark = hidden.filter(h => RUN_MARK.test(h)).pop();
  return mark ? mark.match(RUN_MARK)[1].replace(/\s+/g, ' ').trim().slice(0, 80) : '';
}

function runnerFor(c, list) {
  if (!c || !c.service || CLOSED.has(c.state)) return null;
  const can = v => !!(v.effective && v.effective.run) && !NOT_CARD_ROLES.has(v.role) && v.role !== 'secretary';
  if (list.some(v => v.role === c.role && can(v))) return null;
  const able = list.filter(can);
  return able.find(v => /개발|develop|engineer/i.test(v.role + ' ' + roleName(v.role))) || able[0] || null;
}

function runLeft(a, c) {
  if (!c || waitsReply(a)) return null;
  const what = runMark(a.texts[a.texts.length - 1]);
  if (!what) return null;
  if (!roleList) { loadRoles().then(renderFinish); return null; }
  const who = runnerFor(c, roleList);
  return who && { say: t('명령을 돌려야 하는 일이 남았습니다: {what}', { what }), label: t('{role}에게 이어서 맡기기', { role: roleName(who.role) }),
    send: t('이제 명령을 쓸 수 있습니다. 앞에서 돌리지 못한 것을 이어서 돌리고 결과를 알려 주세요.'), role: who.role, card: c.number };
}

function moreButton(short) {
  const b = el('button', { type: 'button', class: 'primary fin-reply' }, short.label);
  if (!short.role) b.addEventListener('click', () => sendAsPerson(short.send));
  else {
    b.title = t('담당이 바뀝니다. 명령을 돌리기 전에는 지금처럼 묻습니다.');
    b.addEventListener('click', async () => {
      const node = chatNode;
      b.disabled = true;
      try {
        const v = await post('/api/card/role', { number: short.card, role: short.role });
        if (v.type === 'error') throw new Error(v.message);
        await loadCards();
        if (currentCard === short.card) await redrawCard(short.card);
        if (!running.has(node)) sendTo(node, short.send);
      } catch (e) {
        b.disabled = false;
        if (!(e instanceof Reopen)) toast(t('역할을 바꾸지 못했습니다: {why}', { why: e.message }), true);
      }
    });
  }
  return b;
}

function renderShort(c, node, kind) {
  const log = $('log');
  const old = log.querySelector(':scope > li.short');
  const on = answer != null && answer.node === node && answer.li.isConnected && !running.has(node) && !sending.has(node)
    && !['finish', 'closed', 'stale', 'wait'].includes(kind) && !(c && cardOwns(c, node) && CLOSED.has(c.state));
  const short = on ? shortAnswer(answer) || runLeft(answer, c && cardOwns(c, node) && !reviewOf.has(node) ? c : null) : null;
  const key = short ? node + ':' + answer.ledger + ':' + short.label : '';
  if (old && old.dataset.key === key) return;
  if (old) old.remove();
  if (!short) return;
  showFinish(el('li', { class: 'short', 'data-key': key }, el('div', { class: 'finish' },
    el('p', { class: 'fin-h' }, short.say), el('div', { class: 'fin-row' }, moreButton(short)))), log.querySelector(':scope > li.finish'));
}

const fills = new Map();

function fillState(node, ledger) {
  const k = node + ':' + ledger;
  if (!fills.has(k)) {
    const before = [...fills.entries()].filter(([key]) => key.startsWith(node + ':')).pop();
    fills.set(k, { values: new Map(before ? before[1].values : []), ticks: new Set(), asked: new Set(), seen: new Map(), pick: 0, more: false, notes: [], focus: null });
  }
  return fills.get(k);
}

const FILL_SHOWN = 6;

function bookLineOf(name) {
  const key = s => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
  const facts = window.Curator ? window.Curator.facts() : null;
  return (facts || []).find(f => !f.owner && key(f.name) === key(name)) || null;
}

function fillText(drafts, st) {
  return drafts.length > 1 && st.pick !== 'all' ? drafts[st.pick] || drafts[0] : drafts.join('\n\n');
}

function keepDoubt(b, value, draft) {
  const squash = s => String(s).toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
  const facts = window.Curator ? window.Curator.facts() || [] : [];
  const other = facts.find(f => squash(f.value) === squash(value) && squash(f.name) !== squash(b.label));
  if (other) return t('수첩의 "{line}"과 같은 값입니다. 다른 이름으로 또 적을까요?', { line: other.name + ': ' + other.value });
  const once = /날짜|일시|일자|만날|담당|받는|성함|이번|오늘|내일|date|today|meet|recipient/i.test(b.label)
    || (/이번|오늘|내일|임시|특별|\d{1,2}\s*월\s*\d{1,2}\s*일|this (week|saturday|sunday|monday|friday|month)|today|tomorrow|next (week|monday|saturday)/i.test(draft)
      && /\d\s*(시|:\d\d|am|pm|월|일)/i.test(value));
  return once ? t('이번 한 번만 맞는 값 같습니다. 그래도 회사 수첩에 적을까요?') : null;
}

function fillPicks(text, st) {
  if (!window.Curator || !window.Curator.facts()) return [];
  const out = [];
  for (const b of blankList(text)) {
    const value = blankValue(st.values.get(b.key));
    if (!value || !b.label || !st.ticks.has(b.key)) continue;
    const found = bookLineOf(b.label);
    if (found && found.value === value) continue;
    out.push({ name: found ? found.name : b.label, value, old: st.seen.get(b.key) || null });
  }
  return out;
}

function fillHint(row, b, st) {
  const found = bookLineOf(b.label);
  const line = found ? found.name + ': ' + found.value : null;
  if (st.seen.has(b.key) && st.seen.get(b.key) !== line) { st.ticks.delete(b.key); row.tick.checked = false; }
  st.seen.set(b.key, line);
  const value = blankValue(st.values.get(b.key));
  const same = !!found && found.value === value;
  row.old.hidden = !line || same;
  row.old.textContent = line && !same ? t('지금 수첩: {line}. 켜면 새 값으로 바꿉니다.', { line }) : '';
  row.keep.hidden = !value || same || !b.label || !window.Curator || !window.Curator.facts();
}

window.fillHints = () => {
  for (const x of document.querySelectorAll('#log > li.finish .fin-fill')) if (x.hints) x.hints();
};

function fillBox(drafts, node, ledger) {
  const st = fillState(node, ledger);
  const box = el('div', { class: 'fin-fill' });
  box.dataset.sig = JSON.stringify([node, ledger, drafts]);
  const many = drafts.length > 1;
  if (typeof st.pick === 'number' && st.pick >= drafts.length) st.pick = 0;
  const left = el('p', { class: 'fin-blank', role: 'status' });
  const fields = el('div', { class: 'fin-fields' });
  const count = () => {
    let n = 0;
    for (const b of blankList(fillText(drafts, st))) if (!blankValue(st.values.get(b.key))) n++;
    const say = n ? t('빈칸 {n}개가 남아 있습니다. 아래에 적으면 채워서 복사합니다. 비워 두어도 끝낼 수 있습니다.', { n }) : t('빈칸을 모두 채웠습니다.');
    if (left.textContent !== say) left.textContent = say;
  };
  let rows = [];
  const draw = () => {
    rows = [];
    let unnamed = 0;
    const list = blankList(fillText(drafts, st)).map((b, i) => {
      const id = 'fill-' + node + '-' + ledger + '-' + i;
      const name = b.label || t('빈칸 {n}', { n: ++unnamed });
      const input = el('input', { type: 'text', id, maxlength: '300', dir: 'auto', autocomplete: 'off' });
      input.value = st.values.get(b.key) || '';
      const tick = el('input', { type: 'checkbox', id: id + '-keep' });
      tick.checked = st.ticks.has(b.key);
      const old = el('p', { class: 'fill-old', dir: 'auto' });
      const keep = el('div', { class: 'fill-keep' }, tick,
        el('label', { for: id + '-keep' }, t('회사 수첩에 적기'), el('span', { class: 'sr' }, ' (' + name + ')')));
      const row = { b, input, tick, old, keep };
      rows.push(row);
      const sure = el('button', { type: 'button', class: 'link' }, t('그래도 적기'));
      const ask = el('p', { class: 'fill-old fill-ask', role: 'status' });
      ask.hidden = true;
      sure.addEventListener('click', () => {
        st.asked.add(b.key);
        st.ticks.add(b.key);
        tick.checked = true;
        ask.hidden = true;
        tick.focus();
      });
      row.ask = ask;
      tick.addEventListener('change', () => {
        ask.hidden = true;
        const why = tick.checked && !st.asked.has(b.key) ? keepDoubt(b, blankValue(input.value), fillText(drafts, st)) : null;
        if (why) {
          tick.checked = false;
          ask.replaceChildren(why, ' ', sure);
          ask.hidden = false;
        }
        if (tick.checked) st.ticks.add(b.key); else st.ticks.delete(b.key);
      });
      input.addEventListener('input', () => {
        st.values.set(b.key, input.value);
        if (st.asked.delete(b.key)) { st.ticks.delete(b.key); tick.checked = false; }
        ask.hidden = true;
        fillHint(row, b, st);
        count();
      });
      input.addEventListener('focus', () => { st.focus = b.key; });
      input.addEventListener('blur', () => { setTimeout(() => { if (input.isConnected && document.activeElement !== input) st.focus = null; }, 0); });
      input.addEventListener('keydown', ev => {
        if (ev.key !== 'Enter' || ev.isComposing || ev.keyCode === 229) return;
        ev.preventDefault();
        if (ev.repeat) return;
        const next = rows[rows.indexOf(row) + 1];
        const to = next ? next.input : box.closest('li.finish').querySelector('.fin-row button.fin-go, .fin-row button');
        const fold = to.closest('details');
        if (fold) fold.open = true;
        to.focus();
      });
      fillHint(row, b, st);
      return el('div', { class: 'fill-row' }, el('label', { for: id, class: 'fill-name', dir: 'auto' }, name), input, old, keep, ask);
    });
    const shown = list.length > FILL_SHOWN + 1 ? FILL_SHOWN : list.length;
    const rest = list.slice(shown);
    const fold = rest.length ? el('details', { class: 'fill-more' }, el('summary', {}, t('빈칸 {n}개 더 보기', { n: rest.length })), ...rest) : null;
    if (fold) { fold.open = st.more; fold.addEventListener('toggle', () => { st.more = fold.open; }); }
    fields.replaceChildren(...list.slice(0, shown), ...(fold ? [fold] : []));
    count();
  };
  if (many) {
    const choice = (value, label) => {
      const id = 'fill-pick-' + node + '-' + ledger + '-' + value;
      const r = el('input', { type: 'radio', name: 'fill-pick-' + node + '-' + ledger, id });
      r.checked = st.pick === value;
      r.addEventListener('change', () => { st.pick = value; draw(); });
      return el('div', { class: 'fill-choice' }, r, el('label', { for: id, dir: 'auto' }, label));
    };
    box.append(el('fieldset', { class: 'fill-pick' }, el('legend', {}, t('어느 글을 복사할까요?')),
      ...drafts.map((d, i) => choice(i, t('{n}번 글: {head}', { n: i + 1, head: [...d.split('\n')[0]].slice(0, 24).join('') }))),
      choice('all', t('모두'))));
  }
  box.append(left, fields);
  draw();
  box.hints = () => { for (const r of rows) fillHint(r, r.b, st); };
  return box;
}

function fillRefocus(li) {
  const box = li.querySelector('.fin-fill');
  if (!box || !answer) return;
  const st = fillState(answer.node, answer.ledger);
  if (st.focus == null || (document.activeElement && document.activeElement !== document.body)) return;
  const i = blankList(fillText(answerDrafts(answer), st)).findIndex(b => b.key === st.focus);
  const input = box.querySelectorAll('.fill-row input[type="text"]')[i];
  if (input) input.focus({ preventScroll: true });
}

function followCard(c, text, body) {
  openNewCard({ title: t('{title} 이어서', { title: c.title }), body: body || (text ? t('지난 결과:') + '\n' + [...text].slice(0, 4000).join('') : ''), conditions: [], keep: true, service: c.service || '', role: c.role || '' });
}

function conflictBody(c, v) {
  return [
    t('앞 카드: {n} {title}', { n: num3(c.number), title: c.title }),
    v.result ? t('앞 일의 결과: {result}', { result: v.result }) : null,
    t('원본과 겹친 파일: {files}', { files: v.conflicts.join(', ') }),
    ...(v.overlap || []).map(o => t('겹친 파일을 바꿔 원본에 먼저 넣은 일: {n} {title}', { n: num3(o.number), title: o.title })),
    t('지금 원본을 기준으로 앞 카드와 같은 바꿈을 다시 해 주세요.'),
  ].filter(Boolean).join('\n');
}

async function finishCard(c, node, ledger, text, li, msg, buttons, picks, left) {
  const off = on => { for (const b of buttons) b.disabled = on; };
  const focused = li.contains(document.activeElement);
  off(true);
  if (text != null && !(await Work.toClipboard(text))) {
    off(false);
    const area = el('textarea', { class: 'fin-hand', rows: '6', readonly: 'readonly', 'aria-label': t('직접 복사할 글') });
    area.value = text;
    const done = el('button', { type: 'button' }, t('직접 복사했으니 끝내기'));
    done.addEventListener('click', () => finishCard(c, node, ledger, null, li, msg, [done, ...buttons], picks, left));
    const old = li.querySelector('.fin-byhand');
    if (old) old.remove();
    msg.after(el('div', { class: 'fin-byhand' }, area, done));
    setMsg(msg, t('복사하지 못해 끝내지 않았습니다. 아래 글을 직접 복사하십시오.'), true);
    area.focus();
    area.select();
    area.parentElement.scrollIntoView({ block: 'nearest' });
    return;
  }
  setMsg(msg, text != null ? t('복사했습니다. 끝내는 중입니다.') : t('끝내는 중입니다.'));
  try {
    const v = await post('/api/card/finish', left ? { number: c.number, node_id: node, ledger_id: ledger, left } : { number: c.number, node_id: node, ledger_id: ledger });
    const note = await writeFills(node, ledger, picks || []);
    li.remove();
    if (cardData && cardData.number === c.number) cardData.state = '완료';
    await loadCards();
    await redrawCard(c.number);
    toastChange(v);
    if (note) toast(note, 'note');
    renderFinish();
    if (focused) focusFinish(node);
  } catch (e) {
    off(false);
    setMsg(msg, '');
    if (e instanceof Reopen) return;
    toast((text != null ? t('복사는 했지만 끝내지 않았습니다: {why}', { why: e.message }) : t('끝내지 않았습니다: {why}', { why: e.message })), true);
    lefts.delete(c.number + ':' + ledger);
    await loadCards();
    if (chatNode === node) await loadHistory(node);
    await redrawCard(c.number);
  }
}

async function writeFills(node, ledger, picks) {
  if (!picks.length) return '';
  const st = fillState(node, ledger);
  let refused;
  let written = 0;
  try {
    refused = (await window.Curator.fill(picks)).map(webText);
    written = picks.length - refused.length;
  } catch (e) {
    refused = [t('회사 수첩에 적지 못했습니다({names}): {why}', { names: picks.map(p => p.name).join(', '), why: webText(e.message) })];
  }
  st.ticks.clear();
  st.notes = refused;
  for (const x of refused) toast(x, true);
  return written > 0 ? t('회사 수첩에 {n}줄을 적었습니다. 다음 일부터 씁니다.', { n: written }) : '';
}

function redrawCard(n) {
  return currentCard === n ? showCard(n) : Promise.resolve();
}

function focusFinish(node) {
  const box = chatNode === node ? $('log').querySelector(':scope > li.finish') : null;
  if (!box || (document.activeElement && document.activeElement !== document.body)) return;
  box.tabIndex = -1;
  box.focus({ preventScroll: true });
}

function waitsReply(a) {
  if (a.texts.some(x => Work.drafts(x).length)) return false;
  if ($('log').querySelector(':scope > li.rfiles')) return false;
  const last = a.texts[a.texts.length - 1] || '';
  if (markedAsk(last)) return true;
  return looksAsking(last);
}

function markedAsk(text) {
  const lines = text.split('\n').filter(l => l.trim());
  if (!lines.slice(-3).some(l => /<!--\s*ask\s*-->/i.test(l))) return false;
  const end = lines.map(l => l.replace(/<!--[\s\S]*?-->/g, '').trim()).filter(Boolean).pop() || '';
  const tail = end.split(/[.?!]\s+/).pop().trim();
  return !/^((혹시|그\s*밖에|그\s*외에|다른)\s*)*(더|추가로|또)\s*(도와\s*드릴까요|도움이?\s*필요하[^.?!,]{0,12}|(도와\s*드릴\s*(것|게|일|부분)|도울\s*(것|게|일)|필요한\s*(것|게|점|부분|일)|궁금한\s*(것|게|점))[이가은도]?\s*있[^.?!,]{0,16})[.?!]*$/.test(tail)
    && !/^(is there |was there |do you need )?anything else( (i|we) can (help|do)[^.?!]{0,24}| you need[^.?!]{0,12}| you'd like[^.?!]{0,24})?[.?!]*$/i.test(tail);
}

function looksAsking(text) {
  if (text.includes('```')) return false;
  const plain = Work.plainOf(text).trim();
  if (plain.length > 700 || plain.includes('\t')) return false;
  const lines = plain.split('\n').map(s => s.trim()).filter(s => s && !/복사하고 끝내기|Copy and finish|끝내시면 됩니다|finish it below this answer/i.test(s));
  const end = lines[lines.length - 1] || '';
  if (/더 (필요|도와|궁금)|수정|고칠|바꿀|괜찮|있으면|있으시면|anything else|if you|like me to|want me to/i.test(end)) return false;
  return /[?？]["')\]]*$/.test(end)
    || /(알려|말씀해|붙여|보내|적어|골라)\s*주(세요|십시오|시겠어요|시면[^.]*)\s*[.!]?$/.test(end)
    || /\b(please (send|paste|share|tell|give|provide)|let me know (which|what|who|when|where|how)|(could|can) you (send|paste|share|tell|give|provide))\b/i.test(end);
}

function waitBox(li, c, node, msg) {
  li.append(el('p', { class: 'fin-h' }, t('다음 차례가 남아 있습니다.')));
  if (Split.waiting(c) === 'paused') {
    const why = Split.why(c), at = Split.stoppedAt(c);
    if (why) li.append(el('p', { class: 'aask', dir: 'auto' }, why));
    if (at != null && at !== node && nodeById.has(at)) {
      const open = el('button', { type: 'button', class: 'primary' }, t('멈춘 대화 열기({name})', { name: Split.nameOf(at) }));
      open.addEventListener('click', () => { openChat(at); showCard(c.number); });
      li.append(el('div', { class: 'fin-row' }, open), msg);
      return;
    }
    const go = el('button', { type: 'button', class: 'primary' }, t('이어서'));
    const end = el('button', { type: 'button', class: 'link' }, t('그냥 끝내기'));
    go.addEventListener('click', () => { go.disabled = end.disabled = true; Split.resume(c); });
    end.addEventListener('click', () => finishCard(c, node, answer.ledger, null, end.closest('li.finish'), msg, [go, end]));
    li.append(el('div', { class: 'fin-row' }, go, end));
  }
  li.append(msg);
}

function addProposed(li, c, msg) {
  const proposed = (c.proposed || []).filter(x => typeof x === 'string' && x.trim());
  if ((c.conditions || []).length || !proposed.length || c.state !== '대기') return;
  const take = el('button', { type: 'button', id: 'fin-take' }, t('이 조건으로 진행'));
  const fix = el('button', { type: 'button' }, t('고쳐서 받기'));
  fix.addEventListener('click', openCondFix);
  take.addEventListener('click', () => takeConditions(c, proposed, [take, fix], msg));
  li.append(el('details', { class: 'fin-more' }, el('summary', {}, t('완료 조건으로 꼼꼼히 확인하기')),
    el('p', { class: 'fin-sub' }, t('누르면 이 조건을 받고 에이전트에게 조건대로 확인해 달라고 보냅니다.')),
    el('ul', { class: 'fin-cond' }, ...proposed.map(x => el('li', {}, x))),
    el('div', { class: 'fin-row' }, take, fix)));
}

function finishBox(li, c, node, kind, msg) {
  const { drafts, whole } = answerPick(answer);
  const ledger = answer.ledger;
  const st = fillState(node, ledger);
  const filled = s => fillBlanks(s, st.values);
  const all = drafts.join('\n\n');
  const quiet = (label, run) => {
    const b = el('button', { type: 'button', class: 'link' }, label);
    b.addEventListener('click', run);
    return b;
  };
  if (kind === 'closed') {
    li.append(el('p', { class: 'fin-h' }, icon('i-done'), ' ', t('이 카드는 끝났습니다(완료). 글은 이 대화와 카드에 남아 있습니다.')),
      el('div', { class: 'fin-row' },
        drafts.length ? Work.copyButton(t('글 다시 복사'), () => filled(all)) : null,
        quiet(t('이어서 새 카드로'), () => followCard(c, filled(all)))),
      ...st.notes.map(x => el('p', { class: 'fin-sub' }, x)), msg);
    const done = leftOf(c);
    if (done && (done.late || []).length) li.append(lateBox(c, done.late));
    if (codeWaits(done)) li.append(handInBox(c, done));
    return;
  }
  const short = shortAnswer(answer) || runLeft(answer, c);
  if (short) {
    const more = moreButton(short);
    const end = quiet(t('그냥 끝내기'), () => finishCard(c, node, ledger, null, end.closest('li.finish'), msg, [more, end]));
    end.disabled = !!answer.reading;
    li.append(el('p', { class: 'fin-h' }, short.say), el('div', { class: 'fin-row' }, more, end), msg);
    addProposed(li, c, msg);
    return;
  }
  const fixer = kind === 'finish' && typeof Split !== 'undefined' ? Split.reviseBox(c) : null;
  if (waitsReply(answer)) {
    const pass = fixer && Split.checking(node) ? el('button', { type: 'button', class: 'primary' }, t('만든 사람에게 고쳐 달라고 하기')) : null;
    if (pass) pass.addEventListener('click', () => {
      const mine = [...$('log').querySelectorAll(':scope > li.me')].pop();
      pass.hidden = true;
      fixer.openWith(mine ? mine.querySelector('.text').textContent.trim() : '');
    });
    const reply = el('button', { type: 'button', class: (pass ? '' : 'primary ') + 'fin-reply' }, t('답하기'));
    reply.addEventListener('click', () => $('chat-input').focus());
    const end = quiet(t('그냥 끝내기'), () => finishCard(c, node, ledger, null, end.closest('li.finish'), msg, [reply, end]));
    end.disabled = !!answer.reading;
    const earlier = answer.before && answer.before.length
      ? quiet(t('앞의 글을 복사하고 끝내기'), () => finishCard(c, node, ledger, answer.before.join('\n\n'), earlier.closest('li.finish'), msg, [reply, end, earlier]))
      : null;
    if (earlier) earlier.disabled = !!answer.reading;
    li.append(el('p', { class: 'fin-h' }, t('답을 기다리고 있습니다. 아래 칸에 답을 적어 보내십시오.')),
      el('div', { class: 'fin-row' }, pass, reply, end, earlier), ...[pass && fixer, msg].filter(Boolean));
    addProposed(li, c, msg);
    return;
  }
  const blanks = drafts.some(d => blankList(d).length);
  const left = leftOf(c);
  const buttons = [];
  const primary = (label, text, quietly, choice) => {
    const b = el('button', { type: 'button', class: quietly ? 'fin-go' : 'primary fin-go' }, icon('i-done'), label);
    b.disabled = !!answer.reading || !left;
    b.addEventListener('keydown', ev => { if (ev.repeat) ev.preventDefault(); });
    b.addEventListener('click', () => {
      const now = typeof text === 'function' ? text() : text;
      finishCard(c, node, ledger, now == null ? null : filled(now), b.closest('li.finish'), msg, buttons,
        now == null ? [] : fillPicks(now, st), choice);
    });
    buttons.push(b);
    return b;
  };
  const row = el('div', { class: 'fin-row' });
  const more = quiet(t('고쳐 달라고 하기'), () => fixer ? fixer.openWith('') : $('chat-input').focus());
  li.append(el('p', { class: 'fin-h' }, t('결과가 괜찮으면 여기서 끝내십시오. {name}님이 확인한 것으로 적힙니다.', { name: myName() || t('내') })));
  if (blanks && !answer.reading) li.append(fillBox(drafts, node, ledger));
  if (codeWaits(left)) li.append(el('p', { class: 'fin-h' }, t('이 일에서 바꾼 것은 아직 회사 자료에 들어가지 않았습니다. 여기서 끝내도 회사 자료는 바뀌지 않습니다.')));
  if (left && (left.files.length || left.why)) {
    li.append(...leftNote(left));
    const text = drafts.length ? () => fillText(drafts, st) : null;
    if (left.files.length) {
      li.append(choiceRow(primary(t('저장하고 끝내기'), text, false, { commit: true, files: left.files }),
        t('남은 파일을 이 일의 작업 폴더에 저장해 둡니다. 나중에 회사 자료에 넣을 때 함께 갑니다.')));
    }
    li.append(choiceRow(primary(t('저장 없이 끝내기'), text, true, { commit: false }),
      t('남은 파일은 그대로 둡니다. 회사 자료에 넣을 때 빠집니다.')),
    choiceRow(more, t('끝내지 않고 대화에서 더 고칩니다.')));
  } else if (codeWaits(left) && (whole || !drafts.length)) {
    row.append(primary(t('끝내기'), null), more);
    li.append(row);
  } else if (drafts.length > 1 && blanks) {
    row.append(primary(t('복사하고 끝내기'), () => fillText(drafts, st)), more);
    li.append(row);
  } else if (drafts.length > 1) {
    const pick = el('div', { class: 'fin-pick', hidden: true }, el('p', { class: 'fin-sub' }, t('어느 글을 복사할까요?')),
      ...drafts.map((d, i) => primary(t('{n}번 글: {head}', { n: i + 1, head: [...d.split('\n')[0]].slice(0, 24).join('') }), d, true)),
      primary(t('모두 복사하고 끝내기'), all));
    const go = el('button', { type: 'button', class: 'primary fin-go' }, icon('i-done'), t('복사하고 끝내기'));
    go.disabled = !!answer.reading || !left;
    go.addEventListener('click', () => { pick.hidden = false; go.hidden = true; pick.lastElementChild.scrollIntoView({ block: 'center' }); pick.querySelector('button').focus({ preventScroll: true }); });
    row.append(go, more);
    li.append(row, pick);
  } else {
    const label = !drafts.length ? t('받고 끝내기') : whole ? t('답 전체를 복사하고 끝내기') : t('복사하고 끝내기');
    row.append(primary(label, drafts.length ? drafts[0] : null), more);
    li.append(row);
  }
  li.append(...[fixer, msg].filter(Boolean));
  addProposed(li, c, msg);
  const conds = c.conditions || [];
  if (conds.length) {
    li.append(el('details', { class: 'fin-more' }, el('summary', {}, t('체크된 완료 조건 {n}개 보기', { n: conds.length })),
      el('ul', { class: 'fin-cond' }, ...conds.map(x => el('li', {}, x.text)))));
  }
}

function sendAsPerson(text) {
  if (chatNode == null || sending.has(chatNode) || running.has(chatNode)) return;
  const input = $('chat-input');
  const draft = input.value;
  input.value = text;
  send();
  input.value = draft;
}

function stopWhy(outcome, text) {
  const o = String(outcome || '');
  const s = String(text || '');
  const gone = s.match(/DENDRA_(CLAUDE|CODEX)\b/);
  if (gone) return { say: t('이 PC에 {name}가 없습니다. 설치한 뒤 다시 보내 주세요.', { name: gone[1] === 'CODEX' ? 'Codex' : 'Claude Code' }), ready: t('설치하러 가기') };
  if (/budget/i.test(o)) return { say: t('정해 둔 비용 한도에 닿아 멈췄습니다. 이어서 하면 이 창에서 한도 없이 마저 합니다.'), go: true };
  if (/max_turns/i.test(o)) return { say: t('정해 둔 횟수만큼 하고 멈췄습니다.'), go: true };
  if (!/api_error|model_error/i.test(o)) return null;
  if (/rate.?limit|usage limit|limit reached|429/i.test(s)) return { say: t('AI 사용 한도에 닿아 멈췄습니다. 한도가 풀린 뒤 다시 보내 주세요.') };
  if (/overloaded|529|50[023]|internal server|timed? ?out|network|ECONN|fetch failed/i.test(s)) return { say: t('AI 서비스가 지금 응답하지 못했습니다(붐비거나 연결이 끊겼습니다). 잠시 뒤 다시 보내 주세요.') };
  if (/401|403|authenticat|unauthorized|log ?in|api key|oauth/i.test(s)) return { say: t('AI 로그인이 풀렸거나 권한이 없습니다. 로그인한 뒤 다시 보내 주세요.'), ready: t('로그인하러 가기') };
  if (/model/i.test(s)) return { say: t('고른 AI 모델을 쓸 수 없습니다. 모델 이름과 계정의 사용 권한을 확인한 뒤 다시 보내 주세요.') };
  return { say: t('AI 서비스에서 오류가 돌아와 멈췄습니다.') };
}

function errorItem(outcome, text, again, at) {
  const why = stopWhy(outcome, text);
  if (!why) return logItem('err', text || t('오류로 끝났습니다.'), at);
  const li = logItem('err', why.say, at);
  if (again != null) {
    const b = el('button', { type: 'button', class: why.ready ? 'stop-next' : 'primary stop-next' }, why.go ? t('이어서 하기') : t('다시 보내기'));
    b.addEventListener('click', () => { b.disabled = true; sendAsPerson(why.go ? t('멈춘 데서 이어서 해 주세요.') : again); });
    const sign = why.ready ? el('button', { type: 'button', class: 'primary' }, why.ready) : null;
    if (sign) sign.addEventListener('click', () => { if ($('setup').hidden) $('setup-open').click(); loadSetup(true); });
    li.append(el('div', { class: 'actions' }, ...(sign ? [sign] : []), b));
  }
  if (text) li.append(whyDetails(text));
  return li;
}

const TAKE_TEXT = t('받은 완료 조건으로 진행해 주세요. 이 대화에서 이미 확인한 것은 다시 열지 말고, 채운 조건만 체크한 뒤 모두 채웠으면 검토로 옮겨 주세요.');

async function takeConditions(c, proposed, buttons, msg) {
  const node = workNode(c);
  for (const b of buttons) b.disabled = true;
  if (msg) setMsg(msg, t('조건을 받는 중입니다.'));
  try {
    const v = await post('/api/card/edit', { number: c.number, conditions: proposed, seen_conditions: c.conditions.map(x => x.text) });
    if (v.type === 'card_clash') {
      await loadCards();
      await redrawCard(c.number);
      toast(t('그사이 바뀌었습니다. 지금 완료 조건을 확인하십시오.'), 'note');
      return;
    }
    const done = $('log').querySelector(':scope > li.finish');
    if (done) done.remove();
    await loadCards();
    await redrawCard(c.number);
    toastChange(v);
    if (node != null && chatNode === node && !sending.has(node) && !running.has(node)) {
      const input = $('chat-input');
      const draft = input.value;
      input.value = TAKE_TEXT;
      send();
      input.value = draft;
    }
  } catch (e) {
    for (const b of buttons) b.disabled = false;
    if (msg) setMsg(msg, '');
    if (!(e instanceof Reopen)) toast(t('고치지 못했습니다: {why}', { why: e.message }), true);
  }
}

function openCondFix() {
  if ($('cols').classList.contains('right-closed')) $('toggle-right').click();
  const fix = $('cond-fix');
  if (fix) { fix.scrollIntoView({ block: 'nearest' }); fix.click(); }
}

function showFinish(li, before) {
  const m = $('midscroll');
  const near = m.scrollHeight - m.scrollTop - m.clientHeight < 240;
  if (before) $('log').insertBefore(li, before);
  else $('log').append(li);
  if (near) toEnd();
}

function undoneItem(v) {
  const li = logItem('note undone', t('창이 닫혀 있어 허락을 받지 못해 하지 못한 일이 있습니다({names}).', { names: v.tools.join(', ') }));
  const b = el('button', { type: 'button', class: 'primary stop-next' }, t('이어서 하기'));
  b.addEventListener('click', () => sendAsPerson(t('아까 허락을 받지 못해 하지 못한 일을 이어서 해 주세요.')));
  li.append(el('div', { class: 'actions' }, b));
  return li;
}

function syncUndone() {
  const c = cardByNode.get(chatNode) || reviewOf.get(chatNode);
  const off = running.has(chatNode) || sending.has(chatNode) || !!(c && CLOSED.has(c.state));
  for (const x of $('log').querySelectorAll(':scope > li.undone')) x.hidden = off;
}

function renderFinish() {
  syncUndone();
  const log = $('log');
  const old = log.querySelector(':scope > li.finish');
  const c = cardData;
  const node = chatNode;
  const kind = finishKind(c, node);
  renderShort(c, node, kind);
  const side = $('cond-take');
  if (side) side.classList.toggle('primary', kind !== 'finish');
  if (!kind) { if (old) old.remove(); return; }
  const answered = kind === 'finish' || kind === 'closed';
  const key = JSON.stringify([c.number, kind, (c.conditions || []).map(x => [x.text, !!x.checked]),
    answered ? [answer.ledger, !!answer.reading, answerDrafts(answer), waitsReply(answer), c.proposed || []] : 0,
    kind === 'wait' ? [Split.waiting(c), Split.why(c), Split.stoppedAt(c)] : 0,
    leftOf(c), answered ? fillState(node, answer.ledger).notes : 0, answered ? (runLeft(answer, c) || {}).label : 0]);
  if (old && old.dataset.card === key) { while (old.nextSibling) log.insertBefore(old.nextSibling, old); return; }
  const keep = old && kind === 'finish' ? old.querySelector(':scope > .fin-fill') : null;
  if (old && !keep) old.remove();
  const msg = el('p', { class: 'msg', 'aria-live': 'polite' });
  const li = el('li', { class: 'finish', 'data-card': key });
  if (answered) {
    finishBox(li, c, node, kind, msg);
    if (keep) {
      const fresh = li.querySelector(':scope > .fin-fill');
      if (answer.reading || (fresh && fresh.dataset.sig === keep.dataset.sig)) {
        for (const x of [...old.children]) if (x !== keep) x.remove();
        const parts = [...li.children];
        const at = fresh ? parts.indexOf(fresh) : parts.findIndex(x => x.classList.contains('fin-row'));
        keep.before(...parts.slice(0, at));
        keep.after(...parts.slice(fresh ? at + 1 : at));
        old.dataset.card = key;
        keep.hints();
        while (old.nextSibling) log.insertBefore(old.nextSibling, old);
        return;
      }
      old.remove();
    }
    showFinish(li);
    fillRefocus(li);
    return;
  }
  if (kind === 'stale') {
    li.append(el('p', { class: 'fin-h' }, t('다른 차례의 대화에 더 새 답이 있습니다. 끝내기는 그 대화에서 하십시오.')));
    showFinish(li);
    return;
  }
  if (kind === 'wait') {
    waitBox(li, c, node, msg);
    showFinish(li);
    return;
  }
  if (kind === 'take') {
    const proposed = (c.proposed || []).filter(x => typeof x === 'string' && x.trim());
    const go = el('button', { type: 'button', class: 'primary', id: 'fin-take' }, t('이 조건으로 진행'));
    const fix = el('button', { type: 'button' }, t('고쳐서 받기'));
    fix.addEventListener('click', openCondFix);
    go.addEventListener('click', () => takeConditions(c, proposed, [go, fix], msg));
    li.append(
      el('p', { class: 'fin-h' }, t('에이전트가 완료 조건을 제안했습니다. 누르면 이 조건을 받고 에이전트에게 조건대로 확인해 달라고 보냅니다.')),
      el('ul', { class: 'fin-cond' }, ...proposed.map(x => el('li', {}, x))),
      el('div', { class: 'fin-row' }, go, fix), msg);
    showFinish(li);
    return;
  }
  const [lab, input] = nameField('fin-by', t('확인한 사람(이 카드를 일한 사람이 아닌 사람)'), true, true);
  const go = el('button', { type: 'button', class: 'primary' }, icon('i-done'), moveTo('완료'));
  const left = kind === 'confirm'
    ? (c.conditions || []).map((x, i) => ({ text: x.text, index: i + 1, checked: x.checked })).filter(x => !x.checked)
    : [];
  const boxes = left.map((x, i) => {
    const id = 'fin-left-' + i;
    const box = el('input', { type: 'checkbox', id });
    return { x, box, row: el('li', {}, box, el('label', { for: id }, x.text)) };
  });
  const ready = () => { go.disabled = boxes.some(b => !b.box.checked); };
  for (const b of boxes) b.box.addEventListener('change', () => { setMsg(msg, ''); ready(); });
  ready();
  const left2 = leftOf(c);
  const dirty = !!left2 && (left2.files.length > 0 || !!left2.why);
  let choice = null;
  const keepOut = dirty ? el('button', { type: 'button' }, t('저장 없이 끝내기')) : null;
  if (dirty) {
    go.textContent = t('저장하고 끝내기');
    go.hidden = !left2.files.length;
    keepOut.addEventListener('click', () => { choice = { commit: false }; go.click(); });
  }
  const goReady = () => { go.disabled = !left2 || boxes.some(b => !b.box.checked); if (keepOut) keepOut.disabled = go.disabled; };
  for (const b of boxes) b.box.addEventListener('change', goReady);
  goReady();
  li.append(
    ...(codeWaits(left2) ? [el('p', { class: 'fin-h' }, t('이 일에서 바꾼 것은 아직 회사 자료에 들어가지 않았습니다. 여기서 끝내도 회사 자료는 바뀌지 않습니다.'))] : []),
    ...(dirty ? leftNote(left2) : []),
    el('p', { class: 'fin-h' }, kind !== 'confirm'
      ? t('결과를 확인했으면 이 카드를 완료로 옮기십시오.')
      : left.length
        ? t('아래 조건은 아직 체크되지 않았습니다. 줄마다 확인해 체크한 뒤 누르십시오. 체크한 줄을 확인한 사람 이름으로 체크하고 완료로 옮깁니다(검토를 거쳐 기록에 남습니다).')
        : t('완료 조건이 모두 체크됐습니다. 결과를 확인했으면 완료로 옮기십시오(검토를 거쳐 기록에 남습니다).')),
    ...(boxes.length ? [el('ul', { class: 'fin-cond fin-left' }, ...boxes.map(b => b.row))] : []),
    el('div', { class: 'fin-row' }, el('span', { class: 'fin-f' }, lab, input), go, keepOut), msg);
  input.addEventListener('input', () => setMsg(msg, ''));
  go.addEventListener('click', async () => {
    const pick = choice || (dirty ? { commit: true, files: left2.files } : null);
    choice = null;
    const by = input.value.trim();
    if (!by) { setMsg(msg, t('빈 칸을 채우십시오.'), true); input.focus(); return; }
    if (boxes.some(b => !b.box.checked)) { setMsg(msg, t('남은 조건을 줄마다 확인해 체크하십시오.'), true); return; }
    const refused = personRefusal(by, c.workers);
    if (refused) {
      setMsg(msg, refused, true);
      input.focus();
      return;
    }
    localStorage.setItem('dendra.name', by);
    go.disabled = true;
    input.disabled = true;
    for (const b of boxes) b.box.disabled = true;
    setMsg(msg, t('옮기는 중입니다. 마무리하는 데 몇 초 걸릴 수 있습니다.'));
    const done = [];
    try {
      if (boxes.length) {
        const now = (await api('/api/card?n=' + encodeURIComponent(c.number))).card;
        const moved = boxes.find(b => {
          const cur = (now.conditions || [])[b.x.index - 1];
          return !cur || cur.text.trim() !== b.x.text.trim() || cur.checked;
        });
        if (moved) throw new Error(t('그 사이 완료 조건이 바뀌었습니다. 아무것도 체크하지 않았습니다. 다시 읽은 조건을 확인하십시오.'));
      }
      for (const b of boxes) {
        await post('/api/card/check', { number: c.number, index: b.x.index, undo: false, text: b.x.text, by });
        done.push(b);
      }
      done.length = 0;
      if (kind === 'confirm') await post('/api/card/move', { number: c.number, to: '검토' });
      const v = await post('/api/card/move', pick ? { number: c.number, to: '완료', by, left: pick } : { number: c.number, to: '완료', by });
      li.remove();
      await loadCards();
      await redrawCard(c.number);
      toastChange(v);
    } catch (e) {
      for (const b of done.reverse()) {
        try {
          await post('/api/card/check', { number: c.number, index: b.x.index, undo: true, text: b.x.text });
        } catch (e2) {  }
      }
      go.disabled = false;
      input.disabled = false;
      for (const b of boxes) b.box.disabled = false;
      setMsg(msg, '');
      lefts.delete(leftKey(c));
      if (!(e instanceof Reopen)) toast(t('옮기지 못했습니다: {why}', { why: e.message }), true);
      loadCards().then(() => redrawCard(c.number));
    }
  });
  showFinish(li);
}

function reviewRoleName(role) {
  return String(role || '').replace(/\s*\([^()]*\)$/, '') || role;
}

function clashName(dir, plain) {
  return dir && roleClash.has(dir) ? roleName(dir) : plain;
}

function reviewLine(v, closed) {
  if (v.check === true) return t('이 검토 대화는 {role} 역할로 완료 조건을 확인할 수 있습니다', { role: clashName(v.dir, v.role) });
  if (v.role === t('맡은 역할 없음')) {
    return closed
      ? t('닫힌 카드라 이 검토 대화는 읽기만 합니다. 판정 기록은 검토 중에만 남깁니다')
      : t('이 검토 대화는 조건을 읽고 판정해 기록에 남깁니다. 체크 표시는 사람이 합니다');
  }
  return t('이 검토 대화는 지금 완료 조건에 체크 표시를 할 수 없습니다: {why}', { why: v.why });
}

function reviewTip(v) {
  const may = v.check === true ? t('지금 완료 조건 체크 가능') : t('지금 완료 조건 체크 불가');
  return t('노드 {node} · {role} · {may}({why})', { node: v.node, role: v.role, may, why: v.why });
}

function reviewRoleOf(roles, made) {
  const found = roles.filter(v => v.file && v.role !== made && !NOT_CARD_ROLES.has(v.role) && /검토|리뷰|review/i.test(v.role + ' ' + (v.title || '')));
  return found.length === 1 ? found[0].role : '';
}

function drawChatPick() {
  const box = $('chat-pick');
  const c = cardData;
  const reviewers = (c && c.reviewers) || [];
  const works = c ? workNodes(c) : [];
  const show = !!c && chatNode != null && cardOwns(c, chatNode) && works.length > 0 && (reviewers.length > 0 || works.length > 1);
  box.hidden = !show;
  if (!show) { box.replaceChildren(); delete box.dataset.key; return; }
  const rv = reviewers.includes(chatNode) ? chatNode : reviewers[reviewers.length - 1];
  const shown = Split.chats(c, works, chatNode);
  const key = JSON.stringify([c.number, chatNode, shown.map(n => Split.nameOf(n) || n), rv]);
  if (box.dataset.key === key) return;
  box.dataset.key = key;
  const pick = (label, id) => {
    const b = el('button', { type: 'button', 'aria-pressed': String(chatNode === id) }, label);
    b.addEventListener('click', () => { if (chatNode !== id) { openChat(id); showCard(c.number); } });
    return b;
  };
  box.replaceChildren(el('div', { class: 'seg chatpick', role: 'group', 'aria-label': t('대화 고르기') },
    ...shown.map(n => pick(Split.nameOf(n) || (shown.length > 1 ? t('작업') + ' · ' + (providerOf(n) || n) : t('작업')), n)),
    rv != null ? pick(stateName('검토'), rv) : null));
}

const SEEN_LINE = /^(?:- )?\S+: (?:사람이 확인함|Checked by a person): (.*)$/;
const seenDrafts = new Map();
function seenSection(c) {
  if (c.state === '취소' || c.state === '종료' || c.node_id == null) return null;
  const last = (c.log || []).map(l => SEEN_LINE.exec(l)).filter(Boolean).pop();
  const input = el('input', { type: 'text', id: 'seen-text', maxlength: '200', placeholder: t('예: 시험 18개 통과'), 'aria-label': t('내가 확인한 것') });
  input.value = seenDrafts.get(c.number) || '';
  input.addEventListener('input', () => seenDrafts.set(c.number, input.value));
  const b = el('button', { type: 'button', id: 'seen-save' }, t('남기기'));
  const msg = el('p', { class: 'msg', 'aria-live': 'polite' });
  const send = async () => {
    const text = input.value.trim();
    if (!text) { setMsg(msg, t('확인한 것을 한 줄 적으십시오.'), true); return; }
    b.disabled = true;
    try {
      const v = await post('/api/card/seen', { number: c.number, text });
      seenDrafts.delete(c.number);
      toastChange(v);
      await loadCards();
      await redrawCard(c.number);
    } catch (e) {
      b.disabled = false;
      if (!(e instanceof Reopen)) setMsg(msg, t('남기지 못했습니다: {why}', { why: webText(e.message) }), true);
    }
  };
  b.addEventListener('click', send);
  input.addEventListener('keydown', e => { if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); send(); } });
  return el('section', { class: 'seensec', 'aria-label': t('내가 확인한 것') },
    el('h2', { class: 'gh' }, t('내가 확인한 것')),
    el('div', { class: 'grp pad' },
      last ? el('p', { class: 'muted' }, last[1]) : null,
      el('div', { class: 'seen-row' }, input, b), msg));
}

function reviewButton(c) {
  const pick = el('select', { 'aria-label': t('검토 대화가 맡을 역할'), title: t('검토 대화는 역할과 상관없이 읽기만입니다. 팀장급이나 기본 역할을 맡으면 완료 조건도 체크합니다.') },
    el('option', { value: '' }, t('역할 없음(체크 안 함)')));
  const hint = el('span', { class: 'rphint' });
  const ranks = new Map();
  const showRank = () => {
    const r = ranks.get(pick.value);
    hint.textContent = pick.value && r ? t('급: {rank}', { rank: r }) : '';
    hint.hidden = !hint.textContent;
  };
  pick.addEventListener('change', showRank);
  api('/api/roles').then(r => {
    for (const v of r.roles || []) {
      if (!v.file) continue;
      const rank = v.rank || t('팀원');
      ranks.set(v.role, rank);
      pick.append(el('option', { value: v.role, title: rank }, roleName(v.role)));
    }
    const only = reviewRoleOf(r.roles || [], c.role);
    if (only && !pick.value) pick.value = only;
    showRank();
  }).catch(() => {});
  showRank();
  const b = el('button', { type: 'button', title: t('작업 대화와 따로 새 대화를 엽니다(갈라 쓰지 않음). 아직 일을 시키지는 않습니다.') },
    icon('i-eye'), t('검토 대화 열기'));
  b.addEventListener('click', async () => {
    b.disabled = true;
    waitCardNode();
    try {
      const body = { number: c.number };
      if (pick.value) body.role = pick.value;
      const v = await post('/api/card/review', body);
      await loadTree();
      await loadCards();
      cardNodeWait = null;
      if (currentCard !== c.number) { toastChange(v); return; }
      openChat(v.node.id);
      await showCard(c.number);
      toastChange(v);
      $('chat-input').focus();
    } catch (e) {
      cardNodeWait = null;
      renderTree();
      b.disabled = false;
      toast(t('검토 대화를 열지 못했습니다: {why}', { why: e.message }), true);
    }
  });
  return el('span', { class: 'reviewpick' }, pick, hint, b);
}


let roleList = null;

async function loadRoles() {
  try {
    const r = await api('/api/roles');
    roleList = (r.roles || []).filter(v => v.file);
    setRoleNames(roleList);
    renderHead();
  } catch (e) {
    if (!roleList) roleList = [];
  }
  return roleList;
}

function roleShort(v) {
  const g = v.effective || {};
  const on = [t('읽기')];
  if (g.write) on.push(t('작업 폴더 쓰기'));
  if (g.run) on.push(t('명령 실행'));
  if (g.outbound) on.push(t('밖으로 보내기'));
  return on.join(', ');
}

const BASE_ROLE = { curator: t('폴폴 · 지식 정리'), hr: t('두리 · 팀 꾸리기'), secretary: t('몽글 · 비서') };
const BASE_WORDS = [t('몽글'), t('폴폴'), t('두리'), t('비서'), t('큐레이터'), t('지식 정리'), t('팀 꾸리기')];
let roleShown = new Map();
let roleClash = new Set();

function nameKey(s) {
  return String(s).trim().replace(/\s+/g, ' ').toLowerCase();
}

function setRoleNames(list) {
  const plain = v => BASE_ROLE[v.role] || v.title || v.role;
  const reserved = new Set([...Object.values(BASE_ROLE), ...BASE_WORDS, t('역할 없음'), t('역할 없음(읽기와 작업 폴더 쓰기)'), t('검토 세션'), t('에이전트')].map(nameKey));
  for (const v of list) if (BASE_ROLE[v.role] && v.title) reserved.add(nameKey(v.title));
  const count = new Map();
  for (const v of list) {
    const k = nameKey(plain(v));
    count.set(k, (count.get(k) || 0) + 1);
  }
  roleShown = new Map();
  roleClash = new Set();
  for (const v of list) {
    const p = plain(v);
    const k = nameKey(p);
    const own = BASE_ROLE[v.role] || p === v.role;
    const tail = / \(([^()]*)\)$/.exec(p);
    const lookalike = !!tail && list.some(o => o.role !== v.role && nameKey(o.role) === nameKey(tail[1]));
    const clash = !own && (lookalike || count.get(k) > 1 || reserved.has(k) || list.some(o => o.role !== v.role && nameKey(o.role) === k));
    if (clash) roleClash.add(v.role);
    roleShown.set(v.role, clash ? p + ' (' + v.role + ')' : p);
  }
  for (let round = 0; round <= list.length; round++) {
    const seen = new Map();
    for (const v of list) {
      const k = nameKey(roleName(v.role));
      seen.set(k, (seen.get(k) || 0) + 1);
    }
    const again = list.filter(v => !BASE_ROLE[v.role] && seen.get(nameKey(roleName(v.role))) > 1);
    if (!again.length) break;
    for (const v of again) {
      if (roleClash.has(v.role) && roleName(v.role).endsWith(' (' + v.role + ')')) continue;
      roleClash.add(v.role);
      roleShown.set(v.role, roleName(v.role) + ' (' + v.role + ')');
    }
  }
}

function roleName(id) {
  if (BASE_ROLE[id]) return BASE_ROLE[id];
  return roleShown.get(id) || id;
}

function roleBit(id) {
  const name = roleName(id);
  const tail = roleClash.has(id) ? ' (' + id + ')' : '';
  if (!tail || !name.endsWith(tail)) return el('span', { class: 'rname', dir: 'auto', title: name }, el('span', { class: 'rname-t' }, name));
  return el('span', { class: 'rname', dir: 'auto', title: name }, el('span', { class: 'rname-t' }, name.slice(0, -tail.length)), el('span', { class: 'rname-d' }, tail));
}
const NOT_CARD_ROLES = new Set(['curator', 'hr']);

function fillRoleOptions(sel, list, cur, short) {
  sel.replaceChildren(el('option', { value: '', title: t('역할 없음(읽기와 작업 폴더 쓰기)') }, short ? t('역할 없음') : t('역할 없음(읽기와 작업 폴더 쓰기)')));
  const shown = list.filter(v => !NOT_CARD_ROLES.has(v.role) || v.role === cur);
  for (const v of shown) sel.append(el('option', { value: v.role, title: roleShort(v) }, short ? roleName(v.role) : roleName(v.role) + ' · ' + roleShort(v)));
  if (cur && !shown.some(v => v.role === cur)) sel.append(el('option', { value: cur }, roleName(cur)));
  sel.value = cur || '';
}

function fillRoles(sel, cur, short) {
  sel.dataset.roles = short ? 'short' : 'long';
  fillRoleOptions(sel, roleList || [], cur, short);
  loadRoles().then(list => fillRoleOptions(sel, list, cur, short));
}

async function refreshRolePickers() {
  const list = await loadRoles();
  for (const sel of document.querySelectorAll('select[data-roles]')) {
    if (sel.disabled) continue;
    fillRoleOptions(sel, list, sel.value, sel.dataset.roles === 'short');
  }
}

function rolePicker(cur) {
  const sel = el('select', { class: 'rolepick' });
  fillRoles(sel, cur, true);
  return sel;
}

async function loadServices() {
  try {
    const v = await api('/api/services');
    $('nc-svc-list').replaceChildren(...(v.services || []).map(s => el('option', { value: s.name }, s.name)));
    return (v.services || []).map(s => s.name);
  } catch (e) {
    return null;
  }
}

function pathField(input, purpose, company) {
  const box = el('div', { class: 'pathpick' });
  if (input.parentNode) input.replaceWith(box);
  const msg = el('p', { class: 'msg', 'aria-live': 'polite' });
  const b = el('button', { type: 'button', class: 'pick' }, t('폴더 고르기…'));
  b.addEventListener('click', async () => {
    b.disabled = true;
    setMsg(msg, t('폴더 고르기 창을 열었습니다. 폴더를 고르고 "확인"을 누르십시오. 창이 보이지 않으면 작업 표시줄을 보십시오.'));
    try {
      const v = await post('/api/folder/pick', { purpose, start: input.value.trim() || null });
      if (!v.path) { setMsg(msg, ''); return; }
      let path = v.path;
      let note = '';
      if (purpose === 'new' && v.empty === false) {
        const sep = path.includes('\\') ? '\\' : '/';
        path = path.replace(/[\\/]+$/, '') + sep + t('{name} 지식 저장소', { name: folderName(company ? company() : '') });
        note = t('고른 폴더에 이미 파일이 있어 그 안에 새 폴더를 만들도록 적었습니다. 이름은 고쳐도 됩니다.');
      }
      input.value = path;
      input.dispatchEvent(new Event('input', { bubbles: true }));
      setMsg(msg, note);
      input.focus();
    } catch (e) {
      if (!(e instanceof Reopen)) setMsg(msg, t('폴더 고르기 창을 띄우지 못했습니다: {why}', { why: webText(e.message) }), true);
    } finally {
      b.disabled = false;
    }
  });
  box.append(el('div', { class: 'pathrow' }, input, b), msg);
  return box;
}

function folderName(company) {
  return String(company).replace(/[<>:"/\\|?*\u0000-\u001f]/g, ' ').split(/\s+/).filter(Boolean).join(' ').slice(0, 60).replace(/^[.\s]+|[.\s]+$/g, '') || t('회사');
}

function serviceForm() {
  const box = $('nc-svc-new');
  const msg = $('nc-svc-msg');
  pathField($('nc-svc-repo'), 'repo');
  $('nc-svc-add').addEventListener('click', () => {
    box.hidden = !box.hidden;
    $('nc-svc-add').setAttribute('aria-expanded', String(!box.hidden));
    if (!box.hidden) {
      $('nc-svc-name').value = $('nc-svc').value;
      setMsg(msg, '');
      $('nc-svc-name').focus();
    }
  });
  const save = $('nc-svc-save');
  save.addEventListener('click', async () => {
    const name = $('nc-svc-name').value.trim();
    const repo = $('nc-svc-repo').value.trim();
    if (!name || !repo) { setMsg(msg, t('서비스 이름과 폴더를 모두 적으십시오.'), true); return; }
    save.disabled = true;
    try {
      const v = await post('/api/service/add', { name, repo });
      $('nc-svc').value = name;
      box.hidden = true;
      $('nc-svc-add').setAttribute('aria-expanded', 'false');
      $('nc-svc-repo').value = '';
      setMsg(msg, '');
      toast([t('서비스를 등록했습니다: {name}', { name })].concat((v.notices || []).map(n => t('알림: {text}', { text: n }))).join('\n'));
      loadServices();
    } catch (e) {
      if (!(e instanceof Reopen)) setMsg(msg, t('등록하지 못했습니다: {why}', { why: webText(e.message) }), true);
    } finally {
      save.disabled = false;
    }
  });
}


const MD_INLINE = /\*\*(?=\S)([\s\S]*?\S)\*\*|\*(?=[^\s*])([^*\n]*?[^\s*])\*(?!\*)|\[([^\[\]\n]+)\]\(((?:[^()\[\]\s]|\([^()\[\]\s]*\))+)\)/g;

function mdSafeUrl(u) {
  try {
    const x = new URL(u);
    return x.protocol === 'http:' || x.protocol === 'https:' ? x.href : null;
  } catch (e) {
    return null;
  }
}

const MD_ENTITY = { nbsp: '\u00a0', amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", '#39': "'", middot: '·', hellip: '…', ndash: '–', mdash: '—', times: '×', larr: '←', rarr: '→', ensp: '\u2002', emsp: '\u2003', thinsp: '\u2009' };
function mdEntities(s) {
  return s.replace(/&(#39|[a-z]{2,6});/g, (m, k) => (Object.prototype.hasOwnProperty.call(MD_ENTITY, k) ? MD_ENTITY[k] : m));
}

function mdRuns(s) {
  const runs = new Map();
  let line = 0;
  for (let i = 0; i < s.length;) {
    const c = s.charCodeAt(i);
    if (c === 10) { line++; i++; continue; }
    if (c !== 96) { i++; continue; }
    let j = i;
    while (j < s.length && s.charCodeAt(j) === 96) j++;
    if (!runs.has(j - i)) runs.set(j - i, { at: [], line: [], p: 0 });
    const r = runs.get(j - i);
    r.at.push(i);
    r.line.push(line);
    i = j;
  }
  return runs;
}

function mdCodeSpans(s) {
  const runs = mdRuns(s);
  const spans = [];
  for (let i = 0; i < s.length;) {
    if (s.charCodeAt(i) !== 96) { i++; continue; }
    let j = i;
    while (j < s.length && s.charCodeAt(j) === 96) j++;
    const k = j - i;
    const r = runs.get(k);
    while (r.p < r.at.length && r.at[r.p] <= i) r.p++;
    if (r.p < r.at.length) {
      const c = r.at[r.p];
      spans.push([i, c + k, j, c]);
      i = c + k;
    } else {
      i = j;
    }
  }
  return spans;
}

function mdCutsCode(spans, si, from, end) {
  for (let j = si; j < spans.length && spans[j][0] < end; j++) {
    if (spans[j][0] < from || spans[j][1] > end) return true;
  }
  return false;
}

function mdInline(s, depth) {
  const out = [];
  let at = 0;
  if ((depth || 0) > 4) return [mdEntities(s)];
  const spans = mdCodeSpans(s);
  let si = 0;
  const re = new RegExp(MD_INLINE.source, 'g');
  let m = null;
  let none = false;
  while (at < s.length) {
    while (si < spans.length && spans[si][0] < at) si++;
    const cs = si < spans.length ? spans[si] : null;
    if (!none && (!m || m.index < at)) {
      re.lastIndex = at;
      m = re.exec(s);
      none = !m;
    }
    const end = m ? m.index + m[0].length : 0;
    if (m && !mdCutsCode(spans, si, m.index, end)) {
      if (m.index > at) out.push(mdEntities(s.slice(at, m.index)));
      if (m[1] != null) out.push(el('strong', {}, ...mdInline(m[1], (depth || 0) + 1)));
      else if (m[2] != null) out.push(el('em', {}, ...mdInline(m[2], (depth || 0) + 1)));
      else {
        const href = mdSafeUrl(mdEntities(m[4]));
        out.push(href ? el('a', { href, target: '_blank', rel: 'noopener noreferrer', title: href }, ...mdInline(m[3], (depth || 0) + 1)) : mdEntities(m[0]));
      }
      at = end;
      m = null;
      continue;
    }
    if (!cs) break;
    if (cs[0] > at) out.push(mdEntities(s.slice(at, cs[0])));
    out.push(el('code', { class: 'md-code', translate: 'no' }, s.slice(cs[2], cs[3]).replace(/^ (.*) $/s, '$1')));
    at = cs[1];
    si++;
  }
  if (at < s.length) out.push(mdEntities(s.slice(at)));
  return out;
}

const MD_FENCE = /^\s*(```+|~~~+)\s*([\w+#.-]*)\s*$/;
const MD_QUOTE = /^\s*(?:>\s?)*/;
function mdNoComments(text, hidden) {
  if (!text.includes('<!--')) return text;
  const out = [];
  let buf = [];
  let fence = null;
  const flush = () => {
    if (!buf.length) return;
    const gone = '\u0000';
    const s = mdCutComments(buf.join('\n').replace(/\u0000/g, ''), hidden, gone);
    for (const l of s.split('\n')) {
      if (l.includes(gone) && !l.replace(/\u0000/g, '').trim()) continue;
      out.push(l.replace(/\u0000/g, ''));
    }
    buf = [];
  };
  for (const line of text.split('\n')) {
    const bare = line.replace(MD_QUOTE, '');
    if (fence) {
      out.push(line);
      if (bare.trim().startsWith(fence)) fence = null;
      continue;
    }
    const f = bare.match(MD_FENCE);
    if (f) { flush(); out.push(line); fence = f[1]; continue; }
    buf.push(line);
  }
  flush();
  return out.join('\n');
}

function mdCutComments(s, hidden, gone) {
  const runs = mdRuns(s);
  let line = 0;
  const out = [];
  let from = 0;
  let noClose = false;
  for (let i = 0; i < s.length;) {
    const c = s.charCodeAt(i);
    if (c === 10) { line++; i++; continue; }
    if (c === 96) {
      let j = i;
      while (j < s.length && s.charCodeAt(j) === 96) j++;
      const r = runs.get(j - i);
      while (r.p < r.at.length && r.at[r.p] <= i) r.p++;
      i = r.p < r.at.length && r.line[r.p] === line ? r.at[r.p] + (j - i) : j;
      continue;
    }
    if (c === 60 && !noClose && s.startsWith('<!--', i)) {
      const end = s.indexOf('-->', i + 4);
      if (end < 0) { noClose = true; i += 4; continue; }
      out.push(s.slice(from, i), gone);
      hidden.push(s.slice(i, end + 3));
      for (let x = i; x < end; x++) if (s.charCodeAt(x) === 10) line++;
      i = end + 3;
      from = i;
      continue;
    }
    i++;
  }
  out.push(s.slice(from));
  return out.join('');
}

const ASK_MARK = /^<!--\s*ask\s*-->$/i;
const RESULT_MARK = /^<!--\s*result[:：]([\s\S]*)-->$/i;
const DONE_MARK = /^<!--\s*done[:：][\s\S]*-->$/i;
const NO_ROLE_MARK = /^<!--\s*no-role[:：][\s\S]*-->$/i;
const RUN_MARK = /^<!--\s*needs-run[:：]([\s\S]*)-->$/i;

function mdKeptNote(hidden) {
  const kept = hidden.filter(h => RESULT_MARK.test(h)).pop();
  const line = kept ? kept.match(RESULT_MARK)[1].replace(/\s+/g, ' ').trim() : '';
  return line ? el('p', { class: 'md-hidden md-keep' }, t('끝내면 회사가 기억할 말: {line}', { line: line.slice(0, 200) })) : null;
}

function mdHiddenNote(hidden) {
  return el('details', { class: 'md-hidden' },
    el('summary', {}, t('숨긴 주석 {n}개', { n: hidden.length })),
    el('pre', { class: 'md-pre', translate: 'no' }, el('code', {}, hidden.join('\n'))));
}

function mdRow(line) {
  let s = line.trim();
  if (s.startsWith('|')) s = s.slice(1);
  if (s.endsWith('|') && !s.endsWith('\\|')) s = s.slice(0, -1);
  return s.split(/(?<!\\)\|/).map(c => c.trim().replace(/\\\|/g, '|'));
}

const MD_MAX = 20000;
const MD_DEPTH = 8;
const MD_SHORT_CELL = 16;
const MD_SHORT_BLANK = 16;

function md(text) {
  let s = String(text == null ? '' : text);
  if (s.length > MD_MAX) s = s.slice(0, MD_MAX) + '…';
  try {
    const hidden = [];
    const bare = mdNoComments(s.replace(/\r\n?/g, '\n'), hidden);
    const box = mdBlocks(bare, 0);
    const shown = hidden.filter(h => !ASK_MARK.test(h) && !RESULT_MARK.test(h) && !DONE_MARK.test(h) && !NO_ROLE_MARK.test(h) && !RUN_MARK.test(h));
    const kept = mdKeptNote(hidden);
    if (kept) box.append(kept);
    if (shown.length) box.append(mdHiddenNote(shown));
    return box;
  } catch (e) {
    return el('div', { class: 'md' }, el('p', {}, s));
  }
}

function mdBlocks(text, depth) {
  const box = el('div', { class: 'md' });
  if (depth > MD_DEPTH) {
    box.append(el('p', {}, text));
    return box;
  }
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  let i = 0;
  let para = [];
  const flush = () => {
    if (!para.length) return;
    box.append(el('p', {}, ...mdInline(para.join('\n'))));
    para = [];
  };
  const isList = l => /^\s*([-*+]|\d{1,9}[.)])\s+/.test(l);
  while (i < lines.length) {
    const line = lines[i];
    const fence = line.match(MD_FENCE);
    if (fence) {
      flush();
      const end = fence[1];
      const body = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(end)) body.push(lines[i++]);
      i++;
      if (fence[2] === 'send') {
        const send = el('div', { class: 'md-send' }, el('p', { class: 'md-send-h' }, t('보낼 글')), mdBlocks(body.join('\n'), depth + 1));
        send._raw = body.join('\n');
        box.append(send);
        continue;
      }
      box.append(el('pre', { class: 'md-pre', translate: 'no' }, el('code', {}, body.join('\n'))));
      continue;
    }
    if (!line.trim()) { flush(); i++; continue; }
    const h = line.match(/^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/);
    if (h) {
      flush();
      box.append(el('p', { class: 'md-h md-h' + h[1].length, role: 'heading', 'aria-level': String(Math.min(6, h[1].length + 2)) }, ...mdInline(h[2])));
      i++;
      continue;
    }
    const blank = line.match(/^\s{0,3}(_{3,})\s*$/);
    if (blank) {
      flush();
      box.append(el('p', { class: 'md-blank' + (blank[1].length > MD_SHORT_BLANK ? ' long' : ''), role: 'img', 'aria-label': t('적는 칸') }));
      i++;
      continue;
    }
    if (/^\s{0,3}(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,})$/.test(line)) { flush(); box.append(el('hr', { class: 'md-hr' })); i++; continue; }
    if (/^\s*>/.test(line)) {
      flush();
      const q = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) q.push(lines[i++].replace(/^\s*>\s?/, ''));
      const inner = mdBlocks(q.join('\n'), depth + 1);
      box.append(el('blockquote', { class: 'md-quote' }, ...inner.childNodes));
      continue;
    }
    if (line.includes('|') && i + 1 < lines.length && /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/.test(lines[i + 1])) {
      flush();
      const head = mdRow(line);
      i += 2;
      const rows = [];
      while (i < lines.length && lines[i].includes('|') && lines[i].trim()) rows.push(mdRow(lines[i++]));
      const cell = (tag, c) => el(tag, { class: c.length <= MD_SHORT_CELL ? 'nw' : null }, ...mdInline(c));
      const table = el('table', { class: 'md-table' },
        el('thead', {}, el('tr', {}, ...head.map(c => cell('th', c)))),
        el('tbody', {}, ...rows.map(r => el('tr', {}, ...head.map((_, k) => cell('td', r[k] || ''))))));
      box.append(el('div', { class: 'md-tablewrap' }, table));
      continue;
    }
    if (isList(line)) {
      flush();
      const ordered = /^\s*\d/.test(line);
      const first = ordered ? parseInt(line.trim(), 10) : 1;
      const list = el(ordered ? 'ol' : 'ul', { class: 'md-list', start: ordered && first !== 1 ? String(first) : null });
      const base = line.match(/^\s*/)[0].length;
      let item = null;
      const sameKind = l => {
        const m = l.match(/^\s*([-*+]|\d{1,9}[.)])\s+/);
        return m && l.match(/^\s*/)[0].length <= base + 1 && /\d/.test(m[1]) === ordered;
      };
      while (i < lines.length) {
        const l = lines[i];
        if (item && !l.trim()) {
          let j = i;
          while (j < lines.length && !lines[j].trim()) j++;
          if (j >= lines.length) break;
          const next = lines[j];
          const nind = next.match(/^\s*/)[0].length;
          if (sameKind(next) || (isList(next) && nind > base + 1)) { i = j; continue; }
          if (nind > base && MD_FENCE.test(next)) { i = j; continue; }
          if (nind > base && !isList(next)) {
            i = j;
            const more = [];
            while (i < lines.length && lines[i].trim() && lines[i].match(/^\s*/)[0].length > base && !isList(lines[i])) more.push(lines[i++].trim());
            item.append(el('p', { class: 'md-lip' }, ...mdInline(more.join('\n'))));
            continue;
          }
          break;
        }
        const ind = l.match(/^\s*/)[0].length;
        const m = l.match(/^\s*([-*+]|\d{1,9}[.)])\s+(.*)$/);
        if (m && ind <= base + 1 && (/\d/.test(m[1]) === ordered)) {
          const task = m[2].match(/^\[([ xX])\]\s+(.*)$/);
          item = el('li', {}, ...(task ? [el('span', { class: 'md-task', 'aria-hidden': 'true' }, task[1] === ' ' ? '☐ ' : '☑ '), ...mdInline(task[2])] : mdInline(m[2])));
          list.append(item);
          i++;
        } else if (item && ind > base && MD_FENCE.test(l)) {
          const end = l.match(MD_FENCE)[1];
          const sub = [l.trim()];
          i++;
          while (i < lines.length && !lines[i].trim().startsWith(end)) {
            const x = lines[i++];
            sub.push(x.slice(Math.min(ind, x.match(/^\s*/)[0].length)));
          }
          i++;
          item.append(...mdBlocks(sub.join('\n'), depth + 1).childNodes);
        } else if (item && l.trim() && ind > base) {
          if (isList(l)) {
            const sub = [];
            while (i < lines.length && lines[i].trim() && lines[i].match(/^\s*/)[0].length > base) sub.push(lines[i++].slice(Math.min(base + 2, lines[i - 1].match(/^\s*/)[0].length)));
            item.append(...mdBlocks(sub.join('\n'), depth + 1).childNodes);
          } else {
            item.append('\n', ...mdInline(l.trim()));
            i++;
          }
        } else {
          break;
        }
      }
      box.append(list);
      continue;
    }
    para.push(line);
    i++;
  }
  flush();
  return box;
}


function lawText(v) {
  const g = v.effective || {};
  const on = [t('읽기')];
  const off = [];
  (g.write ? on : off).push(t('작업 폴더 쓰기'));
  (g.run ? on : off).push(t('명령 실행'));
  (g.outbound ? on : off).push(t('밖으로 보내기'));
  let s = on.join(', ') + (off.length ? ' · ' + t('막음: {list}', { list: off.join(', ') }) : '');
  if (v.unknown && v.unknown.length) s += ' · ' + t('꼴 밖의 말 {n}개(권한 없음)', { n: v.unknown.length });
  if (g.run) s += ' · ' + t('이 역할은 명령으로 파일을 쓸 수 있음');
  if (v.os_wall) s += ' · ' + v.os_wall.split('. ')[0];
  if (v.notes && v.notes.length) s += ' · ' + t('회사 설정 때문에 대략');
  return s;
}

const ISO = '\u0000';
function isoLine(text, names) {
  const parts = text.split(ISO);
  const box = el('span', {});
  parts.forEach((p, i) => { if (i) box.append(el('span', { class: 'rname-i', dir: 'auto' }, names[i - 1])); box.append(p); });
  return box;
}

function lawLine(node, v) {
  const law = lawText(v);
  if (reviewOf.has(node)) {
    if (!v.reviewer) return t('검토 대화(읽기만) · {who} · 실제 권한: {law}', { who: t('역할 없음'), law });
    return isoLine(t('검토 대화(읽기만) · {who} · 실제 권한: {law}', { who: t('{role} 역할', { role: ISO }), law }), [clashName(v.reviewer_role, v.reviewer)]);
  }
  const card = cardByNode.get(node);
  const label = card && card.role && roleClash.has(card.role) ? v.role : (v.title || v.role);
  if (card && CLOSED.has(card.state) && card.role) {
    return isoLine(t('{card} 역할로 일한 닫힌 카드라 그 역할은 더 붙지 않습니다 · 지금 보내면: {role} · 실제 권한: {law}', { card: ISO, role: ISO, law }), [roleName(card.role), label]);
  }
  return isoLine(t('{role} · 실제 권한: {law}', { role: ISO, law }), [label]);
}

function lawTitle(v, gaps) {
  return [
    ...(v.forms || []).map(f => t('알아봄: {what}', { what: f })),
    ...(v.unknown || []).map(u => t('꼴 밖(권한 없음): {what}', { what: u })),
    ...(v.notes || []),
    ...(v.os_wall ? [v.os_wall] : []),
    ...(v.claude_gaps || []).map(g => 'Claude Code: ' + g),
    ...(gaps || []).map(g => 'Claude Code: ' + g),
    ...(v.codex_gaps || []).map(g => 'Codex: ' + g),
  ].join('\n');
}

function logItem(cls, text, at) {
  return el('li', { class: cls }, at ? el('span', { class: 'when' }, when(at)) : null, el('span', { class: 'text' }, text));
}

function agentItem(node, text, at, writing = false) {
  const card = cardByNode.get(node);
  const tool = providerOf(node);
  text = String(text || '').replace(/```dendra-(check|split)[\s\S]*?```/g, '').trim() || t('판정을 냈습니다.');
  const passed = [];
  const rest = text.replace(/```dendra-pass\s*\n([\s\S]*?)```/g, (_, b) => { passed.push(b.trim()); return ''; }).trim();
  text = rest || passed.join('\n\n') || text;
  const role = Split.roleOf(node) || (card && card.role) || (cardData && workNodes(cardData).includes(node) && cardData.role);
  const name = (role && roleName(role)) || tool || t('에이전트');
  const face = role ? Bots.face(role) : null;
  const said = md(text);
  return el('li', { class: 'agent' },
    el('span', { class: 'h' }, face, el('b', {}, face ? Bots.name(role) : name), face ? el('span', {}, Bots.job(role)) : null, name !== tool && tool ? el('span', { translate: 'no' }, tool) : null,
      el('span', { class: 'when' }, when(at || new Date().toISOString()))),
    el('div', { class: 'text' }, said),
    rest && passed.length ? el('details', { class: 'passed' }, el('summary', {}, t('다음 차례로 넘긴 것')), el('div', { class: 'text' }, md(passed.join('\n\n').replace(/^/gm, '- ')))) : null,
    typeof Work !== 'undefined' && !writing ? Work.replyBar(said, text) : null);
}

function drafts(node, live) {
  let li = null;
  return {
    show(text) {
      const m = $('midscroll');
      const end = m.scrollHeight - m.scrollTop - m.clientHeight < 80;
      const now = agentItem(node, text, null, true);
      now.setAttribute('aria-busy', 'true');
      const items = sending.get(node)?.items;
      if (li) {
        const k = items ? items.indexOf(li) : -1;
        if (k >= 0) items[k] = now;
        if (li.isConnected) li.replaceWith(now);
      } else if (items) {
        const k = items.indexOf(live);
        items.splice(k < 0 ? items.length : k, 0, now);
        if (chatNode === node && live.isConnected) live.before(now);
      }
      li = now;
      if (end && chatNode === node) toEnd();
    },
    clear() {
      if (!li) return;
      const items = sending.get(node)?.items;
      const k = items ? items.indexOf(li) : -1;
      if (k >= 0) items.splice(k, 1);
      li.remove();
      li = null;
    },
  };
}

function addLog(node, item) {
  const mine = sending.get(node);
  if (mine && !mine.items.includes(item)) mine.items.push(item);
  if (chatNode !== node) return;
  const log = $('log');
  for (const n of log.querySelectorAll(':scope > li.empty')) n.remove();
  log.append(item);
  toEnd();
}

function toEnd() {
  const m = $('midscroll');
  m.scrollTop = m.scrollHeight;
}

let readAt = null;
function pageTop() {
  const m = $('midscroll');
  readAt = m.scrollTop;
  m.scrollTop = 0;
}
function pageBack() {
  if (readAt != null) $('midscroll').scrollTop = readAt;
  readAt = null;
}

const typed = new Map();
function swapTyped(node) {
  if (chatNode === node) return;
  const input = $('chat-input');
  if (chatNode != null) {
    if (input.value.trim()) typed.set(chatNode, input.value); else typed.delete(chatNode);
  }
  input.value = (node != null && typed.get(node)) || '';
  typed.delete(node);
}

function closeChat() {
  swapTyped(null);
  chatNode = null;
  $('chat').hidden = true;
  $('composer').hidden = true;
  renderTree();
  renderHead();
  renderEmpty();
}

const finishing = new Set();

function renderChatState() {
  renderHead();
  if (chatNode == null) return;
  const busy = running.has(chatNode) || sending.has(chatNode);
  $('send').disabled = busy;
  $('stop').hidden = !busy || finishing.has(chatNode);
  $('busy-note').hidden = !busy || !!(sending.get(chatNode) || {}).wait;
  renderFinish();
}

async function openChat(node) {
  if (currentCard == null && chatNode !== node) clearToasts();
  swapTyped(node);
  chatNode = node;
  unseen.delete(node);
  $('chat').hidden = false;
  $('composer').hidden = false;
  renderChatState();
  renderEmpty();
  renderTree();
  Agents.chat();
  await loadHistory(node);
}

async function loadHistory(node) {
  const log = $('log');
  log.replaceChildren(logItem('note', t('지난 대화를 읽는 중')));
  try {
    const roleP = api('/api/roles?node=' + node).catch(() => null);
    const textsP = api('/api/session/messages?node=' + node).catch(() => null);
    const usedP = api('/api/session/used?node=' + node).catch(() => null);
    const list = (await api('/api/ledger?node=' + node + '&limit=10')).entries;
    const full = await Promise.all(list.map(e => api('/api/ledger/entry?id=' + e.id)));
    const texts = await textsP;
    const usedV = await usedP;
    if (chatNode !== node) return;
    const usedBy = new Map(((usedV && usedV.turns) || []).map(u => [u.turn_id, u.items]));
    const byTurn = new Map();
    for (const m of (texts && texts.items) || []) {
      if (!byTurn.has(m.turn_id)) byTurn.set(m.turn_id, []);
      byTurn.get(m.turn_id).push(m.text);
    }
    const items = [];
    if (list.length === 10) items.push(logItem('note', t('앞의 대화는 생략했습니다(최근 10건).')));
    let lastReply = null;
    let lastTexts = [];
    let before = [];
    for (const f of full) {
      const e = f.entry;
      const handed = Split.label(e.id);
      items.push(handed ? logItem('note', handed, e.requested_at) : logItem('me', requestText(e, true), e.requested_at));
      const said = e.turn_id != null ? byTurn.get(e.turn_id) || [] : [];
      lastReply = null;
      const echo = e.is_error && stopWhy(e.outcome, e.result_text) ? (e.result_text || '').trim() : null;
      for (const s of said) if (!echo || s.trim() !== echo) items.push(lastReply = agentItem(node, s, e.recorded_at));
      const last = said.length ? said[said.length - 1].trim() : null;
      for (const x of lastTexts) {
        const d = Work.drafts(x);
        if (d.length) before = d;
      }
      lastTexts = said.slice();
      if (e.result_text && e.result_text.trim() !== last) lastTexts.push(e.result_text);
      const cut = cutKind(e.outcome);
      if (cut) { items.push(logItem('note', cutText(cut), e.recorded_at)); lastReply = null; }
      else if (e.is_error) {
        items.push(errorItem(e.outcome, e.result_text, f === full[full.length - 1] && !running.has(node) ? requestText(e, true) : null, e.recorded_at));
        lastReply = null;
      }
      else if (!said.length) items.push(lastReply = agentItem(node, e.result_text || t('(응답 글 없음)'), e.recorded_at));
      else if (e.result_text && e.result_text.trim() !== last) items.push(lastReply = agentItem(node, e.result_text, e.recorded_at));
      if (lastReply && usedBy.has(e.turn_id)) Work.usedLine(lastReply, node, e.turn_id, usedBy.get(e.turn_id));
    }
    const lastEntry = full.length ? full[full.length - 1].entry : null;
    if (texts && texts.cut && !running.has(node) && (!lastEntry || lastEntry.outcome !== 'daemon_stopped')) {
      items.push(logItem('note', cutText('restart')));
      lastReply = null;
    }
    const undone = texts && texts.left;
    if (undone && lastEntry && undone.ledger === lastEntry.id && !(lastEntry.is_error && stopWhy(lastEntry.outcome, lastEntry.result_text))) items.push(undoneItem(undone));
    const flying = sending.get(node) || null;
    if (flying) items.push(...flying.items.filter(x => x !== flying.live), flying.live);
    else if (running.has(node)) items.push(logItem('note live', t('일하는 중입니다. 창을 닫았다가 다시 열어도 일은 끝까지 하고, 끝나면 답이 여기 보입니다.')));
    if (!items.length) items.push(logItem('note empty', reviewOf.has(node)
      ? t('아직 대화가 없습니다. 확인할 점을 적거나 "이 카드를 검토해 주세요"를 보내십시오.')
      : t('아직 대화가 없습니다. 할 일을 쓰고 보내기를 누르십시오.')));
    const rv = await roleP;
    if (chatNode !== node) return;
    if (rv && rv.node) {
      const li = logItem('note', lawLine(node, rv.node));
      li.title = lawTitle(rv.node, rv.gaps);
      items.unshift(li);
    }
    log.replaceChildren(...items);
    syncUndone();
    const end = full.length ? full[full.length - 1].entry : null;
    answer = !flying && !running.has(node) && lastReply && end && end.outcome === 'completed'
      ? { node, ledger: end.id, li: lastReply, texts: lastTexts, before, tools: ((texts && texts.tools) || []).includes(end.turn_id) } : null;
    if (!flying && !running.has(node) && lastReply) replyExtras(node, lastReply);
    if (typeof BoardSync !== 'undefined') BoardSync.chatNotes(node);
    toEnd();
  } catch (e) {
    if (e instanceof Reopen) return;
    if (chatNode === node) log.replaceChildren(logItem('err', t('지난 대화를 읽지 못했습니다: {why}', { why: e.message })));
  }
}

function endText(report, node) {
  const bits = [];
  if (report.outcome === 'completed' && !report.is_error) bits.push(t('끝났습니다'));
  else if (cutKind(report.outcome)) bits.push(cutText(cutKind(report.outcome)));
  else bits.push(t('끝났습니다({outcome})', { outcome: report.outcome }));
  if (report.duration_ms != null) bits.push(t('{s}초', { s: (report.duration_ms / 1000).toFixed(1) }));
  if (report.cost_usd != null) bits.push(t('비용 ${cost}', { cost: report.cost_usd.toFixed(4) }));
  else if ((nodeById.get(node) || {}).provider === 'codex') bits.push(t('비용 알 수 없음'));
  return bits.join(' · ');
}

const SEND_MAX = 3;
const Slots = (() => {
  const line = new Map();
  const names = Array.from({ length: SEND_MAX }, (_, i) => 'dendra-send-' + i);
  const hold = (name, opts) => new Promise((got, no) => {
    navigator.locks.request(name, opts, lock => (lock ? new Promise(free => got(free)) : got(null))).catch(no);
  });
  return {
    async take(key, wait) {
      if (!navigator.locks) return () => {};
      if (!line.size) for (const n of names) {
        const free = await hold(n, { ifAvailable: true });
        if (free) return free;
      }
      wait();
      const stop = new AbortController();
      line.set(key, stop);
      let mine = null;
      await Promise.all(names.map(n => hold(n, { signal: stop.signal }).then(free => {
        if (mine) free(); else { mine = free; stop.abort(); }
      }, () => {})));
      line.delete(key);
      return mine;
    },
    drop(key) {
      const stop = line.get(key);
      if (stop) stop.abort();
      return !!stop;
    },
    waiting: () => line.size,
  };
})();

async function send() {
  const node = chatNode;
  const input = $('chat-input');
  const text = input.value;
  if (node == null || sending.has(node) || !text.trim()) return;
  if (currentCard != null && cardData && cardData.number === currentCard && !cardOwns(cardData, node)) {
    closeChat();
    renderEmpty();
    return;
  }
  input.value = '';
  for (const x of $('log').querySelectorAll(':scope > li.undone')) x.remove();
  await sendTo(node, text);
}

async function sendTo(node, text) {
  if (sending.has(node)) return;
  const live = logItem('note live', t('에이전트를 띄우는 중'));
  sending.set(node, { node, live, items: [], text });
  renderChatState();
  const mine = logItem('me', text, new Date().toISOString());
  addLog(node, mine);
  addLog(node, live);
  let gotText = false;
  let lastAgent = null;
  const texts = [];
  let usedTools = false;
  if (chatNode === node) answer = null;
  const topNotes = [];
  const topNote = n => {
    const failed = COMMIT_FAIL.test(n);
    const cut = !failed && n.length > 140 ? n.search(/(?<=\.)\s/) : -1;
    const li = logItem('note turnnote', failed ? commitSentence(false) : t('알림: {text}', { text: cut > 0 ? n.slice(0, cut) : n }));
    if (failed) li.append(whyDetails(n));
    else if (cut > 0) li.append(whyDetails(n.slice(cut + 1)));
    const after = topNotes.length ? topNotes[topNotes.length - 1].li : mine;
    const kept = sending.get(node);
    if (kept) {
      const k = kept.items.indexOf(after);
      kept.items.splice(k < 0 ? kept.items.length : k + 1, 0, li);
    }
    if (after.isConnected) after.after(li);
    topNotes.push({ n, li });
  };
  const draft = drafts(node, live);
  let streaming = false;
  const free = await Slots.take(node, () => {
    live.textContent = t('앞의 일이 끝나면 시작합니다.');
    sending.get(node).wait = true;
    renderChatState();
    renderAll();
  });
  if (!free) {
    live.remove();
    sending.delete(node);
    running.delete(node);
    renderAll();
    renderChatState();
    addLog(node, logItem('note', t('시작하기 전에 거두었습니다.')));
    if (chatNode !== node) { if (!typed.has(node)) typed.set(node, text); }
    else if (!$('chat-input').value.trim()) $('chat-input').value = text;
    return;
  }
  sending.get(node).wait = false;
  renderChatState();
  live.textContent = t('에이전트를 띄우는 중');
  try {
    const r = await check(await fetch('/api/session/send', {
      method: 'POST', credentials: 'same-origin', headers: headers(true),
      body: JSON.stringify({ node_id: node, message: text }),
    }));
    streaming = true;
    await readEvents(r.body, (name, v) => {
      if (name === 'start') {
        live.textContent = t('일하는 중');
        running.add(node);
        renderAll();
        refreshCards();
      } else if (name === 'draft') {
        draft.show(v.text);
      } else if (name === 'assistant') {
        draft.clear();
        if (v.text) { texts.push(v.text); gotText = true; lastAgent = agentItem(node, v.text); addLog(node, lastAgent); }
        if (v.steps && v.steps.length) { usedTools = true; Work.steps(node, v.steps, live); }
        addLog(node, live);
      } else if (name === 'notice') {
        for (const n of v.notices || []) topNote(n);
        refreshCards();
      } else if (name === 'finishing') {
        live.textContent = t('마무리하는 중');
        finishing.add(node);
        addLog(node, live);
        renderChatState();
      } else if (name === 'tool_done') {
        Work.toolDone(v);
      } else if (name === 'permission') {
        Work.permission(node, v, live);
      } else if (name === 'end') {
        if (v.type === 'turn') {
          const rep = v.report;
          if (rep.is_error && lastAgent && stopWhy(rep.outcome, rep.text) && (texts[texts.length - 1] || '').trim() === (rep.text || '').trim()) lastAgent.remove();
          if (rep.is_error && !cutKind(rep.outcome)) addLog(node, errorItem(rep.outcome, rep.text, text));
          else if (!gotText && rep.text) { texts.push(rep.text); lastAgent = agentItem(node, rep.text); addLog(node, lastAgent); }
          const done = rep.outcome === 'completed' && !rep.is_error;
          if (done && lastAgent && chatNode === node) answer = { node, ledger: rep.ledger_id, li: lastAgent, texts, tools: usedTools, fresh: true };
          if (done && lastAgent) {
            const li = lastAgent;
            api('/api/session/used?node=' + node).then(u => {
              const hit = (u.turns || []).find(x => x.turn_id === rep.turn_id);
              if (hit) Work.usedLine(li, node, rep.turn_id, hit.items);
            }).catch(() => {});
          }
          const w = lastAgent && lastAgent.querySelector('.when');
          if (done && w) w.title = endText(rep, node);
          else if (!(rep.is_error && stopWhy(rep.outcome, rep.text))) addLog(node, logItem('note', endText(rep, node)));
          const shown = topNotes.map(x => x.n);
          for (const n of rep.notices || []) {
            const k = shown.indexOf(n);
            if (k >= 0) { shown.splice(k, 1); continue; }
            addLog(node, logItem('note', t('알림: {text}', { text: n })));
          }
        } else {
          addLog(node, stopWhy('', v.message) ? errorItem('', v.message, text) : logItem('err', v.message || t('보내지 못했습니다.')));
        }
      }
    });
  } catch (e) {
    if (streaming && e instanceof TypeError) addLog(node, logItem('note', cutText('restart')));
    else if (!(e instanceof Reopen)) addLog(node, logItem('err', t('보내지 못했습니다: {why}', { why: e.message })));
  } finally {
    draft.clear();
    live.remove();
    Work.end(node);
    finishing.delete(node);
    sending.delete(node);
    running.delete(node);
    free();
    if (chatNode !== node) unseen.add(node);
    renderAll();
    loadTree();
    if (window.loadCurator) window.loadCurator();
    loadCards().then(async () => {
      if (currentCard != null) await showCard(currentCard);
      Agents.chat();
      if (chatNode === node) replyExtras(node, lastAgent);
      Split.answered(node, text);
    });
  }
}

async function interrupt() {
  if (chatNode == null) return;
  const node = chatNode;
  if (Slots.drop(node)) return;
  $('stop').disabled = true;
  try {
    await post('/api/session/interrupt', { node_id: node });
    addLog(node, logItem('note', t('멈추라고 했습니다. 하던 동작이 끝나면 멈춥니다.')));
  } catch (e) {
    addLog(node, logItem('err', t('멈추지 못했습니다: {why}', { why: e.message })));
  } finally {
    $('stop').disabled = false;
  }
}

function chat() {
  const input = $('chat-input');
  input.addEventListener('keydown', ev => {
    if (ev.key !== 'Enter' || ev.shiftKey) return;
    if (ev.isComposing || ev.keyCode === 229) return;
    ev.preventDefault();
    send();
  });
  $('send').addEventListener('click', send);
  $('stop').addEventListener('click', interrupt);
}


function setConn(ok, text) {
  const c = $('conn');
  c.textContent = text || (ok ? t('Dendra 실행 중') : t('다시 잇는 중'));
  c.className = 'badge ' + (ok ? 'st-done dot' : 'st-bad');
  c.title = ok ? t('Dendra 실행 중: 이 창과 이어져 있습니다') : (text || t('Dendra와 끊겼습니다. 다시 잇는 중입니다'));
}

let lastMark = null;

async function refreshCards() {
  const stateOf = () => {
    const c = currentCard != null ? cards.find(x => x.number === currentCard) : null;
    return c ? c.state : null;
  };
  const before = stateOf();
  await loadCards();
  if (currentCard != null && stateOf() !== before) showCard(currentCard);
}

function onChange(v) {
  const before = running;
  if (v.nodes && v.nodes.nodes) setNodes(v.nodes.nodes);
  if (v.running && v.running.node_ids) running = new Set(v.running.node_ids);
  for (const n of sending.keys()) running.add(n);
  const lastId = activity.length ? activity[activity.length - 1].id : 0;
  if (v.activity && v.activity.entries) setActivity(v.activity.entries);
  if (activity.length && activity[activity.length - 1].id !== lastId) Split.refresh().then(() => { renderActivity(); renderTree(); });
  if (v.delegations) setDelegations(v.delegations);
  for (const id of before) {
    if (running.has(id)) continue;
    if (!sending.has(id) && cardData && currentCard === cardData.number && cardOwns(cardData, id)) showCard(currentCard);
    if (id === chatNode && !sending.has(id)) loadHistory(id);
    else if (id !== chatNode && !isLeadReview(id) && !isHrPlan(id) && !isCurator(id)) unseen.add(id);
  }
  const newId = activity.length ? activity[activity.length - 1].id : 0;
  if (window.loadCurator && (before.size !== running.size || [...before].some(id => !running.has(id)))) window.loadCurator();
  const markMoved = v.mark != null && lastMark != null && v.mark !== lastMark;
  if (v.mark != null) lastMark = v.mark;
  if (newId !== lastId || markMoved) refreshCards();
  renderAll();
}

const sleep = ms => new Promise(r => setTimeout(r, ms));

let listening = false;

async function listen() {
  if (listening) return;
  listening = true;
  let replaced = false;
  let lost = 0;
  while (!closedWindow && !replaced) {
    try {
      const r = await check(await fetch('/api/events', { credentials: 'same-origin', headers: headers(false) }));
      lost = 0;
      setConn(true);
      await readEvents(r.body, (name, v) => {
        if (name === 'change') onChange(v);
        else if (name === 'bye' && v.reason === 'replaced') replaced = true;
      });
    } catch (e) {
      if (e instanceof Reopen) break;
      if (e instanceof TypeError && ++lost >= 4) { gone(); break; }
    }
    if (closedWindow || replaced) break;
    setConn(false);
    await sleep(3000);
  }
  listening = false;
  if (replaced && !closedWindow) setConn(false, t('새 소식 멈춤: 이 창을 누르면 다시 잇습니다'));
}


let onboarding = false;
let onb = null;

async function openOnboard() {
  let v;
  try {
    v = await api('/api/onboard');
  } catch (e) {
    if (e instanceof Reopen) return true;
    return false;
  }
  if (v.stage === 'connected') { onbForget(); return false; }
  enterOnboard();
  renderOnboard(v);
  return true;
}

function enterOnboard() {
  onboarding = true;
  document.body.classList.add('solo');
  $('page-title').textContent = t('처음 설정');
  $('page-meta').replaceChildren();
  document.title = t('처음 설정') + ' · Dendra';
  $('cols').hidden = true;
  $('onboard').hidden = false;
  $('toggle-right').hidden = true;
  $('setup-open').hidden = true;
  $('onb-side').append($('setup'));
  $('setup-close').hidden = true;
  $('setup').hidden = false;
  loadSetup(false);
  if (typeof Agents !== 'undefined') Agents.setup();
  const bs = $('bsync-setup');
  if (bs) bs.hidden = true;
}

function leaveOnboard() {
  onboarding = false;
  onb = null;
  onbForget();
  document.body.classList.remove('solo');
  $('onboard').hidden = true;
  $('cols').hidden = false;
  $('toggle-right').hidden = false;
  $('setup-open').hidden = false;
  $('setup').hidden = true;
  $('setup-close').hidden = false;
  document.body.insertBefore($('setup'), $('cols'));
  renderHead();
  renderEmpty();
  if (window.loadCurator) window.loadCurator();
  if (typeof loadApprovals === 'function') loadApprovals();
}

function busyButton(btn, label) {
  const sec = el('span', { class: 'secs' });
  btn.replaceChildren(el('span', { class: 'setup-spin', 'aria-hidden': 'true' }), label, sec);
  btn.setAttribute('aria-busy', 'true');
  btn.classList.add('busybtn');
  const t0 = Date.now();
  const tick = setInterval(() => {
    if (!btn.isConnected || btn.getAttribute('aria-busy') !== 'true') { clearInterval(tick); return; }
    const s = Math.floor((Date.now() - t0) / 1000);
    if (s >= 3) sec.textContent = ' · ' + t('{s}초', { s });
  }, 1000);
}

async function onbAct(op, extra, btn) {
  if (btn) btn.disabled = true;
  const label = btn ? (btn.dataset.label || btn.textContent) : '';
  const keep = (op === 'first' && $('onb-company') != null) || (op === 'connect' && $('onb-conn') != null);
  try {
    const v = await post('/api/onboard', Object.assign({ op, rev: onb ? onb.rev : 0 }, extra || {}));
    if (keep && v.error && (v.stage === 'ask' || v.stage === 'start')) {
      onb = v;
      onbKeep(btn, label, v.error_field, v.error);
    } else renderOnboard(v);
  } catch (e) {
    if (e instanceof Reopen) return;
    if (btn) { btn.disabled = false; btn.removeAttribute('aria-busy'); }
    let v = null;
    try { v = await api('/api/onboard'); } catch (e2) {  }
    if (v && v.stage === 'connected') {
      leaveOnboard();
      reloadAll();
      return;
    }
    if (keep && v && (v.stage === 'ask' || v.stage === 'start')) {
      onb = v;
      onbKeep(btn, label, '', e.message);
      return;
    }
    if (v) renderOnboard(v);
    const box = $('onb-main').querySelector('.msg');
    if (box) setMsg(box, e.message, true);
  }
}

function onbKeep(btn, label, field, text) {
  if (btn) {
    btn.disabled = false;
    btn.removeAttribute('aria-busy');
    btn.classList.remove('busybtn');
    btn.replaceChildren(label);
  }
  onbClearError();
  const main = $('onb-main');
  const msg = $('onb-end');
  if (msg) setMsg(msg, '');
  const box = { company: '#onb-company', line: '#onb-line', people_mode: '[aria-labelledby="onb-mode-l"]', person: '#onb-person', work: '#onb-work', kinds: '.kgrid', path: '#onb-path', name: '#onb-name', email: '#onb-mail', conn: '.onb-connect' }[field];
  const target = box ? main.querySelector(box) : null;
  if (field === 'conn_ask' && $('onb-conn')) {
    const path = $('onb-conn').value;
    const yes = el('button', { type: 'button' }, t('그래도 연결'));
    yes.addEventListener('click', () => onbAct('connect', { path, anyway: true }, yes));
    const ask = el('div', { class: 'onb-ask', role: 'alert' }, el('p', { class: 'msg warn' }, text), el('div', { class: 'actions' }, yes));
    $('onb-conn').addEventListener('input', () => ask.remove(), { once: true });
    main.querySelector('.onb-connect').append(ask);
    yes.focus();
    return;
  }
  if (!target) {
    if (msg) setMsg(msg, text, true);
    return;
  }
  const fold = target.closest('.onb-more');
  if (fold) fold.open = true;
  let at = target;
  while (at.parentElement && at.parentElement !== (fold || main)) at = at.parentElement;
  const err = el('p', { class: 'msg warn onb-ferr', role: 'alert' }, text);
  at.after(err);
  const input = target.matches('input') ? target : target.querySelector('input, button');
  if (input) {
    input.setAttribute('aria-invalid', 'true');
    input.focus({ preventScroll: true });
    input.addEventListener('input', onbClearError, { once: true });
    input.addEventListener('change', onbClearError, { once: true });
  }
  at.scrollIntoView({ block: 'center' });
}

function onbClearError() {
  const main = $('onb-main');
  for (const e of main.querySelectorAll('.onb-ferr, .onb-ask')) e.remove();
  for (const e of main.querySelectorAll('[aria-invalid]')) e.removeAttribute('aria-invalid');
}

function onbMsg(v) {
  const m = el('p', { class: 'msg', 'aria-live': 'polite' });
  if (v && v.error) setMsg(m, v.error, true);
  return m;
}

function enterTo(input, btn) {
  input.addEventListener('keydown', ev => {
    if (ev.key === 'Enter' && !ev.isComposing && ev.keyCode !== 229) { ev.preventDefault(); btn.click(); }
  });
}

const ONB_DRAFT = 'dendra.onb';
let onbSave = null;

function onbDraft() {
  try { return JSON.parse(sessionStorage.getItem(ONB_DRAFT)) || null; } catch (e) { return null; }
}

function onbForget() {
  onbSave = null;
  try { sessionStorage.removeItem(ONB_DRAFT); } catch (e) {  }
}

function renderOnboard(v) {
  onb = v;
  onbSave = null;
  if (v.stage === 'done' || v.stage === 'connected') onbForget();
  const box = $('onb-main');
  box.oninput = box.onchange = () => { if (onbSave) onbSave(); };
  let parts;
  switch (v.stage) {
    case 'start': parts = onbStart(v); break;
    case 'ask': parts = onbAsk(v); break;
    case 'location': parts = onbLocation(v); break;
    case 'confirm': parts = onbConfirm(v); break;
    case 'done': parts = onbDone(v); break;
    case 'connected': leaveOnboard(); reloadAll(); return;
    default: parts = [el('p', { class: 'warn' }, t('알 수 없는 단계입니다: {stage}', { stage: v.stage }))];
  }
  if (v.stage === 'start' || v.stage === 'ask') parts.unshift(onbLang());
  box.replaceChildren(...parts);
  $('onboard').scrollTop = 0;
  const first = box.querySelector('input[type=text], button.primary, button.choice');
  if (first) first.focus({ preventScroll: true });
}

function onbLang() {
  return el('div', { class: 'onb-lang' },
    el('span', { id: 'onb-lang-l', class: 'lab' }, t('화면 말')),
    langPicker('onb-lang-l'),
    el('p', { class: 'muted' }, t('고른 말로 회사 지식 저장소 파일도 만듭니다.')));
}

function workPicks(input) {
  return el('div', { class: 'wpicks', role: 'group', 'aria-label': t('자주 고르는 말') },
    ...[t('개발'), t('디자인'), t('기획'), t('마케팅'), t('운영'), t('대표')].map(word => {
      const b = el('button', { type: 'button' }, word);
      b.addEventListener('click', () => { input.value = word; input.dispatchEvent(new Event('input', { bubbles: true })); });
      return b;
    }));
}

function onbFirst(v) {
  const f = v.first;
  const msg = onbMsg(v);
  msg.id = 'onb-end';
  const company = el('input', { id: 'onb-company', type: 'text', maxlength: '100', autocomplete: 'organization' });
  company.value = f.company || '';
  const person = el('input', { id: 'onb-person', type: 'text', maxlength: '60', autocomplete: 'name', 'aria-describedby': 'onb-person-m' });
  const personMsg = el('p', { id: 'onb-person-m', class: 'msg', 'aria-live': 'polite' });
  const nameRule = () => t('이름에는 쉼표를 쓸 수 없습니다. 호칭은 쉼표 없이 띄어 쓰십시오(예: 박미나 운영팀장).');
  person.addEventListener('input', () => setMsg(personMsg, NAME_BAD.test(person.value) ? nameRule() : '', true));
  const work = el('input', { id: 'onb-work', type: 'text', maxlength: '40', placeholder: t('예: 백엔드 개발') });
  const mode = el('div', { class: 'seg', role: 'radiogroup', 'aria-labelledby': 'onb-mode-l' });
  let modeId = null;
  const approverHint = el('span', { class: 'muted' }, t('(기본 승인자가 됩니다)'));
  const pickMode = (b, id) => {
    modeId = id;
    approverHint.hidden = id === 'solo';
    for (const x of mode.children) x.setAttribute('aria-checked', String(x === b));
    if (onbSave) onbSave();
  };
  for (const o of f.people_mode || []) {
    const b = el('button', { type: 'button', role: 'radio', 'aria-checked': 'false', 'data-id': o.id }, o.label);
    b.addEventListener('click', () => pickMode(b, o.id));
    mode.append(b);
    if (modeId == null) pickMode(b, o.id);
  }
  const line = el('input', { id: 'onb-line', type: 'text', maxlength: '200', placeholder: t('예: 작은 팀이 쓰는 예약 관리 서비스를 만든다') });
  line.value = f.line || '';
  const lineLater = el('input', { type: 'checkbox', id: 'onb-line-later' });
  lineLater.addEventListener('change', () => { if (lineLater.checked) line.value = ''; });
  line.addEventListener('input', () => { if (line.value.trim()) lineLater.checked = false; });
  const kinds = el('div', { class: 'choices list kgrid', role: 'group', 'aria-labelledby': 'onb-kinds-l' });
  const boxes = [];
  const groups = new Map();
  (f.kinds || []).forEach((o, i) => {
    if (o.custom) return;
    const c = el('input', { type: 'checkbox', id: 'onb-k' + i });
    c.addEventListener('change', () => {
      if (!c.checked) return;
      for (const [x, e] of boxes) if (x !== c && (o.exclusive || e.exclusive)) x.checked = false;
    });
    boxes.push([c, o]);
    const g = o.group || '';
    if (!groups.has(g)) groups.set(g, el('div', { class: 'kcols' }));
    groups.get(g).append(el('label', { class: 'check', for: 'onb-k' + i }, c, el('span', {}, o.label)));
  });
  const folded = [];
  let shown = 0;
  for (const [g, box] of groups) {
    const gid = 'onb-kg-' + kinds.children.length;
    box.setAttribute('role', 'group');
    if (g && ++shown > 2) {
      box.setAttribute('aria-label', g);
      const fold = el('details', { class: 'kdev' }, el('summary', { class: 'kgh' }, g), box);
      folded.push(fold);
      kinds.append(fold);
      continue;
    }
    if (g) kinds.append(el('p', { class: 'kgh', id: gid }, g));
    if (g) box.setAttribute('aria-labelledby', gid);
    kinds.append(box);
  }
  const customOpt = (f.kinds || []).find(o => o.custom);
  const own = el('input', { id: 'onb-k-own', type: 'text', maxlength: '200', placeholder: t('쉼표로 여러 개') });
  const ownRow = customOpt
    ? el('div', { class: 'kown' }, el('label', { for: 'onb-k-own' }, customOpt.label), own)
    : null;
  const path = el('input', { id: 'onb-path', type: 'text', maxlength: '400', placeholder: t('비우면 문서 폴더에 "<회사 이름> 지식 저장소"') });
  const whereText = el('span', {});
  const whereBtn = el('button', { type: 'button', class: 'link', 'aria-expanded': 'false' }, t('전체 경로 보기'));
  const where = el('p', { class: 'muted onb-where', 'aria-live': 'polite' }, whereText, ' ', whereBtn);
  let whereFull = false;
  const showWhere = () => {
    if (path.value.trim() || !f.suggest_dir) { where.hidden = true; return; }
    const name = folderName(company.value);
    const sep = f.suggest_dir.includes('\\') ? '\\' : '/';
    const dir = f.suggest_dir.replace(/[\\/]+$/, '');
    const last = dir.split(/[\\/]/).pop();
    const folder = t('{name} 지식 저장소', { name });
    where.hidden = false;
    whereText.textContent = t('여기에 만듭니다: {path}', {
      path: whereFull ? dir + sep + folder : (last === 'Documents' ? t('문서') : last) + sep + folder,
    });
    whereBtn.textContent = whereFull ? t('짧게 보기') : t('전체 경로 보기');
    whereBtn.setAttribute('aria-expanded', String(whereFull));
  };
  whereBtn.addEventListener('click', () => { whereFull = !whereFull; showWhere(); });
  company.addEventListener('input', showWhere);
  path.addEventListener('input', showWhere);
  showWhere();
  const parts = [
    el('h2', {}, t('처음 설정')),
    el('p', {}, t('회사 이름, 하는 일, 내 이름만 적으면 됩니다. 나머지는 비워 두어도 되고, 언제든 몽글의 보고에서 답하거나 고칠 수 있습니다.')),
    el('label', { for: 'onb-company' }, t('회사 이름')), company,
    el('label', { for: 'onb-line' }, t('무엇을 하는 회사입니까?'), ' ', el('span', { class: 'muted' }, t('(한 줄)'))), line,
    el('label', { class: 'check inline', for: 'onb-line-later' }, lineLater, el('span', {}, f.later || t('나중에'))),
    el('p', { class: 'flabel', id: 'onb-mode-l' }, t('함께 일하는 사람')), mode,
    el('label', { for: 'onb-person' }, t('내 이름이나 호칭'), ' ', approverHint), person, personMsg,
  ];
  const extra = [
    el('p', { class: 'flabel', id: 'onb-kinds-l' }, t('실제로 일하는 직군'), ' ', el('span', { class: 'muted' }, t('(여러 개)'))), kinds,
    ...(ownRow ? [ownRow] : []),
    el('label', { for: 'onb-work' }, t('내가 하는 일')), work, workPicks(work),
    el('label', { for: 'onb-path' }, t('만들 폴더'), ' ', el('span', { class: 'muted' }, t('(없는 폴더나 빈 폴더)'))), pathField(path, 'new', () => company.value),
  ];
  let mail = null;
  if (f.need_identity) {
    mail = el('input', { id: 'onb-mail', type: 'text', maxlength: '200', inputmode: 'email', 'aria-describedby': 'onb-mail-m' });
    extra.push(
      el('label', { for: 'onb-mail' }, t('메일')), mail,
      el('p', { id: 'onb-mail-m', class: 'muted' }, t('누가 바꿨는지 기록에 내 이름과 함께 남깁니다. 이 회사 지식 저장소에만 적습니다.')));
  }
  const more = el('details', { class: 'onb-more' }, el('summary', {}, t('더 적기(직군, 하는 일, 만들 폴더). 건너뛰어도 됩니다.')), ...extra);
  parts.push(more, where);
  const fields = { company, line, person, work, own, path, mail };
  const checks = { lineLater };
  const kept = onbDraft();
  if (kept) {
    for (const [k, x] of Object.entries(fields)) if (x && typeof kept[k] === 'string') x.value = kept[k];
    for (const [k, x] of Object.entries(checks)) x.checked = !!kept[k];
    for (const [c, o] of boxes) c.checked = (kept.kinds || []).includes(o.id);
    for (const b of mode.children) if (b.dataset.id === kept.mode) pickMode(b, kept.mode);
    for (const d of folded) if (d.querySelector('input:checked')) d.open = true;
    more.open = [work, own, path, mail].some(x => x && x.value) || boxes.some(([c]) => c.checked);
    showWhere();
  }
  onbSave = () => {
    const d = { mode: modeId, kinds: boxes.filter(([c]) => c.checked).map(([, o]) => o.id) };
    for (const [k, x] of Object.entries(fields)) if (x) d[k] = x.value;
    for (const [k, x] of Object.entries(checks)) d[k] = x.checked;
    try { sessionStorage.setItem(ONB_DRAFT, JSON.stringify(d)); } catch (e) {  }
  };
  const go = el('button', { type: 'button', class: 'primary' }, t('만들기'));
  go.addEventListener('click', () => {
    const no = (field, why) => onbKeep(null, '', field, why);
    if (!company.value.trim()) return no('company', t('회사 이름을 적으십시오.'));
    if (!line.value.trim() && !lineLater.checked) return no('line', t('무엇을 하는 회사인지 한 줄로 적거나 "{later}"를 고르십시오.', { later: f.later || t('나중에') }));
    const picked = boxes.filter(([c]) => c.checked).map(([, o]) => o.id)
      .concat(own.value.split(/[,、]/).map(x => x.trim()).filter(Boolean));
    if (!modeId) return no('people_mode', t('함께 일하는 사람을 고르십시오.'));
    if (!person.value.trim()) return no('person', t('내 이름이나 호칭을 적으십시오.'));
    if (NAME_BAD.test(person.value)) return no('person', nameRule());
    onbClearError();
    go.dataset.label = t('만들기');
    busyButton(go, t('만드는 중'));
    setMsg(msg, t('폴더를 만들고, 회사 지식 파일을 쓰고, 첫 기록을 남긴 뒤 Dendra에 연결합니다. 30초쯤 걸릴 수 있습니다.'));
    onbAct('first', {
      company: company.value, line: lineLater.checked ? '' : line.value, people_mode: modeId, person: person.value, work: work.value, kinds: picked, path: path.value,
      email: mail ? mail.value : null,
    }, go);
  });
  const other = el('button', { type: 'button', class: 'link' }, t('이미 있는 지식 저장소 연결'));
  const conn = el('div', { class: 'onb-connect', hidden: true });
  const cpath = el('input', { id: 'onb-conn', type: 'text', maxlength: '400', placeholder: t('예: C:\\Users\\나\\Documents\\회사 지식 저장소') });
  const cgo = el('button', { type: 'button', class: 'primary' }, t('연결'));
  cgo.addEventListener('click', () => onbAct('connect', { path: cpath.value }, cgo));
  enterTo(cpath, cgo);
  conn.append(el('label', { for: 'onb-conn' }, t('지식 저장소 폴더(맨 위 폴더)')), pathField(cpath, 'knowledge'),
    el('p', { class: 'muted' }, t('연결만 하고 파일은 바꾸지 않습니다.')), el('div', { class: 'actions' }, cgo));
  other.addEventListener('click', () => { conn.hidden = false; cpath.focus(); });
  parts.push(
    el('p', { class: 'muted' }, t('만들기를 누르면 폴더를 만들고 첫 기록을 남긴 뒤 Dendra에 연결합니다. 모델은 부르지 않습니다.')),
    el('div', { class: 'actions' }, go, other), conn, msg);
  return parts;
}

function onbStart(v) {
  if (v.first) return onbFirst(v);
  const msg = onbMsg(v);
  const go = el('button', { type: 'button', class: 'primary' }, t('새로 만들기'));
  go.addEventListener('click', () => onbAct('start', null, go));
  const other = el('button', { type: 'button' }, t('이미 있는 지식 저장소 연결'));
  const conn = el('div', { class: 'onb-connect', hidden: true });
  const path = el('input', { id: 'onb-conn', type: 'text', maxlength: '400', placeholder: t('예: C:\\Users\\나\\Documents\\회사 지식 저장소') });
  const cgo = el('button', { type: 'button', class: 'primary' }, t('연결'));
  cgo.addEventListener('click', () => onbAct('connect', { path: path.value }, cgo));
  enterTo(path, cgo);
  conn.append(el('label', { for: 'onb-conn' }, t('지식 저장소 폴더(맨 위 폴더)')), path,
    el('p', { class: 'muted' }, t('연결만 하고 파일은 바꾸지 않습니다.')), el('div', { class: 'actions' }, cgo));
  other.addEventListener('click', () => { conn.hidden = false; path.focus(); });
  return [
    el('h2', {}, t('처음 설정')),
    el('p', {}, t('회사 지식 저장소가 아직 없습니다. 회사 소개, 일하는 규칙, 카드를 담아 두는 폴더입니다. 몇 가지를 보기로 묻고, 답으로 이 폴더를 만듭니다.')),
    el('p', { class: 'muted' }, t('모르는 것은 "미정"이나 "나중에"로 넘겨도 됩니다. 끝에서 "만들기"를 누르기 전에는 아무것도 쓰지 않고, 모델도 부르지 않습니다.')),
    el('div', { class: 'actions' }, go, other), conn, msg,
  ];
}

function onbNav(v) {
  const back = el('button', { type: 'button' }, t('앞 질문으로'));
  back.addEventListener('click', () => onbAct('back', null, back));
  const reset = el('button', { type: 'button', class: 'link' }, t('처음으로'));
  reset.addEventListener('click', () => {
    if (window.confirm(t('받은 답을 모두 버리고 처음으로 돌아갈까요? 아직 아무것도 쓰지 않았습니다.'))) onbAct('reset', null, reset);
  });
  return el('div', { class: 'actions onb-nav' }, back, reset);
}

function onbAsk(v) {
  if (v.first) return onbFirst(v);
  const a = v.ask;
  const msg = onbMsg(v);
  const head = t('질문 {n}', { n: v.answered + 1 }) + (a.place ? ' · ' + a.place : '');
  const parts = [el('p', { class: 'muted' }, head), el('h2', { class: 'q', id: 'onb-q' }, a.text)];
  const choices = el('div', { class: 'choices', role: 'group', 'aria-labelledby': 'onb-q' });
  const opts = (a.entries || []).filter(e => e.kind === 'opt');
  const seg = a.form !== 'multi' && opts.length >= 2 && opts.length <= 5 && opts.every(e => !e.custom && [...e.label].length <= 12);
  choices.classList.add(seg ? 'seg' : 'list');
  const later = el('div', { class: 'actions' });
  const entries = a.entries || [];
  const press = (i, extra, btn) => onbAct('answer', Object.assign({ entry: i }, extra || {}), btn);
  if (a.form === 'multi') {
    const boxes = [];
    entries.forEach((e, i) => {
      if (e.kind !== 'opt') return;
      const c = el('input', { type: 'checkbox', id: 'onb-o' + i, 'data-id': e.id });
      c.addEventListener('change', () => {
        if (!c.checked) return;
        for (const [o, x] of boxes) if (o !== c && (e.exclusive || x.exclusive)) o.checked = false;
      });
      boxes.push([c, e]);
      choices.append(el('label', { class: 'check', for: 'onb-o' + i }, c, el('span', {}, e.label)));
    });
    const go = el('button', { type: 'button', class: 'primary' }, t('답하기'));
    go.addEventListener('click', () => {
      const picked = boxes.filter(([c]) => c.checked).map(([, e]) => e.id);
      if (!picked.length) { setMsg(msg, t('하나 이상 고르십시오.'), true); return; }
      onbAct('answer', { picked }, go);
    });
    parts.push(choices);
    parts.push(el('div', { class: 'actions' }, go));
  } else {
    entries.forEach((e, i) => {
      if (e.kind === 'text') {
        const input = el('input', { id: 'onb-text', type: 'text', maxlength: '300' });
        const go = el('button', { type: 'button', class: 'primary' }, t('답하기'));
        go.addEventListener('click', () => press(i, { text: input.value }, go));
        enterTo(input, go);
        choices.classList.replace('list', 'text');
        choices.append(el('label', { for: 'onb-text', class: 'sr' }, a.text), input, el('div', { class: 'actions' }, go));
      } else if (e.kind === 'opt' && e.custom) {
        const b = el('button', { type: 'button', class: 'choice' }, e.label);
        const wrap = el('div', { class: 'onb-custom', hidden: true });
        const input = el('input', { id: 'onb-c' + i, type: 'text', maxlength: '300' });
        const go = el('button', { type: 'button', class: 'primary' }, t('답하기'));
        go.addEventListener('click', () => press(i, { text: input.value }, go));
        enterTo(input, go);
        wrap.append(el('label', { for: 'onb-c' + i }, t('직접 적기')), input, el('div', { class: 'actions' }, go));
        b.addEventListener('click', () => { wrap.hidden = false; input.focus(); });
        choices.append(b, wrap);
      } else if (e.kind === 'undecided' || e.kind === 'skip') {
        const b = el('button', { type: 'button' }, e.label);
        b.addEventListener('click', () => press(i, null, b));
        later.append(b);
      } else {
        const b = el('button', { type: 'button', class: 'choice', 'aria-pressed': seg ? 'false' : null }, e.label);
        b.addEventListener('click', () => {
          if (seg) b.setAttribute('aria-pressed', 'true');
          press(i, null, b);
        });
        choices.append(b);
      }
    });
  }
  entries.forEach((e, i) => {
    if (a.form !== 'multi' || (e.kind !== 'undecided' && e.kind !== 'skip')) return;
    const b = el('button', { type: 'button' }, e.label);
    b.addEventListener('click', () => press(i, null, b));
    later.append(b);
  });
  if (!parts.includes(choices)) parts.push(choices);
  if (later.childNodes.length) parts.push(el('p', { class: 'muted later-h' }, t('지금 정하기 어려우면')), later);
  if (a.field) parts.push(el('details', { class: 'muted' }, el('summary', {}, t('어디에 적히나요')), el('span', {}, a.field)));
  parts.push(msg, onbNav(v));
  return parts;
}

function onbLocation(v) {
  const msg = onbMsg(v);
  const path = el('input', { id: 'onb-path', type: 'text', maxlength: '400' });
  path.value = v.suggest || '';
  const parts = [
    el('h2', {}, t('어디에 만들까요')),
    el('p', {}, t('질문은 끝났습니다. 회사 지식 저장소를 만들 폴더를 정하십시오. 없는 폴더나 빈 폴더여야 합니다. 한글과 띄어쓰기가 있어도 됩니다.')),
    el('label', { for: 'onb-path' }, t('만들 폴더')), path,
  ];
  let name = null;
  let mail = null;
  if (v.need_identity) {
    name = el('input', { id: 'onb-name', type: 'text', maxlength: '100' });
    mail = el('input', { id: 'onb-mail', type: 'text', maxlength: '200', inputmode: 'email' });
    parts.push(
      el('h3', {}, t('기록에 남길 이름')),
      el('p', { class: 'muted' }, t('이 PC에 기록에 남길 이름과 메일이 아직 없습니다. 카드와 회사 지식이 바뀔 때마다 누가 바꿨는지 남기는 데 씁니다. 이 회사 지식 저장소에만 적습니다.')),
      el('label', { for: 'onb-name' }, t('이름')), name,
      el('label', { for: 'onb-mail' }, t('메일')), mail);
  }
  const go = el('button', { type: 'button', class: 'primary' }, t('다음'));
  go.addEventListener('click', () => onbAct('location', {
    path: path.value, name: name ? name.value : null, email: mail ? mail.value : null,
  }, go));
  enterTo(path, go);
  parts.push(el('div', { class: 'actions' }, go), msg, onbNav(v));
  return parts;
}

function onbConfirm(v) {
  const msg = onbMsg(v);
  const dl = el('dl');
  const row = (k, x) => { if (x) dl.append(el('dt', {}, k), el('dd', {}, x)); };
  row(t('만들 폴더'), v.path);
  row(t('회사 이름'), v.company);
  if (v.who) row(t('기록에 남길 이름'), v.who.name + ' <' + v.who.email + '>');
  const und = v.undecided || [];
  const go = el('button', { type: 'button', class: 'primary' }, t('만들기'));
  go.addEventListener('click', () => {
    busyButton(go, t('만드는 중'));
    onbAct('create', null, go);
  });
  const back = el('button', { type: 'button' }, t('폴더 고치기'));
  back.addEventListener('click', () => onbAct('back', null, back));
  const parts = [el('h2', {}, t('이대로 만들까요')), dl];
  if (und.length) {
    parts.push(el('p', {}, t('미정(나중에)으로 둔 칸 {n}개. 그 칸에 기대는 일만 멈추고, 첫 카드에서 에이전트와 함께 채울 수 있습니다.', { n: und.length })),
      el('details', { class: 'muted' }, el('summary', {}, t('미정으로 둔 칸 보기')), el('ul', {}, ...und.map(u => el('li', {}, u)))));
  }
  if (v.estimated) parts.push(el('p', { class: 'muted' }, t('묻지 않고 채워 (추정)을 붙일 칸 {n}개.', { n: v.estimated })));
  parts.push(el('p', { class: 'muted' }, t('만들기를 누르면 폴더를 만들고 첫 기록을 남긴 뒤 Dendra에 연결합니다. 모델은 부르지 않습니다.')),
    el('div', { class: 'actions' }, go, back), msg);
  return parts;
}

function shortFolder(path) {
  const sep = path.includes('\\') ? '\\' : '/';
  const parts = path.split(/[\\/]/).filter(Boolean);
  const name = parts.pop() || path;
  const parent = parts.pop();
  if (parent === 'Documents') return t('문서') + sep + name;
  const home = /^(users|home)$/i.test(parts[parts.length - 1] || '');
  return parent && !home && !/:$/.test(parent) ? '…' + sep + parent + sep + name : '…' + sep + name;
}

function onbPathLine(v) {
  const text = el('span', {});
  const btn = el('button', { type: 'button', class: 'link', 'aria-expanded': 'false' });
  let full = false;
  const show = () => {
    const path = full ? v.path : shortFolder(v.path);
    text.textContent = v.created ? t('만든 곳: {path}', { path }) : t('연결한 곳: {path}', { path });
    btn.textContent = full ? t('짧게 보기') : t('전체 경로 보기');
    btn.setAttribute('aria-expanded', String(full));
  };
  btn.addEventListener('click', () => { full = !full; show(); });
  show();
  return el('li', { class: 'onb-where' }, text, ' ', btn);
}

function onbDone(v) {
  const go = fill => { leaveOnboard(); reloadAll(); openNewCard(fill); };
  const picks = el('div', { class: 'choices list', role: 'group', 'aria-label': t('첫 카드 예시') });
  const some = (v.first_cards || []).length ? v.first_cards : TODAY_IDEAS.map(f => ({ title: f() }));
  for (const c of some) {
    const b = el('button', { type: 'button', class: 'choice' }, el('span', {}, c.title));
    b.addEventListener('click', () => go({ title: c.title, conditions: c.done || [], ask: c.ask, note: t('예시입니다. 내 일에 맞게 고쳐서 만들면 됩니다.') }));
    picks.append(b);
  }
  const own = el('button', { type: 'button', class: 'choice' }, el('span', {}, t('직접 쓰기')));
  own.addEventListener('click', () => go(null));
  picks.append(own);
  const docs = el('button', { type: 'button', class: 'primary' }, t('가지고 있는 문서로 채우기'));
  docs.addEventListener('click', () => { leaveOnboard(); reloadAll(); window.Fill.open(); });
  const later = el('button', { type: 'button' }, t('카드 화면으로'));
  later.addEventListener('click', () => { leaveOnboard(); reloadAll(); });
  const lines = el('ul', { class: 'onb-lines' }, ...(v.path ? [onbPathLine(v)] : []), ...(v.lines || []).map(l => el('li', {}, l)));
  api('/api/questions').then(q => {
    if (q.view && q.view.open && q.view.open.length) lines.append(el('li', {}, t('나머지는 지금 답하지 않아도 됩니다. 일하다 필요할 때 하나씩 묻고, 몽글의 보고에서도 답할 수 있습니다.')));
  }).catch(() => {});
  if (typeof loadSetup === 'function') loadSetup(false);
  if (typeof Agents !== 'undefined') Agents.setup();
  return [
    el('h2', {}, v.created ? t('회사 지식 저장소를 만들었습니다') : t('지식 저장소를 연결했습니다')),
    lines,
    ...(v.created ? [onbGoal()] : []),
    ...(v.created ? [
      el('h3', {}, t('가지고 있는 문서가 있다면')),
      el('p', {}, t('안내문, 가격표, 하는 법을 올리면 회사가 알아 둘 것을 뽑아 드립니다. 첫 일부터 그 내용으로 합니다.')),
      el('div', { class: 'actions' }, docs),
    ] : []),
    el('h3', {}, t('첫 카드')),
    el('p', {}, t('맡길 일 하나를 카드로 만듭니다. 예시를 고르면 말할 거리가 채워집니다. 고쳐서 만들어도 됩니다.')),
    picks,
    el('div', { class: 'actions' }, later),
    el('h3', {}, t('함께 일할 친구들을 소개할게요')),
    el('p', {}, t('먼지처럼 작지만 할 일은 똑 부러지게 하는 셋이에요. 화면 곳곳을 돌아다니다가, 눌러 보면 말도 걸어요.')),
    Bots.intro(),
    el('p', { class: 'muted' }, t('너무 분주하면 개인 설정에서 쉬게 할 수 있어요.')),
    el('h3', {}, t('개인 설정(나중에 해도 됩니다)')),
    el('p', { class: 'muted' }, v.personal || ''),
  ];
}

function onbGoal() {
  const input = el('input', { id: 'onb-goal', type: 'text', maxlength: '200', placeholder: t('예: 올해 안에 다음 게임을 낸다') });
  const save = el('button', { type: 'button' }, t('저장'));
  const box = el('div', {}, el('label', { for: 'onb-goal' }, t('우리의 목표 한 줄(비워 두어도 됩니다)')), el('div', { class: 'svcrow' }, input, save));
  save.addEventListener('click', async () => {
    if (!input.value.trim()) return;
    save.disabled = true;
    try {
      await post('/api/team/goal', { company: [input.value.trim()] });
      box.replaceChildren(el('p', { class: 'muted' }, t('목표를 적었습니다. 다음 일부터 실립니다.')));
      Team.load();
    } catch (e) {
      save.disabled = false;
      toast(e.message, true);
    }
  });
  return box;
}



function rightToggle() {
  const cols = $('cols');
  const btn = $('toggle-right');
  const apply = closed => {
    cols.classList.toggle('right-closed', closed);
    btn.setAttribute('aria-expanded', String(!closed));
    const label = closed ? t('오른쪽 칸 펴기') : t('오른쪽 칸 접기');
    btn.setAttribute('aria-label', label);
    btn.title = label;
  };
  const slim = matchMedia('(max-width: 900px)');
  const fit = () => apply(slim.matches || localStorage.getItem('dendra.right') === 'closed');
  fit();
  slim.addEventListener('change', fit);
  btn.addEventListener('click', () => {
    const closed = !cols.classList.contains('right-closed');
    if (!slim.matches) localStorage.setItem('dendra.right', closed ? 'closed' : 'open');
    apply(closed);
  });
  const left = $('toggle-left');
  const drawer = open => {
    cols.classList.toggle('left-open', open);
    left.setAttribute('aria-expanded', String(open));
    const label = open ? t('카드 목록 접기') : t('카드 목록 펴기');
    left.setAttribute('aria-label', label);
    left.title = label;
  };
  left.addEventListener('click', () => drawer(!cols.classList.contains('left-open')));
  $('left').addEventListener('click', e => { if (e.target.closest('button')) drawer(false); });
  $('mid').addEventListener('click', () => drawer(false));
  document.addEventListener('keydown', e => { if (e.key === 'Escape') drawer(false); });
}

async function reloadAll() {
  const b = $('reload');
  b.classList.add('busy');
  b.setAttribute('aria-busy', 'true');
  if (window.loadQuestions) window.loadQuestions();
  if (typeof loadApprovals === 'function') loadApprovals();
  loadRoles();
  try {
    await Promise.all([
      loadTree(),
      loadCards().then(() => (currentCard != null ? showCard(currentCard) : null)),
    ]);
    if (chatNode != null) await loadHistory(chatNode);
  } finally {
    b.classList.remove('busy');
    b.removeAttribute('aria-busy');
  }
}

let companyNow = '';

function companyEditor() {
  const form = $('company-form');
  const input = $('company-name');
  const open = on => {
    form.hidden = !on;
    $('company-edit').hidden = on;
    $('repo').hidden = on;
    if (on) { input.value = companyNow; input.focus(); input.select(); }
  };
  $('company-edit').addEventListener('click', () => open(true));
  $('company-cancel').addEventListener('click', () => open(false));
  input.addEventListener('keydown', ev => { if (ev.key === 'Escape') open(false); });
  form.addEventListener('submit', async ev => {
    ev.preventDefault();
    const name = input.value.trim();
    if (!name) { input.focus(); return; }
    if (name === companyNow) { open(false); return; }
    const save = form.querySelector('button[type=submit]');
    save.disabled = true;
    try {
      const v = await post('/api/company/name', { name });
      toast(v.message, v.saved ? false : 'note');
      open(false);
      await loadCards();
      if (window.loadQuestions) window.loadQuestions();
    } catch (e) {
      toast(t('회사 이름을 고치지 못했습니다: {why}', { why: e.message }), true);
    } finally {
      save.disabled = false;
    }
  });
}

document.addEventListener('DOMContentLoaded', () => {
  rightToggle();
  chat();
  companyEditor();
  newCardForm();
  document.addEventListener('keydown', ev => {
    if (ev.key !== 'Escape' || ev.isComposing || ev.defaultPrevented || !$('new-form').hidden) return;
    const box = document.querySelector('#card .cedit');
    if (box) { ev.preventDefault(); box._esc(); }
  });
  window.addEventListener('beforeunload', ev => {
    if (closedWindow ? !unsentLeft : !(Slots.waiting() || [...cardDrafts.values()].some(cardDraftDirty))) return;
    ev.preventDefault();
    ev.returnValue = '';
  });
  setupPanel();
  $('reload').addEventListener('click', reloadAll);
  if (!KEY) { reopen(); return; }
  window.addEventListener('focus', () => {
    if (!closedWindow) { loadCards(); listen(); if (window.loadQuestions) window.loadQuestions(); }
  });
  const opened = /^#(\d{1,7})$/.exec(location.hash);
  reloadAll().then(() => {
    const n = opened ? Number(opened[1]) : null;
    if (n != null && currentCard == null && cards.some(c => c.number === n)) showCard(n);
  });
  listen();
  api('/api/ping').then(v => { for (const n of v.notices || []) toast(n, true); }).catch(() => {});
});
