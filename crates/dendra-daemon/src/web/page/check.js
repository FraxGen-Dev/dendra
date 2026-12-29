'use strict';

const OutCheck = (() => {
  const views = new Map();
  const asked = new Set();
  const shut = new Set();
  const fixing = new Set();
  const quiet = e => typeof Reopen === 'function' && e instanceof Reopen;
  const bare = s => s.replace(/^\s*(?:[-*]|\d+\.)\s+/, '');
  let timer = null;

  function now() {
    if (!answer || answer.node !== chatNode || !answer.li.isConnected || answer.ledger == null || answer.reading) return null;
    if (running.has(answer.node) || sending.has(answer.node)) return null;
    if (cardData && cardOwns(cardData, answer.node) && CLOSED.has(cardData.state)) return null;
    const p = answerPick(answer);
    return p.whole || !p.drafts.length ? null : { a: answer, text: p.drafts.join('\n\n') };
  }

  async function call(body) {
    const v = await post('/api/curator/check', body);
    if (v.ledger != null) views.set(v.ledger, v);
    return v;
  }

  async function look(a, text, byHand) {
    if (!byHand && asked.has(a.ledger)) return;
    asked.add(a.ledger);
    const start = byHand || (a.fresh && !fixing.delete(a.node));
    try {
      await call(start ? { do: 'start', node: a.node, ledger: a.ledger, text, by_hand: !!byHand }
        : { do: 'view', node: a.node, ledger: a.ledger });
    } catch (e) {
      if (byHand && !quiet(e)) toast(e.message, true);
    }
    poll();
    render();
  }

  function poll() {
    clearTimeout(timer);
    const v = answer && views.get(answer.ledger);
    if (!v || v.state !== 'reading') return;
    timer = setTimeout(async () => {
      try { await call({ do: 'view', node: v.node, ledger: v.ledger }); } catch (e) { return; }
      poll();
      render();
    }, 2000);
  }

  function link(label, run) {
    const b = el('button', { type: 'button', class: 'link' }, label);
    b.addEventListener('click', async () => {
      b.disabled = true;
      try { await run(); } catch (e) { b.disabled = false; if (!quiet(e)) toast(e.message, true); }
    });
    return b;
  }

  async function auto(v, on) {
    await post('/api/curator/check', { do: 'auto', on });
    for (const x of views.values()) x.auto = on;
    toast(on ? t('앞으로 보낼 글이 나오면 회사 글과 대조합니다.') : t('저절로 대조하지 않습니다. 답 아래에서 직접 할 수 있습니다.'));
    render();
  }

  function foundBox(a, v) {
    const go = el('button', { type: 'button', class: 'primary' }, t('짚은 대로 고치기'));
    go.addEventListener('click', async () => {
      if (chatNode !== a.node || running.has(a.node) || sending.has(a.node)) return;
      go.disabled = true;
      try {
        const r = await post('/api/curator/check', { do: 'fix', node: a.node, ledger: a.ledger });
        fixing.add(a.node);
        shut.add(a.ledger);
        sendAsPerson(r.say);
      } catch (e) {
        go.disabled = false;
        if (!quiet(e)) toast(e.message, true);
      }
    });
    return [
      el('p', { class: 'fin-h' }, t('보낼 글에서 회사 글과 다른 곳 {n}곳을 찾았습니다.', { n: v.spots.length })),
      el('ol', { class: 'out-spots' }, ...v.spots.map(s => el('li', {},
        s.where ? el('p', { class: 'fin-sub', dir: 'auto' }, t('보낼 글: {line}', { line: bare(s.where) })) : null,
        el('p', { class: 'fin-sub', dir: 'auto' }, t('회사 글: {line}', { line: bare(s.rule) })),
        el('p', { dir: 'auto' }, s.where ? t('고칠 말') : t('빠진 말'), ': ', el('b', {}, s.fix))))),
      el('div', { class: 'fin-row' }, go,
        link(t('이대로 둘게요'), () => { shut.add(a.ledger); render(); }),
        v.auto ? link(t('앞으로 저절로 대조하지 않기'), () => auto(v, false)) : null),
    ];
  }

  function parts(a, text, v) {
    if (v.state === 'reading') return [el('p', { class: 'fin-sub', role: 'status' }, t('보낼 글을 회사 글과 대조하고 있습니다. 기다리지 않고 복사해도 됩니다.'))];
    if (v.state === 'done' && v.spots.length) return foundBox(a, v);
    if (!a.fresh) return null;
    if (v.state === 'done') return [el('p', { class: 'fin-sub', role: 'status' }, t('회사 글과 다른 곳을 찾지 못했습니다. 놓치는 것도 있으니 중요한 글은 한 번 더 보십시오.'))];
    if (v.state === 'failed') return [el('p', { class: 'fin-sub', role: 'status' }, t('회사 글과 대조하지 못했습니다.'), ' ', link(t('다시 대조하기'), () => look(a, text, true)))];
    if (!v.auto) return [el('p', { class: 'fin-sub' }, link(t('회사 글과 대조하기'), () => look(a, text, true)), ' ', link(t('앞으로 저절로 하기'), () => auto(v, true)))];
    return null;
  }

  function render() {
    const log = $('log');
    const old = log.querySelector(':scope > li.outcheck');
    const x = now();
    if (x && !asked.has(x.a.ledger)) look(x.a, x.text, false);
    const v = x && !shut.has(x.a.ledger) ? views.get(x.a.ledger) : null;
    const key = v ? JSON.stringify([v.ledger, v.state, v.auto, v.spots]) : '';
    const finish = log.querySelector(':scope > li.finish');
    if (old && old.dataset.key === key) {
      if (finish && old.nextElementSibling !== finish) log.insertBefore(old, finish);
      return;
    }
    if (old) old.remove();
    const body = v ? parts(x.a, x.text, v) : null;
    if (!body) return;
    const found = v.state === 'done' && v.spots.length > 0;
    showFinish(el('li', { class: found ? 'outcheck found' : 'outcheck', 'data-key': key }, el('div', { class: 'finish' }, ...body)), finish);
  }

  return { render };
})();
