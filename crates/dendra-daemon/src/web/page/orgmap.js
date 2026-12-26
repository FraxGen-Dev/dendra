'use strict';

const OrgMap = (() => {
  const NS = 'http://www.w3.org/2000/svg';
  const svg = (tag, attrs) => {
    const e = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs || {})) e.setAttribute(k, String(v));
    return e;
  };

  function path(points) {
    const pts = points.filter((p, i) => i === 0 || Math.abs(p[0] - points[i - 1][0]) > 0.5 || Math.abs(p[1] - points[i - 1][1]) > 0.5);
    const near = (a, b, r) => {
      const d = Math.hypot(b[0] - a[0], b[1] - a[1]);
      const k = Math.min(r, d / 2) / (d || 1);
      return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k];
    };
    let d = 'M' + pts[0].join(' ');
    for (let i = 1; i < pts.length - 1; i++) {
      const before = near(pts[i], pts[i - 1], 9);
      const after = near(pts[i], pts[i + 1], 9);
      d += 'L' + before.join(' ') + 'Q' + pts[i].join(' ') + ' ' + after.join(' ');
    }
    return d + 'L' + pts[pts.length - 1].join(' ');
  }

  const total = groups => groups.reduce((n, g) => n + g.lines.length, 0);

  function parentOf(m, edits) {
    const e = edits && edits.get(m.role);
    if (e && e.up != null) return e.up || null;
    return m.parent || null;
  }

  function inheritedOf(m, view, byRole, edits) {
    const chain = [];
    let at = parentOf(m, edits);
    while (at && byRole.has(at) && !chain.includes(at) && chain.length < 3) {
      chain.unshift(at);
      at = parentOf(byRole.get(at), edits);
    }
    const out = [];
    if (view.company.length) out.push({ from: t('회사'), lines: view.company, company: true });
    for (const r of chain) {
      const p = byRole.get(r);
      if (p.own.length) out.push({ from: p.name, lines: p.own, company: false });
    }
    return { chain, groups: out };
  }

  function build(opts) {
    const { view, edits, working, selected } = opts;
    const members = view.members.slice();
    const asks = new Map((view.asking || []).map(a => [a.role, a]));
    for (const a of view.asking || []) {
      if (a.kind === 'new' && !members.some(m => m.role === a.role)) {
        members.push({ role: a.role, name: a.title, duty: '', own: [], inherited: [], parent: a.up || null, ghost: true });
      }
    }
    const byRole = new Map(members.map(m => [m.role, m]));
    const kids = new Map();
    const tops = [];
    for (const m of members) {
      let up = parentOf(m, edits);
      if (up && (!byRole.has(up) || up === m.role)) up = null;
      if (up) kids.set(up, [...(kids.get(up) || []), m]);
      else tops.push(m);
    }
    const seen = new Set();
    const mark = m => { if (!seen.has(m.role)) { seen.add(m.role); (kids.get(m.role) || []).forEach(mark); } };
    tops.forEach(mark);
    for (const m of members) if (!seen.has(m.role)) { tops.push(m); mark(m); }

    const lines = svg('svg', { class: 'org-lines', 'aria-hidden': 'true', focusable: 'false' });
    const edges = [];
    const nodes = new Map();
    const drawn = new Set();

    function memberItem(m, tone, depth, parentBtn) {
      drawn.add(m.role);
      const e = edits && edits.get(m.role);
      const inh = inheritedOf(m, view, byRole, edits);
      const got = total(inh.groups);
      const ask = asks.get(m.role);
      const busy = working.has(m.role);
      const tags = [];
      if (m.ghost) tags.push([t('들이기 전'), 'ask']);
      else if (ask) tags.push([ask.kind === 'remove' ? t('빼기를 묻는 중') : t('바꾸기를 묻는 중'), 'ask']);
      if (e && e.remove) tags.push([t('뺄 팀원'), 'gone']);
      else if (e) tags.push([t('고침'), 'edit']);
      if ((view.changed || []).includes(m.role)) tags.push([t('방금 바뀜'), 'new']);
      if (m.problem) tags.push([t('확인 필요'), 'ask']);
      const duty = e && e.duty != null ? e.duty : m.duty;
      const meter = el('span', { class: 'org-meter', 'aria-hidden': 'true' });
      const bits = [...inh.groups.map(g => [g.lines.length, g.company ? 'c' : 'u']), [m.own.length, 'o']];
      for (const [n, kind] of bits) {
        for (let i = 0; i < Math.min(n, 12); i++) meter.append(el('i', { class: kind }));
      }
      const label = [m.name, duty, t('자기 규칙 {n}', { n: m.own.length }), t('위에서 받은 규칙 {n}', { n: got }),
        busy ? t('지금 일하는 중') : null, ...tags.map(x => x[0])].filter(Boolean).join(', ');
      const cls = 'org-node tone' + tone + (depth ? ' sub' : '') + (kids.has(m.role) ? ' lead' : '')
        + (tags.length ? ' tag-' + tags[0][1] : '') + (m.ghost ? ' ghost' : '') + (busy ? ' busy' : '');
      const btn = el('button', { type: 'button', class: cls, 'aria-label': label, 'aria-pressed': selected === m.role ? 'true' : 'false', 'data-role': m.role },
        el('span', { class: 'org-top' },
          el('span', { class: 'org-mono', 'aria-hidden': 'true' }, [...m.name][0] || '?'),
          el('span', { class: 'org-name', dir: 'auto' }, m.name),
          busy ? el('span', { class: 'org-busy' }, t('일하는 중')) : null),
        el('span', { class: 'org-duty', dir: 'auto' }, duty || t('맡은 일을 아직 적지 않았습니다')),
        meter,
        el('span', { class: 'org-count' }, t('자기 {own} · 받음 {got}', { own: m.own.length, got })),
        tags.length ? el('span', { class: 'org-tags' }, ...tags.map(x => el('span', { class: 'org-tag ' + x[1] }, x[0]))) : null);
      if (!m.ghost) btn.addEventListener('click', () => opts.onPick(m.role));
      nodes.set(m.role, { btn, m, chain: inh.chain, groups: inh.groups, parentBtn, kids: kids.get(m.role) || [] });
      edges.push({ from: parentBtn, to: btn, role: m.role, rail: depth > 0, tone });
      const li = el('li', {}, btn);
      const below = (kids.get(m.role) || []).filter(k => !drawn.has(k.role));
      if (below.length) li.append(el('ul', { class: 'org-kids' }, ...below.map(k => memberItem(k, tone, depth + 1, btn))));
      return li;
    }

    const goal = view.goal[0] || t('목표를 아직 적지 않았습니다');
    const company = el('button', { type: 'button', class: 'org-node company', 'aria-pressed': selected === '' ? 'true' : 'false',
      'aria-label': [t('회사'), goal, t('모두가 함께 지키는 규칙 {n}', { n: view.company.length })].join(', ') },
      el('span', { class: 'org-kicker' }, t('회사')),
      el('span', { class: 'org-goal', dir: 'auto' }, goal),
      el('span', { class: 'org-shared' }, t('모두가 함께 지키는 규칙 {n}', { n: view.company.length })));
    company.addEventListener('click', () => opts.onPick(''));

    const buddies = el('ul', { class: 'org-buddies', 'aria-label': t('최측근') },
      ...['secretary', 'hr', 'curator'].map(id => el('li', { class: 'org-buddy ' + id },
        typeof Bots !== 'undefined' ? Bots.face(id) : null,
        el('span', {}, el('b', {}, Bots.name(id)), el('small', {}, Bots.job(id))))));

    const list = tops.map((m, i) => memberItem(m, i % 5, 0, company));
    const root = el('ul', { class: 'org-root' },
      el('li', {},
        el('div', { class: 'org-head' }, company, buddies),
        list.length ? el('ul', { class: 'org-tops' }, ...list)
          : el('p', { class: 'org-none' }, t('아직 팀원이 없습니다. 역할 없이도 일할 수 있고, 두리에게 팀을 짜 달라고 할 수도 있습니다.'))));
    const canvas = el('div', { class: 'org-canvas' }, lines, root);
    const scroll = el('div', { class: 'org-scroll' }, canvas);
    const box = el('div', { class: 'orgmap' });
    const trail = el('div', { class: 'org-trail', 'aria-live': 'polite' });

    function draw() {
      if (!canvas.isConnected) return;
      const base = canvas.getBoundingClientRect();
      if (!base.width) return;
      const at = x => {
        const r = x.getBoundingClientRect();
        return { l: r.left - base.left, r: r.right - base.left, t: r.top - base.top, b: r.bottom - base.top, cx: (r.left + r.right) / 2 - base.left, cy: (r.top + r.bottom) / 2 - base.top };
      };
      lines.setAttribute('width', canvas.offsetWidth);
      lines.setAttribute('height', canvas.offsetHeight);
      const topEdges = edges.filter(e => !e.rail);
      const rowTops = topEdges.map(e => at(e.to).t);
      const first = Math.min(...rowTops);
      const oneColumn = topEdges.length > 1 && topEdges.every(e => Math.abs(at(e.to).l - at(topEdges[0].to).l) < 4);
      const made = edges.map(e => {
        const a = at(e.from);
        const b = at(e.to);
        let pts;
        if (e.rail) {
          const x = a.l + 16;
          pts = [[x, a.b], [x, b.t + 24], [b.l, b.t + 24]];
        } else if (oneColumn) {
          pts = [[a.cx, a.b], [a.cx, a.b + 12], [7, a.b + 12], [7, b.t + 24], [b.l, b.t + 24]];
        } else if (Math.abs(b.t - first) < 4) {
          const y = b.t - 18;
          pts = [[a.cx, a.b], [a.cx, y], [b.cx, y], [b.cx, b.t]];
        } else {
          pts = [[a.cx, a.b], [a.cx, first - 18], [7, first - 18], [7, b.t - 13], [b.cx, b.t - 13], [b.cx, b.t]];
        }
        const p = svg('path', { d: path(pts), class: 'org-edge tone' + e.tone });
        p.dataset.role = e.role;
        return p;
      });
      const head = at(company);
      const side = buddies.getBoundingClientRect();
      if (side.left - base.left > head.r) {
        const b = at(buddies);
        made.unshift(svg('path', { d: path([[head.r, head.cy], [b.l, head.cy]]), class: 'org-edge near' }));
      }
      lines.replaceChildren(...made);
      if (current != null) light(current);
    }

    let current = null;
    function light(role) {
      current = role;
      const n = nodes.get(role);
      const way = n ? [...n.chain, role] : [];
      canvas.classList.toggle('tracing', !!n);
      for (const [r, x] of nodes) x.btn.classList.toggle('on', way.includes(r));
      company.classList.toggle('on', !!n);
      for (const p of [...lines.querySelectorAll('.org-edge')]) {
        const on = way.includes(p.dataset.role);
        p.classList.toggle('on', on);
        if (on) lines.append(p);
      }
      const float = !!n && role !== selected;
      box.classList.toggle('tracing', float);
      trail.hidden = !nodes.size || (!float && selected != null && selected !== '');
      tell(float ? n : null);
    }

    function tell(n) {
      if (!n) {
        trail.replaceChildren(el('p', { class: 'muted' }, t('팀원에 올려놓으면 회사에서 내려오는 길과 받는 규칙이 보입니다. 누르면 자세히 봅니다.')));
        return;
      }
      const way = [t('회사'), ...n.chain.map(r => byRole.get(r).name), n.m.name];
      const groups = [...n.groups, { from: t('{name}만의 규칙', { name: n.m.name }), lines: n.m.own, own: true }].filter(g => g.lines.length);
      trail.replaceChildren(
        el('p', { class: 'org-way' }, ...way.flatMap((w, i) => [i ? el('span', { class: 'org-arrow', 'aria-hidden': 'true' }, '›') : null, el('span', { dir: 'auto' }, w)])),
        groups.length
          ? el('div', { class: 'org-rules' }, ...groups.map(g => el('div', { class: 'org-rule ' + (g.company ? 'c' : g.own ? 'o' : 'u') },
            el('p', { class: 'side-h', dir: 'auto' }, g.own ? g.from : t('{name}에서 받음', { name: g.from }) + ' ' + g.lines.length),
            el('ul', {}, ...g.lines.slice(0, 4).map(l => el('li', { dir: 'auto' }, l)),
              g.lines.length > 4 ? el('li', { class: 'muted' }, t('외 {n}개', { n: g.lines.length - 4 })) : null))))
          : el('p', { class: 'muted' }, t('아직 받는 규칙이 없습니다')));
    }

    for (const [role, n] of nodes) {
      n.btn.addEventListener('mouseenter', () => light(role));
      n.btn.addEventListener('focus', () => light(role));
    }

    canvas.addEventListener('keydown', ev => {
      const role = ev.target.dataset && ev.target.dataset.role;
      let to = null;
      if (ev.target === company && ev.key === 'ArrowDown') to = tops[0] && nodes.get(tops[0].role).btn;
      const n = nodes.get(role);
      if (n) {
        const siblings = [...nodes.values()].filter(x => x.parentBtn === n.parentBtn);
        const i = siblings.indexOf(n);
        if (ev.key === 'ArrowUp') to = n.parentBtn;
        else if (ev.key === 'ArrowDown') to = n.kids.length && nodes.has(n.kids[0].role) ? nodes.get(n.kids[0].role).btn : siblings[i + 1] && siblings[i + 1].btn;
        else if (ev.key === 'ArrowRight') to = siblings[i + 1] && siblings[i + 1].btn;
        else if (ev.key === 'ArrowLeft') to = siblings[i - 1] && siblings[i - 1].btn;
      }
      if (to) { ev.preventDefault(); to.focus(); }
    });

    tell(null);
    current = selected || null;
    new ResizeObserver(() => draw()).observe(canvas);
    requestAnimationFrame(() => { draw(); light(current); });
    const legend = el('p', { class: 'org-legend', 'aria-hidden': 'true' },
      ...[['c', t('회사 규칙')], ['u', t('위에서 받은 규칙')], ['o', t('자기 규칙')]].map(([k, w]) => el('span', {}, el('i', { class: k }), w)));
    box.append(...[list.length ? legend : null, scroll, trail].filter(Boolean));
    box.addEventListener('mouseleave', () => { if (!box.contains(document.activeElement)) light(selected || null); });
    return box;
  }

  return { build, parentOf };
})();
