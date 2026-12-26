'use strict';

(() => {
  const LIMIT_HIGH = 80;
  const NAME = { five_hour: t('5시간'), seven_day: t('7일'), seven_day_opus: t('7일') + ' Opus', seven_day_sonnet: t('7일') + ' Sonnet' };
  const AUTH = { login: t('구독'), api_key: t('API 키'), cloud: t('클라우드'), profile: t('프로필') };
  const WHO = { claude: 'Claude', codex: 'Codex' };
  const TIME = new Intl.DateTimeFormat(LOCALE, {
    month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hour12: false,
  });

  function level(w, overall) {
    const st = w.status || overall || '';
    const p = w.used_pct;
    if (st === 'rejected' || (p != null && p >= 100)) return 'full';
    if (st === 'allowed_warning' || (p != null && p >= LIMIT_HIGH)) return 'high';
    return 'ok';
  }

  function item(seen, w) {
    const lv = level(w, seen.status);
    const name = NAME[w.name] || w.name || t('한도');
    const who = (WHO[seen.provider] || seen.provider) + ' ' + (AUTH[seen.auth] || seen.auth);
    const pct = w.used_pct == null ? null : w.used_pct;
    const said = lv === 'full' ? t('다 씀') : (pct == null ? (lv === 'high' ? t('높음') : '') : pct + '%');
    const tip = [t('{who} 사용 한도', { who }) + ' · ' + name];
    if (pct != null) tip.push(t('{pct}% 사용', { pct }));
    if (lv === 'full') tip.push(t('다 썼습니다'));
    else if (lv === 'high') tip.push(t('높음'));
    if (w.resets_at != null) tip.push(t('{when} 초기화', { when: TIME.format(new Date(w.resets_at * 1000)) }));
    tip.push(t('에이전트를 쓴 양입니다. 다 쓰면 초기화 때까지 에이전트가 멈춥니다.'));
    const label = (seen.auth === 'login' ? '' : (AUTH[seen.auth] || seen.auth) + ' ') + name;
    return el('span', { class: 'lim lv-' + lv, title: tip.join(', '), 'aria-label': tip.join(', ') },
      el('span', { class: 'lim-n' }, label),
      pct == null ? null : el('progress', { max: '100', value: String(Math.min(pct, 100)), 'aria-hidden': 'true' }),
      said ? el('span', { class: 'lim-v' }, said) : null);
  }

  async function load() {
    const box = $('limits');
    if (!box) return;
    let v;
    try {
      v = await api('/api/limits');
    } catch (e) {
      return;
    }
    const list = [];
    for (const seen of v.limits || []) for (const w of seen.windows || []) list.push(item(seen, w));
    if (list.length) list.unshift(el('span', { class: 'lim-head' }, t('사용 한도')));
    box.replaceChildren(...list);
    box.hidden = !list.length;
  }

  document.addEventListener('DOMContentLoaded', () => {
    if (!$('limits')) return;
    load();
    window.addEventListener('focus', load);
    setInterval(() => { if (document.visibilityState === 'visible') load(); }, 20000);
    const r = $('reload');
    if (r) r.addEventListener('click', load);
  });
})();
