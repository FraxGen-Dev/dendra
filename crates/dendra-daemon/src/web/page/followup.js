//

(() => {
  let list = [];
  const picked = new Set();
  let notes = [];
  let finishing = false;

  const keyOf = x => x.number + ':' + x.ledger;

  function held(x) {
    const why = x.why || [];
    const a = { texts: [x.answer || ''], tools: true };
    const out = [];
    if (why.includes('files')) out.push(t('파일을 고친 일'));
    if (why.includes('send') || Work.drafts(x.answer || '').length) out.push(t('보낼 글이 있는 일'));
    const asks = markedAsk(x.answer || '');
    if (why.includes('open') || asks || looksAsking(x.answer || '')) out.push(t('정할 것이 남은 일'));
    else if (looksUnfinished(a) || onlyAnnounced(a)) out.push(t('결과가 덜 온 일'));
    if (runMark(x.answer || '')) out.push(t('명령을 돌릴 일이 남은 일'));
    if (why.includes('split')) out.push(t('나눠 맡긴 일'));
    return out;
  }

  const firstLine = x => Work.plainOf(x.answer || '').split('\n').map(s => s.trim()).find(Boolean) || t('답에 글이 없습니다.');

  function kept(x) {
    const hidden = [];
    mdNoComments((x.answer || '').replace(/\r\n?/g, '\n'), hidden);
    return mdKeptNote(hidden);
  }

  function row(x, why) {
    const name = String(x.number).padStart(3, '0') + ' ' + x.title;
    const see = el('button', { type: 'button' }, t('카드 보기'));
    see.addEventListener('click', () => { window.Answered.leave(); showCard(x.number); });
    let pick = null;
    if (!why.length) {
      pick = el('input', { type: 'checkbox', 'aria-label': t('{title} 고르기', { title: name }) });
      pick.checked = picked.has(keyOf(x));
      pick.disabled = finishing;
      pick.addEventListener('change', () => {
        if (pick.checked) picked.add(keyOf(x));
        else picked.delete(keyOf(x));
        window.Answered.redraw();
      });
    }
    return el('li', { class: 'qrow ans' },
      el('div', { class: 'qhead' }, el('h3', { dir: 'auto' }, pick ? el('label', {}, pick, ' ', name) : name), see),
      el('p', { class: 'qval ans-line', dir: 'auto' }, firstLine(x)),
      kept(x),
      why.length ? el('p', { class: 'qmeta muted' }, why.join(', ')) : null);
  }

  async function finishPicked() {
    const todo = list.filter(x => picked.has(keyOf(x)) && !held(x).length);
    if (!todo.length || finishing) return;
    finishing = true;
    notes = [];
    window.Answered.redraw();
    let done = 0;
    for (const x of todo) {
      try {
        const v = await post('/api/card/finish', { number: x.number, node_id: x.node, ledger_id: x.ledger });
        if (v.type === 'error') throw new Error(v.message);
        done++;
      } catch (e) {
        if (e instanceof Reopen) return;
        notes.push(t('카드 {n}: 끝내지 않았습니다. {why}', { n: String(x.number).padStart(3, '0'), why: webText(e.message) }));
      }
    }
    picked.clear();
    finishing = false;
    if (done) toast(t('{n}개를 끝냈습니다.', { n: done }));
    await loadCards();
    await load();
  }

  async function load() {
    try {
      const v = await api('/api/card/answered');
      list = v.cards || [];
    } catch (e) {
      if (e instanceof Reopen) return;
      list = [];
    }
    const now = new Set(list.map(keyOf));
    for (const k of [...picked]) if (!now.has(k)) picked.delete(k);
    window.Answered.redraw();
  }

  function section() {
    if (!list.length && !notes.length) return [];
    const rows = list.map(x => ({ x, why: held(x) }));
    const can = rows.filter(r => !r.why.length);
    const apart = rows.filter(r => r.why.length);
    const parts = [el('h3', { class: 'desk-h' }, t('답이 온 일'), el('span', { class: 'n' }, String(list.length)))];
    for (const n of notes) parts.push(el('p', { class: 'msg err' }, n));
    if (can.length) {
      const count = can.filter(r => picked.has(keyOf(r.x))).length;
      const go = el('button', { type: 'button', class: 'primary' }, finishing ? t('끝내는 중입니다.') : t('고른 {n}개 끝내기', { n: count }));
      go.disabled = finishing || !count;
      go.addEventListener('click', finishPicked);
      parts.push(el('ul', { class: 'grp qlist' }, ...can.map(r => row(r.x, r.why))), el('div', { class: 'actions' }, go));
    }
    if (apart.length) {
      parts.push(el('p', { class: 'muted' }, t('아래는 하나씩 보고 끝내십시오.')), el('ul', { class: 'grp qlist' }, ...apart.map(r => row(r.x, r.why))));
    }
    return parts;
  }

  let pairs = [];

  async function loadOld() {
    try {
      const v = await api('/api/card/superseded');
      const next = v.pairs || [];
      const changed = JSON.stringify(next) !== JSON.stringify(pairs);
      pairs = next;
      if (changed) window.Answered.changed();
    } catch (e) {  }
  }

  const num = n => String(n).padStart(3, '0');

  function oldItem(x) {
    const fold = el('button', { type: 'button', class: 'primary' }, t('옛 일 접기'));
    const stay = el('button', { type: 'button' }, t('그냥 두기'));
    const see = el('button', { type: 'button' }, t('카드 보기'));
    see.addEventListener('click', () => { window.Answered.leave(); showCard(x.old); });
    const act = async run => {
      fold.disabled = stay.disabled = true;
      try {
        const v = await run();
        if (v.type === 'error') throw new Error(v.message);
        pairs = pairs.filter(p => p.old !== x.old || p.new !== x.new);
        await loadCards();
        await load();
        window.Answered.changed();
      } catch (e) {
        fold.disabled = stay.disabled = false;
        if (!(e instanceof Reopen)) toast(webText(e.message), true);
      }
    };
    fold.addEventListener('click', () => act(() => post('/api/card/move', { number: x.old, to: '취소', by: myName(), reason: t('{n}번 일이 이어받음', { n: num(x.new) }) })));
    stay.addEventListener('click', () => act(() => post('/api/card/superseded/keep', { old: x.old, new: x.new })));
    return el('article', { class: 'grp aitem', 'aria-label': t('옛 일을 접을까요') },
      el('p', { class: 'ameta' }, t('옛 일을 접을까요')),
      el('h3', { class: 'atitle', dir: 'auto' }, num(x.old) + ' ' + x.old_title),
      el('p', { class: 'areason', dir: 'auto' }, t('{n} {title}에서 이어 하고 있습니다. 접어도 지우지 않습니다.', { n: num(x.new), title: x.new_title })),
      el('div', { class: 'actions' }, fold, stay, see));
  }

  window.Answered = {
    load, section, loadOld, oldItem, old: () => pairs, leave: () => {}, redraw: () => {}, changed: () => {},
    mark: () => JSON.stringify([list.map(x => [x.number, x.ledger, x.why]), [...picked], notes, finishing]),
  };
})();

