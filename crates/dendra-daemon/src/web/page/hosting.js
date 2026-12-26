//
'use strict';

(() => {
  const W = {
    title: t('회사 저장소 공유'),
    sync: t('받아 오기'),
    share: t('올리기'),
    keep: t('내 변경 보관하고 회사 것 받기'),
    keepSure: t('한 번 더 누르면 보관하고 받습니다'),
    guide: t('저장소 나누기 안내'),
    guarded: t('서버 쪽 막기 있음'),
    unguarded: t('서버 쪽 막기 없음'),
    me: t('나의 자리'),
    staff: t('직원'),
    approver: t('승인권자'),
    toStaff: t('직원으로 정하기'),
    toApprover: t('승인권자로 정하기'),
  };
  let conflict = null;
  let busy = false;

  function box() { return $('hosting'); }

  async function act(path, body, btns) {
    if (busy) return;
    busy = true;
    btns.forEach(b => { b.disabled = true; });
    try {
      const v = await post(path, body);
      const view = v.view || v;
      conflict = view.conflict || null;
      const said = (view.done || []).concat(view.notices || []);
      if (said.length) toast(said[0], !!view.conflict);
      render(view);
    } catch (e) {
      if (!(typeof Reopen === 'function' && e instanceof Reopen)) toast(e.message, true);
      btns.forEach(b => { b.disabled = false; });
    } finally {
      busy = false;
    }
  }

  function repoItem(r) {
    const hosted = !!(r.remote && r.host);
    const kids = [
      el('div', { class: 'setup-head' },
        el('strong', {}, r.name),
        r.host ? badge(r.host === 'github' ? 'GitHub' : 'GitLab', 'st-rest') : null,
        r.ahead ? badge(t('올릴 것 {n}', { n: r.ahead }), 'st-check') : null,
        r.behind ? badge(t('받을 것 {n}', { n: r.behind }), 'st-check') : null,
        r.guard === true ? badge(W.guarded, 'st-rest') : null,
        hosted && r.guard !== true ? badge(W.unguarded, 'st-check') : null),
    ];
    for (const l of r.lines || []) kids.push(el('p', {}, l));
    if ((r.guarded || []).length) {
      kids.push(el('ul', { class: 'hfiles', 'aria-label': t('승인자가 봐야 하는 파일') },
        ...r.guarded.slice(0, 20).map(f => el('li', {}, f))));
    }
    if (!hosted) {
      kids.push(el('p', { class: 'hcmd' }, el('code', {}, t('dndr hosting create --host github --repo <주인/이름>'))));
      return el('li', { class: 'hrepo' }, ...kids);
    }
    const repo = r.main ? null : r.name;
    const sync = el('button', { type: 'button' }, W.sync);
    const share = el('button', { type: 'button', class: 'primary' }, W.share);
    share.disabled = !r.ahead;
    const btns = [sync, share];
    sync.addEventListener('click', () => act('/api/hosting/sync', { repo }, btns));
    share.addEventListener('click', () => act('/api/hosting/share', { repo }, btns));
    if (conflict && conflict.repo === r.name) {
      const c = el('div', { class: 'setup-plan hconf', role: 'alert' });
      if (conflict.message) c.append(el('p', {}, conflict.message));
      c.append(el('ul', {}, ...conflict.files.map(f => el('li', {}, f))));
      const keep = el('button', { type: 'button' }, W.keep);
      let armed = false;
      keep.addEventListener('click', () => {
        if (!armed) { armed = true; keep.textContent = W.keepSure; return; }
        act('/api/hosting/sync', { repo, keep_theirs: true }, [keep, sync, share]);
      });
      c.append(el('div', { class: 'actions' }, keep));
      kids.push(c);
    }
    kids.push(el('div', { class: 'setup-acts' }, sync, share));
    return el('li', { class: 'hrepo' }, ...kids);
  }

  function meItem(v) {
    const me = v.me || { role: 'approver' };
    const staff = me.role === 'staff';
    const to = el('button', { type: 'button' }, staff ? W.toApprover : W.toStaff);
    to.addEventListener('click', () => act('/api/hosting/me', { role: staff ? 'approver' : 'staff' }, [to]));
    return el('li', { class: 'hrepo hme' },
      el('div', { class: 'setup-head' },
        el('strong', {}, W.me),
        badge(staff ? W.staff : W.approver, 'st-rest')),
      v.me_help ? el('p', { class: 'muted' }, v.me_help) : null,
      el('div', { class: 'setup-acts' }, to));
  }

  function render(v) {
    const b = box();
    if (!b) return;
    const repos = v.repos || [];
    b.hidden = false;
    b.replaceChildren(...[
      el('h3', { id: 'h-hosting' }, W.title),
      el('ul', { class: 'setup-list hlist' }, meItem(v), ...repos.map(r => repoItem(r))),
      v.guide ? keepOpen(el('details', { class: 'hguide' }, el('summary', {}, W.guide), el('p', {}, v.guide)), 'hosting:guide') : null].filter(Boolean));
  }

  async function load() {
    const b = box();
    if (!b || busy) return;
    try {
      const v = await api('/api/hosting?check=1');
      render(v.view || v);
    } catch (e) {
      if (!(typeof Reopen === 'function' && e instanceof Reopen)) {
        b.hidden = false;
        b.replaceChildren(el('h3', {}, W.title), el('p', { class: 'muted' }, e.message));
      }
    }
  }

  document.addEventListener('DOMContentLoaded', () => {
    const open = $('setup-open');
    if (open) open.addEventListener('click', () => setTimeout(() => { if (!$('setup').hidden) load(); }, 0));
    const again = $('setup-again');
    if (again) again.addEventListener('click', load);
  });
})();
