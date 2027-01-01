'use strict';


function outInline(node) {
  if (node.nodeType === 3) return node.textContent;
  if (node.tagName === 'BR') return '\n';
  const text = [...node.childNodes].map(outInline).join('');
  if (node.tagName !== 'A') return text;
  const href = (node.getAttribute('href') || '').replace(/%E3%80%90(?:%[0-9A-F]{2}|[^%\s])*?%E3%80%91/gi, m => {
    try { return decodeURIComponent(m); } catch (e) { return m; }
  });
  return !href || href === text || href === 'mailto:' + text ? text : text + ' (' + href + ')';
}

function outList(list, indent) {
  let n = parseInt(list.getAttribute('start') || '1', 10);
  const lines = [];
  for (const li of list.children) {
    const mark = list.tagName === 'OL' ? (n++) + '. ' : '- ';
    let line = indent + mark;
    for (const c of li.childNodes) {
      if (c.nodeType === 1 && (c.tagName === 'UL' || c.tagName === 'OL')) line += '\n' + outList(c, indent + '  ');
      else if (c.nodeType === 1 && /^(P|PRE|DIV|BLOCKQUOTE)$/.test(c.tagName)) line += '\n' + indent + '  ' + outBlock(c);
      else line += outInline(c);
    }
    lines.push(line);
  }
  return lines.join('\n');
}

function outBlock(e) {
  if (e.nodeType !== 1) return e.textContent;
  if (e.tagName === 'UL' || e.tagName === 'OL') return outList(e, '');
  if (e.tagName === 'PRE') return e.textContent;
  if (e.tagName === 'HR' || e.classList.contains('md-hidden')) return '';
  if (e.classList.contains('md-blank')) return '________';
  if (e.classList.contains('md-send')) return outSend(e._raw);
  if (e.classList.contains('md-tablewrap')) return outTsv(outRows(e));
  if (e.tagName === 'BLOCKQUOTE' || e.classList.contains('md')) return outPlain(e);
  return outGuard(outInline(e));
}

function outPlain(box) {
  return [...box.childNodes].map(outBlock).filter(s => s !== '').join('\n\n');
}