(() => {
  const CODE = /코드|버그|빌드|컴파일|테스트|배포|함수|스크립트|프로그램|커밋|리팩|서버|API|홈페이지|웹\s?(페이지|사이트|앱)|게임|화면.{0,12}(고치|고쳐|바꾸|바꿔|만들)|\b(code|bug|build|compile|deploy|script|commit|refactor|server|website|webpage|app)\b|[\w-]+\.(js|mjs|ts|tsx|py|rs|go|java|kt|swift|html|css|cs|cpp|c|php|sql)\b/i;
  const FIX = /고치|고쳐|바꾸|바꿔|수정|추가|넣어|빼\s?줘|지워|\b(fix|change|update|edit|add|remove)\b/i;
  let names = [];
  let touched = false;
  let filled = '';
  let held = null;

  async function services() {
    names = (await loadServices()) || names;
    return names;
  }

  const hint = () => $('nc-svc-hint');
  function say(...parts) {
    held = null;
    const p = hint();
    p.replaceChildren(...parts);
    p.hidden = !parts.length;
  }

  function named(text) {
    if (!FIX.test(text)) return '';
    const flat = x => x.toLowerCase().replace(/\s+/g, '');
    const hit = names.filter(n => flat(n).length > 1 && flat(text).includes(flat(n)));
    return hit.length === 1 ? hit[0] : '';
  }

  function typed() {
    const box = $('nc-svc');
    const own = named($('nc-title').value);
    if (own && !touched && (!box.value || box.value === filled)) {
      if (own === filled) return;
      box.value = filled = own;
      say(t('글에 서비스 "{s}"의 이름이 있어 넣었습니다. 아니면 지우십시오.', { s: own }));
      return;
    }
    const code = CODE.test($('nc-title').value);
    if (!touched && names.length === 1 && code && !box.value) {
      box.value = filled = names[0];
      say(t('코드 일 같아 서비스 "{s}"을(를) 넣었습니다. 아니면 지우십시오.', { s: filled }));
    } else if (!code && filled && box.value === filled && !touched) {
      box.value = filled = '';
      say();
    }
  }

  const wants = () => !touched && names.length > 1 && CODE.test($('nc-title').value) && (!$('nc-svc').value || $('nc-svc').value === filled);
  function guess(name) {
    if (held && !$('nc-svc').value) {
      if (!names.includes(name)) return;
      const again = held;
      $('nc-svc').value = filled = name;
      say();
      again();
      return;
    }
    if (!wants() || (name || '') === filled || named($('nc-title').value)) return;
    const box = $('nc-svc');
    if (!names.includes(name)) { box.value = filled = ''; say(); return; }
    box.value = filled = name;
    const other = (value, label) => {
      const b = el('button', { type: 'button' }, label);
      b.addEventListener('click', () => { box.value = value; touched = true; say(); });
      return b;
    };
    say(el('span', {}, t('지난 일을 보고 서비스 "{s}"을(를) 넣었습니다. 아니면 바꾸십시오.', { s: name })), ' ',
      ...names.filter(n => n !== name).map(n => other(n, n)), other('', t('서비스 없이')));
  }

  function init() {
    $('nc-title').addEventListener('input', typed);
    $('nc-svc').addEventListener('input', () => { touched = true; say(); });
    document.addEventListener('dendra:newcard', () => { touched = false; filled = ''; say(); services(); });
  }

  function mustPick(text, again) {
    typed();
    if (touched || $('nc-svc').value || names.length < 2 || !CODE.test(text)) return false;
    const pick = (value, label) => {
      const b = el('button', { type: 'button' }, label);
      b.addEventListener('click', () => { $('nc-svc').value = value; touched = true; say(); again(); });
      return b;
    };
    say(el('span', {}, t('코드 일 같습니다. 어느 서비스인지 고르십시오.')), ' ',
      ...names.map(n => pick(n, n)), pick('', t('서비스 없이')));
    hint().querySelector('button').focus();
    held = again;
    return true;
  }

  function cardRow(c, row, dl) {
    const open = c.state != null && !CLOSED.has(c.state);
    if (!open) return row('i-box', t('서비스'), c.service);
    const started = c.node_id != null || !!c.node_label || (c.workers || []).length > 0;
    const value = el('span', {}, c.service || t('없음'));
    row('i-box', t('서비스'), value);
    const cell = dl.lastElementChild;
    services().then(list => {
      if (!list.length && !c.service) { cell.previousElementSibling.remove(); cell.remove(); return; }
      cell.classList.add('full');
      if (started) {
        if (c.service) return;
        const next = el('button', { type: 'button', class: 'link' }, t('이어서 새 카드로'));
        next.addEventListener('click', () => followCard(c, null, c.todo || ''));
        cell.append(el('p', { class: 'muted' }, t('시작한 뒤에는 작업 폴더가 정해져 서비스를 바꾸지 못합니다.'), ' ', next));
        return;
      }
      const sel = el('select', { 'aria-label': t('서비스') }, el('option', { value: '' }, t('없음')),
        ...list.map(n => el('option', { value: n }, n)));
      sel.value = c.service || '';
      sel.addEventListener('change', async () => {
        sel.disabled = true;
        try {
          const v = await post('/api/card/service', { number: c.number, service: sel.value });
          if (v.type === 'error') throw new Error(v.message);
          await loadCards();
          await redrawCard(c.number);
          toastChange(v);
        } catch (e) {
          sel.value = c.service || '';
          sel.disabled = false;
          if (!(e instanceof Reopen)) toast(webText(e.message), true);
        }
      });
      value.replaceWith(sel);
    });
  }

  window.Svc = { init, mustPick, cardRow, wants, guess };
  init();
})();
