//
'use strict';

function setupBadge(it) {
  switch (it.state) {
    case 'ok': return [t('됨'), 'st-done'];
    case 'missing': return [t('없음'), it.required ? 'st-check' : 'st-rest'];
    case 'login': return [t('로그인 필요'), 'st-check'];
    case 'unknown': return [t('확인 못 함'), it.required ? 'st-check' : 'st-rest'];
    case 'error': return [t('오류'), 'st-bad'];
    default: return ['?', 'st-rest'];
  }
}

let setupBusy = false;
let setupPoll = null;
let setupOpen = null;
let setupJob = null;
let setupScroll = false;
let setupHostOpen = false;
const setupDraft = new Map();

function rowKey(it) {
  return it.id + (it.service ? ':' + it.service : '');
}

async function loadSetup(fresh) {
  if (setupBusy) return;
  setupBusy = true;
  clearTimeout(setupPoll);
  const list = $('setup-list');
  const again = $('setup-again');
  again.disabled = true;
  if (!list.dataset.loaded) list.replaceChildren(el('li', { class: 'muted' }, t('확인하는 중(몇 초 걸립니다)')));
  let busy = false;
  try {
    const v = await api('/api/setup' + (fresh ? '?fresh=1' : ''));
    const job = v.job || null;
    const running = !!(job && job.state === 'running');
    busy = !!v.checking || running;
    noticeJob(job);
    const all = (v.items || []).filter(it => !(it.id === 'git_identity' && it.state === 'missing' && !it.can_set));
    const hostOnly = it => !it.service && (it.id === 'gh' || it.id === 'glab') && it.state !== 'ok' && it.state !== 'error'
      && !(job && job.tool === it.id);
    const items = all.filter(it => !hostOnly(it)).map(it => setupItem(it, job));
    const host = all.filter(hostOnly);
    if (host.length) items.push(hostFold(host, job));
    if (items.length) list.dataset.loaded = '1';
    const head = v.checking ? [el('li', { class: 'muted' }, items.length ? t('다시 확인하는 중') : t('확인하는 중(몇 초 걸립니다)'))] : [];
    const focused = document.activeElement && list.contains(document.activeElement) ? document.activeElement.id : null;
    list.replaceChildren(...head, ...items);
    if (focused && $(focused)) $(focused).focus();
    for (const b of list.querySelectorAll('button[data-run]')) b.disabled = running;
    const opened = list.querySelector('.setup-plan, .setup-id');
    if (opened && setupScroll) {
      setupScroll = false;
      opened.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
      if (opened.classList.contains('setup-id')) opened.querySelector('input').focus({ preventScroll: true });
    }
  } catch (e) {
    if (!(e instanceof Reopen)) list.replaceChildren(el('li', { class: 'warn' }, t('확인하지 못했습니다: {why}', { why: e.message })));
  } finally {
    setupBusy = false;
    again.disabled = busy;
  }
  if (busy && !$('setup').hidden && !closedWindow) setupPoll = setTimeout(() => loadSetup(false), 1000);
}

function hostFold(host, job) {
  const box = el('details', { class: 'setup-host' },
    el('summary', {}, t('GitHub·GitLab 도구: 코드 저장소를 쓰는 회사에만 필요')),
    el('ul', {}, ...host.map(it => setupItem(it, job))));
  box.open = setupHostOpen;
  box.addEventListener('toggle', () => { setupHostOpen = box.open; });
  return el('li', {}, box);
}

function noticeJob(job) {
  const was = setupJob;
  setupJob = job;
  if (!job || job.state === 'running' || !was || was.state !== 'running') return;
  if (was.tool !== job.tool || was.action !== job.action) return;
  if (job.action === 'install' || job.error) toast(job.name + ' · ' + job.message, !!job.error);
}

async function runSetup(it, action, msg) {
  try {
    await post('/api/setup/run', { tool: it.id, action });
    setupOpen = null;
    setupJob = { tool: it.id, action: action === 'install' ? 'install' : 'login', state: 'running' };
    loadSetup(false);
    return true;
  } catch (e) {
    if (e instanceof Reopen) return false;
    if (msg) setMsg(msg, e.message, true);
    else toast(it.name + ' · ' + e.message, false);
    return false;
  }
}

