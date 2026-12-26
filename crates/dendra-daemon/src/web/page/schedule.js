'use strict';

(() => {
  const AUTH = { login: t('본인 로그인'), api_key: t('API 키') };

  function every(m) {
    if (m == null) return t('한 번');
    if (m % 10080 === 0) return t('{n}주마다', { n: m / 10080 });
    if (m % 1440 === 0) return t('{n}일마다', { n: m / 1440 });
    if (m % 60 === 0) return t('{n}시간마다', { n: m / 60 });
    return t('{n}분마다', { n: m });
  }

  function state(s) {
    if (s.off_reason) return badge(t('꺼짐: {why}', { why: s.off_reason }), 'st-rest');
    const o = s.last_outcome;
    if (!o) return badge(t('아직 돌지 않음'), 'st-rest');
    if (o === 'completed' || o === 'success') return badge(t('지난 실행 끝남'), 'st-done');
    if (o === 'not_started' || o === 'error') return badge(t('지난 실행 오류'), 'st-bad');
    return badge(t('지난 실행 멈춤'), 'st-check');
  }

  function caps(s) {
    const v = [];
    if (s.max_runs != null) v.push(t('{runs}/{max}번', { runs: s.runs || 0, max: s.max_runs }));
    if (s.expires_at) v.push(t('{when} 만료', { when: when(s.expires_at) }));
    return v.join(' · ');
  }

  function item(s) {
    const target = s.card != null ? num3(s.card) : t('대화 {n}', { n: s.node_id });
    const next = s.off_reason ? t('꺼짐') : s.next_at ? when(s.next_at) : t('끝남');
    const cap = caps(s);
    const tip = [
      s.message,
      t('예약 {id}', { id: s.id }) + ' · ' + every(s.every_minutes) + ' · ' + (AUTH[s.auth] || s.auth) + ' · ' + s.permission_mode
        + (cap ? ' · ' + cap : ''),
      s.off_reason ? t('꺼짐: {why}', { why: s.off_reason }) + ' ' + t('(지우지 않았습니다)') : '',
      s.last_at ? t('지난 실행 {when}', { when: when(s.last_at) }) + ' ' + (s.last_outcome || '') : t('아직 돌지 않음'),
    ].filter(Boolean).join('\n');
    const b = el('button', { type: 'button', title: tip },
      dot(state(s)),
      el('span', { class: 'what' }, s.message),
      el('span', { class: 'where' }, next + ' · ' + target + ' · ' + every(s.every_minutes) + (cap ? ' · ' + cap : '')));
    b.addEventListener('click', () => {
      if (s.card != null) showCard(s.card); else openChat(s.node_id);
    });
    return el('li', {}, b);
  }

  function sourceLabel(ref) {
    const s = String(ref);
    const heads = [
      ['맡기기 승인 기다림', t('맡기기 승인 기다림')],
      ['맡긴 일 결과 이어가기', t('맡긴 일 결과 이어가기')],
      ['큐레이터 하루 정리', t('폴폴의 하루 정리')],
    ];
    for (const [head, shown] of heads) {
      if (s.startsWith(head)) return shown + s.slice(head.length);
    }
    return s;
  }

  function readyItem(r) {
    const target = r.card != null ? num3(r.card) : t('대화 {n}', { n: r.node_id });
    const card = r.card != null && r.source === 'handoff' ? cards.find(c => c.number === r.card) : null;
    const first = card ? t('앞 일의 결과를 이어받아 할 일: {title}', { title: card.title }) : String(r.message).split('\n')[0];
    const o = r.options || {};
    const head = el('h3', { class: 'atitle' }, first);
    const again = String(r.source_ref).startsWith('맡긴 일 결과 이어가기');
    const approve = String(r.source_ref).startsWith('맡기기 승인 기다림');
    const go = el('button', { type: 'button', class: 'primary' }, again ? t('이어가기') : t('시작'));
    const look = el('button', { type: 'button' }, r.card != null ? t('카드 보기') : t('대화 보기'));
    look.addEventListener('click', () => {
      if (r.card != null) showCard(r.card); else openChat(r.node_id);
    });
    go.addEventListener('click', async () => {
      go.disabled = true;
      try {
        const v = await post('/api/ready/start', { id: r.id });
        toast((v.notices && v.notices[0]) || t('시작했습니다.'));
      } catch (e) {
        if (!(typeof Reopen === 'function' && e instanceof Reopen)) toast(t('시작하지 못했습니다: {err}', { err: e.message }), true);
      }
      load();
      if (typeof loadCards === 'function') loadCards();
    });
    return el('article', { class: 'grp aitem', 'aria-label': first },
      el('p', { class: 'ameta' }, t('{from}에서 준비됨', { from: sourceLabel(r.source_ref) }) + ' · ' + when(r.created_at)),
      head,
      el('p', { class: 'areason' }, target + ' · ' + t('권한 방식 {mode}', { mode: o.permission_mode || '-' }) + (o.model ? ' · ' + o.model : '')),
      approve ? el('pre', { class: 'areason' }, t('에이전트가 맡기려 한 메시지(사람이 쓴 글이 아닙니다):') + '\n' + String(r.message)) : null,
      el('p', { class: 'aask' }, badge(t('확인 필요'), 'st-check dot'),
        el('span', {}, approve
          ? t('맡기기 상한에 닿아 에이전트가 맡기지 못한 일입니다. 누르면 사람의 턴으로 시작하고 작업 대장에 시작한 사람으로 남습니다.')
          : t('구독 로그인이라 스스로 시작하지 않습니다. 누르면 작업 대장에 시작한 사람으로 남습니다.'))),
      el('div', { class: 'actions ready-go' }, go, look));
  }

  function renderReady(ready) {
    const nav = document.getElementById('ready-nav');
    const box = document.getElementById('ready-box');
    if (!nav || !box) return;
    const n = ready.length;
    nav.hidden = !n || (typeof onboarding !== 'undefined' && onboarding);
    document.getElementById('ready-n').textContent = String(n);
    nav.title = t('시작 기다림 {n}건', { n });
    nav.setAttribute('aria-label', t('시작 기다림 {n}건', { n }));
    const sig = JSON.stringify(ready.map(r => r.id));
    if (box.dataset.sig === sig) return;
    box.dataset.sig = sig;
    box.hidden = !n;
    if (!n) { box.replaceChildren(); return; }
    box.replaceChildren(
      el('h2', { id: 'h-ready', class: 'gh' }, t('시작 기다림'), el('span', { class: 'n' }, String(n))),
      ...ready.map(readyItem),
      el('p', { class: 'appr-note' }, t('예약과 넘기기를 Dendra가 준비했습니다. 시작은 사람이 합니다.')));
  }

  function openReady() {
    if ($('cols').classList.contains('right-closed')) $('toggle-right').click();
    const box = document.getElementById('ready-box');
    box.scrollIntoView({ block: 'start', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
    const first = box.querySelector('button.primary');
    if (first) first.focus({ preventScroll: true });
  }

  async function load() {
    const sec = document.getElementById('sched-sec');
    const box = document.getElementById('schedules');
    if (!sec || !box || !KEY || closedWindow) return;
    let v;
    try {
      v = await api('/api/schedules');
    } catch (e) {
      return;
    }
    const list = v.schedules || [];
    sec.hidden = !list.length;
    box.replaceChildren(...list.map(item));
    readyNow = v.ready || [];
    renderReady(readyNow);
    if (window.Desk) window.Desk.changed();
  }

  let readyNow = [];
  window.Ready = { list: () => readyNow, item: r => readyItem(r) };

  document.addEventListener('DOMContentLoaded', () => {
    const nav = document.getElementById('ready-nav');
    if (nav) nav.addEventListener('click', openReady);
    load();
    window.addEventListener('focus', load);
    setInterval(() => { if (document.visibilityState === 'visible') load(); }, 20000);
    const r = document.getElementById('reload');
    if (r) r.addEventListener('click', load);
  });
})();
