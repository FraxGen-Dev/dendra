'use strict';

(() => {
  let view = null;

  const usd = n => (n == null ? '-' : '$' + Number(n).toFixed(2));
  const CAUSE = { person: t('사람이 누름'), ready: t('준비한 것을 사람이 시작'), schedule: t('하루 한 번, 사람 없이') };
  const STATE = { done: t('스스로 함'), applied: t('수락해 반영'), rejected: t('거절함'), undone: t('되돌림') };

  const linkIds = () => new Set(((view && view.items) || []).filter(i => i.state === 'confirm' && (i.change || {}).type === 'links').map(i => i.id));
  function moreAt(before) {
    const fresh = ((view && view.items) || []).filter(i => i.state === 'confirm' && (i.change || {}).type === 'links' && !before.has(i.id));
    const n = fresh.reduce((a, i) => a + ((i.change.rows || []).length || 1), 0);
    const log = $('log');
    if (!n || !log) return;
    for (const x of log.querySelectorAll(':scope > li.morelinks')) x.remove();
    const see = el('button', { type: 'button' }, t('보기'));
    see.addEventListener('click', open);
    log.append(el('li', { class: 'morelinks' }, el('span', { class: 'muted' }, t('이어진 곳 {n}곳을 더 볼 수 있습니다', { n })), see));
    if (typeof toEnd === 'function') toEnd();
  }
  let pressedInChat = false;
  document.addEventListener('click', e => { pressedInChat = !!(e.target.closest && e.target.closest('#log')); }, true);

  async function act(path, body, ok) {
    const before = linkIds();
    const inChat = pressedInChat;
    try {
      const v = await post(path, body);
      if (v.view) { view = v.view; render(); }
      if (inChat) moreAt(before);
      toast((v.view && v.view.notices && v.view.notices[0]) || ok);
      return v;
    } catch (e) {
      if (!(typeof Reopen === 'function' && e instanceof Reopen)) toast(e.message, true);
      load(true);
      throw e;
    }
  }

  const SIGN = { del: ['−', t('지움')], add: ['+', t('더함')], ctx: [' ', t('그대로')] };
  function diffList(label, ops) {
    const list = el('ol', { class: 'diff', 'aria-label': label });
    for (const o of ops) {
      list.append(el('li', { class: o.t }, el('span', { class: 'sg', 'aria-label': SIGN[o.t][1] }, SIGN[o.t][0]), el('span', {}, o.l)));
    }
    return list;
  }
  const nm = p => (view && view.names && view.names[p]) || t('회사 안내');
  const head = p => el('p', { class: 'side-h' }, nm(p));
  function details(it) {
    const c = it.change || {};
    const kids = [];
    if (c.type === 'edit') {
      kids.push(head(c.path), diffList(nm(c.path), lineDiff(c.before, c.after)));
    } else if (c.type === 'merge') {
      kids.push(el('p', { class: 'side-h' }, nm(c.into) + ' · ' + t('보관할 스킬: {names}', { names: (c.from || []).map(nm).join(', ') })),
        diffList(nm(c.into), lineDiff('', c.content)));
    } else if (c.type === 'archive') {
      kids.push(el('p', { class: 'side-h' }, nm(c.from) + ' ' + t('(지우지 않습니다)')));
    } else if (c.type === 'add') {
      const old = it.replaced ? [{ t: 'del', l: it.replaced }] : [];
      kids.push(head(c.path), diffList(nm(c.path), [...old, { t: 'add', l: '- ' + c.line }]));
    } else if (c.type === 'combine') {
      const ops = [...(c.lines || []).map(l => ({ t: 'del', l: '- ' + l })), { t: 'add', l: '- ' + c.line }];
      kids.push(head(c.path), diffList(nm(c.path), ops));
    } else if (c.type === 'facts') {
      const ops = (c.lines || []).flatMap(l => [
        ...(l.was ? [{ t: 'del', l: l.was }] : []),
        ...(l.delete ? [] : [{ t: 'add', l: '- ' + l.name + ': ' + l.value + (l.owner && !l.wide ? ' · ' + whose(l.owner) : '') }]),
      ]);
      const tried = (c.lines || []).map(l => !!l.tried);
      const names = [...(tried.includes(false) ? [t('회사 수첩')] : []), ...(tried.includes(true) ? [t('해 본 일')] : [])].join(', ');
      kids.push(el('p', { class: 'side-h' }, names), diffList(names, ops));
    } else if (c.type === 'shorten') {
      kids.push(el('p', { class: 'side-h' }, (c.files || []).map(nm).join(', ')));
    } else if (c.type === 'session') {
      kids.push(el('p', { class: 'apath' }, t('대화 {n}', { n: c.node_id }) + ' · ' + c.how));
    }
    if (!kids.length) return null;
    return keepOpen(el('details', { class: 'adet' }, el('summary', {}, t('자세히')), ...kids), 'curator:' + it.id + ':' + it.at);
  }

  const linkOff = new Set();
  const linkOn = new Set();
  const kept = new Set();
  const LINK_HEAD = {
    apart: t('여기는 따로 정한 값입니다 (바꾸지 않습니다)'),
    upper: t('위에 적힌 말입니다 (아래의 바뀜으로 고치지 않습니다)'),
    locked: t('승인, 권한, 밖으로 보내는 일의 글은 여기서 바꾸지 않습니다. 직접 고치십시오.'),
    draft: t('초안에 남은 옛 말입니다 (초안은 저절로 바꾸지 않습니다)'),
    read: t('읽어 볼 곳'),
  };
  function fixAsk(c, own, kind) {
    const places = [...new Set(own.map(r => r.place))].join(', ');
    if (c.type !== 'links') return { title: t('{places}의 옛 말 고치기: {what}', { places, what: own[0].old }) };
    const all = [...c.new];
    const now = all.length > 40 ? all.slice(0, 40).join('').trimEnd() + '…' : c.new;
    return {
      title: t('{new} · {places}에 남은 옛 말 고치기', { new: now, places: kind === 'draft' ? t('초안') : places }),
      body: [t('아래에 남은 옛 말을 새 말에 맞춰 줘. 옛 말: {old} / 새 말: {new}', { old: c.old, new: c.new }),
        ...own.map(r => '- ' + r.place + ': ' + r.old)].join('\n'),
    };
  }
  function fixCard(it, own, kind) {
    const places = [...new Set(own.map(r => r.place))].join(', ');
    const open = el('button', { type: 'button' }, t('고칠 카드 만들기'));
    open.addEventListener('click', () => openNewCard({ ...fixAsk(it.change || {}, own, kind), conditions: [], service: null }));
    return el('p', { class: 'aask' }, el('span', {}, kind === 'draft' ? t('초안도 새 말에 맞추려면 카드로 맡기십시오.')
      : t('{places}에서 직접 고치거나 카드로 맡기십시오.', { places })), open);
  }

  function lostRows(it) {
    return (it.links || []).filter(r => r.kind === 'lost');
  }
  function lostNote(row, action) {
    return el('div', { class: 'lost' }, el('p', { class: 'aask' }, badge(t('확인 필요'), 'st-check dot'),
      el('span', { dir: 'auto' }, t('빠지는 말: {words}', { words: row.old }))), action);
  }

  function linkList(it, head, onChange) {
    const rows = (it.links || []).filter(r => r.kind !== 'lost');
    const boxes = [];
    const can = rows.filter(r => r.new && r.key);
    const ticked = r => (r.kind === 'unsure' ? linkOn.has(r.key) : !linkOff.has(r.key));
    const change = r => {
      const id = 'link-' + it.id + '-' + r.key;
      const box = el('input', { type: 'checkbox', id });
      box.checked = ticked(r);
      box.addEventListener('change', () => {
        if (box.checked) { linkOff.delete(r.key); linkOn.add(r.key); }
        else { linkOff.add(r.key); linkOn.delete(r.key); }
        if (onChange) onChange();
      });
      boxes.push({ box, key: r.key });
      return el('li', {}, box, el('label', { for: id, class: 'fact-body' },
        el('p', { class: 'fact-tag' }, r.place + (r.kind === 'unsure' ? ' · ' + t('확실하지 않음') : '')),
        el('p', { class: 'fact-old', dir: 'auto' }, r.old),
        el('p', { dir: 'auto' }, r.new)));
    };
    const still = r => el('li', {}, el('div', { class: 'fact-body' }, el('p', { class: 'fact-tag' }, r.place), el('p', { dir: 'auto' }, r.old)));
    const sure = can.filter(r => r.kind !== 'unsure');
    const unsure = can.filter(r => r.kind === 'unsure');
    const kids = [];
    if (sure.length) kids.push(el('p', { class: 'side-h' }, head || t('이어진 곳 {n}곳도 함께 바꿉니다', { n: sure.length })), el('ul', { class: 'facts-pick' }, ...sure.map(change)));
    if (unsure.length) kids.push(el('p', { class: 'side-h' }, t('확실하지 않은 곳 (켜야 바꿉니다)')), el('ul', { class: 'facts-pick' }, ...unsure.map(change)));
    for (const kind of ['apart', 'upper', 'locked', 'draft', 'read']) {
      const own = rows.filter(r => r.kind === kind || (kind === 'read' && r.kind === 'seen'));
      if (own.length) kids.push(el('p', { class: 'side-h' }, LINK_HEAD[kind]), el('ul', { class: 'facts-pick' }, ...own.map(still)));
      const linked = (it.change || {}).type === 'links';
      if (own.length && (kind === 'locked' || (kind === 'draft' && linked))) kids.push(fixCard(it, own, kind));
    }
    return {
      el: kids.length ? el('div', { class: 'links' }, ...kids) : null,
      keys: () => boxes.filter(b => b.box.checked).map(b => b.key),
      count: can.length,
    };
  }

  const brief = s => ([...s].length > 160 ? [...s].slice(0, 160).join('').trimEnd() + '…' : s);
  function linksItem(it) {
    const c = it.change || {};
    const yes = el('button', { type: 'button', class: 'primary' }, t('모두 바꾸기'));
    const no = el('button', { type: 'button' }, t('그대로 두기'));
    let busy = false;
    let list = null;
    function sync() {
      const n = list.keys().length;
      yes.disabled = busy || !n;
      yes.textContent = n === list.count ? t('모두 바꾸기') : t('고른 {n}곳 바꾸기', { n });
      no.disabled = busy;
    }
    list = linkList(it, t('고칠 곳'), () => sync());
    const run = async (path, body, ok) => {
      busy = true; sync();
      try { await act(path, body, ok); } catch (e) { busy = false; sync(); }
    };
    yes.addEventListener('click', () => run('/api/curator/links', { id: it.id, keys: list.keys() }, t('바꿨습니다.')));
    no.addEventListener('click', () => run('/api/curator/confirm', { id: it.id, approve: false }, t('그대로 두었습니다.')));
    sync();
    const unread = (c.rows || []).some(r => r.kind === 'read');
    const read = !c.asking && (unread || c.read === 'failed') ? el('button', { type: 'button' }, t('폴폴에게 물어보기')) : null;
    if (read) read.addEventListener('click', () => run('/api/curator/linksask', { id: it.id }, t('읽어 보게 했습니다.')));
    const product = (c.product || []).map(p => {
      const open = el('button', { type: 'button' }, t('새 카드로 잇기'));
      open.addEventListener('click', () => openNewCard({ title: p.files ? p.request + ' ' + p.files : p.request, conditions: [], service: p.service, from: { id: it.id, service: p.service } }));
      return el('div', { class: 'aask' }, p.card ? null : badge(t('확인 필요'), 'st-check dot'),
        el('span', {}, t('{name} 제품 파일에도 옛 값이 있습니다 ({n}곳)', { name: p.service, n: p.count })),
        p.card ? el('span', { class: 'muted' }, t('카드 {n}(으)로 이었습니다', { n: num3(p.card) })) : open,
        (p.lines || []).length ? el('ul', { class: 'aplines' }, ...p.lines.map(l =>
          el('li', {}, el('span', { class: 'muted' }, l.file + ' · '), el('span', {}, l.text)))) : null);
    });
    return el('article', { class: 'grp aitem curator-links', 'aria-label': t('이어진 곳') },
      el('p', { class: 'ameta' }, t('이어진 곳') + ' · ' + when(it.at)),
      el('h3', { class: 'atitle' }, (c.old ? brief(c.old) + ' → ' : t('새로 더함') + ': ') + (c.new.trim() ? brief(c.new) : t('지움'))),
      !c.asking && c.read === 'failed' ? el('p', { class: 'muted' }, t('이어진 곳을 아직 다 읽지 못했습니다.')) : null,
      c.asking ? el('p', { class: 'muted' }, t('폴폴이 읽어 보는 중입니다.')) : null,
      list.el,
      ...product,
      list.count ? el('p', { class: 'muted' }, t('누른 것만 바뀌고 한 번에 되돌릴 수 있습니다.')) : null,
      el('div', { class: 'actions ready-go' }, list.count ? yes : null, read, no));
  }

  function proposal(it) {
    const c = it.change || {};
    const text = c.type === 'edit' ? c.after : c.type === 'merge' ? c.content : null;
    const clash = it.conflict || null;
    let box = null;
    let fix = null;
    let edit = null;
    const done = (v, fallback) => {
      if (v.view) { view = v.view; render(); }
      toast((v.view && v.view.notices && v.view.notices[0]) || fallback);
    };
    if (text != null) {
      edit = editBox('curator:' + it.id + ':' + it.at, text, t('고치는 글만 바뀝니다. 대상 파일과 권한 칸은 바꿀 수 없습니다.'),
        clash ? t('이 파일에 넣을 글 고치기') : null,
        { toggle: open => { if (open && fix) { fix.close(); sync(); } } });
    }
    const links = linkList(it);
    box = decideBox(async (approve, confirm) => {
      const own = approve && edit && edit.changed() ? edit.value() : null;
      const v = own != null
        ? await post('/api/curator/edit', { id: it.id, text: own, confirm, links: links.keys() })
        : await post('/api/curator/decide', approve ? { id: it.id, approve, confirm, links: links.keys() } : { id: it.id, approve });
      if (edit) edit.done();
      done(v, approve ? t('수락해 반영했습니다.') : t('거절했습니다.'));
    });
    let pair = null;
    let other = null;
    const which = clash ? el('p', { class: 'muted' }, t('아래에서 수락하면 {path}만 바뀝니다.', { path: nm(c.path || clash.path) })) : null;
    let sync = () => {};
    if (clash) {
      const go = el('button', { type: 'button', class: 'primary', disabled: true }, t('이 줄 고쳐 넣기'));
      let typed = false;
      const ready = () => { go.disabled = !(typed && fix.changed()); };
      const tc = typedConfirm(on => { typed = on; ready(); });
      fix = editBox('curator-other:' + it.id + ':' + it.at, clash.line, t('고쳐 넣으면 위 제안은 반영하지 않고 이 줄만 바꿉니다.'), t('이 파일의 줄 고치기'),
        { toggle: open => { if (open && edit) edit.close(); sync(); ready(); }, input: () => ready() });
      const [before, after] = t('수락하려면 {word}을 직접 치십시오.').split('{word}');
      const label = el('label', { for: tc.input.id }, before, el('b', {}, CONFIRM_WORD), after || '');
      fix.panel.prepend(el('p', { class: 'side-h' }, t('{path}의 줄을 고칩니다', { path: nm(clash.path) })));
      fix.panel.append(label, tc.input, tc.msg, el('div', { class: 'actions ready-go' }, go));
      go.addEventListener('click', async () => {
        if (!tc.ok() || !fix.changed()) return;
        go.disabled = true;
        try {
          const v = await post('/api/curator/edit', { id: it.id, text: fix.value(), other: true, confirm: tc.input.value });
          fix.done();
          done(v, t('고쳤습니다.'));
        } catch (e) {
          go.disabled = false;
          toast(t('고치지 못했습니다: {err}', { err: e.message }), true);
        }
      });
      const lines = clash.ours;
      const mine = el('div', { class: 'side' },
        el('p', { class: 'side-h' }, t('제안이 바꾸는 파일')),
        el('p', { class: 'muted' }, nm(c.path)),
        lines ? el('p', { class: 'rline', dir: 'auto' }, lines[0]) : null,
        lines ? el('p', { class: 'muted' }, t('제안대로 바꾸면')) : null,
        lines ? el('p', { class: 'rline next', dir: 'auto' }, lines[1]) : null,
        edit ? edit.toggle : null);
      const theirs = el('div', { class: 'side' },
        el('p', { class: 'side-h' }, t('말이 어긋난 파일')),
        el('p', { class: 'muted' }, nm(clash.path)),
        el('p', { class: 'rline', dir: 'auto' }, clash.line),
        fix.toggle);
      pair = el('div', { class: 'conflict' },
        el('p', { class: 'aask' }, badge(t('서로 어긋남'), 'st-check dot'), el('span', {}, t('두 파일의 말이 다릅니다. 틀린 쪽을 바꾸십시오.'))),
        el('div', { class: 'pair' }, mine, theirs));
      if (edit) edit.panel.prepend(el('p', { class: 'side-h' }, t('{path}에 넣을 글', { path: nm(c.path) })));
      other = fix.panel;
      sync = () => {
        box.hidden = fix.isOpen();
        which.hidden = fix.isOpen();
        mine.classList.toggle('editing', !!edit && edit.isOpen());
        theirs.classList.toggle('editing', fix.isOpen());
      };
      sync();
    }
    return el('article', { class: 'grp aitem', 'aria-label': it.what },
      el('p', { class: 'ameta' }, t('폴폴의 제안') + ' · ' + when(it.at)),
      el('h3', { class: 'atitle' }, it.what),
      el('p', { class: 'areason' }, it.why || '-'),
      el('p', { class: 'aask' }, badge(t('확인 필요'), 'st-check dot'), el('span', {}, it.ask || t('사람이 정합니다.'))),
      pair, details(it), links.el, clash ? (edit ? edit.panel : null) : (edit ? edit.el : null), other, which, box);
  }

  const revealed = new Set();
  function ruleItem(it) {
    const c = it.change || {};
    const near = it.near || null;
    const intro = /^roles\/[^/]+\/role\.md$/.test(c.path || '');
    const newWord = !!it.word || revealed.has(it.id);
    const oldWord = newWord || !!(near && near.ask);
    const replace = near ? el('button', { type: 'button', class: near.claimed ? 'primary' : null }, t('바꾸기')) : null;
    const yes = near ? el('button', { type: 'button', class: near.claimed ? null : 'primary' }, t('둘 다 두기')) : el('button', { type: 'button', class: 'primary' }, t('넣기'));
    const no = el('button', { type: 'button' }, near ? t('넣지 않기') : t('넣지 않음'));
    const sides = near ? null : it.sides || null;
    const sideButtons = !sides ? [] : [false, true].map(role => {
      const path = role ? sides.role : sides.all;
      const marked = !!sides.whom && sides.whom.role === role;
      return { path, el: el('button', { type: 'button', class: marked ? 'primary' : null }, t('{place}에 넣기', { place: nm(path) })) };
    });
    const tc = newWord || oldWord ? typedConfirm(() => sync()) : null;
    let busy = false;
    function sync() {
      const typed = !!tc && tc.ok();
      yes.disabled = busy || (newWord && !typed);
      for (const b of sideButtons) b.el.disabled = busy || (newWord && !typed);
      if (replace) replace.disabled = busy || (oldWord && !typed);
      no.disabled = busy;
    }
    const links = linkList(it, near ? t('바꾸면 이어진 곳도 함께 바꿉니다') : null);
    const edit = editBox('rule:' + it.id + ':' + it.at, c.line || '', t('한 줄로 적습니다. 넣을 파일은 바꿀 수 없습니다.'), t('고쳐서 넣기'));
    const run = async (approve, old) => {
      busy = true; sync();
      const body = { id: it.id, approve };
      if (approve && edit.changed()) body.text = edit.value();
      if (old != null) body.replaces = old;
      if (old != null) body.links = links.keys();
      if (approve && tc) body.confirm = tc.input.value;
      try {
        await act('/api/curator/confirm', body, approve ? (intro ? t('역할 소개를 바꿨습니다.') : t('회사 규칙에 넣었습니다.')) : t('넣지 않았습니다.'));
        revealed.delete(it.id);
        edit.done();
      } catch (e) {
        busy = false; sync();
        if (!tc && String(e && e.message).includes('"' + CONFIRM_WORD + '"')) { revealed.add(it.id); render(); }
      }
    };
    yes.addEventListener('click', () => run(true));
    for (const b of sideButtons) {
      b.el.addEventListener('click', async () => {
        if (b.path !== c.path) {
          try { await act('/api/curator/place', { id: it.id, file: b.path }, t('넣을 곳을 바꿨습니다.')); }
          catch (e) { return; }
        }
        run(true);
      });
    }
    no.addEventListener('click', () => run(false));
    if (replace) replace.addEventListener('click', () => run(true, near.line));
    sync();
    const lost = lostRows(it)[0];
    let keep = null;
    if (lost && lost.new) {
      keep = el('button', { type: 'button' }, t('옛 말 그대로 두기'));
      keep.addEventListener('click', () => edit.set(lost.new));
    }
    const asked = it.asked || [];
    const why = it.ask || (near && near.ask) || null;
    const places = (view && view.places) || [];
    const here = places.find(p => p.path === c.path);
    const options = here ? places : [...places, { path: c.path }];
    const select = el('select', { id: 'place-' + it.id, 'aria-label': t('넣을 곳') },
      ...options.map(p => el('option', { value: p.path }, nm(p.path))));
    select.value = c.path;
    select.addEventListener('change', async () => {
      try { await act('/api/curator/place', { id: it.id, file: select.value }, t('넣을 곳을 바꿨습니다.')); }
      catch (e) { select.value = c.path; }
    });
    const place = !sides && !intro && places.length > 1
      ? el('div', { class: 'rword' }, el('label', { for: select.id }, t('넣을 곳')), select)
      : null;
    let typing = null;
    if (tc) {
      const [before, after] = t('수락하려면 {word}을 직접 치십시오.').split('{word}');
      typing = el('div', { class: 'rword' }, el('label', { for: tc.input.id }, before, el('b', {}, CONFIRM_WORD), after || ''), tc.input, tc.msg);
    }
    const lines = near
      ? el('div', { class: 'rpair' },
        el('p', { class: 'ask-h' }, near.claimed ? (intro ? t('역할 소개의 이 줄을 바꾸자고 합니다') : t('이 규칙을 바꾸자고 합니다')) : t('비슷한 규칙이 이미 있습니다')),
        el('p', { class: 'side-h' }, t('지금 있는 줄')),
        el('p', { class: 'rline old', dir: 'auto' }, '- ' + near.line),
        el('p', { class: 'side-h' }, intro ? t('새 줄') : t('새 규칙')),
        el('p', { class: 'rline', dir: 'auto' }, '- ' + (c.line || '')))
      : el('p', { class: 'rline', dir: 'auto' }, '- ' + (c.line || ''));
    const buttons = intro ? [replace, no] : sides ? [...sideButtons.map(b => b.el), no]
      : near && !near.claimed ? [yes, replace, no] : [replace, yes, no];
    const hint = sides && sides.whom
      ? el('p', { class: 'muted' }, t('에이전트의 제안: {place}', { place: nm(sides.whom.role ? sides.role : sides.all) })
        + (sides.whom.why ? ' (' + sides.whom.why + ')' : ''))
      : null;
    return el('article', { class: 'grp aitem curator-rule', 'aria-label': intro ? t('역할 소개 고침 제안') : t('회사 규칙 제안') },
      el('p', { class: 'ameta' }, (intro ? t('역할 소개 고침 제안') : t('회사 규칙 제안')) + ' · ' + it.by + ' · ' + when(it.at)),
      lines,
      near ? links.el : null,
      place,
      near || place || sides ? null : intro ? el('p', { class: 'muted' }, t('바꿀 옛 줄이 그 사이에 달라졌습니다. 대화에서 다시 부탁하십시오.')) : el('p', { class: 'muted' }, t('넣을 곳: {path} 끝에 한 줄', { path: nm(c.path) })),
      hint,
      near && !place ? el('p', { class: 'muted' }, nm(c.path)) : null,
      el('p', { class: 'areason' }, asked.length ? t('근거(사람이 대화에서 한 말):') : t('사람이 직접 올렸습니다.')),
      asked.length ? el('ul', { class: 'asked' }, ...asked.map(a => el('li', {}, '"' + a + '"'))) : null,
      it.reworded ? el('p', { class: 'areason' }, t('에이전트가 다듬어 적은 문장입니다. 하신 말씀과 뜻이 같은지 보십시오.')) : null,
      it.agreed ? el('p', { class: 'areason' }, t('앞 답에서 에이전트가 쓴 문장:')) : null,
      it.agreed ? el('ul', { class: 'asked' }, el('li', { dir: 'auto' }, '"' + it.agreed.said + '"')) : null,
      it.agreed ? el('p', { class: 'areason' }, t('그 답에 사람이 한 대답:')) : null,
      it.agreed ? el('ul', { class: 'asked' }, el('li', { dir: 'auto' }, '"' + it.agreed.yes + '"')) : null,
      why ? el('p', { class: 'aask' }, badge(t('확인 필요'), 'st-check dot'), el('span', {}, why)) : null,
      lost ? lostNote(lost, keep) : null,
      el('p', { class: 'muted' }, near ? t('바꾸면 옛 줄 자리에 새 줄이 들어갑니다. 되돌릴 수 있습니다.') : t('누르면 회사 규칙에 들어가고 다음 메시지부터 적용됩니다. 되돌릴 수 있습니다.')),
      edit.el,
      typing,
      el('div', { class: 'actions ready-go' }, ...buttons));
  }

  function combineItem(it) {
    const c = it.change || {};
    const yes = el('button', { type: 'button', class: 'primary' }, t('한 줄로 합치기'));
    const no = el('button', { type: 'button' }, t('그대로 두기'));
    const tc = it.word ? typedConfirm(() => sync()) : null;
    const links = linkList(it);
    let busy = false;
    function sync() { yes.disabled = busy || (!!tc && !tc.ok()); no.disabled = busy; }
    const run = async approve => {
      busy = true; sync();
      const body = { id: it.id, approve };
      if (approve && tc) body.confirm = tc.input.value;
      if (approve) body.links = links.keys();
      try { await act('/api/curator/confirm', body, approve ? t('합쳤습니다.') : t('합치지 않았습니다.')); }
      catch (e) { busy = false; sync(); }
    };
    yes.addEventListener('click', () => run(true));
    no.addEventListener('click', () => run(false));
    sync();
    let typing = null;
    if (tc) {
      const [before, after] = t('수락하려면 {word}을 직접 치십시오.').split('{word}');
      typing = el('div', { class: 'rword' }, el('label', { for: tc.input.id }, before, el('b', {}, CONFIRM_WORD), after || ''), tc.input, tc.msg);
    }
    return el('article', { class: 'grp aitem curator-rule', 'aria-label': t('겹치는 규칙') },
      el('p', { class: 'ameta' }, t('겹치는 규칙') + ' · ' + it.by + ' · ' + when(it.at)),
      el('p', { class: 'side-h' }, t('지금 있는 줄')),
      ...(c.lines || []).map(l => el('p', { class: 'rline old', dir: 'auto' }, '- ' + l)),
      el('p', { class: 'side-h' }, t('합친 줄')),
      el('p', { class: 'rline', dir: 'auto' }, '- ' + (c.line || '')),
      el('p', { class: 'muted' }, nm(c.path)),
      links.el,
      el('p', { class: 'areason' }, it.why || ''),
      it.ask ? el('p', { class: 'aask' }, badge(t('확인 필요'), 'st-check dot'), el('span', {}, it.ask)) : null,
      el('p', { class: 'muted' }, t('누르면 옛 줄들이 빠지고 합친 줄이 들어갑니다. 되돌릴 수 있습니다.')),
      typing,
      el('div', { class: 'actions ready-go' }, yes, no));
  }

  const unticked = new Set();
  const wide = new Map();
  const whose = name => t('역할 {name}', { name });
  const choice = new Map();
  const apart = new Map();
  function factsItem(it) {
    const lines = (it.change || {}).lines || [];
    const keyOf = l => it.id + ':' + l.name + ':' + l.value + ':' + (l.owner || '');
    const yes = el('button', { type: 'button', class: 'primary' }, t('기억하기'));
    const no = el('button', { type: 'button' }, t('적지 않기'));
    let busy = false;
    const boxes = [];
    const oldOf = l => (l.owner && (wide.has(keyOf(l)) ? wide.get(keyOf(l)) : !!l.wide) ? l.old_company : l.wide ? null : l.old) || null;
    const choiceKey = l => keyOf(l) + '<' + (oldOf(l) || '');
    const apartOf = l => apart.get(choiceKey(l)) || { name: l.name, value: l.bare || l.value };
    const same = (a, b) => a.trim().normalize('NFC').toLowerCase() === b.trim().normalize('NFC').toLowerCase();
    const settled = l => {
      if (!oldOf(l)) return true;
      const c = choice.get(choiceKey(l));
      const a = apartOf(l);
      return c === 'swap' || (c === 'apart' && !!a.name.trim() && !!a.value.trim() && !same(a.name, l.name));
    };
    const wait = el('p', { class: 'aask', role: 'status' });
    const sync = () => {
      const open = lines.some((l, k) => boxes[k].checked && !settled(l));
      yes.disabled = busy || open || boxes.every(b => !b.checked); no.disabled = busy;
      const unnamed = open && lines.every((l, k) => !boxes[k].checked || settled(l) || choice.get(choiceKey(l)) === 'apart');
      wait.textContent = !open ? '' : unnamed ? t('따로 적을 이름을 옛 줄과 다르게 고치면 기억할 수 있습니다.')
        : t('이미 적힌 줄이 있습니다. 바꿀지 따로 적을지 고르면 기억할 수 있습니다.');
      wait.hidden = !open;
      if (links.el) links.el.hidden = lines.some(oldOf) && !lines.some((l, k) => boxes[k].checked && oldOf(l) && choice.get(choiceKey(l)) === 'swap');
    };
    const rows = lines.map((l, k) => {
      const id = 'fact-' + it.id + '-' + k + '-' + Math.random().toString(36).slice(2, 7);
      const box = el('input', { type: 'checkbox', id });
      box.checked = !unticked.has(keyOf(l));
      box.addEventListener('change', () => { if (box.checked) unticked.delete(keyOf(l)); else unticked.add(keyOf(l)); sync(); });
      boxes.push(box);
      const now = el('label', { for: id, class: 'fact-new', dir: 'auto' }, el('b', {}, l.name), ' ', l.value);
      const lost = lostRows(it).find(r => r.key === 'lost:' + k);
      let keep = null;
      if (lost && lost.new) {
        const kid = id + '-keep';
        const b = el('input', { type: 'checkbox', id: kid });
        b.checked = kept.has(keyOf(l));
        b.addEventListener('change', () => { if (b.checked) kept.add(keyOf(l)); else kept.delete(keyOf(l)); });
        keep = el('label', { for: kid, class: 'keep-old', dir: 'auto' }, b, ' ', t('옛 말 그대로 두고 적기: {line}', { line: lost.new }));
      }
      const before = el('div', {});
      const also = el('div', {});
      const from = l.from ? el('p', { class: 'fact-from', dir: 'auto' }, t('말한 곳: "{from}"', { from: l.from })) : null;
      box.setAttribute('aria-label', bookLine(l));
      const tidy = () => {
        now.hidden = !!oldOf(l) && choice.get(choiceKey(l)) === 'apart';
        if (from) from.hidden = !!oldOf(l);
      };
      const companyWide = () => (wide.has(keyOf(l)) ? wide.get(keyOf(l)) : !!l.wide);
      const drawn = () => {
        const all = !!l.owner && companyWide();
        const old = oldOf(l);
        before.replaceChildren(...(old ? [pair(l, old, id)] : []));
        also.replaceChildren(...(!all && l.old_company
          ? [el('p', { class: 'fact-from', dir: 'auto' }, t('회사 전체의 줄은 그대로 둡니다: {line}', { line: l.old_company }))] : []));
        if (keep) keep.hidden = (!!l.owner && all !== !!l.wide) || choice.get(choiceKey(l)) === 'apart';
        tidy();
      };
      const pair = (l, old, id) => {
        const ck = choiceKey(l);
        const a = apartOf(l);
        const field = (key, label) => {
          const i = el('input', { type: 'text', dir: 'auto', 'aria-label': label });
          i.value = a[key];
          i.addEventListener('input', () => { a[key] = i.value; apart.set(ck, a); sync(); });
          return el('label', {}, el('span', {}, label), i);
        };
        const form = el('div', { class: 'fact-apart' },
          el('p', { class: 'fact-tag' }, t('옛 줄과 가려지게 이름을 고쳐 적으십시오. 옛 줄은 그대로 둡니다.')),
          field('name', t('이름')), field('value', t('값')));
        form.hidden = choice.get(ck) !== 'apart';
        const way = (v, text) => {
          const r = el('input', { type: 'radio', name: id + '-way', value: v });
          r.checked = choice.get(ck) === v;
          r.addEventListener('change', () => {
            choice.set(ck, v);
            form.hidden = v !== 'apart';
            if (keep) keep.hidden = v === 'apart';
            tidy();
            sync();
            if (v === 'apart') form.querySelector('input').focus();
          });
          return el('label', { class: 'fact-way' }, r, el('span', {}, text));
        };
        return el('div', {},
          el('div', { class: 'fact-pair' },
            el('div', {}, el('p', { class: 'fact-tag' }, t('지금 적힌 줄')), el('p', { dir: 'auto' }, old)),
            el('div', {}, el('p', { class: 'fact-tag' }, l.from ? t('이번에 한 말') : t('새 값')), el('p', { dir: 'auto' }, l.from || l.value))),
          el('fieldset', { class: 'fact-ways' }, el('legend', {}, t('같은 것입니까?')),
            way('swap', t('같은 것입니다. 이 줄을 새 값으로 바꾸기')), way('apart', t('다른 것이라 따로 적기'))),
          form);
      };
      let owned = null;
      if (l.owner) {
        const wid = id + '-own';
        const b = el('input', { type: 'checkbox', id: wid });
        b.checked = !companyWide();
        b.addEventListener('change', () => { wide.set(keyOf(l), !b.checked); drawn(); sync(); });
        owned = el('label', { for: wid, class: 'keep-old', dir: 'auto' }, b, ' ', t('역할 {name}만의 것으로 적기', { name: l.owner }));
      }
      drawn();
      return el('li', {}, box, el('div', { class: 'fact-body' },
        before,
        now,
        owned,
        also,
        from,
        l.pasted ? el('p', { class: 'fact-tag' }, t('붙여 넣은 긴 글에서 왔습니다. 남이 쓴 글이면 맞는지 확인하세요.')) : null,
        lost ? lostNote(lost, keep) : null));
    });
    const group = (tried, head) => {
      const own = rows.filter((r, k) => !!lines[k].tried === tried);
      if (!own.length) return [];
      return [head ? el('p', { class: 'side-h' }, head) : null, el('ul', { class: 'facts-pick' }, ...own)];
    };
    const mixed = lines.some(l => l.tried) && lines.some(l => !l.tried);
    const only = lines.length && lines.every(l => l.tried);
    const links = linkList(it);
    yes.addEventListener('click', async () => {
      const picks = lines.map((l, k) => {
        const keep = kept.has(keyOf(l)) ? { keep: true } : {};
        const old = oldOf(l);
        const all = wide.has(keyOf(l)) ? wide.get(keyOf(l)) : !!l.wide;
        const to = l.owner ? { company: all } : {};
        if (old && choice.get(choiceKey(l)) === 'apart') return { index: k, old: null, apart: apartOf(l), ...to };
        return { index: k, old, replace: !!old && choice.get(choiceKey(l)) === 'swap', ...to, ...(!l.owner || all === !!l.wide ? keep : {}) };
      }).filter((p, k) => boxes[k].checked);
      busy = true; sync();
      try { await act('/api/facts/accept', { id: it.id, shown: lines.map(bookLine), picks, links: links.keys() }, t('회사 수첩에 적었습니다. 다음 일부터 씁니다.')); }
      catch (e) { busy = false; sync(); }
    });
    no.addEventListener('click', async () => {
      busy = true; sync();
      try { await act('/api/curator/confirm', { id: it.id, approve: false }, t('수첩에 적지 않았습니다.')); }
      catch (e) { busy = false; sync(); }
    });
    sync();
    return el('article', { class: 'grp aitem curator-facts', 'aria-label': t('기억할까요?') },
      el('p', { class: 'ameta' }, (only ? t('해 본 일') : t('회사 수첩')) + ' · ' + when(it.at)),
      el('h3', { class: 'atitle' }, t('기억할까요?')),
      ...group(false, mixed ? t('회사 수첩') : null),
      ...group(true, mixed ? t('해 본 일') : null),
      links.el,
      el('p', { class: 'muted' }, t('적으면 다음 일부터 씁니다. 되돌릴 수 있습니다.')),
      wait,
      el('div', { class: 'actions ready-go' }, yes, no));
  }

  let editing = null;
  let edited = null;
  let spot = null;
  const draft = { name: '', value: '' };
  const draftTried = { name: '', value: '' };

  const bookLine = f => f.name + ': ' + f.value;

  async function saveFact(body, ok) {
    try { await act('/api/facts/edit', body, ok); return true; } catch (e) { return false; }
  }

  function bookForm(name, value, submit, extra, tried, passed) {
    const n = el('input', { type: 'text', 'aria-label': t('이름'), placeholder: tried ? t('예: 하트 시스템') : t('예: 환불 기한'), dir: 'auto' });
    const v = el('textarea', { rows: '1', 'aria-label': tried ? t('결과') : t('값'), placeholder: tried ? t('예: 첫 이틀 잔존이 떨어져 뺐다') : t('예: 결제하고 7일 안'), dir: 'auto' });
    n.value = name; v.value = value;
    const go = el('button', { type: 'submit', class: 'primary' }, extra ? t('저장') : t('적기'));
    const note = el('div', { class: 'book-long', role: 'status' });
    const max = view.line_max || {};
    const over = () => [...v.value.trim()].length > max.value || /[\r\n]/.test(v.value.trim());
    const tell = () => {
      const long = over();
      if (long === !!note.firstChild) return;
      const move = el('button', { type: 'button' }, t('문서로 채우기로 넘기기'));
      move.addEventListener('click', () => {
        const text = (n.value.trim() ? n.value.trim() + '\n' : '') + v.value;
        if (passed) passed();
        window.Fill.open(text);
      });
      note.replaceChildren(...(!long ? [] : view.staff
        ? [el('p', {}, t('한 줄에 적기에는 깁니다. 아직 저장하지 않았습니다. {n}자까지의 한 줄로 나눠 적어 주세요.', { n: max.value }))]
        : [el('p', {}, t('한 줄에 적기에는 깁니다. 아직 저장하지 않았습니다. 문서로 채우기로 넘기면 폴폴이 읽고 여러 줄로 나눕니다.')), move]));
    };
    v.addEventListener('input', tell);
    v.addEventListener('keydown', ev => {
      if (ev.key !== 'Enter' || ev.shiftKey || ev.isComposing) return;
      ev.preventDefault();
      form.requestSubmit();
    });
    const form = el('form', { class: 'book-form' }, n, v, el('div', { class: 'book-act' }, go, extra || null), note);
    tell();
    form.addEventListener('submit', async ev => {
      ev.preventDefault();
      if (over()) { const b = note.querySelector('button'); if (b) b.focus(); return; }
      if (!n.value.trim() || !v.value.trim()) { toast(t('이름과 값을 모두 적으십시오.'), true); return; }
      go.disabled = true;
      if (!(await submit(n.value, v.value))) go.disabled = false;
    });
    return { form, n, v };
  }

  function bookRow(f, tried) {
    const line = bookLine(f);
    const found = (tried ? 'tried:' : '') + line;
    const key = found + (f.owner ? '\u0001' + f.owner : '');
    const owner = f.owner || null;
    if (editing === key) {
      const cancel = el('button', { type: 'button' }, t('그만두기'));
      cancel.addEventListener('click', () => { editing = null; edited = null; renderBook(true); });
      const now = edited || { name: f.name, value: f.value };
      const { form, n, v } = bookForm(now.name, now.value, async (name, value) => {
        const ok = await saveFact({ old: line, name, value, tried, owner }, t('수첩에 적었습니다.'));
        if (ok) { editing = null; edited = null; renderBook(true); }
        return ok;
      }, cancel, tried, () => { editing = null; edited = null; });
      for (const x of [n, v]) x.addEventListener('input', () => { edited = { name: n.value, value: v.value }; });
      return el('li', { class: 'book-row editing' }, form);
    }
    const fix = el('button', { type: 'button', 'aria-label': t('{name} 고치기', { name: f.name }) }, t('고치기'));
    const del = el('button', { type: 'button', 'aria-label': t('{name} 지우기', { name: f.name }) }, t('지우기'));
    fix.addEventListener('click', () => { editing = key; edited = null; renderBook(true); const x = document.querySelector('#notebook .book-row.editing textarea'); if (x) x.focus(); });
    del.addEventListener('click', async () => {
      del.disabled = true;
      if (!(await saveFact({ old: line, tried, owner }, t('수첩에서 지웠습니다. 폴폴 칸에서 되돌릴 수 있습니다.')))) del.disabled = false;
      renderBook(true);
    });
    const day = String(f.last || '').split('-');
    const count = f.used ? el('span', { class: 'book-used' }, t('{n}번 씀 · {day}', { n: f.used, day: Number(day[1]) + '/' + Number(day[2]) })) : null;
    return el('li', { class: found === spot ? 'book-row spot' : 'book-row' },
      el('div', { class: 'book-text' }, el('b', { dir: 'auto' }, f.name), el('span', { dir: 'auto' }, f.value),
        f.owner ? el('span', { class: 'book-used', dir: 'auto' }, whose(f.owner)) : null, count,
        connected(f.links, 'fact:' + key)),
      el('div', { class: 'book-act' }, fix, del));
  }

  function connected(links, key) {
    if (!links || !links.length) return null;
    return keepOpen(el('details', { class: 'weight linked' },
      el('summary', {}, t('이어진 곳 {n}', { n: links.length })),
      el('ul', {}, ...links.map(l => el('li', { dir: 'auto' }, el('b', {}, l.place), ' ', l.old)))), 'linked:' + key);
  }

  function fillLink() {
    const b = el('button', { type: 'button', class: 'link fill-link' }, t('가지고 있는 문서로 채우기'));
    b.addEventListener('click', () => window.Fill.open());
    b.hidden = !!(view && view.staff);
    return b;
  }

  function startFill() {
    const b = el('button', { type: 'button', class: 'primary' }, t('가진 글 붙여 넣기'));
    b.addEventListener('click', () => window.Fill.open());
    return el('div', { class: 'grp book-start' },
      el('p', {}, t('가격표, 인계 메모, 안내문이 있으면 통째로 붙여 넣으세요. 폴폴이 읽고 줄로 나누면 고른 것만 적습니다.')), b);
  }

  const KEY_MODEL_HINT = 'dendra.meaning.hint';
  let modelOff = false;
  function askModel() {
    let seen = null;
    try { seen = localStorage.getItem(KEY_MODEL_HINT); } catch (e) {  }
    if (seen) return;
    api('/api/model').then(v => {
      const off = !v.on && v.now.state !== 'unsupported';
      if (off !== modelOff) { modelOff = off; renderBook(); }
    }, () => {});
  }
  function modelHint() {
    if (!modelOff) return '';
    const go = el('button', { type: 'button', class: 'link' }, t('내 설정에서 보기'));
    go.addEventListener('click', () => { closeBook(); openModelSetting(); });
    const no = el('button', { type: 'button', class: 'link' }, t('그만 보기'));
    no.addEventListener('click', () => {
      modelOff = false;
      try { localStorage.setItem(KEY_MODEL_HINT, 'no'); } catch (e) {  }
      renderBook(true);
    });
    return el('p', { class: 'muted model-hint' }, t('뜻으로 찾기를 켜면 말이 달라도 뜻이 가까운 글을 더 잘 찾습니다.'), ' ', go, no);
  }

  function renderBook(force) {
    const box = $('notebook');
    if (!box || box.hidden || !view) return;
    if (!force && box.contains(document.activeElement) && /^(INPUT|TEXTAREA)$/.test(document.activeElement.tagName)) return;
    const facts = view.facts || [];
    const tried = view.tried || [];
    const close = el('button', { type: 'button', class: 'ghost ico', 'aria-label': t('닫기'), title: t('닫기') }, icon('i-x'));
    close.addEventListener('click', closeBook);
    const adder = (d, isTried, cls) => {
      const add = bookForm(d.name, d.value, async (name, value) => {
        const ok = await saveFact({ name, value, tried: isTried }, t('수첩에 적었습니다.'));
        if (ok) { d.name = ''; d.value = ''; renderBook(true); const x = document.querySelector('#notebook .' + cls + ' input'); if (x) x.focus(); }
        return ok;
      }, null, isTried, () => { d.name = ''; d.value = ''; });
      add.form.classList.add('book-add', cls);
      add.n.addEventListener('input', () => { d.name = add.n.value; });
      add.v.addEventListener('input', () => { d.value = add.v.value; });
      return add.form;
    };
    box.replaceChildren(
      el('div', { class: 'head-row' }, el('h2', {}, t('회사 수첩')), close),
      weightLine(view.weight),
      el('p', { class: 'muted' }, facts.length
        ? t('에이전트가 일할 때 보는 회사의 사실입니다.')
        : t('아직 적은 것이 없습니다. 대화에서 영업시간이나 전화번호를 말하면 "기억할까요?"를 묻고, 아래에 직접 적어도 됩니다.')),
      facts.length || view.staff ? fillLink() : startFill(),
      modelHint(),
      facts.length ? el('ul', { class: 'grp book-list' }, ...facts.map(f => bookRow(f, false))) : '',
      adder(draft, false, 'book-add-fact'),
      el('h2', { class: 'book-tried-h' }, t('해 본 일')),
      el('p', { class: 'muted' }, tried.length
        ? t('해 봤거나 뺀 일과 결과입니다. 비슷한 것을 권할 때 먼저 말합니다.')
        : t('아직 없습니다. 지난 실험이나 뺀 기능의 결과를 말하거나 붙이면 "기억할까요?"를 묻습니다.')),
      tried.length ? el('ul', { class: 'grp book-list' }, ...tried.map(f => bookRow(f, true))) : '',
      adder(draftTried, true, 'book-add-tried'),
      (view.rules || []).length ? el('h2', { class: 'book-tried-h' }, t('회사 규칙')) : '',
      (view.rules || []).length ? el('ul', { class: 'grp book-list' }, ...view.rules.map((r, k) => el('li', { class: 'book-row' },
        el('div', { class: 'book-text' }, el('b', {}, r.place), el('span', { dir: 'auto' }, r.line), connected(r.links, 'rule:' + k + ':' + r.line))))) : '');
  }

  function weightLine(w) {
    if (!w || !(w.tokens || w.basic_tokens)) return '';
    const num = n => (n >= 100 ? Math.round(n / 100) * 100 : n).toLocaleString();
    const rows = [
      t('우리 회사 규칙 {n}줄: 약 {tokens}토큰', { n: w.rules, tokens: num(w.rules_tokens) }),
      w.facts ? t('회사 수첩 {n}줄: 약 {tokens}토큰', { n: w.facts, tokens: num(w.facts_tokens) }) : null,
      w.tried ? t('해 본 일 {n}줄: 약 {tokens}토큰', { n: w.tried, tokens: num(w.tried_tokens) }) : null,
      w.done ? t('끝낸 일 {n}건: 약 {tokens}토큰', { n: w.done, tokens: num(w.done_tokens) }) : null,
      ...(w.services || []).map(s => t('{name} 서비스의 일에는 규칙 {n}줄이 더 실립니다(약 {tokens}토큰)', { name: s.name, n: s.lines, tokens: num(s.tokens) })),
      w.basic_tokens ? t('따로 Dendra의 기본 규칙 {n}줄: 약 {tokens}토큰', { n: w.basic, tokens: num(w.basic_tokens) }) : null,
    ].filter(Boolean);
    return keepOpen(el('details', { class: 'weight' },
      el('summary', {}, t('일 하나에 우리 회사 지식이 약 {tokens}토큰 실립니다 (규칙 {rules}줄, 수첩 {facts}줄, 끝낸 일 {done}건)', { tokens: num(w.tokens), rules: w.rules, facts: w.facts, done: w.done })),
      el('ul', {}, ...rows.map(r => el('li', {}, r))),
      el('p', { class: 'muted' }, t('이 PC에서 글 길이로 어림한 수입니다. 대화가 길어지면 그 대화의 글이 더해집니다.'))), 'book:weight');
  }

  function openBook() {
    if (window.Fill) window.Fill.close();
    if (typeof closePersonal === 'function') closePersonal();
    const q = $('questions');
    if (q && !q.hidden) $('q-nav').click();
    pageTop();
    document.body.classList.add('v-book');
    $('notebook').hidden = false;
    $('book-nav').setAttribute('aria-current', 'true');
    $('page-title').textContent = t('회사 수첩');
    $('page-meta').replaceChildren(t('회사가 한 번 말해 준 사실'));
    document.title = t('회사 수첩') + ' · Dendra';
    if (matchMedia('(max-width: 900px)').matches && !$('cols').classList.contains('right-closed')) $('toggle-right').click();
    renderBook(true);
    load();
    askModel();
  }

  function closeBook() {
    if ($('notebook').hidden) return;
    document.body.classList.remove('v-book');
    $('notebook').hidden = true;
    pageBack();
    $('book-nav').removeAttribute('aria-current');
    editing = null;
    edited = null;
    spot = null;
    renderHead();
    renderEmpty();
  }

  function showLine(line, tried) {
    spot = (tried ? 'tried:' : '') + line;
    openBook();
    const row = document.querySelector('#notebook .book-row.spot');
    if (!row) return;
    row.scrollIntoView({ block: 'center' });
    const b = row.querySelector('button');
    if (b) b.focus({ preventScroll: true });
  }

  function pairItem(it) {
    const c = it.change;
    const buttons = [];
    const run = async (approve, replaces) => {
      buttons.forEach(b => { b.disabled = true; });
      try {
        await act('/api/curator/confirm', { id: it.id, approve, replaces }, approve ? t('바뀐 기록에 적었습니다.') : t('둘 다 맞다고 적었습니다.'));
      } catch (e) { buttons.forEach(b => { b.disabled = false; }); }
    };
    const button = (label, cls, approve, replaces) => {
      const b = el('button', { type: 'button', class: cls }, label);
      b.addEventListener('click', () => run(approve, replaces));
      buttons.push(b);
      return b;
    };
    if (c.ordered) button(t('바뀐 것'), 'primary', true);
    else { button(t('뒤 줄이 지금 값'), '', true); button(t('앞 줄이 지금 값'), '', true, 'swap'); }
    button(t('둘 다 맞음'), '', false);
    return el('article', { class: 'grp aitem curator-pair', 'aria-label': it.what },
      el('p', { class: 'ameta' }, t('확인 기다림') + ' · ' + it.by + ' · ' + when(it.at)),
      el('h3', { class: 'atitle' }, t('값이 달라 보입니다. 바뀐 것입니까?')),
      el('p', { class: 'areason' }, t('전') + ': ' + c.old),
      el('p', { class: 'areason' }, t('뒤') + ': ' + c.new),
      el('div', { class: 'actions ready-go' }, ...buttons));
  }

  function healthLine(h) {
    if (!h) return '';
    const parts = [
      h.doubts ? t('바뀐 것인지 봐야 할 줄 {n}', { n: h.doubts }) : '',
      h.missed ? t('찾았는데 없던 것 {n}', { n: h.missed }) : '',
      h.repeats ? t('겹쳐 적은 줄 {n}', { n: h.repeats }) : '',
    ].filter(Boolean);
    return parts.length ? el('p', { class: 'ameta curator-health' }, parts.join(' · ')) : '';
  }

  function alsoItem(it) {
    const yes = el('button', { type: 'button', class: 'primary' }, t('더하기'));
    const no = el('button', { type: 'button' }, t('거절'));
    const run = async approve => {
      yes.disabled = true; no.disabled = true;
      try {
        await act('/api/curator/confirm', { id: it.id, approve }, approve ? t('수락해 반영했습니다.') : t('거절했습니다.'));
      } catch (e) { yes.disabled = false; no.disabled = false; }
    };
    yes.addEventListener('click', () => run(true));
    no.addEventListener('click', () => run(false));
    return el('article', { class: 'grp aitem curator-also', 'aria-label': it.what },
      el('p', { class: 'ameta' }, t('확인 기다림') + ' · ' + when(it.at)),
      el('h3', { class: 'atitle' }, it.what),
      el('p', { class: 'areason' }, it.why),
      el('div', { class: 'actions ready-go' }, yes, no));
  }

  function confirmItem(it) {
    if ((it.change || {}).type === 'pair') return pairItem(it);
    if ((it.change || {}).type === 'edit') return alsoItem(it);
    if ((it.change || {}).type === 'links') return linksItem(it);
    if ((it.change || {}).type === 'add') return ruleItem(it);
    if ((it.change || {}).type === 'combine') return combineItem(it);
    if ((it.change || {}).type === 'facts') return factsItem(it);
    const yes = el('button', { type: 'button', class: 'primary' }, t('적기'));
    const no = el('button', { type: 'button' }, t('적지 않음'));
    const run = async approve => {
      yes.disabled = true; no.disabled = true;
      try {
        await act('/api/curator/confirm', { id: it.id, approve }, approve ? t('적었습니다.') : t('적지 않았습니다.'));
      } catch (e) { yes.disabled = false; no.disabled = false; }
    };
    yes.addEventListener('click', () => run(true));
    no.addEventListener('click', () => run(false));
    return el('article', { class: 'grp aitem', 'aria-label': it.what },
      el('p', { class: 'ameta' }, t('확인 기다림') + ' · ' + it.by + ' · ' + when(it.at)),
      el('h3', { class: 'atitle' }, it.what),
      el('p', { class: 'areason' }, t('누르면 회사 지식의 "묻지 않고 할 것"에 허락한 사람으로 적힙니다.')),
      it.ask ? el('p', { class: 'aask' }, badge(t('확인 필요'), 'st-check dot'), el('span', {}, it.ask)) : null,
      el('div', { class: 'actions ready-go' }, yes, no));
  }

  function shorterItem(s) {
    const title = s.tokens
      ? t('기본 규칙의 새 글이 있습니다. 약 {n}토큰을 아낍니다', { n: (Math.round(s.tokens / 10) * 10).toLocaleString() })
      : t('기본 규칙의 새 글이 있습니다');
    const yes = el('button', { type: 'button', class: 'primary', disabled: true }, t('바꾸기'));
    const no = el('button', { type: 'button' }, t('그대로 두기'));
    const tc = typedConfirm(on => { yes.disabled = !on; });
    const [before, after] = t('바꾸려면 {word}을 직접 치십시오.').split('{word}');
    const run = async approve => {
      if (approve && !tc.ok()) return;
      yes.disabled = true; no.disabled = true; tc.input.disabled = true;
      try {
        await act('/api/curator/shorten', { approve, shown: s.shown, confirm: approve ? tc.input.value : null }, approve ? t('기본 규칙을 바꿨습니다.') : t('그대로 두었습니다.'));
      } catch (e) { no.disabled = false; tc.input.disabled = false; tc.clear(); }
    };
    yes.addEventListener('click', () => run(true));
    no.addEventListener('click', () => run(false));
    const files = (s.files || []).flatMap(f => [head(f.path), diffList(nm(f.path), lineDiff(f.old, f.new))]);
    return el('article', { class: 'grp aitem', 'aria-label': title },
      el('h3', { class: 'atitle' }, title),
      el('p', { class: 'areason' }, t('고친 적 없는 파일만입니다. 바뀐 말은 아래에서 보십시오. 나중에 뺄 수 있습니다.')),
      keepOpen(el('details', { class: 'adet' }, el('summary', {}, t('바꿔 보기')), ...files,
        el('div', { class: 'decide' }, el('label', { for: tc.input.id }, before, el('b', {}, CONFIRM_WORD), after || ''), tc.input, tc.msg,
          el('div', { class: 'actions' }, yes, no))), 'curator:shorter:' + s.shown));
  }

  function notice(it) {
    const kids = [
      el('p', { class: 'ameta' }, (STATE[it.state] || it.state) + ' · ' + when(it.decided_at || it.at)
        + (it.no_ask ? ' · ' + t('묻지 않고 할 것: {what}', { what: it.no_ask }) : '')),
      el('h3', { class: 'atitle' }, it.what),
      el('p', { class: 'areason' }, it.why || '-'),
      details(it),
    ];
    if ((view.reopen || []).includes(it.id)) {
      const again = el('button', { type: 'button' }, t('다시 보기'));
      again.title = t('어긋난 두 줄이 아직 그대로입니다. 누르면 제안을 다시 엽니다.');
      again.addEventListener('click', async () => {
        again.disabled = true;
        try { await act('/api/curator/reopen', { id: it.id }, t('다시 열었습니다.')); } catch (e) { again.disabled = false; }
      });
      kids.push(el('div', { class: 'actions ready-go' }, again));
    }
    if ((it.state === 'done' || it.state === 'applied') && it.kind !== 'session_refresh') {
      const undo = el('button', { type: 'button' }, t('이 바꿈 빼기'));
      let sure = false;
      undo.addEventListener('click', async () => {
        if (!sure) { sure = true; undo.textContent = t('한 번 더 누르면 뺍니다'); setTimeout(() => { sure = false; undo.textContent = t('이 바꿈 빼기'); }, 6000); return; }
        undo.disabled = true;
        try { await act('/api/curator/undo', { id: it.id }, t('되돌렸습니다.')); } catch (e) { undo.disabled = false; }
      });
      kids.push(el('div', { class: 'actions ready-go' }, undo));
    }
    return el('article', { class: 'grp aitem', 'aria-label': it.what }, ...kids);
  }

  function noAskList(lines, note) {
    const rows = lines.map(l => {
      const off = el('button', { type: 'button' }, t('취소하기'));
      off.addEventListener('click', async () => {
        off.disabled = true;
        try { await act('/api/curator/revoke', { line: l.line, what: l.what }, t('뺐습니다.')); } catch (e) { off.disabled = false; }
      });
      return el('li', { class: 'noask' },
        el('span', { class: 'what' }, l.what),
        el('span', { class: 'where' }, t('허락 {who}', { who: l.by }) + ' · ' + l.date),
        l.always_ask ? badge(t('늘 물음: {what}', { what: l.always_ask }), 'st-check') : null,
        off);
    });
    return keepOpen(el('details', { class: 'noask-list' },
      el('summary', {}, lines.length ? t('묻지 않고 할 것 {n}줄', { n: lines.length }) : t('묻지 않고 바로 하도록 허락한 것: 없음')),
      el('p', { class: 'muted' }, t('승인자, 권한, 돈, 밖으로 보내는 일, 지우는 일은 목록에 있어도 매번 묻습니다.')),
      note ? el('p', { class: 'aask noask-why' }, badge(t('확인 필요'), 'st-check dot'), el('span', {}, note)) : null,
      lines.length ? el('ul', {}, ...rows) : el('p', { class: 'muted' }, t('아직 없습니다.'))), 'curator:noask');
  }

  function runRow(v) {
    const e = v.estimate;
    const go = el('button', { type: 'button', class: 'primary' }, t('정리하기'));
    go.disabled = !!v.running || v.ready != null;
    go.title = e ? e.formula : '';
    go.addEventListener('click', async () => {
      go.disabled = true;
      try { await act('/api/curator/run', {}, t('정리를 시작했습니다.')); } catch (err) { go.disabled = false; }
    });
    const est = e
      ? t('지식 파일 {n}개 · 예상 {usd} ({model}) · 직접 누른 정리는 상한 없음, 사람 없이 돌 때 상한 {cap}', { n: e.files, usd: usd(e.usd), model: e.model, cap: usd(e.cap_usd) })
        + (e.left_after ? ' · ' + t('다음 차례로 {n}개', { n: e.left_after }) : '')
      : t('지식 저장소가 없습니다.');
    const state = v.running ? t('정리하는 중') : v.ready != null ? t('시작 기다림에 하루 정리가 있습니다') : est;
    const kids = [el('p', { class: 'areason', title: e ? e.formula : '' }, state)];
    const l = v.last;
    if (l) {
      kids.push(el('p', { class: 'ameta' },
        t('지난 정리 {when}', { when: when(l.at) }) + ' · ' + (CAUSE[l.cause] || l.cause) + ' · ' + t('실제 {usd}', { usd: usd(l.cost_usd) })
        + (l.estimate_usd != null ? ' ' + t('(예상 {usd})', { usd: usd(l.estimate_usd) }) : '')));
      kids.push(el('p', { class: 'areason' }, l.summary));
      const no = l.refused || [];
      if (no.length) {
        kids.push(keepOpen(el('details', { class: 'weight refused' },
          el('summary', {}, t('받지 않은 {n}건과 까닭', { n: no.length })),
          el('ul', {}, ...no.map(r => el('li', {}, r)))), 'curator:refused'));
      }
    }
    kids.push(el('div', { class: 'actions ready-go' }, go));
    kids.push(fillLink());
    return el('div', { class: 'grp aitem' }, ...kids);
  }

  let wasRunning = false;

  function render() {
    if (window.fillHints) window.fillHints();
    for (const x of document.querySelectorAll('.fill-link')) x.hidden = !!(view && view.staff);
    const nav = document.getElementById('curator-nav');
    const box = document.getElementById('curator-box');
    if (!nav || !box || !view) return;
    const items = view.items || [];
    const off0 = typeof onboarding !== 'undefined' && onboarding;
    for (const id of ['book-nav', 'book-open']) { const x = $(id); if (x) x.hidden = !view.facts || off0; }
    const bn = $('book-n');
    const booked = (view.facts || []).length + (view.tried || []).length;
    if (bn) bn.textContent = booked ? String(booked) : '';
    renderBook();
    if (window.Desk) window.Desk.changed();
    const ask = items.filter(i => i.state === 'waiting');
    const conf = items.filter(i => i.state === 'confirm');
    const again = view.reopen || [];
    const recent = items.filter(i => i.state !== 'waiting' && i.state !== 'confirm').filter((i, k) => k < 5 || again.includes(i.id));
    const n = ask.length + conf.length;
    const off = typeof onboarding !== 'undefined' && onboarding;
    nav.hidden = !n || off;
    document.getElementById('curator-n').textContent = String(n);
    nav.title = t('폴폴 {n}건', { n });
    nav.setAttribute('aria-label', t('폴폴 {n}건', { n }));
    const show = !off && (view.estimate || items.length || view.last);
    box.hidden = !show;
    if (!show) {
      box.replaceChildren();
      if (typeof window.chatRules === 'function') window.chatRules();
      return;
    }
    box.replaceChildren(
      el('h2', { id: 'h-curator', class: 'gh' }, t('폴폴 · 지식 정리'), n ? el('span', { class: 'n' }, String(n)) : null),
      healthLine(view.health),
      ...conf.map(confirmItem),
      ...ask.map(proposal),
      runRow(view),
      view.shorter ? shorterItem(view.shorter) : '',
      ...recent.map(notice),
      noAskList(view.no_ask || [], view.no_ask_note),
      el('p', { class: 'appr-note', title: view.usage_source }, t('스킬 사용 횟수는 추정입니다. 보관은 지우지 않고 옮깁니다.')));
    if (typeof window.chatRules === 'function') window.chatRules();
    const done = wasRunning && !view.running;
    wasRunning = !!view.running;
    if (done) {
      const row = box.querySelector('.ready-go');
      const item = row && row.closest('.aitem');
      if (item) item.scrollIntoView({ block: 'nearest', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
    }
  }

  function open() {
    if ($('cols').classList.contains('right-closed')) $('toggle-right').click();
    const box = document.getElementById('curator-box');
    box.scrollIntoView({ block: 'start', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
    const first = box.querySelector('input, button.primary');
    if (first) first.focus({ preventScroll: true });
  }

  let drawn = '';
  async function load(again) {
    if (!KEY || closedWindow) return;
    const box = document.getElementById('curator-box');
    if (box && box.contains(document.activeElement) && /^(INPUT|TEXTAREA)$/.test(document.activeElement.tagName)) return;
    try {
      const v = await api('/api/curator');
      const off = typeof onboarding !== 'undefined' && onboarding;
      const key = JSON.stringify([v.view, !!off]);
      if (again !== true && key === drawn && JSON.stringify([view, !!off]) === key) {
        if (typeof window.chatRules === 'function') window.chatRules();
        return;
      }
      drawn = key;
      view = v.view;
    } catch (e) {
      return;
    }
    render();
  }

  window.Curator = {
    show: showLine,
    reload: load,
    staff: () => !!(view && view.staff),
    async carded(from, card) {
      try {
        await act('/api/curator/linkscard', { id: from.id, service: from.service, card }, t('카드 {n}(으)로 이었습니다', { n: num3(card) }));
      } catch (e) {
        toast(e.message, true);
      }
    },
    todo() {
      if (!view) return [];
      return (view.items || []).filter(i => i.state === 'waiting' || i.state === 'confirm').map(i => ({
        id: i.id,
        key: [i.id, i.state, i.at, i.word ? 1 : 0, revealed.has(i.id) ? 1 : 0].join(':'),
        make: () => (i.state === 'confirm' ? confirmItem(i) : proposal(i)),
      }));
    },
    pendingRules(node) {
      if (!view || node == null || (typeof onboarding !== 'undefined' && onboarding)) return [];
      return (view.items || []).filter(i => i.state === 'confirm' && ['add', 'facts'].includes((i.change || {}).type) && i.node === node);
    },
    ruleBox(it) { return confirmItem(it); },
    facts() { return view ? view.facts || null : null; },
    async fill(lines) {
      const v = await post('/api/facts/fill', { lines });
      if (v.view) { view = v.view; render(); }
      return (v.view && v.view.notices) || [];
    },
    ruleKey(it) {
      const facts = ((it.change || {}).lines || []).map(l => (l.tried ? '!' : '') + l.name + '=' + l.value + '<' + (l.old || '') + '@' + (l.owner || '') + '<' + (l.old_company || '') + (l.wide ? '*' : '')).join(';');
      return [it.id, it.near ? it.near.line : '', it.word ? 1 : 0, revealed.has(it.id) ? 1 : 0, facts].join(':');
    },
  };

  document.addEventListener('DOMContentLoaded', () => {
    const nav = document.getElementById('curator-nav');
    if (nav) nav.addEventListener('click', open);
    $('book-nav').addEventListener('click', () => ($('notebook').hidden ? openBook() : closeBook()));
    $('book-open').addEventListener('click', () => ($('notebook').hidden ? openBook() : closeBook()));
    document.addEventListener('dendra:newcard', closeBook);
    for (const id of ['cards', 'tree', 'new-card', 'me-row', 'q-nav']) {
      const x = $(id);
      if (x) x.addEventListener('click', closeBook, true);
    }
    load();
    window.loadCurator = load;
    window.addEventListener('focus', load);
    setInterval(() => { if (document.visibilityState === 'visible') load(); }, 30000);
    const r = document.getElementById('reload');
    if (r) r.addEventListener('click', load);
  });
})();
