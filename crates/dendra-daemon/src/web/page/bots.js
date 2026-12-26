
const Bots = (() => {
  const NS = 'http://www.w3.org/2000/svg';
  const KEY_MODE = 'dendra.bots';
  const W = 34;
  const KIND = {
    secretary: { name: t('몽글'), job: t('비서'), seed: 3 },
    curator: { name: t('폴폴'), job: t('지식 정리'), seed: 11 },
    hr: { name: t('두리'), job: t('팀 꾸리기'), seed: 23 },
  };


  let uid = 0;
  function s(tag, attrs, ...kids) {
    const e = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs || {})) e.setAttribute(k, String(v));
    e.append(...kids);
    return e;
  }

  function fuzz(seed, cx, cy, r) {
    let x = seed * 9301 + 49297;
    const rnd = () => (x = (x * 9301 + 49297) % 233280) / 233280;
    const n = 17;
    const at = (a, d) => (cx + Math.cos(a) * d).toFixed(2) + ' ' + (cy + Math.sin(a) * d * 0.95).toFixed(2);
    const step = (Math.PI * 2) / n;
    let d = 'M' + at(-step / 2, r);
    for (let i = 0; i < n; i++) {
      const a = i * step;
      const out = r * (1.2 + rnd() * 0.2);
      d += 'Q' + at(a + (rnd() - 0.5) * step * 0.5, out * 1.12) + ' ' + at(a + step / 2, r);
    }
    return d + 'Z';
  }

  const line = (d, cls) => s('path', { class: cls || 'p-line', d });
  const box = (x, y, w, h, cls, rx) => s('rect', { x, y, width: w, height: h, rx: rx == null ? 1.2 : rx, class: cls });
  const PROPS = {
    secretary: () => [
      s('g', { class: 'p p-note' }, box(30, 27, 14, 17, 'p-paper'), line('M33 32h8M33 35.5h8M33 39h5', 'p-write'), s('g', { class: 'p-pencil' }, line('M39 33l7-9', 'p-stick'), line('M39 33l.9-1.2', 'p-ink'))),
      s('g', { class: 'p p-mail' }, box(15, -1, 18, 12, 'p-paper'), line('M15.5 0l8.5 6.5L32.5 0', 'p-ink')),
    ],
    curator: () => [
      s('g', { class: 'p p-book' }, s('path', { class: 'p-cover', d: 'M8 33.5q8-2 16 1.5 8-3.5 16-1.5v11.5q-8-2-16 1.5-8-3.5-16-1.5z' }), s('path', { class: 'p-paper', d: 'M9.5 32q7.5-1.5 14.5 2v10q-7-3.5-14.5-2zM38.5 32q-7.5-1.5-14.5 2v10q7-3.5 14.5-2z' }), s('path', { class: 'p-page', d: 'M24 34q7-3.5 13-2v10q-6-1.5-13 2z' })),
      s('g', { class: 'p p-wipe' }, s('path', { class: 'p-cloth', d: 'M13 33q5-4 10 0l1 7q-6 3-12 0z' }), s('path', { class: 'p-star', d: 'M37 12l1.5 4 4 1.5-4 1.5-1.5 4-1.5-4-4-1.5 4-1.5z' })),
      s('g', { class: 'p p-dust' }, s('g', { class: 'p-duster' }, line('M36 38l7-10', 'p-stick'), s('ellipse', { class: 'p-feather', cx: 45.5, cy: 23, rx: 4, ry: 6.5, transform: 'rotate(35 45.5 23)' })), s('circle', { class: 'p-puff', cx: 50, cy: 28, r: 2.5 }), s('circle', { class: 'p-puff p-puff2', cx: 54, cy: 22, r: 2 }), s('circle', { class: 'p-puff p-puff3', cx: 53, cy: 33, r: 1.7 })),
    ],
    hr: () => [
      s('g', { class: 'p p-scope' }, s('g', { class: 'p-tube' }, box(30, 25, 8, 6.5, 'p-brass'), box(37, 24, 8, 8.5, 'p-brass2'), box(44, 22.5, 8, 11.5, 'p-brass'), box(51, 22, 2, 12.5, 'p-glassy', 1))),
      s('g', { class: 'p p-sign' }, line('M41 44V14', 'p-stick'), box(29, -5, 24, 19, 'p-paper', 3), s('circle', { class: 'p-man', cx: 38, cy: 1.5, r: 3 }), s('path', { class: 'p-man', d: 'M32.5 10.5q0-5 5.5-5t5.5 5z' }), line('M48 2.5v6M45 5.5h6', 'p-plus')),
      s('g', { class: 'p p-water' }, s('g', { class: 'p-can' }, box(37, 16, 11, 9, 'p-tin', 2), line('M48 22l6-5', 'p-tinline'), line('M38 17q-5 3 0 7', 'p-tinline')), line('M55 21v3M57.5 24v3M55 28v3', 'p-drops'), s('g', { class: 'p-sprout' }, line('M55 46.5V38', 'p-stem'), s('path', { class: 'p-leaf', d: 'M55 40q-6 0-6-5 6 0 6 5zM55 38q0-6 6-6 0 6-6 6z' }))),
    ],
  };
  const ACTS = {
    secretary: [
      ['note', 3800, () => t('받아 적을 준비 됐습니다요!')],
      ['bow', 2600, () => t('잘 부탁드립니다요!')],
      ['mail', 2800, () => t('편지 날리는 연습입니다요~ 진짜로 보내진 않습니다요')],
    ],
    curator: [
      ['book', 4400, () => t('음, 이 대목이 참 좋습니다요')],
      ['wipe', 3600, () => t('이제야 글자가 보입니다요')],
      ['dust', 3400, () => t('에취! …방금 그건 친척이었습니다요')],
    ],
    hr: [
      ['scope', 4600, () => t('어디 좋은 분 안 계십니까요…?')],
      ['sign', 3600, () => t('저, 저희 팀 좋습니다요…')],
      ['water', 4200, () => t('무럭무럭 자라십시오요')],
    ],
  };

  function draw(kind, full) {
    const id = 'bot-g' + (++uid);
    const extra = {
      secretary: [s('path', { class: 'b-item', d: 'M24 40.4l-5-2.7v5.4zM24 40.4l5-2.7v5.4z' }), s('circle', { class: 'b-item', cx: 24, cy: 40.4, r: 1.5 })],
      curator: [s('g', { class: 'b-glass' }, s('circle', { cx: 18.4, cy: 28, r: 5.5 }), s('circle', { cx: 29.6, cy: 28, r: 5.5 }), s('path', { d: 'M23.9 27.4q.1-.5.2 0' }))],
      hr: [s('g', { class: 'b-flower' }, ...[0, 1, 2, 3, 4].map(i => s('circle', { cx: 36 + Math.cos(i * 1.2566) * 2.7, cy: 17.5 + Math.sin(i * 1.2566) * 2.7, r: 2.1 })), s('circle', { class: 'b-core', cx: 36, cy: 17.5, r: 1.7 }))],
    }[kind];
    const eye = x => s('g', { class: 'b-eye' },
      s('ellipse', { class: 'b-white', cx: x, cy: 28, rx: 4, ry: 4.4 }),
      s('g', { class: 'b-pupil' }, s('circle', { class: 'b-black', cx: x, cy: 28.4, r: 2.5 }), s('circle', { class: 'b-spark', cx: x + 0.9, cy: 27.4, r: 0.85 })));
    return s('svg', { class: 'bot-svg bot-' + kind, viewBox: '0 0 48 48', 'aria-hidden': 'true' },
      s('defs', {}, s('radialGradient', { id, cx: '38%', cy: '30%', r: '75%' }, s('stop', { class: 'b-c1', offset: '0' }), s('stop', { class: 'b-c2', offset: '1' }))),
      s('g', { class: 'b-legs' }, s('path', { class: 'b-l1', d: 'M19.5 41v5.2' }), s('path', { class: 'b-l2', d: 'M28.5 41v5.2' })),
      s('g', { class: 'b-ant' }, s('path', { d: 'M24 16V9.4M24 11.6l-4.2-4.2M24 10l3.8-4.8' }), s('circle', { cx: 19.4, cy: 7, r: 2 }), s('circle', { cx: 28.2, cy: 4.6, r: 2.3 })),
      s('path', { class: 'b-body', d: fuzz(KIND[kind].seed, 24, 29, 13.6), fill: 'url(#' + id + ')' }),
      eye(18.4), eye(29.6),
      s('ellipse', { class: 'b-cheek', cx: 14, cy: 34, rx: 2.3, ry: 1.4 }), s('ellipse', { class: 'b-cheek', cx: 34, cy: 34, rx: 2.3, ry: 1.4 }),
      s('path', { class: 'b-mouth', d: 'M21.9 34.2q2.1 2.2 4.2 0' }), ...extra, ...(full ? PROPS[kind]() : []));
  }

  function face(role) {
    if (!Object.prototype.hasOwnProperty.call(KIND, role)) return null;
    return el('span', { class: 'bot-face', 'aria-hidden': 'true' }, draw(role));
  }


  const JOKES = {
    secretary: [
      () => t('부르셨습니까요? 아니면 말고요~'),
      () => t('저 먼지 아닙니다요. 먼지처럼 생긴 겁니다요'),
      () => t('커피는 못 타지만 마음은 탑니다요'),
      () => t('할 일이 산더미면 저는 산 먼지입니다요'),
      () => t('오늘도 한 톨의 힘을 보탭니다요!'),
      () => t('저 방금 0.3초 쉬었습니다요. 비밀입니다요'),
    ],
    curator: [
      () => t('책 사이에 끼는 게 특기입니다요'),
      () => t('정리하다 보면 저도 정리될까 봐 무섭습니다요'),
      () => t('안경은 도수가 없습니다요. 멋입니다요'),
      () => t('지식이 쌓이면 저도 쌓입니다요. 먼지니까요'),
      () => t('흠흠, 이건 어디에 꽂아 두지요…'),
      () => t('쉿, 폴더들이 자고 있습니다요'),
    ],
    hr: [
      () => t('면접 볼 때 제가 더 떱니다요'),
      () => t('우리 팀 분위기요? 보송보송합니다요'),
      () => t('청소기만 안 오면 근속 백 년입니다요'),
      () => t('물 한 잔 드셨습니까요? 헤헤…'),
      () => t('이 꽃이요? 제가 저한테 줬습니다요'),
      () => t('어깨 펴십시오요. 저는 어깨가 없습니다요'),
    ],
  };
  const NAMES = {
    secretary: [() => t('몽글입니다요! 부르시면 제일 먼저 달려옵니다요!'), () => t('몽글몽글해서 몽글입니다요!'), () => t('몽, 글! 두 글자라 외우기 쉽습니다요!')],
    curator: [() => t('에헴, 폴폴이라고 합니다요. 책장 담당입니다요'), () => t('폴폴… 먼지 소리가 아니라 제 이름입니다요'), () => t('제 이름은 폴폴. 가나다순으로는 끝자락입니다요')],
    hr: [() => t('두, 두리입니다요… 헤헤'), () => t('두리번거리다 두리가 됐습니다요…'), () => t('저 두리… 기억해 주시면 좋겠습니다요')],
  };
  const POKE = [
    () => t('앗, 간지럽습니다요!'), () => t('후 불지만 말아 주십시오요'), () => t('네네, 여기 있습니다요!'), () => t('들켰습니다요…'),
  ];
  const PEEK = [() => t('빼꼼'), () => t('안 봤습니다요. 진짜로요'), () => t('저 여기 없습니다요'), () => t('바쁘십니까요…?')];
  const SKITS = [
    ['secretary', () => t('먼지가 셋 모이면 뭐라 합니까요?'), 'curator', () => t('회의라고 합니다요')],
    ['hr', () => t('폴폴은 왜 늘 구석에 있습니까요?'), 'curator', () => t('구석이 제일 잘 모입니다요')],
    ['curator', () => t('몽글, 자네 좀 커졌습니다요?'), 'secretary', () => t('일복이 붙었습니다요')],
    ['hr', () => t('다들 연차 쓰셨습니까요?'), 'secretary', () => t('저희는 바람 불면 휴가입니다요')],
  ];

  function ownerOf(node) {
    if (isCurator(node)) return 'curator';
    if (isHrPlan(node)) return 'hr';
    const c = cardByNode.get(node) || reviewOf.get(node);
    return c && KIND[c.role] ? c.role : 'secretary';
  }

  function workLine(node) {
    const who = ownerOf(node);
    if (who === 'curator') return t('지식을 정리하고 있습니다요~');
    if (who === 'hr') return t('인력계획을 짜고 있습니다요~');
    const c = cardByNode.get(node);
    if (c && c.role === 'secretary') return t('{card} 카드 하고 있습니다요~', { card: num3(c.number) });
    if (c) return t('{card} 카드가 돌아가고 있습니다요~', { card: num3(c.number) });
    const r = reviewOf.get(node);
    if (r) return t('{card} 카드를 검토하고 있습니다요~', { card: num3(r.number) });
    return t('열심히 하고 있습니다요~');
  }


  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  let layer = null;
  let list = [];
  let timer = null;
  let typedAt = 0;
  let nextTalk = 0;
  let before = null;
  let activeAt = Date.now();
  const DOZE_MS = 60000;
  const dozing = () => Date.now() - activeAt > DOZE_MS;
  const IDLE_MS = 5000;
  const idle = () => Date.now() - activeAt > IDLE_MS;
  const rand = (a, b) => a + Math.random() * (b - a);
  const pick = a => a[Math.floor(Math.random() * a.length)];

  function mode() {
    let v = null;
    try { v = localStorage.getItem(KEY_MODE); } catch (e) {  }
    return v === 'quiet' || v === 'off' ? v : 'on';
  }

  const seen = e => !!e && e.getClientRects().length > 0;

  function floors() {
    const out = [];
    const add = (key, e, more) => {
      if (!seen(e)) return;
      const r = e.getBoundingClientRect();
      const f = { key, x0: r.left + 10, x1: r.right - W - 10, y: r.top + 2, ...more };
      if (f.x1 > f.x0 && f.y > W && f.y <= innerHeight + 2) out.push(f);
    };
    const composer = seen($('composer'));
    if (composer) add('field', $('composer').querySelector('.field'));
    else if (seen($('empty'))) {
      const r = $('mid').getBoundingClientRect();
      out.push({ key: 'mid', x0: r.left + 10, x1: r.right - W - 10, y: r.bottom + 1 });
    }
    add('me', $('me-row'), { above: true });
    document.querySelectorAll('.dash .tile').forEach((e, i) => add('tile' + i, e));
    return out;
  }

  function peeks() {
    const out = [];
    if (seen($('mid')) && innerWidth > 900) {
      const r = $('mid').getBoundingClientRect();
      out.push({ key: 'hang', hang: true, x0: r.left + 6, x1: r.left + 10, y: r.top - 3 });
    }
    out.push({ key: 'edge', edge: true, x0: innerWidth - W * 0.6, x1: innerWidth - W * 0.6, y: rand(innerHeight * 0.35, innerHeight * 0.8) });
    return out;
  }


  const cross = (a, q) => q.left < a.right && q.right > a.left && q.top < a.bottom && q.bottom > a.top;

  function hasText(e, area, range) {
    for (const n of e.childNodes) {
      if (n.nodeType === 3) {
        if (!n.data.trim()) continue;
        range.selectNodeContents(n);
        for (const q of range.getClientRects()) if (cross(area, q)) return true;
      } else if (n.nodeType === 1) {
        const q = n.getBoundingClientRect();
        if (cross(area, q) && hasText(n, area, range)) return true;
      }
    }
    return false;
  }

  function covers(b, x, spot) {
    const top = spot.hang ? spot.y : spot.y - W;
    const area = { left: Math.max(1, x + 3), right: Math.min(innerWidth - 1, x + W - 3), top: Math.max(1, top + 4), bottom: Math.min(innerHeight - 1, top + W - 4) };
    if (area.right <= area.left || area.bottom <= area.top) return false;
    for (const o of list) {
      if (o !== b && o.box.classList.contains('talk') && cross(area, o.say.getBoundingClientRect())) return true;
    }
    const seenAt = new Set();
    const range = document.createRange();
    for (const px of [area.left, (area.left + area.right) / 2, area.right]) {
      for (const py of [area.top, (area.top + area.bottom) / 2, area.bottom]) {
        const e = document.elementsFromPoint(px, py).find(n => !layer.contains(n));
        if (!e || seenAt.has(e)) continue;
        seenAt.add(e);
        if (e.closest('button, input, textarea, select, summary, a, progress') || hasText(e, area, range)) return true;
      }
    }
    return false;
  }

  function onList(b) {
    const q = b.say.getBoundingClientRect();
    return [$('left').querySelector('.navscroll'), $('empty'), $('right')]
      .some(e => seen(e) && cross(q, e.getBoundingClientRect()) && hasText(e, q, document.createRange()));
  }

  const crowded = (b, spot, x) => list.some(o => o !== b && o.spot && o.spot.key === spot.key && Math.abs(o.x - x) < W + 6);

  function freeSpot(b, all) {
    if (!all.length) return null;
    for (let i = 0; i < 12; i++) {
      const f = pick(all);
      const x = rand(f.x0, f.x1);
      if (!crowded(b, f, x) && !covers(b, x, f)) return { f, x };
    }
    return null;
  }

  function clearOff(b, all) {
    const to = freeSpot(b, all);
    b.box.classList.toggle('away', !to);
    b.box.classList.remove('talk');
    if (!to) return;
    if (mode() === 'on' && !typing() && !dozing()) return hop(b, to.f, to.x);
    sit(b, to.f);
    place(b, to.x, to.f.y);
  }

  function place(b, x, y) {
    b.x = x;
    b.y = y;
    b.box.style.transform = 'translate(' + x.toFixed(1) + 'px,' + (b.spot && b.spot.hang ? y : y - W).toFixed(1) + 'px)';
  }

  function sit(b, spot) {
    b.spot = spot;
    b.box.classList.toggle('hang', !!spot.hang);
    b.box.classList.toggle('edge', !!spot.edge);
  }

  function walk(b, to) {
    const from = b.x;
    const ms = Math.abs(to - from) * 26;
    if (ms < 120) return;
    b.box.classList.toggle('b-flip', to < from);
    b.box.classList.add('walk');
    place(b, to, b.y);
    b.move = b.box.animate([{ transform: 'translate(' + from + 'px,' + (b.y - W) + 'px)' }, { transform: b.box.style.transform }], { duration: ms, easing: 'linear' });
    b.move.onfinish = b.move.oncancel = () => b.box.classList.remove('walk');
    b.until = Date.now() + ms;
  }

  function hop(b, spot, x) {
    const a = { x: b.x, y: b.spot && b.spot.hang ? b.y : b.y - W };
    sit(b, spot);
    place(b, x, spot.y);
    if (calm.matches) return;
    const z = { x, y: spot.hang ? spot.y : spot.y - W };
    const far = Math.hypot(z.x - a.x, z.y - a.y);
    const up = 30 + Math.min(90, far * 0.18);
    const frames = [];
    for (let i = 0; i <= 14; i++) {
      const k = i / 14;
      frames.push({ transform: 'translate(' + (a.x + (z.x - a.x) * k).toFixed(1) + 'px,' + (a.y + (z.y - a.y) * k - 4 * up * k * (1 - k)).toFixed(1) + 'px)' });
    }
    b.box.classList.toggle('b-flip', z.x < a.x);
    b.box.classList.add('fly');
    const ms = Math.min(1300, 480 + far * 0.7);
    b.move = b.box.animate(frames, { duration: ms, easing: 'linear' });
    b.move.onfinish = b.move.oncancel = () => { b.box.classList.remove('fly'); cheer(b, 'land'); };
    b.until = Date.now() + ms;
  }

  function cheer(b, cls) {
    b.box.classList.remove(cls);
    void b.box.offsetWidth;
    b.box.classList.add(cls);
    setTimeout(() => b.box.classList.remove(cls), 900);
  }

  function say(b, text, ms) {
    if ((b.spot && b.spot.edge) || b.box.classList.contains('away')) {
      const all = floors();
      if (all.length) clearOff(b, all);
      if (b.box.classList.contains('away')) return;
    }
    if (b.move && b.move.playState === 'running') {
      b.move.finished.then(() => say(b, text, ms)).catch(() => {});
      return;
    }
    b.box.classList.remove('doze');
    b.say.textContent = text;
    const stay = ms || 2600 + text.length * 70;
    const inSide = !!(b.spot && b.spot.above);
    const right = seen($('right')) ? $('right').getBoundingClientRect() : null;
    const end = inSide ? $('left').getBoundingClientRect().right : right && right.width > 40 && right.left > b.x + W ? right.left : innerWidth;
    const max = Math.max(150, end - 8);
    b.say.style.maxWidth = Math.min(inSide ? 190 : 340, max - 8) + 'px';
    const w = b.say.offsetWidth;
    let at = b.x + W + 6;
    let up = inSide;
    if (!up && at + w > max) {
      at = b.x - 6 - w;
      up = at < 8;
    }
    const edge = !inSide && seen($('left')) && innerWidth > 900 ? $('left').getBoundingClientRect().right + 4 : 8;
    if (up) at = Math.max(edge, Math.min(max - w, b.x + W / 2 - w / 2));
    else if (at < edge) {
      up = true;
      at = edge;
    }
    b.box.classList.toggle('above', up);
    b.say.style.left = (at - b.x).toFixed(1) + 'px';
    const mine = b.say.getBoundingClientRect();
    for (const o of list) {
      if (o === b || !o.box.classList.contains('talk')) continue;
      const r = o.say.getBoundingClientRect();
      if (mine.left < r.right + 8 && r.left < mine.right + 8 && mine.top < r.bottom + 8 && r.top < mine.bottom + 8) o.box.classList.remove('talk');
    }
    b.box.classList.add('talk');
    if (b.say.getBoundingClientRect().top < 2) b.box.classList.remove('above');
    if (onList(b)) {
      b.box.classList.remove('talk');
      const to = inSide && freeSpot(b, floors().filter(f => f.key !== 'me'));
      if (to) {
        hop(b, to.f, to.x);
        say(b, text, ms);
      }
      return;
    }
    const bubble = b.say.getBoundingClientRect();
    const all = floors();
    for (const o of list) {
      if (o !== b && all.length && !o.box.classList.contains('away') && cross(bubble, o.box.getBoundingClientRect())) clearOff(o, all);
    }
    clearTimeout(b.hush);
    b.hush = setTimeout(() => b.box.classList.remove('talk'), stay);
    b.until = Math.max(b.until, Date.now() + stay);
  }

  function perform(b, name, loud) {
    if (calm.matches || b.doing || (b.spot && (b.spot.hang || b.spot.edge))) return;
    const one = ACTS[b.id].find(a => a[0] === name) || pick(ACTS[b.id]);
    b.doing = true;
    b.box.classList.remove('b-flip');
    b.box.classList.add('do-' + one[0]);
    b.until = Math.max(b.until, Date.now() + one[1]);
    if (loud) say(b, one[2](), one[1]);
    setTimeout(() => { b.box.classList.remove('do-' + one[0]); b.doing = false; }, one[1]);
  }

  const typing = () => Date.now() - typedAt < 4000;
  const bot = id => list.find(b => b.id === id);

  function news() {
    const now = new Set(running);
    const old = before;
    before = now;
    for (const b of list) b.box.classList.toggle('busy', [...now].some(n => ownerOf(n) === b.id));
    if (!old) return false;
    const loud = n => !(typeof Split !== 'undefined' && Split.quiet(n));
    const fresh = [...now].find(n => !old.has(n) && loud(n));
    if (fresh != null) {
      say(bot(ownerOf(fresh)), workLine(fresh));
      return true;
    }
    const over = [...old].find(n => !now.has(n) && loud(n));
    if (over != null) {
      const b = bot(ownerOf(over));
      const c = cardByNode.get(over);
      cheer(b, 'jump');
      say(b, c ? t('{card} 카드, 한 차례 끝났습니다요. 봐 주시겠습니까요?', { card: num3(c.number) }) : t('한 차례 끝났습니다요!'));
      return true;
    }
    return false;
  }

  function chatter() {
    const b = pick(list);
    if (b.spot && b.spot.edge) return;
    if (b.spot && b.spot.hang) return say(b, pick(PEEK)());
    const work = [...running];
    if (work.length && Math.random() < 0.6) {
      const n = pick(work);
      const w = bot(ownerOf(n));
      return w.spot && w.spot.edge ? undefined : say(w, workLine(n));
    }
    const wait = cards.filter(c => !running.has(workNode(c)) && attnReason(workNode(c), c)).length;
    if (wait && Math.random() < 0.3) return say(bot('secretary'), t('봐 주실 카드가 {n}장 있습니다요', { n: wait }));
    const hour = new Date().getHours();
    if ((hour >= 22 || hour < 5) && Math.random() < 0.3) return say(b, t('밤이 늦었습니다요. 먼지도 이제 가라앉습니다요'));
    if (Math.random() < 0.4 && !idle()) return perform(b, null, true);
    if (Math.random() < 0.35) {
      const k = pick(SKITS);
      const one = bot(k[0]), two = bot(k[2]);
      say(one, k[1](), 5200);
      setTimeout(() => { if (layer && !typing()) say(two, k[3]()); }, 2400);
      return;
    }
    say(b, pick(JOKES[b.id])());
  }

  function act(b, all, only) {
    const quiet = mode() !== 'on' || calm.matches;
    const here = b.spot && (b.spot.hang || b.spot.edge ? b.spot : all.find(f => f.key === b.spot.key));
    if (!here) {
      const to = freeSpot(b, all);
      b.box.classList.toggle('away', !to);
      if (to) hop(b, to.f, to.x);
      return;
    }
    if (!here.edge && (Math.abs(here.y - b.y) > 1 || b.x < here.x0 - 1 || b.x > here.x1 + 1)) {
      if (b.move) b.move.cancel();
      b.box.classList.remove('talk');
      sit(b, here);
      place(b, Math.min(here.x1, Math.max(here.x0, b.x)), here.y);
    }
    const moving = b.move && b.move.playState === 'running';
    if (!moving && b.box.classList.contains('talk') && onList(b)) b.box.classList.remove('talk');
    if (!moving && (b.box.classList.contains('away') || covers(b, b.x, here))) return clearOff(b, all);
    if (only || quiet || dozing() || Date.now() < b.until || typing()) return;
    const dice = Math.random();
    const wait = () => { b.until = Math.max(b.until, Date.now() + (idle() ? rand(20000, 45000) : rand(4000, 12000))); };
    const jumpTo = () => { const to = freeSpot(b, all); if (to) hop(b, to.f, to.x); };
    if (here.hang || here.edge) {
      if (dice < 0.4) jumpTo();
      return wait();
    }
    if (dice < 0.2) {
      if (!idle()) perform(b, null, false);
    } else if (dice < 0.5) {
      const x = rand(here.x0, here.x1);
      const far = idle() ? 60 : 180;
      const to = Math.abs(x - b.x) > far ? b.x + Math.sign(x - b.x) * far : x;
      if (!crowded(b, here, to) && !covers(b, to, here)) walk(b, to);
    } else if (dice < 0.62) {
      jumpTo();
    } else if (dice < 0.7 && !list.some(o => o.spot && (o.spot.hang || o.spot.edge))) {
      const f = pick(peeks());
      if (!covers(b, f.x0, f)) hop(b, f, f.x0);
    } else if (dice < 0.76) cheer(b, 'jump');
    wait();
  }

  function settle() {
    if (!layer || layer.hidden || document.hidden) return;
    const all = floors();
    if (all.length) for (const b of list) act(b, all, true);
  }

  function tick() {
    if (!layer || document.hidden) return;
    const all = floors();
    layer.hidden = !all.length || onboarding || closedWindow;
    if (layer.hidden) return;
    for (const b of list) {
      b.box.classList.toggle('doze', dozing() && !b.box.classList.contains('talk'));
      if (!dozing() && !calm.matches && Date.now() > b.blinkAt) {
        cheer(b, 'blink');
        b.blinkAt = Date.now() + (idle() ? rand(9000, 20000) : rand(3500, 9000));
      }
      act(b, all);
    }
    if (mode() !== 'on') { news(); return; }
    if (news()) nextTalk = Date.now() + (idle() ? rand(30000, 60000) : rand(12000, 20000));
    else if (Date.now() > nextTalk && !typing() && !dozing()) {
      nextTalk = Date.now() + (idle() ? rand(30000, 60000) : rand(11000, 24000));
      chatter();
    }
  }

  let looked = 0;
  function look(e) {
    if (!layer || layer.hidden || Date.now() - looked < 90) return;
    looked = Date.now();
    for (const b of list) {
      const dx = e.clientX - (b.x + W / 2);
      const dy = e.clientY - (b.y - W / 2);
      const far = Math.hypot(dx, dy) || 1;
      const flip = b.box.classList.contains('b-flip') ? -1 : 1;
      const turn = b.spot && b.spot.hang ? -1 : 1;
      for (const p of b.pupils) p.style.transform = 'translate(' + ((dx / far) * 1.4 * flip * turn).toFixed(2) + 'px,' + ((dy / far) * 1.5 * turn).toFixed(2) + 'px)';
    }
  }

  function start() {
    stop();
    if (mode() === 'off') return;
    document.documentElement.classList.add('bots-on');
    layer = el('div', { id: 'bots', class: 'bots', 'aria-hidden': 'true' });
    list = Object.keys(KIND).map(id => {
      const say_ = el('span', { class: 'bot-say' });
      const box = el('div', { class: 'bot bot-' + id }, el('div', { class: 'bot-in' }, draw(id, true)), say_);
      const b = { id, box, say: say_, x: rand(260, innerWidth - 60), y: -W, spot: null, until: 0, move: null, hush: null, blinkAt: Date.now() + rand(1500, 6000), pupils: box.querySelectorAll('.b-pupil') };
      box.firstChild.addEventListener('click', () => {
        const dice = Math.random();
        if (dice < 0.3 && !b.doing) return perform(b, null, true);
        cheer(b, 'jump');
        say(b, pick(dice < 0.65 ? NAMES[id] : dice < 0.8 ? POKE : JOKES[id])());
      });
      layer.append(box);
      return b;
    });
    document.body.append(layer);
    nextTalk = Date.now() + 2500;
    timer = setInterval(tick, 900);
    tick();
  }

  function stop() {
    clearInterval(timer);
    if (layer) layer.remove();
    layer = null;
    list = [];
    before = null;
    document.documentElement.classList.remove('bots-on');
  }

  function picker(labelId) {
    const seg = el('div', { class: 'seg botpick', role: 'radiogroup', 'aria-labelledby': labelId });
    for (const [v, name] of [['on', t('돌아다니기')], ['quiet', t('조용히 있기')], ['off', t('쉬게 하기')]]) {
      const b = el('button', { type: 'button', role: 'radio', 'aria-checked': String(mode() === v) }, name);
      b.addEventListener('click', () => {
        try { localStorage.setItem(KEY_MODE, v); } catch (e) {  }
        for (const x of seg.children) x.setAttribute('aria-checked', String(x === b));
        start();
      });
      seg.append(b);
    }
    return seg;
  }

  function intro() {
    const about = {
      secretary: [t('맡기신 일을 제일 먼저 받아요'), t('글 초안, 정리, 요약을 돕고 어디까지 됐는지 챙겨요. 메일을 보내거나 결제를 하지는 않아요.')],
      curator: [t('회사 지식을 반듯하게 정리해요'), t('낡거나 겹친 내용을 찾아 고칠 점을 알려 드려요. 고칠지 말지는 직접 고르시면 돼요.')],
      hr: [t('함께 일할 팀을 꾸려요'), t('회사가 하는 일을 살펴보고 어떤 역할이 있으면 좋을지 추천해요. 마음에 드는 것만 받아 주세요.')],
    };
    const cards = Object.keys(KIND).map(id => {
      const stage = el('div', { class: 'meet-bot bot-' + id, 'aria-hidden': 'true' }, el('div', { class: 'bot-in' }, draw(id, true)));
      return { id, stage, li: el('li', { class: 'meet meet-' + id }, stage, el('div', {}, el('h3', {}, KIND[id].name), el('p', { class: 'meet-job' }, about[id][0]), el('p', { class: 'muted' }, about[id][1]))) };
    });
    let turn = 0;
    const show = () => {
      const c = cards[turn % 3];
      const one = ACTS[c.id][Math.floor(turn / 3) % 3];
      turn++;
      c.stage.classList.add('do-' + one[0]);
      setTimeout(() => c.stage.classList.remove('do-' + one[0]), one[1]);
      return one[1];
    };
    let started = false;
    const loop = () => {
      if (started && !cards[0].li.isConnected) return;
      started = started || cards[0].li.isConnected;
      setTimeout(loop, !calm.matches && !document.hidden && cards[0].li.offsetParent ? show() + 300 : 1500);
    };
    setTimeout(loop, 600);
    return el('ul', { class: 'meets' }, ...cards.map(c => c.li));
  }

  document.addEventListener('DOMContentLoaded', () => {
    document.addEventListener('input', () => { typedAt = Date.now(); }, true);
    document.addEventListener('pointermove', look, { passive: true });
    const woke = () => {
      const was = dozing();
      activeAt = Date.now();
      if (was) for (const b of list) b.box.classList.remove('doze');
    };
    for (const type of ['pointermove', 'pointerdown', 'keydown', 'wheel', 'input', 'scroll']) document.addEventListener(type, woke, { passive: true, capture: true });
    addEventListener('resize', () => { for (const b of list) b.box.classList.remove('talk'); });
    let later = 0;
    document.addEventListener('scroll', () => { if (!later) later = requestAnimationFrame(() => { later = 0; settle(); }); }, { passive: true, capture: true });
    for (const [id, role] of [['curator-nav', 'curator'], ['hr-nav', 'hr']]) {
      const i = $(id).querySelector('.i');
      if (i) i.replaceWith(face(role));
    }
    start();
  });

  return { face, picker, intro, settle, name: role => (KIND[role] ? KIND[role].name : null), job: role => (KIND[role] ? KIND[role].job : null) };
})();
