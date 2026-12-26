'use strict';

const Team = (() => {
  let view = null;
  let draft = null;
  let asked = false;
  let linked = 0;
  let changesOpen = false;
  let picked = null;
  let editing = false;
  const edits = new Map();
  let preview = { lines: [], error: '', busy: false };
  let previewNo = 0;
  let waiting = 0;

  const list = lines => el('ul', { class: 'team-lines' }, ...lines.map(l => el('li', { dir: 'auto' }, l)));

  async function load() {
    try {
      view = (await api('/api/team')).view;
    } catch (e) {
      view = null;
    }
    const nav = $('team-nav');
    if (nav) nav.hidden = !view || (!view.members.length && !view.company.length && !view.goal.length);
    render();
  }

  function goalBox() {
    const current = draft || { company: view.goal.join('\n'), services: Object.fromEntries(view.service_goals) };
    const company = el('textarea', { id: 'team-goal', rows: '3', maxlength: '240', placeholder: t('예: 올해 안에 다음 게임을 낸다') });
    company.value = current.company;
    const services = view.services.map(name => {
      const input = el('input', { id: 'team-goal-' + name, type: 'text', maxlength: '200' });
      input.value = current.services[name] || '';
      return [name, input];
    });
    const word = asked ? el('input', { id: 'team-goal-word', type: 'text', autocomplete: 'off' }) : null;
    const keep = () => { draft = { company: company.value, services: Object.fromEntries(services.map(([n, i]) => [n, i.value])) }; };
    company.addEventListener('input', keep);
    services.forEach(([, i]) => i.addEventListener('input', keep));
    const save = el('button', { type: 'button', class: 'primary' }, t('저장'));
    save.addEventListener('click', async () => {
      save.disabled = true;
      try {
        const body = { company: company.value.split('\n').map(s => s.trim()).filter(Boolean), services: services.map(([n, i]) => [n, i.value]) };
        if (word) body.confirm = word.value;
        view = (await post('/api/team/goal', body)).view;
        linked = view.linked || 0;
        if (linked && typeof loadApprovals === 'function') loadApprovals();
        draft = null;
        asked = false;
        toast(t('목표를 적었습니다. 다음 일부터 실립니다.'), 'note');
        render(true);
      } catch (e) {
        save.disabled = false;
        toast(e.message, true);
        if (!asked && e.message.includes(CONFIRM_WORD)) { asked = true; keep(); render(true); }
      }
    });
    return el('section', { class: 'grp team-goal', 'aria-label': t('우리의 목표') },
      el('h3', {}, t('우리의 목표')),
      el('p', { class: 'muted' }, t('세 줄까지 적습니다. 모든 일이 함께 받습니다. 비우면 아무것도 싣지 않습니다.')),
      el('label', { for: 'team-goal', class: 'sr' }, t('회사의 목표')), company,
      ...services.flatMap(([n, i]) => [el('label', { for: i.id }, t('{name} 서비스의 목표 한 줄', { name: n })), i]),
      word ? el('div', { class: 'rword' }, el('label', { for: 'team-goal-word' }, t('수락하려면 {word}을 직접 치십시오.', { word: CONFIRM_WORD })), word) : null,
      el('div', { class: 'actions' }, save));
  }

  function linkedNote() {
    if (!linked) return null;
    const see = el('button', { type: 'button' }, t('보기'));
    see.addEventListener('click', () => openApprovals());
    return el('p', { class: 'aask team-linked' }, el('span', {}, t('이어진 곳 {n}곳을 더 볼 수 있습니다', { n: linked })), see);
  }

  function changeBox() {
    const undone = view.redo || [];
    const lines = undone.length ? undone : view.changes || [];
    if (!lines.length) return null;
    const go = el('button', { type: 'button' }, undone.length ? t('다시 넣기') : t('되돌리기'));
    const warn = el('p', { class: 'aask', hidden: '' }, view.undo_note || '');
    let sure = !!undone.length;
    go.addEventListener('click', async () => {
      if (!sure) {
        sure = true;
        warn.hidden = false;
        go.textContent = t('한 번 더 누르면 되돌립니다');
        return;
      }
      go.disabled = true;
      try {
        view = (await post(undone.length ? '/api/team/redo' : '/api/team/undo', {})).view;
        toast(undone.length ? t('다시 넣었습니다.') : t('되돌렸습니다.'), 'note');
        render(true);
      } catch (e) {
        go.disabled = false;
        toast(e.message, true);
      }
    });
    const head = undone.length ? t('방금 되돌린 것') : t('최근에 바뀐 팀');
    const actions = el('div', { class: 'actions' }, go);
    if (!undone.length && lines.length > 2) {
      const more = el('details', {}, el('summary', {}, t('최근에 바뀐 팀 {n}가지', { n: lines.length })), list(lines), warn, actions);
      more.open = changesOpen;
      more.addEventListener('toggle', () => { changesOpen = more.open; });
      return el('div', { class: 'org-changed', role: 'group', 'aria-label': head }, more);
    }
    return el('div', { class: 'org-changed', role: 'group', 'aria-label': head },
      el('p', { class: 'side-h' }, head), list(lines), warn, actions);
  }

  function working() {
    const out = new Set();
    for (const c of cards) {
      if (!c.role || !running.has(workNode(c))) continue;
      const m = view.members.find(x => x.role === c.role || x.name === c.role);
      if (m) out.add(m.role);
    }
    return out;
  }

  function pick(role) {
    picked = picked === role ? null : role;
    render(true);
    const node = document.querySelector('#team .org-node[aria-pressed="true"]');
    if (node) node.focus({ preventScroll: true });
    const detail = $('team-detail');
    if (detail && picked != null) detail.scrollIntoView({ block: 'nearest' });
  }

  function stopEditing() {
    editing = false;
    edits.clear();
    clearTimeout(waiting);
    preview = { lines: [], error: '', busy: false };
    previewNo++;
  }

  function editList() {
    return [...edits].map(([role, e]) => ({ role, ...e }));
  }

  function redrawMap() {
    const old = document.querySelector('#team .org-section');
    if (old) old.replaceWith(mapSection());
  }

  async function ask() {
    const no = ++previewNo;
    if (!edits.size) {
      preview = { lines: [], error: '', busy: false };
      redrawMap();
      return;
    }
    preview = { lines: preview.lines, error: '', busy: true };
    redrawMap();
    let got;
    try {
      got = { lines: (await post('/api/team/apply', { edits: editList(), dry: true })).view.preview || [], error: '', busy: false };
    } catch (e) {
      got = { lines: [], error: e.message, busy: false };
    }
    if (no !== previewNo) return;
    preview = got;
    redrawMap();
  }

  function change(m, patch) {
    const e = { ...(edits.get(m.role) || {}), ...patch };
    if (e.up != null && e.up === (m.parent || '')) delete e.up;
    if (e.duty != null && e.duty.trim() === m.duty) delete e.duty;
    if (!e.remove) delete e.remove;
    if (Object.keys(e).length) edits.set(m.role, e);
    else edits.delete(m.role);
    clearTimeout(waiting);
    waiting = setTimeout(ask, patch.duty == null ? 0 : 400);
  }

  function editor(m) {
    const e = edits.get(m.role) || {};
    const byRole = new Map(view.members.map(x => [x.role, x]));
    const under = x => {
      let at = x;
      for (let i = 0; at && i < 8; i++) {
        if (at.role === m.role) return true;
        const up = OrgMap.parentOf(at, edits);
        at = up ? byRole.get(up) : null;
      }
      return false;
    };
    const up = el('select', { id: 'team-up' },
      el('option', { value: '' }, t('회사 바로 아래')),
      ...view.members.filter(x => !under(x)).map(x => el('option', { value: x.role }, x.name)));
    up.value = OrgMap.parentOf(m, edits) || '';
    up.addEventListener('change', () => change(m, { up: up.value }));
    const duty = el('input', { id: 'team-duty', type: 'text', maxlength: '200' });
    duty.value = e.duty != null ? e.duty : m.duty;
    duty.addEventListener('input', () => change(m, { duty: duty.value }));
    const gone = el('input', { type: 'checkbox' });
    gone.checked = !!e.remove;
    gone.addEventListener('change', () => change(m, { remove: gone.checked }));
    return el('div', { class: 'grp org-editor' },
      el('h3', {}, el('span', { dir: 'auto' }, t('{name} 고치기', { name: m.name }))),
      el('label', { for: 'team-up' }, t('누구 아래에 둘까요')), up,
      el('label', { for: 'team-duty' }, t('맡은 일')), duty,
      el('label', { class: 'check' }, gone, el('span', {}, t('팀에서 빼기'))));
  }

  function editBar() {
    if (!editing) return null;
    const save = el('button', { type: 'button', class: 'primary' }, t('이대로 바꾸기'));
    save.disabled = !preview.lines.length || preview.busy || !!preview.error;
    save.addEventListener('click', async () => {
      save.disabled = true;
      try {
        view = (await post('/api/team/apply', { edits: editList() })).view;
        stopEditing();
        toast(t('팀을 바꿨습니다. 한 번에 되돌릴 수 있습니다.'), 'note');
      } catch (e) {
        toast(e.message, true);
      }
      render(true);
    });
    const drop = el('button', { type: 'button' }, t('그만두기'));
    drop.addEventListener('click', () => { stopEditing(); render(true); });
    return el('div', { class: 'org-bar', role: 'status' },
      preview.error ? el('p', { class: 'aask' }, preview.error)
        : preview.lines.length ? list(preview.lines.slice(0, 3).concat(preview.lines.length > 3 ? [t('외 {n}개', { n: preview.lines.length - 3 })] : []))
          : el('p', { class: 'muted' }, t('팀원을 누르면 누구 아래인지, 맡은 일, 빼기를 고칠 수 있습니다. 권한은 바뀌지 않습니다.')),
      el('div', { class: 'actions' }, save, drop));
  }

  function mapSection() {
    const toggle = el('button', { type: 'button' }, t('팀 고치기'));
    toggle.addEventListener('click', () => { editing = true; picked = null; render(true); });
    const asking = (view.asking || []).length;
    const see = el('button', { type: 'button' }, t('보고 정하기'));
    see.addEventListener('click', () => openApprovals());
    return el('section', { class: 'grp org-section', 'aria-label': t('팀 그림') },
      el('div', { class: 'head-row' }, el('h3', {}, t('팀 그림')), editing || !view.members.length ? null : toggle),
      asking ? el('p', { class: 'aask org-asking' }, el('span', {}, t('두리가 정해 달라고 하는 것 {n}건', { n: asking })), see) : null,
      changeBox(),
      OrgMap.build({ view, edits, working: working(), selected: picked, onPick: pick }),
      editBar());
  }

  function detail() {
    if (picked == null) return null;
    let body;
    if (picked === '') {
      body = el('div', { class: 'grp' }, el('h3', {}, t('모두가 함께 받는 것')),
        view.company.length ? list(view.company) : el('p', { class: 'muted' }, t('아직 모두가 함께 받는 줄이 없습니다.')));
    } else {
      const m = view.members.find(x => x.role === picked);
      if (!m) return null;
      body = editing ? editor(m) : el('ul', { class: 'team-tree' }, member(m));
    }
    return el('div', { id: 'team-detail' }, body);
  }

  function autoBox() {
    const notes = view.again_notes || [];
    const flip = (key, on, label) => {
      const box = el('input', { type: 'checkbox' });
      box.checked = on;
      box.addEventListener('change', async () => {
        box.disabled = true;
        try {
          view = (await post('/api/team/auto', { [key]: box.checked })).view;
          render(true);
        } catch (e) {
          box.disabled = false;
          box.checked = on;
          toast(e.message, true);
        }
      });
      return el('label', { class: 'check' }, box, el('span', {}, label));
    };
    let ask = null;
    if (notes.length) {
      const go = el('button', { type: 'button' }, t('두리에게 팀 다시 보게 하기'));
      go.addEventListener('click', () => openHrPlan());
      ask = el('div', {}, el('p', {}, t('팀을 다시 볼 일이 있습니다.')), list(notes), el('div', { class: 'actions' }, go));
    }
    let looked = null;
    const node = Split.lookNode();
    if (node != null) {
      looked = el('button', { type: 'button', class: 'link' }, t('업종을 찾아본 대화 보기'));
      looked.addEventListener('click', () => openActivity(node));
    }
    return el('section', { class: 'grp team-auto', 'aria-label': t('두리가 하는 일') },
      el('h3', {}, t('두리가 하는 일')),
      ask,
      flip('look', view.look_on, t('팀을 짤 때 업종을 웹에서 찾아보기 (회사와 사람 이름, 숫자는 보내지 않습니다)')),
      flip('again', view.again_on, t('회사가 바뀌면 하루에 한 번 팀 다시 보기 (구독 로그인이면 알려만 드립니다)')),
      flip('split', view.split_on, t('부탁을 두리가 나눠 맡기기 (시작은 늘 직접 누릅니다)')),
      looked);
  }

  function personaBox(m) {
    const names = [t('책임'), t('좋은 결과'), t('받고 넘기기'), t('넘기기 전 확인')];
    const inputs = names.map((n, i) => {
      const x = el('input', { type: 'text', maxlength: '200', 'aria-label': n });
      x.value = (m.persona || [])[i] || '';
      return x;
    });
    const send = async (path, body, said) => {
      try {
        view = (await post(path, body)).view;
        toast(said, 'note');
        render(true);
      } catch (e) {
        toast(e.message, true);
      }
    };
    const save = el('button', { type: 'button' }, t('저장'));
    save.addEventListener('click', () => send('/api/team/persona', { role: m.role, values: inputs.map(x => x.value) }, t('역할 소개를 적었습니다.')));
    const drop = el('button', { type: 'button', class: 'ghost' }, t('이 역할 빼기'));
    let sure = false;
    drop.addEventListener('click', () => {
      if (!sure) { sure = true; drop.textContent = t('한 번 더 누르면 뺍니다'); return; }
      send('/api/team/remove', { role: m.role }, t('역할을 뺐습니다. 두리는 다시 만들지 않습니다.'));
    });
    return keepOpen(el('details', { class: 'weight' }, el('summary', {}, t('역할 소개 고치기, 빼기')),
      ...names.flatMap((n, i) => [el('p', { class: 'side-h' }, n), inputs[i]]),
      el('div', { class: 'actions' }, save, drop)), 'team:persona:' + m.role);
  }

  function member(m) {
    const parts = m.inherited.map(g => g.company ? t('회사 규칙 {n}개', { n: g.lines.length }) : t('{name} 규칙 {n}개', { name: g.from, n: g.lines.length }));
    const note = parts.length ? t('{parts}를 함께 지킵니다', { parts: parts.join(', ') }) : '';
    const above = m.inherited.filter(g => !g.company).flatMap(g => [el('p', { class: 'side-h' }, t('{name}에서 받음', { name: g.from })), list(g.lines)]);
    return el('li', { class: 'team-member' },
      el('div', { class: 'grp' },
        el('h3', {}, el('span', { dir: 'auto' }, m.name)),
        m.duty ? el('p', { class: 'muted', dir: 'auto' }, m.duty) : null,
        m.why ? el('p', { class: 'muted team-why', dir: 'auto' }, m.why) : null,
        m.problem ? el('p', { class: 'aask' }, badge(t('확인 필요'), 'st-check dot'), el('span', {}, m.problem)) : null,
        m.own.length ? list(m.own) : el('p', { class: 'muted' }, t('이 역할만의 규칙은 아직 없습니다')),
        !note ? null : above.length ? keepOpen(el('details', { class: 'weight' }, el('summary', {}, note), ...above), 'team:in:' + m.role)
          : el('p', { class: 'muted' }, note),
        personaBox(m)));
  }

  function serviceLines() {
    const all = view.service_lines || [];
    if (!all.length) return null;
    return el('section', { class: 'grp', 'aria-label': t('서비스') },
      el('h3', {}, t('서비스')),
      ...all.map(([name, lines]) => keepOpen(el('details', { class: 'weight' },
        el('summary', {}, t('{name} 줄 {n}', { name, n: lines.length })), list(lines)), 'team:service:' + name)));
  }

  function render(force) {
    const box = $('team');
    if (!box || box.hidden || !view) return;
    if (!force && box.contains(document.activeElement) && /^(TEXTAREA|INPUT)$/.test(document.activeElement.tagName)) return;
    const close = el('button', { type: 'button', class: 'ghost ico', 'aria-label': t('닫기'), title: t('닫기') }, t('닫기'));
    close.addEventListener('click', closeBox);
    const focused = box.contains(document.activeElement) && document.activeElement.dataset ? document.activeElement.dataset.role : null;
    box.replaceChildren(...[
      el('div', { class: 'head-row' }, el('h2', {}, t('우리 팀')), close),
      el('p', { class: 'muted team-duri' }, typeof Bots !== 'undefined' ? Bots.face('hr') : null,
        t('일은 저마다 달라도 같은 목표와 같은 기준을 함께 받습니다. 팀을 새로 짜려면 두리에게 맡기십시오.')),
      mapSection(),
      detail(),
      goalBox(),
      linkedNote(),
      autoBox(),
      serviceLines(),
    ].filter(Boolean));
    if (focused) {
      const node = [...box.querySelectorAll('.org-node')].find(x => x.dataset.role === focused);
      if (node) node.focus({ preventScroll: true });
    }
  }

  function openBox() {
    if (typeof closePersonal === 'function') closePersonal();
    const q = $('questions');
    if (q && !q.hidden) $('q-nav').click();
    if (!$('notebook').hidden) $('book-nav').click();
    pageTop();
    document.body.classList.add('v-book');
    $('team').hidden = false;
    $('team-nav').setAttribute('aria-current', 'true');
    $('page-title').textContent = t('우리 팀');
    $('page-meta').replaceChildren(t('같은 목표, 같은 기준'));
    document.title = t('우리 팀') + ' · Dendra';
    if (matchMedia('(max-width: 900px)').matches && !$('cols').classList.contains('right-closed')) $('toggle-right').click();
    render(true);
    load();
  }

  function closeBox() {
    if ($('team').hidden) return;
    document.body.classList.remove('v-book');
    $('team').hidden = true;
    pageBack();
    $('team-nav').removeAttribute('aria-current');
    draft = null;
    asked = false;
    linked = 0;
    picked = null;
    stopEditing();
    renderHead();
    renderEmpty();
  }

  document.addEventListener('DOMContentLoaded', () => {
    $('team-nav').addEventListener('click', () => ($('team').hidden ? openBox() : closeBox()));
    document.addEventListener('dendra:newcard', closeBox);
    for (const id of ['cards', 'tree', 'new-card', 'me-row', 'q-nav', 'book-nav', 'book-open']) {
      const x = $(id);
      if (x) x.addEventListener('click', closeBox, true);
    }
    load();
    window.addEventListener('focus', load);
    const r = $('reload');
    if (r) r.addEventListener('click', load);
    let was = '';
    setInterval(() => {
      if ($('team').hidden || !view || editing) return;
      const now = [...working()].sort().join('|');
      const at = document.activeElement;
      if (now === was || (at && /^(TEXTAREA|INPUT|SELECT)$/.test(at.tagName))) return;
      was = now;
      render(true);
    }, 4000);
  });

  return { load };
})();