function setupItem(it, job) {
  const [text, cls] = setupBadge(it);
  const ok = it.state === 'ok';
  const idKey = rowKey(it) + '/identity';
  const idOpen = !!it.can_set && setupOpen === idKey;
  let right;
  if (ok) right = it.version ? el('span', { class: 'muted ver', title: it.detail || '' }, it.version) : null;
  else if (it.can_set) {
    right = idOpen ? null : el('button', { type: 'button', class: 'setup-write', 'aria-expanded': 'false' }, t('적기'));
    right?.addEventListener('click', () => { setupOpen = idKey; setupScroll = true; loadSetup(false); });
  } else right = el('span', { class: 'muted' }, it.required ? t('꼭 필요') : t('선택'));
  const head = el('div', { class: 'setup-head' },
    el('strong', {}, it.service ? it.name + ' · ' + it.service : it.name), badge(text, cls), right);
  const li = el('li', { 'data-id': rowKey(it), title: ok && !it.version ? it.detail || '' : null }, head);
  if (ok) return li;
  if (it.can_set) {
    if (idOpen) li.append(el('p', {}, it.detail), identityForm(it));
    return li;
  }
  const mine = job && job.tool === it.id && !it.service ? job : null;
  const waiting = mine && mine.state === 'running';
  if (waiting && mine.action === 'login') {
    li.append(el('div', { class: 'setup-job', role: 'status' }, el('span', { class: 'setup-spin', 'aria-hidden': 'true' }),
      el('span', {}, mine.message)));
    if (mine.fallback) li.append(fallbackLink(it));
    return li;
  }
  if (it.version) li.append(el('div', { class: 'muted ver' }, it.version));
  li.append(el('p', {}, it.detail));
  if (waiting) {
    li.append(el('div', { class: 'setup-job', role: 'status' }, el('span', { class: 'setup-spin', 'aria-hidden': 'true' }),
      el('span', {}, mine.message)));
  } else if (mine && mine.state === 'failed') {
    li.append(el('p', { class: 'setup-note' + (mine.error ? ' warn' : ' check') }, mine.message));
  }
  const acts = el('div', { class: 'setup-acts' });
  if (it.install && it.install.blocked) {
    li.append(el('p', { class: 'setup-note' }, it.install.blocked));
  } else if (it.install) {
    const key = rowKey(it) + '/install';
    const open = setupOpen === key;
    const b = el('button', { type: 'button', 'aria-expanded': String(open), 'data-run': '1' }, it.install.label);
    b.addEventListener('click', () => {
      setupOpen = open ? null : key;
      setupScroll = !open;
      loadSetup(false);
    });
    acts.append(b);
    if (open) li.append(acts, planBox(it, it.install));
  } else if (it.login) {
    const b = el('button', { type: 'button', 'data-run': '1' }, it.login.label);
    b.addEventListener('click', () => { b.disabled = true; runSetup(it, 'login'); });
    acts.append(b);
  }
  if (typeof it.url === 'string' && it.url.startsWith('https://')) {
    acts.append(el('a', { href: it.url, target: '_blank', rel: 'noopener noreferrer' }, t('공식 안내 열기')));
  }
  if (!li.contains(acts) && acts.children.length) li.append(acts);
  if (mine && mine.fallback && !waiting && it.login) li.append(fallbackLink(it));
  return li;
}

function fallbackLink(it) {
  const b = el('button', { type: 'button', class: 'setup-fallback' }, t('브라우저에서 끝나지 않나요? 창에서 로그인'));
  b.addEventListener('click', () => { b.disabled = true; runSetup(it, 'login_window'); });
  return el('div', { class: 'setup-fb' }, b);
}