function outSend(raw) {
  const s = String(raw || '').replace(/^\n+|\s+$/g, '');
  if (/\*\*|`|\]\(|^\s{0,3}#{1,6}\s|^\s*>|^\s*\|.*\|\s*$/m.test(s)) return outPlain(mdBlocks(s, 0));
  const shown = s.split(/(\n[ \t]*\n)/).map((p, i) => (i % 2 ? p : mdInline(p).map(x => (typeof x === 'string' ? x : outInline(x))).join(''))).join('');
  return outGuard(shown);
}

function outGuard(text) {
  const tabbed = text.includes('\t');
  return text.split('\n').map(line => (!tabbed && outHeading(line) ? line : line.split('\t')
    .map(c => (outRunnable(c) && !/^\s*[-•·] (?![=+@(-])[^(|!]*$/.test(c) ? "'" + c : c)).join('\t'))).join('\n');
}

function outHeading(line) {
  return /^\s*=+(?![+\-@(])[^=()|!]*=+\s*$/.test(line);
}

function outRows(wrap) {
  return [...wrap.querySelectorAll('tr')].map(tr => [...tr.children].map(c => outInline(c).trim()));
}

function outRisky(s) {
  if (/^[\t\r]/.test(s)) return true;
  const u = s.replace(/^[\s"']+/, '');
  return /^[=+\-@＝＋－＠]/.test(u) && !/^[+-]?(\d{1,3}(,\d{3})+|\d+)(\.\d+)?%?$/.test(u);
}

function outRunnable(s) {
  if (!outRisky(s)) return false;
  if (/^[\t\r]/.test(s)) return true;
  const u = s.normalize('NFKC').replace(/^[\s"']+/, '');
  return u.startsWith('=') || /^[+\-@]\d+([+*\/^]\d+)+$/.test(u) || /[A-Za-z0-9_.]\(|^[+\-@\s]+[A-Za-z_][A-Za-z0-9_.]*\s*\(|\||![$A-Za-z]|^[+\-@\s(]+\$?[A-Za-z]{1,3}\$?\d/.test(u);
}

function outDigits(s) {
  return /^(0\d+|\d{12,})$/.test(s);
}

function outTsv(rows, sheet) {
  return rows.map(r => r.map(c => {
    const risky = sheet ? outRisky(c) || outDigits(c) : outRunnable(c);
    const s = (risky ? "'" + c : c).replace(/[\t\r\n]+/g, ' ');
    return s.startsWith('"') ? '"' + s.replace(/"/g, '""') + '"' : s;
  }).join('\t')).join('\r\n');
}

function outCsv(rows) {
  return '\ufeff' + rows.map(r => r.map(c => '"' + ((outRisky(c) || outDigits(c) ? '\t' : '') + c).replace(/"/g, '""') + '"').join(',')).join('\r\n') + '\r\n';
}


function blankEach(text, fn, done) {
  return String(text).split('\n').map(line => {
    let empty = 0;
    let changed = false;
    const out = line.replace(/【([^【】]*)】/g, (m, inner, at) => {
      const words = inner.replace(/\s+/g, '');
      const key = words ? 'w:' + words : 'e:' + line + '#' + (empty++);
      const v = fn(key, inner, line.slice(0, at));
      if (typeof v !== 'string') return m;
      changed = true;
      return v;
    });
    return changed && done ? done(out) : out;
  }).join('\n');
}

function blankBefore(before) {
  const near = before.slice(before.lastIndexOf('】') + 1).split(/[.!?。,，;]\s|[\t|·\/]/).filter(s => s.trim()).pop() || '';
  const s = near.replace(/[*`#<>\[\]()]+/g, ' ').replace(/[:：]+/g, ' ').replace(/\s+/g, ' ')
    .replace(/^[\s\-–—•=>"'“‘]+|^\d+[.)]\s*/g, '').replace(/[\s\-–—=~"'“”‘’]+$/, '');
  return /\p{L}/u.test(s) ? [...s].slice(-20).join('').trim() : '';
}

function blankList(text) {
  const list = [];
  const at = new Map();
  blankEach(text, (key, inner, before) => {
    let b = at.get(key);
    if (!b) {
      b = { key, label: inner.replace(/\s+/g, ' ').trim() || blankBefore(before), n: 0 };
      at.set(key, b);
      list.push(b);
    }
    b.n++;
  });
  return list;
}

function blankValue(v) {
  return String(v || '').replace(/[\t\r\n]+/g, ' ').trim();
}

function fillBlanks(text, values) {
  return blankEach(text, key => blankValue(values.get(key)) || null,
    line => line.split('\t').map(c => (c.startsWith("'") ? c : outGuard(c))).join('\t'));
}

const Work = (() => {
  const ICONS = {
    'i-file': ['M5.75 3.5h5L14.5 7.25v8a1.25 1.25 0 0 1-1.25 1.25h-7.5A1.25 1.25 0 0 1 4.5 15.25V4.75c0-.69.56-1.25 1.25-1.25z', 'M10.5 3.75V7.5h3.75'],
    'i-shield': ['M10 2.75l5.75 2.25v4.6c0 3.55-2.4 6.15-5.75 7.15-3.35-1-5.75-3.6-5.75-7.15V5z', 'M10 7v3.25', 'M10 12.75v.01'],
  };
  function addIcons() {
    const sprite = document.querySelector('svg.sprite');
    if (!sprite) return;
    for (const [id, paths] of Object.entries(ICONS)) {
      if (document.getElementById(id)) continue;
      const s = document.createElementNS(SVG_NS, 'symbol');
      s.setAttribute('id', id);
      s.setAttribute('viewBox', '0 0 20 20');
      for (const d of paths) {
        const p = document.createElementNS(SVG_NS, 'path');
        p.setAttribute('d', d);
        s.append(p);
      }
      sprite.append(s);
    }
  }
  document.addEventListener('DOMContentLoaded', addIcons);


  const rows = new Map();
  const denied = new Set();
  const asked = new Set();
  let failedRows = [];
  let group = null;
  let groupNode = null;

  function mark(kind) {
    return el('span', { class: 'mk ' + kind, 'aria-hidden': 'true' });
  }

  function stepRow(s) {
    const what = el('span', { class: 'what' }, s.doing);
    const row = el('li', { class: 'step', title: s.detail || null },
      mark('run'), what, s.target ? el('span', { class: 'tgt', translate: 'no' }, s.target) : null);
    row._s = s;
    row._what = what;
    return row;
  }

  function steps(node, list, live) {
    if (!list || !list.length) return;
    if (!group || groupNode !== node || !group.isConnected || group.nextElementSibling !== live) {
      group = el('li', { class: 'steps' }, el('ul', { class: 'steplist', 'aria-label': t('에이전트가 한 일') }));
      groupNode = node;
      addLog(node, group);
    }
    const ul = group.firstChild;
    for (const s of list) {
      const r = stepRow(s);
      rows.set(s.id, r);
      ul.append(r);
    }
    fold(group);
  }

  function toolDone(v) {
    const r = rows.get(v.id);
    if (!r) return;
    rows.delete(v.id);
    const s = r._s;
    r.querySelector('.mk').className = 'mk ' + (v.ok ? 'ok' : 'bad');
    r._what.textContent = v.ok ? s.done : s.failed;
    if (!v.ok) {
      for (const a of [...asks.values()]) {
        if (a.tool === v.id && !a.answering) settle(a, t('답이 없어 거절했습니다'), 'no');
      }
      const no = denied.has(v.id);
      r._why = el('span', { class: 'why' }, no ? t('거절함') : t('안 됨'));
      r.append(r._why);
      if (!no && !asked.has(v.id)) failedRows.push(r);
      return;
    }
    const tool = s.tool;
    if (!tool) return;
    const groups = new Set();
    failedRows = failedRows.filter(f => {
      if (!f._s || f._s.tool !== tool) return true;
      const empty = f._s.detail === tool;
      const fixed = tool.startsWith('mcp__') || s.target === tool;
      if (!empty && fixed && f._s.detail !== s.detail) return true;
      if (!fixed && f._s.target && f._s.target !== s.target) return true;
      f.classList.add('retried');
      f.querySelector('.mk').className = 'mk retried';
      if (f._why) f._why.textContent = t('다시 해서 됨');
      f.title = [t('처음에는 안 됐지만 다시 해서 됐습니다.'), f._s.detail].filter(Boolean).join('\n');
      const g = f.closest('li.steps');
      if (g) groups.add(g);
      return false;
    });
    for (const g of groups) fold(g);
  }

  function fold(g) {
    const ul = g.querySelector('.steplist');
    const all = [...ul.children];
    const items = all.filter(it => !it.classList.contains('retried'));
    const retried = all.length - items.length;
    const keep = 4;
    let more = g.querySelector(':scope > button.more');
    if ((items.length <= keep + 1 && !retried) || g.classList.contains('open')) {
      if (more) more.remove();
      for (const i of all) i.hidden = false;
      return;
    }
    const cut = items.length <= keep + 1 ? 0 : items.length - keep;
    for (const it of all) it.hidden = it.classList.contains('retried') || items.indexOf(it) < cut;
    const n = cut + retried;
    if (!more) {
      more = el('button', { type: 'button', class: 'more link', 'aria-expanded': 'false' });
      more.addEventListener('click', () => {
        g.classList.add('open');
        fold(g);
      });
      g.prepend(more);
    }
    more.textContent = t('앞의 {n}개 보기', { n });
  }


  const asks = new Map();

  function waitText(secs) {
    return secs >= 60 ? t('{n}분', { n: Math.round(secs / 60) }) : t('{n}초', { n: secs });
  }

  const FOLD = 12;

  function previewBox(lines, more) {
    if (!lines || !lines.length) return null;
    const box = el('div', { class: 'diff', translate: 'no' });
    const row = l => {
      const k = l.k === '+' ? 'add' : l.k === '-' ? 'del' : 'ctx';
      const sign = l.k === '+' ? '+' : l.k === '-' ? '−' : ' ';
      return el('div', { class: 'ln ' + k }, el('span', { class: 'sg', 'aria-hidden': 'true' }, sign), el('span', { class: 's' }, l.s || ' '));
    };
    for (const l of lines.slice(0, FOLD)) box.append(row(l));
    const rest = lines.length - FOLD;
    if (rest > 0) {
      const b = el('button', { type: 'button', class: 'ln gap link', 'aria-expanded': 'false' }, el('span', { class: 'sg' }), el('span', { class: 's' }, t('… {n}줄 더', { n: rest + (more || 0) })));
      b.addEventListener('click', () => {
        b.replaceWith(...lines.slice(FOLD).map(row));
        if (more) box.append(el('div', { class: 'ln gap' }, el('span', { class: 'sg' }), el('span', { class: 's' }, t('… {n}줄은 너무 길어 싣지 않았습니다', { n: more }))));
      });
      box.append(b);
    } else if (more) {
      box.append(el('div', { class: 'ln gap' }, el('span', { class: 'sg' }), el('span', { class: 's' }, t('… {n}줄 더', { n: more }))));
    }
    return box;
  }

  function settle(a, text, cls) {
    clearTimeout(a.timer);
    asks.delete(a.id);
    if (cls === 'no' && a.tool) denied.add(a.tool);
    const end = el('p', { class: 'ask-end ' + cls }, icon(cls === 'ok' ? 'i-done' : 'i-block'), el('span', {}, text));
    a.card.classList.add('done');
    a.foot.replaceWith(end);
  }

  const IRREVERSIBLE = /\b(git\s+push|(?<!\w-)push|publish|deploy|rm\s|rmdir|del\s|Remove-Item|DELETE|drop\s|send|mail|pay|purchase|invoice)\b|배포|보내|지우|삭제|결제|송금/i;
  const FILE_TOOL = /^(Read|Write|Edit|MultiEdit|NotebookEdit|Glob|Grep)( ·|$)/;
  function irreversible(v) {
    if (FILE_TOOL.test(v.detail || '')) return false;
    return IRREVERSIBLE.test([v.title, v.target].concat(v.preview || []).filter(Boolean).join(' '));
  }

  function permission(node, v, live) {
    const id = v.id;
    const deny = el('button', { type: 'button' }, t('거절'));
    const allow = el('button', { type: 'button', class: 'primary' }, t('허락'));
    const left = el('span', { class: 'wait' }, icon('i-clock'), t('{wait} 뒤 거절', { wait: waitText(v.wait_secs) }));
    left.title = t('{wait} 안에 답하지 않으면 거절합니다.', { wait: waitText(v.wait_secs) });
    const always = v.always ? el('button', { type: 'button' }, t('이 서비스에서 이 명령은 앞으로 묻지 않기')) : null;
    const rest = v.rest ? el('button', { type: 'button' }, t('이 답에서는 그만 묻기')) : null;
    const foot = el('div', { class: 'ask-foot' }, left, el('span', { class: 'btns' }, deny, rest || always, allow));
    const scripts = el('div', { class: 'ask-scripts' });
    const showScripts = list => scripts.replaceChildren(...(list || []).map(s => el('details', { class: 'ask-more' },
      el('summary', {}, t('{name}의 내용 보기', { name: s.name })),
      s.text != null ? el('pre', { class: 'ask-script', translate: 'no' }, s.text) : el('p', { class: 'muted' }, webText(s.note || '')))));
    showScripts(v.scripts);
    const moved = el('p', { class: 'ask-warn', hidden: true }, t('보인 뒤에 파일이 바뀌었습니다. 다시 보고 누르십시오.'));
    const titleId = 'ask-' + id;
    const card = el('li', { class: 'ask', role: 'group', 'aria-labelledby': titleId },
      el('div', { class: 'ask-h' }, icon('i-shield'), el('span', {}, t('허락이 필요합니다'))),
      el('div', { class: 'ask-b' },
        el('p', { class: 'ask-t', id: titleId }, v.title),
        v.target ? el('p', { class: 'ask-tgt', translate: 'no', title: v.target }, v.target) : null,
        previewBox(v.preview, v.more),
        scripts, moved,
        irreversible(v) ? el('p', { class: 'ask-warn' }, t('허락하면 되돌릴 수 없습니다(밖으로 보내기, 지우기, 배포, 돈이 드는 일).')) : null,
        v.detail ? el('details', { class: 'ask-more' }, el('summary', {}, v.detail_cut ? t('자세히 · 잘림') : t('자세히')), el('code', { translate: 'no' }, v.detail)) : null,
        rest ? el('p', { class: 'ask-always' }, t('"이 답에서는 그만 묻기"를 누르면 이 답이 끝날 때까지, 이 답에서 이미 허락한 프로그램의 명령을 묻지 않고 실행합니다. 처음 보는 프로그램은 묻습니다. 창을 닫아도 이어집니다. 지우기, 인터넷, 설치, git은 그래도 묻습니다. 명령이 부르는 파일 안의 일까지는 가리지 못합니다.')) : null,
        always && !rest ? el('p', { class: 'ask-always' }, t('"앞으로 묻지 않기"를 누르면 이번도 허락하고, 이 서비스의 작업 폴더에서 똑같은 명령은 부르는 파일이 바뀌어도 묻지 않고 실행합니다. 개인 설정에서 지웁니다.')) : null,
        always && !rest && v.always_what ? el('p', { class: 'ask-always' }, t('묻지 않을 명령:'), ' ', el('code', { translate: 'no' }, v.always_what)) : null,
        foot));
    const a = { id, node, card, foot, timer: null, tool: v.tool_use_id };
    asks.set(id, a);
    if (a.tool) asked.add(a.tool);
    a.timer = setTimeout(() => { if (asks.has(id)) settle(a, t('답이 없어 거절했습니다'), 'no'); }, v.wait_secs * 1000 + 1500);
    const answer = async (ok, keep, stop) => {
      a.answering = true;
      deny.disabled = true;
      allow.disabled = true;
      for (const b of [always, rest]) if (b) b.disabled = true;
      if (!ok && a.tool) denied.add(a.tool);
      try {
        const r = await post('/api/session/permission', { node_id: node, request_id: id, allow: ok, always: !!keep, rest: !!stop });
        if (r.type === 'changed') {
          showScripts(r.scripts);
          moved.hidden = false;
          a.answering = false;
          for (const b of [deny, allow, always, rest]) if (b) b.disabled = false;
          return;
        }
        settle(a, r.allow ? (stop ? t('허락했습니다. 이 답에서는 더 묻지 않습니다') : keep ? t('허락했습니다. 이 명령은 앞으로 묻지 않습니다') : t('허락했습니다')) : t('거절했습니다'), r.allow ? 'ok' : 'no');
      } catch (e) {
        if (e instanceof Reopen) return;
        settle(a, webText(e.message), 'no');
      }
    };
    deny.addEventListener('click', () => answer(false));
    allow.addEventListener('click', () => answer(true));
    if (always) always.addEventListener('click', () => answer(true, true));
    if (rest) rest.addEventListener('click', () => answer(true, false, true));
    addLog(node, card);
    if (live) addLog(node, live);
    const askMark = t('(허락)') + ' ';
    if (document.hidden && !document.title.startsWith(askMark)) {
      document.title = askMark + document.title;
      const back = () => { if (document.title.startsWith(askMark)) document.title = document.title.slice(askMark.length); document.removeEventListener('visibilitychange', back); };
      document.addEventListener('visibilitychange', back);
    }
  }

  function end(node) {
    for (const a of [...asks.values()]) {
      if (a.node === node) settle(a, t('턴이 끝나 거절했습니다'), 'no');
    }
    for (const [id, r] of [...rows]) {
      if (!r.isConnected) rows.delete(id);
    }
    group = null;
    failedRows = [];
  }


  async function toClipboard(text) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch (e) {
      const was = document.activeElement;
      const area = el('textarea', { class: 'clip', 'aria-hidden': 'true' });
      area.value = text;
      document.body.append(area);
      area.select();
      let ok = false;
      try { ok = document.execCommand('copy'); } catch (x) { ok = false; }
      area.remove();
      if (was && was.focus) was.focus();
      return ok;
    }
  }

  function outButton(label, run) {
    const b = el('button', { type: 'button', class: 'link' }, label);
    b.addEventListener('click', () => run(b));
    return b;
  }

  function copyButton(label, text) {
    let timer = null;
    return outButton(label, async b => {
      let s;
      try {
        s = await text();
      } catch (e) {
        if (!(e instanceof Reopen)) toast(t('복사하지 못했습니다: {why}', { why: webText(e.message) }), true);
        return;
      }
      if (s == null) return;
      if (!(await toClipboard(s))) { toast(t('복사하지 못했습니다. 글을 골라 직접 복사하십시오.'), true); return; }
      b.textContent = t('복사했습니다');
      clearTimeout(timer);
      timer = setTimeout(() => { b.textContent = label; }, 1600);
    });
  }

  function outBar(...buttons) {
    return el('div', { class: 'outbar', 'aria-live': 'polite' }, ...buttons);
  }

  function saveBlob(name, blob) {
    const url = URL.createObjectURL(blob);
    const a = el('a', { href: url, download: name, hidden: true });
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
  }

  function csvName(base) {
    const title = typeof cardData !== 'undefined' && cardData ? cardData.title : '';
    const name = [title, base].filter(Boolean).join(' - ').replace(/[\\/:*?"<>|\u0000-\u001f]+/g, ' ').replace(/\s+/g, ' ').trim();
    return [...name].slice(0, 80).join('').replace(/[. ]+$/, '') || t('표');
  }

  function outMarks(box, base) {
    const tables = [...box.querySelectorAll('.md-tablewrap')];
    tables.forEach((wrap, i) => {
      wrap.after(outBar(
        copyButton(t('표 복사'), () => outTsv(outRows(wrap), true)),
        outButton(t('CSV 저장'), () => saveBlob(csvName(base) + (tables.length > 1 ? '-' + (i + 1) : '') + '.csv', new Blob([outCsv(outRows(wrap))], { type: 'text/csv;charset=utf-8' })))));
    });
    for (const d of box.querySelectorAll('.md-send')) {
      d.append(outBar(copyButton(t('복사'), () => outSend(d._raw))));
    }
    for (const pre of box.querySelectorAll('pre.md-pre')) {
      if (pre.closest('.md-hidden')) continue;
      pre.after(outBar(copyButton(t('복사'), () => pre.textContent)));
    }
    return box;
  }

  function plainOf(text) {
    return outPlain(mdBlocks(mdNoComments(String(text || '').replace(/\r\n?/g, '\n'), []), 0));
  }

  function drafts(text) {
    const box = mdBlocks(mdNoComments(String(text || '').replace(/\r\n?/g, '\n'), []), 0);
    return [...box.querySelectorAll('.md-send')].map(d => outSend(d._raw)).filter(s => s.trim());
  }

  function replyBar(box, text) {
    outMarks(box);
    return outBar(copyButton(t('복사'), () => plainOf(text)));
  }

  async function fileBytes(node, path) {
    const r = await check(await fetch('/api/changes/raw?node=' + node + '&path=' + encodeURIComponent(path), { credentials: 'same-origin', headers: headers(false) }));
    return new Uint8Array(await r.arrayBuffer());
  }

  function fileText(bytes) {
    const utf16 = bytes[0] === 0xff && bytes[1] === 0xfe;
    if (!utf16 && bytes.subarray(0, 8000).includes(0)) return null;
    try {
      return new TextDecoder(utf16 ? 'utf-16le' : 'utf-8', { fatal: true }).decode(bytes);
    } catch (e) {
      return new TextDecoder('euc-kr').decode(bytes);
    }
  }

  function fileBar(node, f) {
    if (f.state === 'outside' || f.state === 'gone') return null;
    const name = splitPath(f.path)[1];
    const card = cardByNode.get(node) || reviewOf.get(node);
    const copy = copyButton(t('복사'), async () => {
      const text = fileText(await fileBytes(node, f.path));
      if (text == null) { toast(t('글 파일이 아니라 복사할 수 없습니다. 저장하거나 폴더에서 여십시오.'), true); return null; }
      return isMarkdown(f.path) ? plainOf(text) : text;
    });
    const save = outButton(t('저장'), async () => {
      try {
        let bytes = await fileBytes(node, f.path);
        if (/\.(csv|tsv)$/i.test(name) && !(bytes[0] === 0xef && bytes[1] === 0xbb) && utf8(bytes)) bytes = new Blob([new Uint8Array([0xef, 0xbb, 0xbf]), bytes]);
        saveBlob(name, new Blob([bytes], { type: 'application/octet-stream' }));
      } catch (e) {
        if (!(e instanceof Reopen)) toast(t('저장하지 못했습니다: {why}', { why: webText(e.message) }), true);
      }
    });
    const show = card ? outButton(t('폴더에서 보기'), async b => {
      b.disabled = true;
      try {
        await post('/api/file/reveal', { card: card.number, file: f.path });
      } catch (e) {
        if (!(e instanceof Reopen)) toast(t('폴더를 열지 못했습니다: {why}', { why: webText(e.message) }), true);
      }
      b.disabled = false;
    }) : null;
    const bar = outBar(copy, save, show);
    bar.setAttribute('role', 'group');
    bar.setAttribute('aria-label', t('{path} 꺼내기', { path: f.path }));
    return bar;
  }

  function utf8(bytes) {
    try {
      new TextDecoder('utf-8', { fatal: true }).decode(bytes);
      return true;
    } catch (e) {
      return false;
    }
  }


  const openPath = new Map();
  const SHOW = 8;

  function splitPath(p) {
    const i = Math.max(p.lastIndexOf('\\'), p.lastIndexOf('/'));
    return i < 0 ? ['', p] : [p.slice(0, i + 1), p.slice(i + 1)];
  }

  function counts(f) {
    const box = el('span', { class: 'cnt' });
    if (f.added != null && f.added > 0) box.append(el('span', { class: 'a' }, '+' + f.added));
    if (f.removed != null && f.removed > 0) box.append(el('span', { class: 'r' }, '−' + f.removed));
    const word = { new: t('새 파일'), gone: t('지움'), saved: t('기록됨'), outside: t('폴더 밖') }[f.state];
    if (word && !(f.state === 'new' && f.added)) box.append(el('span', { class: 'w' }, word));
    else if (f.state === 'new') box.prepend(el('span', { class: 'w' }, t('새')));
    return box;
  }

  function wholeText(v) {
    const body = (v.lines || []).filter(l => l.k !== '@');
    if (!body.length) return null;
    const want = v.kind === 'text' ? ' ' : '+';
    if (!body.every(l => l.k === want)) return null;
    return body.map(l => l.s || '').join('\n');
  }

  function isMarkdown(path) {
    return /\.(md|markdown)$/i.test(path || '');
  }

  function fileView(v) {
    const parts = [];
    if (v.note) parts.push(el('p', { class: 'pv-note' }, v.note));
    const whole = wholeText(v);
    const label = t('{path} 미리 보기', { path: v.path });
    if (whole != null && isMarkdown(v.path)) {
      const drawn = el('div', { class: 'pv pvmd', tabindex: '0', 'aria-label': label }, outMarks(md(whole), splitPath(v.path)[1].replace(/\.[^.]*$/, '')));
      const raw = el('div', { class: 'pv pvtext', translate: 'no', tabindex: '0', 'aria-label': label, hidden: true }, whole);
      const seg = el('div', { class: 'seg pvpick', role: 'group', 'aria-label': t('보기 고르기') });
      const pick = (name, showDrawn) => {
        const b = el('button', { type: 'button', 'aria-pressed': String(showDrawn) }, name);
        b.addEventListener('click', () => {
          drawn.hidden = !showDrawn;
          raw.hidden = showDrawn;
          for (const x of seg.children) x.setAttribute('aria-pressed', String(x === b));
        });
        return b;
      };
      seg.append(pick(t('그린 보기'), true), pick(t('원문'), false));
      parts.push(seg, drawn, raw);
    } else if (whole != null) {
      const prose = /\.(txt|text)$/i.test(v.path || '') || !/\.[^\\/.]+$/.test(v.path || '');
      parts.push(el('div', { class: 'pv pvtext' + (prose ? ' prose' : ''), translate: prose ? null : 'no', tabindex: '0', 'aria-label': label }, whole));
    } else if (v.lines && v.lines.length) {
      const box = el('div', { class: 'diff pv', translate: 'no', tabindex: '0', 'aria-label': label });
      for (const l of v.lines) {
        if (l.k === '@') { box.append(el('div', { class: 'ln hunk' }, el('span', { class: 'sg' }), el('span', { class: 's' }, '⋯'))); continue; }
        const k = l.k === '+' ? 'add' : l.k === '-' ? 'del' : 'ctx';
        const sign = l.k === '+' ? '+' : l.k === '-' ? '−' : ' ';
        box.append(el('div', { class: 'ln ' + k }, el('span', { class: 'sg', 'aria-hidden': 'true' }, sign), el('span', { class: 's' }, l.s || ' ')));
      }
      parts.push(box);
    } else if (!v.note) {
      parts.push(el('p', { class: 'pv-note' }, t('바뀐 줄이 없습니다.')));
    }
    if (v.truncated) parts.push(el('p', { class: 'pv-note' }, t('앞부분만 보입니다.')));
    return parts;
  }

  async function toggle(node, f, li, btn) {
    const open = btn.getAttribute('aria-expanded') === 'true';
    for (const o of li.parentNode.querySelectorAll(':scope > li.open')) {
      o.classList.remove('open');
      o.querySelector('button').setAttribute('aria-expanded', 'false');
      const pv = o.querySelector('.pvbox');
      if (pv) pv.remove();
    }
    if (open) { openPath.delete(node); return; }
    openPath.set(node, f.path);
    li.classList.add('open');
    btn.setAttribute('aria-expanded', 'true');
    const box = el('div', { class: 'pvbox' }, el('p', { class: 'pv-note' }, t('읽는 중')));
    li.append(box);
    try {
      const v = await api('/api/changes/file?node=' + node + '&path=' + encodeURIComponent(f.path));
      box.replaceChildren(...fileView(v));
      if (box.isConnected) box.scrollIntoView({ block: 'nearest' });
    } catch (e) {
      if (!(e instanceof Reopen)) box.replaceChildren(el('p', { class: 'pv-note warn' }, t('미리 보지 못했습니다: {why}', { why: webText(e.message) })));
    }
  }

  function fileRow(node, f) {
    const [dir, name] = splitPath(f.path);
    const can = f.state !== 'outside';
    const label = el('span', { class: 'fn' }, el('span', { class: 'nm', translate: 'no' }, draftTitle(f.path) || name), dir && !draftTitle(f.path) ? el('span', { class: 'dir', translate: 'no' }, dir) : null);
    const btn = el('button', { type: 'button', class: 'frow', 'aria-expanded': 'false', title: f.path, disabled: !can || null },
      icon('i-file'), label, counts(f));
    const li = el('li', {}, btn, fileBar(node, f));
    if (can) btn.addEventListener('click', () => toggle(node, f, li, btn));
    return { li, btn, f };
  }

  const seen = new Map();

  function changes(node) {
    const n = el('span', { class: 'n' });
    const body = el('div', {}, el('p', { class: 'muted chg-note' }, t('읽는 중')));
    const sec = el('section', { class: 'chg', 'aria-label': t('바뀐 파일') }, el('h2', { class: 'gh' }, t('바뀐 파일'), n), body);
    const had = seen.get(node);
    if (had) draw(had.v);
    (async () => {
      let v;
      try {
        v = await changesOf(node);
      } catch (e) {
        if (!(e instanceof Reopen)) body.replaceChildren(el('p', { class: 'muted chg-note' }, t('읽지 못했습니다: {why}', { why: webText(e.message) })));
        return;
      }
      const key = JSON.stringify(v);
      seen.set(node, { v, key });
      if (had && had.key === key) return;
      draw(v);
    })();
    return sec;

    function draw(v) {
      const files = v.files || [];
      n.textContent = files.length ? String(files.length) : '';
      if (!files.length) {
        body.replaceChildren(el('p', { class: 'muted chg-note' }, t('아직 바뀐 파일이 없습니다.')));
        return;
      }
      const lists = [];
      const recent = files.filter(f => f.last);
      const before = files.filter(f => !f.last);
      const made = [];
      const list = (title, fs) => {
        const ul = el('ul', { class: 'grp files' });
        fs.forEach((f, i) => {
          const r = fileRow(node, f);
          if (i >= SHOW) r.li.hidden = true;
          ul.append(r.li);
          made.push(r);
        });
        const kids = [];
        if (title) kids.push(el('h3', { class: 'sub' }, title));
        kids.push(ul);
        if (fs.length > SHOW) {
          const more = el('button', { type: 'button', class: 'link more' }, t('{n}개 더 보기', { n: fs.length - SHOW }));
          more.addEventListener('click', () => { for (const li of ul.children) li.hidden = false; more.remove(); });
          kids.push(more);
        }
        return kids;
      };
      if (recent.length && before.length) {
        lists.push(...list(t('마지막 대화'), recent), ...list(t('앞서'), before));
      } else {
        lists.push(...list(null, files));
      }
      body.replaceChildren(...lists);
      const want = openPath.get(node);
      const r = made.find(x => x.f.path === want);
      if (r) { r.li.hidden = false; toggle(node, r.f, r.li, r.btn); }
    }
  }

  const READABLE = /\.(md|markdown|txt|csv|tsv)$/i;
  const READ_MAX = 256 * 1024;
  const READ_OPEN = 2;

  function letters(s) {
    return String(s).replace(/[^\p{L}\p{N}]+/gu, '');
  }

  function alreadyShown(text, anchor) {
    const said = letters(anchor.textContent);
    const lines = text.split('\n').map(letters).filter(x => x.length > 3);
    return lines.length > 0 && lines.filter(x => said.includes(x)).length >= lines.length * 0.7;
  }

  async function readable(node, f) {
    if (!READABLE.test(f.path)) return null;
    try {
      const v = await api('/api/changes/file?node=' + node + '&path=' + encodeURIComponent(f.path));
      if (v.kind === 'binary' || v.kind === 'gone') return null;
      const bytes = await fileBytes(node, f.path);
      if (bytes.length > READ_MAX) return null;
      const text = fileText(bytes);
      if (text == null || !text.trim()) return null;
      return text.replace(/^\uFEFF/, '').replace(/\r\n/g, '\n').replace(/\n+$/, '');
    } catch (e) {
      return null;
    }
  }

  function draftTitle(path, text) {
    const m = /^drafts[\\/](.+)\.md$/i.exec(path);
    if (!m) return null;
    const head = text && /^\uFEFF?# +(.+)$/m.exec(text);
    const name = head ? head[1].trim() : m[1].replace(/^\d[\d\-_ ]*[-_ ](?=[^\d\-_ ])/, '').replace(/[-_]/g, ' ');
    return t('초안 "{name}"', { name });
  }
  const named = p => draftTitle(p) || String(p).replace(/\.md$/i, '');
  const draftsNamed = s => String(s).replace(/\x60?(drafts\/[^\s()\]\x60]+\.md)\x60?/g, (all, path) => draftTitle(path));

  function readBox(node, f, text) {
    const view = { path: f.path, kind: 'text', truncated: false, lines: text.split('\n').map(s => ({ k: ' ', s })) };
    const box = el('section', { class: 'rfread', 'aria-label': t('{path} 미리 보기', { path: f.path }) },
      el('p', { class: 'rfname' }, icon('i-file'), el('span', { translate: 'no', title: f.path }, draftTitle(f.path, text) || splitPath(f.path)[1])),
      el('div', { class: 'pvbox' }, ...fileView(view)),
      fileBar(node, f));
    if (/\.(md|markdown|txt)$/i.test(f.path)) {
      const found = drafts(text);
      box._send = found.length ? found : [isMarkdown(f.path) ? plainOf(text) : outSend(text)];
    }
    return box;
  }

  const listing = new Map();
  function changesOf(node) {
    if (!listing.has(node)) {
      listing.set(node, api('/api/changes?node=' + node).finally(() => listing.delete(node)));
    }
    return listing.get(node);
  }

  async function replyFiles(node, anchor) {
    let v;
    try {
      v = await changesOf(node);
    } catch (e) {
      return;
    }
    const files = (v.files || []).filter(f => f.last && f.state !== 'outside' && f.state !== 'gone' && !/^board[\\/]cards[\\/]/.test(f.path));
    if (!files.length || !anchor.isConnected || chatNode !== node) return;
    const opened = [];
    const read = [];
    for (const f of files.filter(f => READABLE.test(f.path)).slice(0, READ_OPEN)) {
      const text = await readable(node, f);
      if (text == null || !anchor.isConnected || alreadyShown(text, anchor)) continue;
      opened.push(f);
      read.push(readBox(node, f, text));
    }
    if (!anchor.isConnected || chatNode !== node) return;
    const rest = files.filter(f => !opened.includes(f));
    for (const x of document.querySelectorAll('#log > li.rfiles')) x.remove();
    const list = el('ul', { class: 'rflist' });
    for (const f of rest.slice(0, SHOW)) {
      const [dir, name] = splitPath(f.path);
      const btn = el('button', { type: 'button', class: 'frow', 'aria-expanded': 'false', title: f.path },
        icon('i-file'), el('span', { class: 'fn' }, el('span', { class: 'nm', translate: 'no' }, draftTitle(f.path) || name), dir && !draftTitle(f.path) ? el('span', { class: 'dir', translate: 'no' }, dir) : null), counts(f));
      const li = el('li', {}, btn, fileBar(node, f));
      btn.addEventListener('click', async () => {
        const open = btn.getAttribute('aria-expanded') === 'true';
        const old = li.querySelector('.pvbox');
        if (old) old.remove();
        btn.setAttribute('aria-expanded', String(!open));
        if (open) return;
        const box = el('div', { class: 'pvbox' }, el('p', { class: 'pv-note' }, t('읽는 중')));
        li.append(box);
        try {
          box.replaceChildren(...fileView(await api('/api/changes/file?node=' + node + '&path=' + encodeURIComponent(f.path))));
        } catch (e) {
          if (!(e instanceof Reopen)) box.replaceChildren(el('p', { class: 'pv-note warn' }, t('미리 보지 못했습니다: {why}', { why: webText(e.message) })));
        }
      });
      list.append(li);
    }
    const det = rest.length ? el('details', { class: 'rfdet' },
      el('summary', {}, icon('i-file'), opened.length ? t('그 밖에 바뀐 파일 {n}개 보기', { n: rest.length }) : t('이번에 바뀐 파일 {n}개 보기', { n: rest.length })), list) : null;
    const li = el('li', { class: 'rfiles' }, ...read, det);
    const m = $('midscroll');
    const near = m.scrollHeight - m.scrollTop - m.clientHeight < 240;
    anchor.after(li);
    if (near && read.length) li.scrollIntoView({ block: 'nearest' });
    if (typeof renderFinish === 'function') renderFinish();
  }

  let usedSeq = 0;
  const USED_KIND = { fact: () => t('회사 수첩'), tried: () => t('해 본 일'), done: () => t('끝낸 일'), decision: () => t('정한 것'), howto: () => t('하는 법'), rule: () => t('규칙'), left: () => t('본문을 싣지 않은 규칙') };

  function usedRow(x) {
    let go = null;
    if (x.kind === 'done' && x.card != null) {
      go = el('button', { type: 'button', class: 'link', 'aria-label': t('{name} 카드 열기', { name: x.text }) }, t('카드 열기'));
      go.addEventListener('click', () => showCard(x.card));
    } else if (x.kind !== 'done' && x.kind !== 'rule' && window.Curator) {
      go = el('button', { type: 'button', class: 'link', 'aria-label': t('{name} 수첩에서 보기', { name: x.text }) }, t('수첩에서 보기'));
      go.addEventListener('click', () => window.Curator.show(x.line, x.kind === 'tried'));
    }
    let from = null;
    if (x.gone) from = t('그 뒤에 바뀌었거나 지워졌습니다');
    else if (x.by) from = t('{who} · {day}에 적음', { who: x.by, day: x.on });
    if (x.place) from = from ? x.place + ' · ' + from : x.place;
    return el('li', {},
      el('span', { class: 'used-kind' }, USED_KIND[x.kind] ? USED_KIND[x.kind]() : ''),
      el('span', { class: 'used-text', dir: 'auto' }, draftsNamed(x.text)),
      from ? el('span', { class: 'used-from' }, from) : null,
      go);
  }

  function usedLine(li, node, turn, items) {
    if (!li || !items || !items.length || li.querySelector(':scope > .used')) return;
    const id = 'used-' + (++usedSeq);
    const list = el('ul', { class: 'used-list', id, hidden: '' });
    const btn = el('button', { type: 'button', class: 'link used-btn', 'aria-expanded': 'false', 'aria-controls': id },
      icon('i-book'), el('span', {}, t('회사 지식 {n}가지를 썼습니다', { n: items.length })));
    let loaded = false;
    btn.addEventListener('click', async () => {
      const open = btn.getAttribute('aria-expanded') !== 'true';
      btn.setAttribute('aria-expanded', String(open));
      list.hidden = !open;
      if (!open || loaded) return;
      loaded = true;
      list.replaceChildren(...items.map(usedRow));
      try {
        const v = await api('/api/session/used?node=' + node + '&turn=' + turn);
        if (v.items && v.items.length) list.replaceChildren(...v.items.map(usedRow));
      } catch (e) {
        loaded = false;
      }
    });
    li.append(el('div', { class: 'used' }, btn, list));
  }

  const asking = () => [...new Set([...asks.values()].map(a => a.node))];

  return { asking, named, usedLine, steps, toolDone, permission, end, changes, replyFiles, replyBar, drafts, plainOf, toClipboard, copyButton };
})();
