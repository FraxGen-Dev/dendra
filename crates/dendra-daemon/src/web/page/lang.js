//

function t(s, v) {
  const tr = window.DENDRA_T && Object.prototype.hasOwnProperty.call(window.DENDRA_T, s) ? window.DENDRA_T[s] : s;
  if (!v) return tr;
  return tr.replace(/\{([\p{L}\p{N}_]+)\}(?:(['"’”」』)\]`>]*)(은\(는\)|는\(은\)|이\(가\)|을\(를\)|를\(을\)|과\(와\)|와\(과\)|\(으\)로|\(이\)))?/gu,
    (m, k, close, mark) => {
      if (!Object.prototype.hasOwnProperty.call(v, k) || v[k] == null) return m;
      const value = String(v[k]);
      return mark ? value + close + particle(value, mark) : value;
    });
}

function particle(value, mark) {
  const s = value.replace(/[^\p{L}\p{N}]+$/u, '');
  const last = s.slice(-1);
  let end = null;
  if (last >= '가' && last <= '힣') {
    const k = (last.charCodeAt(0) - 0xac00) % 28;
    end = k === 0 ? 0 : k === 8 ? 1 : 2;
  } else if (/[0-9]/.test(last)) {
    end = '178'.includes(last) ? 1 : '036'.includes(last) ? 2 : 0;
  } else if (/[A-Za-z]/.test(last)) {
    const word = /[A-Za-z]+$/.exec(s)[0];
    const spelled = word.length === 1 || word === word.toUpperCase();
    const c = last.toLowerCase();
    end = c === 'l' || (c === 'r' && spelled) ? 1 : c === 'm' || c === 'n' || (c === 'g' && !spelled && /n.$/i.test(word)) ? 2 : 0;
  }
  if (end === null) return mark;
  const pair = { '은(는)': ['은', '는'], '는(은)': ['은', '는'], '이(가)': ['이', '가'], '을(를)': ['을', '를'], '를(을)': ['을', '를'],
    '과(와)': ['과', '와'], '와(과)': ['과', '와'], '(으)로': ['으로', '로'], '(이)': ['이', ''] }[mark];
  const has = end === 2 || (end === 1 && mark !== '(으)로');
  return pair[has ? 0 : 1];
}

const LOCALE = window.DENDRA_LANG === 'en' ? 'en-US' : 'ko-KR';

const LANGS = [['en', 'English'], ['ko', '한국어']];

function langPicker(labelId) {
  const seg = document.createElement('div');
  seg.className = 'seg langpick';
  seg.setAttribute('role', 'radiogroup');
  if (labelId) seg.setAttribute('aria-labelledby', labelId);
  for (const [code, name] of LANGS) {
    const on = window.DENDRA_LANG === code;
    const b = document.createElement('button');
    b.type = 'button';
    b.setAttribute('role', 'radio');
    b.setAttribute('aria-checked', String(on));
    b.setAttribute('lang', code);
    b.textContent = name;
    b.addEventListener('click', async () => {
      if (window.DENDRA_LANG === code) return;
      for (const x of seg.children) x.disabled = true;
      try {
        const v = await post('/api/lang', { lang: code });
        if (v.lang !== code) {
          if (typeof toast === 'function') toast(t('저장했습니다. 이 Dendra는 환경 변수(DENDRA_LANG)로 말을 정해 다시 켜야 바뀝니다.'), true);
          for (const x of seg.children) x.disabled = false;
          return;
        }
        location.reload();
      } catch (e) {
        for (const x of seg.children) x.disabled = false;
        if (typeof toast === 'function') toast(e.message, true);
      }
    });
    seg.append(b);
  }
  return seg;
}