function planBox(it, plan) {
  const box = el('div', { class: 'setup-plan', id: 'plan-' + it.id, role: 'group', 'aria-label': t('{name} 설치 안내', { name: it.name }) });
  box.append(el('ul', {}, ...(plan.lines || []).map((l, i) => el('li', { class: i === 2 && plan.admin ? 'admin' : null }, l))));
  const a = plan.agree;
  if (a && typeof a.url === 'string' && a.url.startsWith('https://')) {
    box.append(el('p', { class: 'agree' }, a.text + ' ',
      el('a', { href: a.url, target: '_blank', rel: 'noopener noreferrer' }, a.label)));
  }
  const more = el('details', { class: 'setup-more' }, el('summary', {}, t('자세히')));
  if ((plan.more || []).length) more.append(el('ul', {}, ...plan.more.map(l => el('li', {}, l))));
  more.append(el('div', { class: 'cmd', title: t('띄울 명령') }, el('code', {}, plan.shown)));
  if (typeof plan.source === 'string' && plan.source.startsWith('https://')) {
    more.append(el('a', { href: plan.source, target: '_blank', rel: 'noopener noreferrer' }, t('근거: 공식 안내')));
  }
  box.append(keepOpen(more, 'setup:' + it.id));
  const msg = el('p', { class: 'msg', 'aria-live': 'polite' });
  const cancel = el('button', { type: 'button' }, t('그만두기'));
  cancel.addEventListener('click', () => { setupOpen = null; loadSetup(false); });
  const go = el('button', { type: 'button', class: 'primary', 'data-run': '1' }, t('설치 시작'));
  go.addEventListener('click', async () => {
    go.disabled = true;
    cancel.disabled = true;
    if (!(await runSetup(it, 'install', msg))) {
      go.disabled = false;
      cancel.disabled = false;
    }
  });
  box.append(el('div', { class: 'actions' }, cancel, go), msg);
  return box;
}

function identityForm(it) {
  const key = rowKey(it);
  const d = setupDraft.get(key) || { name: '', email: '' };
  const base = 'idf-' + (it.service ? 'svc-' + [...it.service].map(c => c.codePointAt(0).toString(36)).join('') : 'kn');
  const name = el('input', { id: base + '-n', type: 'text', maxlength: '100', autocomplete: 'name' });
  const mail = el('input', { id: base + '-m', type: 'text', maxlength: '200', inputmode: 'email', autocomplete: 'email' });
  name.value = d.name;
  mail.value = d.email;
  const keep = () => setupDraft.set(key, { name: name.value, email: mail.value });
  name.addEventListener('input', keep);
  mail.addEventListener('input', keep);
  const msg = el('p', { class: 'msg', 'aria-live': 'polite' });
  const cancel = el('button', { type: 'button' }, t('그만두기'));
  cancel.addEventListener('click', () => { setupOpen = null; loadSetup(false); });
  const save = el('button', { type: 'button', class: 'primary' }, t('이 저장소에 적기'));
  save.addEventListener('click', async () => {
    save.disabled = true;
    try {
      const body = { name: name.value, email: mail.value };
      if (it.service) body.service = it.service;
      await post('/api/setup/identity', body);
      setupDraft.delete(key);
      setupOpen = null;
      toast(t('기록에 남길 이름을 적었습니다'), false);
      loadSetup(false);
    } catch (e) {
      if (e instanceof Reopen) return;
      setMsg(msg, e.message, true);
      save.disabled = false;
    }
  });
  mail.addEventListener('keydown', e => { if (e.key === 'Enter' && !e.isComposing) save.click(); });
  return el('div', { class: 'setup-id' },
    el('label', { for: name.id }, t('이름')), name,
    el('label', { for: mail.id }, t('메일')), mail,
    el('div', { class: 'actions' }, cancel, save), msg);
}

function setupPanel() {
  $('setup-open').addEventListener('click', () => {
    const s = $('setup');
    s.hidden = !s.hidden;
    if (!s.hidden) { loadSetup(false); Agents.setup(); }
  });
  $('setup-close').addEventListener('click', () => { $('setup').hidden = true; });
  document.addEventListener('keydown', ev => {
    if (ev.key === 'Escape' && !ev.isComposing && !$('setup').hidden && !onboarding) $('setup').hidden = true;
  });
  $('setup-again').addEventListener('click', () => { loadSetup(true); Agents.setup(); });
}
