'use strict';

(() => {
  const ACCEPT = ['txt', 'md', 'markdown', 'csv', 'tsv', 'html', 'htm', 'docx'];
  const KIND = { fact: t('사실'), rule: t('규칙'), decision: t('정한 것'), tried: t('해 본 일') };
  let view = null;
  let drawn = '';
  let timer = null;
  let busy = false;
  let pasted = '';
  const picked = new Set();
  let putting = 0;
  let placed = false;
  const kept = new Map();
  const edits = new Map();

  const box = () => $('fill');
  const isOpen = () => box() && !box().hidden;
  const quiet = e => typeof Reopen === 'function' && e instanceof Reopen;

  async function send(path, body) {
    try {
      view = await post('/api/curator/fill' + path, body);
    } catch (e) {
      if (!quiet(e)) toast(e.message, true);
      await load();
      return false;
    }
    for (const n of view.notes || []) toast(n);
    render(true);
    return true;
  }

  async function load() {
    if (!KEY || closedWindow || !isOpen()) return;
    try {
      view = await api('/api/curator/fill');
    } catch (e) {
      if (!quiet(e) && !view) toast(e.message, true);
      return;
    }
    render();
  }

  function poll() {
    clearTimeout(timer);
    if (!isOpen() || !view || !(view.docs || []).some(d => d.reading)) return;
    timer = setTimeout(async () => { await load(); poll(); }, 700);
  }

  function base64(bytes) {
    let s = '';
    for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(s);
  }

  async function wordBody(buf, max) {
    const bad = () => new Error(t('워드 파일을 읽지 못했습니다. 글을 복사해 붙여 주세요.'));
    const big = () => new Error(t('파일이 너무 큽니다. 나눠 올려 주세요.'));
    const d = new DataView(buf);
    let end = -1;
    for (let i = buf.byteLength - 22; i >= 0 && i >= buf.byteLength - 22 - 65535; i--) {
      if (d.getUint32(i, true) === 0x06054b50) { end = i; break; }
    }
    if (end < 0 || typeof DecompressionStream !== 'function') throw bad();
    let at = d.getUint32(end + 16, true);
    for (let n = d.getUint16(end + 10, true); n > 0 && at + 46 <= buf.byteLength; n--) {
      if (d.getUint32(at, true) !== 0x02014b50) break;
      const method = d.getUint16(at + 10, true);
      const packed = d.getUint32(at + 20, true);
      const size = d.getUint32(at + 24, true);
      const nameLen = d.getUint16(at + 28, true);
      const name = new TextDecoder().decode(new Uint8Array(buf, at + 46, nameLen));
      const local = d.getUint32(at + 42, true);
      if (name === 'word/document.xml') {
        if (size > max) throw big();
        if (local + 30 > buf.byteLength) throw bad();
        const from = local + 30 + d.getUint16(local + 26, true) + d.getUint16(local + 28, true);
        const body = new Uint8Array(buf, from, packed);
        if (method === 0) return body;
        if (method !== 8) throw bad();
        const reader = new Blob([body]).stream().pipeThrough(new DecompressionStream('deflate-raw')).getReader();
        const parts = [];
        let total = 0;
        for (;;) {
          const { value, done } = await reader.read();
          if (done) break;
          total += value.length;
          if (total > max) { reader.cancel(); throw big(); }
          parts.push(value);
        }
        return new Uint8Array(await new Blob(parts).arrayBuffer());
      }
      at += 46 + nameLen + d.getUint16(at + 30, true) + d.getUint16(at + 32, true);
    }
    throw bad();
  }

  async function addFiles(files) {
    if (busy || !view) return;
    busy = true;
    const max = view.file_max || 5000000;
    try {
      for (const f of files) {
        const ext = (f.name.split('.').pop() || '').toLowerCase();
        try {
          if (!ACCEPT.includes(ext)) throw new Error(t('이 꼴은 읽지 못합니다. 글, 표(csv), 웹 문서, 워드 파일을 올려 주세요.'));
          if (f.size > (ext === 'docx' ? max * 8 : max)) throw new Error(t('파일이 너무 큽니다. 나눠 올려 주세요.'));
          const buf = await f.arrayBuffer();
          const bytes = ext === 'docx' ? await wordBody(buf, max) : new Uint8Array(buf);
          await send('/add', { name: f.name, data: base64(bytes) });
        } catch (e) {
          toast(f.name + ': ' + e.message, true);
        }
      }
    } finally {
      busy = false;
    }
  }

  function uploader() {
    const input = el('input', { type: 'file', id: 'fill-file', multiple: true, accept: ACCEPT.map(x => '.' + x).join(','), class: 'sr' });
    input.addEventListener('change', () => { const files = [...input.files]; input.value = ''; addFiles(files); });
    const choose = el('button', { type: 'button', class: 'primary' }, t('파일 고르기'));
    choose.addEventListener('click', () => input.click());
    const drop = el('div', { class: 'grp fill-drop' },
      el('p', {}, t('파일을 여기에 끌어다 놓거나 고르세요.')),
      el('p', { class: 'muted' }, t('글, 표(csv), 웹 문서, 워드 파일')),
      choose, input);
    const area = el('textarea', { rows: pasted ? '10' : '4', 'aria-label': t('붙여 넣을 글'), placeholder: t('또는 글을 여기에 붙여 넣으세요.') });
    area.value = pasted;
    const add = el('button', { type: 'button' }, t('붙인 글 올리기'));
    add.disabled = !pasted.trim();
    area.addEventListener('input', () => { pasted = area.value; add.disabled = !pasted.trim(); });
    add.addEventListener('click', async () => {
      add.disabled = true;
      if (await send('/add', { name: '', data: base64(new TextEncoder().encode(pasted)) })) { pasted = ''; render(true); }
      else add.disabled = false;
    });
    return [drop, el('div', { class: 'fill-paste' }, area, add)];
  }

  function startRow() {
    const docs = view.docs || [];
    if (docs.some(d => d.reading)) {
      const stop = el('button', { type: 'button' }, t('멈추기'));
      stop.addEventListener('click', () => { stop.disabled = true; send('/stop', {}); });
      return el('div', { class: 'fill-go' }, el('p', { class: 'muted' }, t('폴폴이 읽고 있습니다. 창을 닫아도 이어 읽습니다.')), stop);
    }
    const e = view.estimate;
    if (!e) return '';
    const go = el('button', { type: 'button', class: 'primary' }, t('읽기 시작'));
    go.addEventListener('click', () => { go.disabled = true; send('/start', {}); });
    return el('div', { class: 'fill-go' },
      el('p', { class: 'muted' }, t('{n}번에 나눠 읽습니다. 예상 ${usd}', { n: e.chunks, usd: Number(e.usd).toFixed(2) })), go);
  }

  function nextRow() {
    if (!placed || putting) return '';
    const go = el('button', { type: 'button', class: 'primary' }, t('일 맡기기'));
    go.addEventListener('click', () => { closeFill(); openNewCard(null); });
    return el('div', { class: 'fill-go', role: 'status' }, el('p', {}, t('회사 지식에 넣었습니다. 이제 맡기는 일은 이 내용을 알고 합니다.')), go);
  }

  function pick(c, replace, confirm) {
    const p = { id: c.id, old: c.old, replace, confirm: confirm || null };
    const e = edits.get(c.id);
    if (e) { p.name = e.name; p.value = e.value; }
    const not = kept.get(c.id);
    if (replace && not && not.size) p.only = c.olds.map(o => o.text).filter(x => !not.has(x));
    return p;
  }

  async function put(picks) {
    if (!picks.length || putting) return;
    putting = picks.length;
    render(true);
    const ok = await send('/put', { picks });
    putting = 0;
    if (ok) { picks.forEach(p => { picked.delete(p.id); }); placed = true; }
    render(true);
    if (ok && window.Curator) window.Curator.reload();
  }

  const plain = c => !c.old && !c.word;

  function candidate(c) {
    const edit = edits.get(c.id);
    const tick = plain(c) ? el('input', { type: 'checkbox', 'aria-label': t('고르기'), 'data-c': String(c.id) }) : null;
    if (tick) {
      tick.checked = picked.has(c.id);
      tick.addEventListener('change', () => { if (tick.checked) picked.add(c.id); else picked.delete(c.id);
        render(true);
        const again = box().querySelector('input[data-c="' + c.id + '"]');
        if (again) again.focus({ preventScroll: true });
      });
    }
    let body;
    if (edit) {
      const name = el('input', { type: 'text', 'aria-label': t('이름'), value: edit.name });
      const value = el('input', { type: 'text', 'aria-label': t('값'), value: edit.value });
      name.addEventListener('input', () => { edit.name = name.value; });
      value.addEventListener('input', () => { edit.value = value.value; });
      body = el('div', { class: 'book-form' }, name, value);
    } else {
      body = el('p', { class: 'fill-line', dir: 'auto' }, el('b', {}, c.name), ' ', c.value);
    }
    const change = [];
    const kids = [
      el('p', { class: 'ameta' }, KIND[c.kind] || c.kind),
      body,
      el('p', { class: 'fill-quote', dir: 'auto' }, t('근거: {line}', { line: c.quote })),
    ];
    for (const o of c.olds || []) {
      const said = c.alike ? t('뜻이 같은 말이 이미 있습니다: {line}', { line: o.text }) : t('지금 회사에 적힌 것: {line}', { line: o.text });
      kids.push(el('p', { class: 'fill-old', dir: 'auto' }, badge(t('확인 필요'), 'st-check dot'), ' ', said));
      if (!o.line || edit) continue;
      const after = t('바꾸면: {line}', { line: o.line });
      if (c.olds.length < 2) { kids.push(el('p', { class: 'fill-new', dir: 'auto' }, after)); continue; }
      const not = kept.get(c.id) || new Set();
      const on = el('input', { type: 'checkbox' });
      on.checked = !not.has(o.text);
      on.addEventListener('change', () => {
        if (on.checked) not.delete(o.text); else not.add(o.text);
        kept.set(c.id, not);
        change.forEach(b => { b.disabled = !!putting || not.size >= c.olds.length; });
      });
      kids.push(el('label', { class: 'fill-new', dir: 'auto' }, on, ' ', after));
    }
    if ((c.clash || []).length) kids.push(el('p', { class: 'fill-old' }, badge(t('확인 필요'), 'st-check dot'), ' ', t('올린 문서끼리 다릅니다. 하나만 고르세요.')));
    const actions = el('div', { class: 'actions' });
    const button = (label, cls, run) => {
      const b = el('button', { type: 'button', class: cls }, label);
      b.disabled = !!putting;
      b.addEventListener('click', () => { b.disabled = true; run(); });
      actions.append(b);
      return b;
    };
    const ask = c.word || (!!edit && (c.kind === 'rule' || c.kind === 'decision'));
    const gated = [];
    const tc = ask ? typedConfirm(on => { gated.forEach(b => { b.disabled = !on; }); }) : null;
    const go = (label, cls, replace) => {
      const b = button(label, cls, () => put([pick(c, replace, tc ? tc.input.value : null)]));
      if (c.word) { b.disabled = true; gated.push(b); }
      return b;
    };
    if (!c.old) go(t('넣기'), '', false);
    else {
      if (c.can_replace) { const b = go((c.olds || []).length > 1 ? t('고른 줄 바꾸기') : t('바꿔 넣기'), '', true); if (!c.word) change.push(b); }
      if (c.can_both) go(c.alike ? t('그래도 넣기') : t('둘 다 두기'), '', false);
    }
    if (tc) {
      tc.input.disabled = !!putting;
      const [before, after] = t('넣으려면 {word}을 직접 치십시오.').split('{word}');
      kids.push(el('div', { class: 'fill-word' }, el('label', { for: tc.input.id }, before, el('b', {}, CONFIRM_WORD), after || ''), tc.input, tc.msg));
    }
    button(edit ? t('고치기 취소') : t('고치기'), 'ghost', () => {
      if (edit) edits.delete(c.id); else edits.set(c.id, { name: c.name, value: c.value });
      render(true);
    });
    button(c.old && !c.alike ? t('지금 것 그대로 두기') : t('버리기'), 'ghost', () => send('/discard', { ids: [c.id] }));
    kids.push(actions);
    return el('li', { class: 'book-row fill-row' }, tick || '', el('div', { class: 'book-text' }, ...kids));
  }

  function document_(d) {
    const rows = (view.candidates || []).filter(c => c.doc === d.id);
    const state = d.weighing ? t('지금 회사에 적힌 것과 견주는 중') : d.reading ? t('읽는 중 {done}/{n}', { done: d.done, n: d.chunks })
      : d.waiting ? (d.done || d.failed ? t('일부만 읽었습니다({done}/{n})', { done: d.done, n: d.chunks }) : t('읽기 전'))
        : t('다 읽었습니다');
    const info = [
      state,
      t('{n}자', { n: Number(d.chars).toLocaleString() }),
      d.secrets ? t('비밀로 보여 뺀 줄 {n}', { n: d.secrets }) : '',
      d.dropped ? t('근거가 맞지 않아 뺀 것 {n}', { n: d.dropped }) : '',
      d.already ? t('이미 아는 것 {n}', { n: d.already }) : '',
      d.cost ? t('실제 {usd}', { usd: '$' + Number(d.cost).toFixed(2) }) : '',
    ].filter(Boolean).join(' · ');
    const drop = el('button', { type: 'button', class: 'ghost' }, t('이 문서 빼기'));
    drop.addEventListener('click', () => { drop.disabled = true; send('/drop', { doc: d.id }); });
    const bulk = el('div', { class: 'actions' });
    if (putting) bulk.append(el('span', { class: 'muted', role: 'status' }, t('{n}개를 하나씩 기록하며 넣고 있습니다…', { n: putting })));
    const open = rows.filter(plain);
    if (open.length) {
      const chosen = open.filter(c => picked.has(c.id));
      const some = el('button', { type: 'button', class: chosen.length ? 'primary' : '' }, t('고른 것 넣기 ({n})', { n: chosen.length }));
      some.disabled = !chosen.length || !!putting;
      some.addEventListener('click', () => { some.disabled = true; put(chosen.map(c => pick(c, false))); });
      const all = open.filter(c => !(c.clash || []).length);
      const every = el('button', { type: 'button', class: chosen.length ? '' : 'primary' }, t('모두 넣기 ({n})', { n: all.length }));
      every.disabled = !all.length || !!putting;
      every.addEventListener('click', () => { every.disabled = true; put(all.map(c => pick(c, false))); });
      bulk.append(every, some);
    }
    const gated = rows.filter(c => !c.old && c.word && !(c.clash || []).length && !edits.has(c.id));
    let gate = '';
    if (gated.length > 1 && !putting) {
      const together = el('button', { type: 'button' }, t('이 {n}개 넣기', { n: gated.length }));
      const tc = typedConfirm(on => { together.disabled = !on; });
      together.disabled = true;
      together.addEventListener('click', () => { together.disabled = true; put(gated.map(c => pick(c, false, tc.input.value))); });
      const [before, after] = t('돈, 승인, 보내기에 닿는 규칙 {n}개는 아래에서 읽어 보고 {word}을 직접 치면 함께 들어갑니다.', { n: gated.length, word: '{word}' }).split('{word}');
      gate = el('div', { class: 'fill-word fill-gate' }, el('label', { for: tc.input.id }, before, el('b', {}, CONFIRM_WORD), after || ''), tc.input, tc.msg, together);
    }
    if (rows.length) {
      const none = el('button', { type: 'button', class: 'ghost' }, t('모두 버리기'));
      none.disabled = !!putting;
      let sure = false;
      none.addEventListener('click', () => {
        if (!sure) { sure = true; none.textContent = t('한 번 더 누르면 버립니다'); return; }
        none.disabled = true;
        send('/discard', { ids: rows.map(c => c.id) });
      });
      bulk.append(none);
    }
    return el('section', { class: 'fill-doc', 'aria-label': d.name },
      el('div', { class: 'head-row' }, el('h2', { class: 'book-tried-h', dir: 'auto' }, d.name), drop),
      el('p', { class: 'muted' }, info),
      d.note ? el('p', { class: 'aask' }, badge(t('확인 필요'), 'st-check dot'), el('span', {}, d.note)) : '',
      rows.length ? bulk : '',
      gate,
      rows.length ? el('ul', { class: 'grp book-list' }, ...rows.map(candidate))
        : (!d.reading && !d.waiting ? el('p', { class: 'muted' }, t('새로 넣을 것이 없습니다.')) : ''));
  }

  function render(force) {
    if (!isOpen() || !view) return;
    const now = JSON.stringify([view.staff, view.docs, view.candidates, view.estimate]);
    if (!force && now === drawn) { poll(); return; }
    const b = box();
    if (!force && b.contains(document.activeElement) && /^(TEXTAREA|INPUT)$/.test(document.activeElement.tagName)
      && document.activeElement.type !== 'checkbox') { poll(); return; }
    drawn = now;
    const close = el('button', { type: 'button', class: 'ghost ico', 'aria-label': t('닫기'), title: t('닫기') }, icon('i-x'));
    close.addEventListener('click', closeFill);
    const head = el('div', { class: 'head-row' }, el('h2', {}, t('문서로 지식 채우기')), close);
    if (view.staff) {
      b.replaceChildren(head, el('p', { class: 'muted' }, t('문서로 채우기는 승인하는 분의 PC에서 합니다.')));
      return;
    }
    b.replaceChildren(
      head,
      el('p', { class: 'muted' }, t('가지고 있는 문서를 올리면 폴폴이 읽고 회사가 알아 둘 것을 뽑습니다. 고른 것만 넣고, 올린 원본은 남기지 않습니다.')),
      nextRow(),
      ...uploader(),
      startRow(),
      ...(view.docs || []).map(document_));
    poll();
  }

  function openFill(text) {
    if (typeof text === 'string' && text.trim()) pasted = (pasted.trim() ? pasted + '\n\n' : '') + text;
    if (typeof closePersonal === 'function') closePersonal();
    const q = $('questions');
    if (q && !q.hidden) $('q-nav').click();
    if (!$('notebook').hidden) $('book-nav').click();
    if (!$('team').hidden) $('team-nav').click();
    if (isOpen()) return;
    pageTop();
    document.body.classList.add('v-book');
    box().hidden = false;
    $('page-title').textContent = t('문서로 지식 채우기');
    $('page-meta').replaceChildren(t('고른 것만 들어갑니다'));
    document.title = t('문서로 지식 채우기') + ' · Dendra';
    if (matchMedia('(max-width: 900px)').matches && !$('cols').classList.contains('right-closed')) $('toggle-right').click();
    drawn = '';
    placed = false;
    render(true);
    load();
  }

  function closeFill() {
    if (!isOpen()) return;
    clearTimeout(timer);
    document.body.classList.remove('v-book');
    box().hidden = true;
    pageBack();
    renderHead();
    renderEmpty();
  }

  document.addEventListener('DOMContentLoaded', () => {
    const b = box();
    b.addEventListener('dragover', e => { e.preventDefault(); });
    b.addEventListener('drop', e => {
      e.preventDefault();
      if (e.dataTransfer && e.dataTransfer.files.length) addFiles([...e.dataTransfer.files]);
    });
    document.addEventListener('dendra:newcard', closeFill);
    for (const id of ['cards', 'tree', 'new-card', 'me-row', 'q-nav', 'book-nav', 'book-open', 'team-nav']) {
      const x = $(id);
      if (x) x.addEventListener('click', closeFill, true);
    }
    window.addEventListener('focus', load);
  });

  window.Fill = { open: openFill, close: closeFill };
})();
