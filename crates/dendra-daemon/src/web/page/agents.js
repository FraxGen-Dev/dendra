//
'use strict';

const Agents = (() => {
  const NAME = { claude: 'Claude', codex: 'Codex' };
  const other = s => (s === 'codex' ? 'claude' : 'codex');
  let seq = 0;

  const shows = v => !!(v && v.now && (v.both || v.now.told || v.now.refused || v.now.side === 'codex'));

  function failed(e) {
    if (!(e instanceof Reopen)) toast(t('에이전트를 바꾸지 못했습니다: {why}', { why: e.message }), true);
  }

  async function changed(v, number) {
    await loadTree();
    await loadCards();
    const node = v.view.now && v.view.now.node;
    if (node != null && chatNode !== node && (number != null || chatNode == null)) openChat(node);
    if (number != null && currentCard === number) await showCard(number);
    chat();
  }

  function picker(v, body, number) {
    const now = v.now;
    const sel = el('select', { class: 'agpick', 'aria-label': t('일할 에이전트') },
      el('option', { value: '' }, t('알아서 정함')));
    for (const a of v.agents || []) {
      sel.append(el('option', { value: a.side, disabled: a.absent || null }, NAME[a.side] + (a.text ? ' (' + a.text + ')' : '')));
    }
    sel.value = now.picked || '';
    sel.addEventListener('change', async () => {
      sel.disabled = true;
      try {
        await changed(await post('/api/agents/pick', { ...body, side: sel.value || null }), number);
      } catch (e) {
        sel.value = now.picked || '';
        sel.disabled = false;
        failed(e);
      }
    });
    return sel;
  }

  function beside(v, number, box) {
    const to = other(v.now.side);
    if (!v.now.can_move) return null;
    const open = el('button', { type: 'button', class: 'link agmove' }, t('{agent}로 바꾸기', { agent: NAME[to] }));
    open.addEventListener('click', () => {
      const go = el('button', { type: 'button', class: 'primary' }, t('새 대화 열기'));
      const no = el('button', { type: 'button' }, t('그만두기'));
      no.addEventListener('click', () => { box.replaceChildren(); open.disabled = false; open.focus(); });
      go.addEventListener('click', async () => {
        go.disabled = true;
        try {
          await changed(await post('/api/agents/fresh', { number, side: to }), number);
          $('chat-input').focus();
        } catch (e) {
          go.disabled = false;
          failed(e);
        }
      });
      open.disabled = true;
      box.replaceChildren(el('div', { class: 'grp agask' },
        el('p', {}, t('{agent}의 새 대화를 엽니다. 파일과 카드 기록은 그대로 이어집니다. 지금까지 나눈 대화는 넘어가지 않으니 이어서 할 일을 한 번 적어 주십시오.', { agent: NAME[to] })),
        el('div', { class: 'actions' }, no, go)));
      go.focus();
    });
    return open;
  }

  function words(now) {
    if (now.refused) return [reason(now.refused, 'agwhy warn')];
    return [el('b', { translate: 'no' }, NAME[now.side] || now.side),
      reason(now.why || '', 'agwhy' + (now.told ? ' told' : ''))];
  }

  const LONG = 90;
  function reason(text, cls) {
    if (text.length <= LONG) return el('span', { class: cls }, text);
    const head = text.slice(0, LONG);
    const at = Math.max(head.lastIndexOf(': '), head.lastIndexOf('. '));
    const cut = at > 30 ? at : head.lastIndexOf(' ');
    return keepOpen(el('details', { class: cls + ' agmore' },
      el('summary', {}, el('span', {}, text.slice(0, cut > 0 ? cut : LONG)), ' ', el('u', {}, t('자세히'))),
      el('p', {}, text)), 'agent:' + text);
  }

  function cardRow(c, dl, box) {
    const dt = el('dt', { hidden: true }, icon('i-chat'), t('에이전트'));
    const dd = el('dd', { class: 'full agrow', hidden: true });
    dl.append(dt, dd);
    const node = typeof workNode === 'function' ? workNode(c) : c.node_id;
    api('/api/agents?card=' + encodeURIComponent(c.number)).then(r => {
      const v = r.view;
      const closed = CLOSED.has(c.state);
      if (!shows(v) || (closed && node == null)) return;
      dd.replaceChildren(...words(v.now));
      const busy = node != null && (running.has(node) || sendingNode === node);
      if (v.both && !closed && !busy) {
        const ctl = v.now.started ? beside(v, c.number, box) : picker(v, { number: c.number }, c.number);
        if (ctl) dd.append(ctl);
      }
      dt.hidden = false;
      dd.hidden = false;
    }).catch(() => {});
  }

  async function chat() {
    const line = $('agent-line');
    const node = chatNode;
    const my = ++seq;
    if (node == null) { line.hidden = true; return; }
    let v;
    try {
      v = (await api('/api/agents?node=' + encodeURIComponent(node))).view;
    } catch (e) {
      if (my === seq) line.hidden = true;
      return;
    }
    if (my !== seq || chatNode !== node) return;
    if (!shows(v)) { line.hidden = true; return; }
    const busy = running.has(node) || sendingNode === node;
    const parts = words(v.now);
    if (v.both && !v.now.started && !busy) parts.push(picker(v, { node_id: node }, null));
    line.replaceChildren(...parts);
    line.hidden = false;
  }

  async function setup() {
    const box = $('agents-setup');
    let v;
    try {
      v = (await api('/api/agents')).view;
    } catch (e) {
      box.hidden = true;
      return;
    }
    box.hidden = !v.both;
    if (!v.both) return;
    const co = v.company || {};
    const save = async next => {
      for (const x of box.querySelectorAll('select, input')) x.disabled = true;
      try {
        await post('/api/agents/company', next);
        toast(t('회사 설정을 바꿨습니다.'));
        if (currentCard != null) showCard(currentCard);
        chat();
      } catch (e) {
        failed(e);
      }
      setup();
    };
    const review = co.other_reviews !== false;
    const later = typeof onboarding !== 'undefined' && onboarding;
    const def = el('select', { id: 'ag-default', class: 'agpick', disabled: !v.can_set || null },
      el('option', { value: 'claude' }, 'Claude'), el('option', { value: 'codex' }, 'Codex'));
    def.value = co.default || 'claude';
    def.addEventListener('change', () => save({ default: def.value, other_reviews: review }));
    const sw = el('input', { type: 'checkbox', class: 'switch', id: 'ag-review', role: 'switch', disabled: !v.can_set || null, 'aria-checked': String(review) });
    sw.checked = review;
    sw.addEventListener('change', () => save({ default: co.default || null, other_reviews: sw.checked }));
    const gone = (v.agents || []).filter(a => a.absent).map(a => el('p', { class: 'warn' }, NAME[a.side] + ': ' + a.text));
    box.replaceChildren(
      el('h3', { id: 'h-agents' }, t('일하는 에이전트')),
      el('ul', { class: 'setup-list' },
        el('li', {}, el('div', { class: 'setup-head' }, el('label', { class: 'swlabel', for: 'ag-default' }, t('회사 기본값')), el('span', { class: 'swend' }, def)),
          el('p', { class: 'muted' }, t('역할에 정해 두지 않은 일은 이 에이전트가 합니다.')), ...gone),
        el('li', {}, el('div', { class: 'setup-head' }, el('label', { class: 'swlabel', for: 'ag-review' }, t('검토는 다른 에이전트가')), el('span', { class: 'swend' }, sw)),
          el('p', { class: 'muted' }, t('일한 쪽이 아닌 에이전트가 검토합니다. 검토할 수 없으면 같은 쪽이 하고 까닭을 보입니다.')),
          v.can_set ? null : el('p', { class: 'muted' }, later && !v.staff ? t('회사 지식을 만든 뒤 준비 점검에서 바꿀 수 있습니다.') : t('회사 설정은 승인하는 사람만 바꿉니다.')))));
  }

  return { cardRow, chat, setup };
})();
