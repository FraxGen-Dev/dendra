use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::done::{self, Finished};
use super::facts::{self, Fact};
use super::pick;

const ITEMS_MAX: usize = 20;
const TEXT_MAX: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Fact,
    Tried,
    Done,
    Decision,
    Howto,
    Rule,
    Left,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub kind: Kind,
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
}

pub struct Known<'a> {
    pub facts: &'a str,
    pub tried: &'a str,
    pub finished: &'a [Finished],
    pub given: &'a [u32],
    pub said: &'a [String],
    pub other: &'a [(Kind, Fact, String)],
    pub rules: &'a [(String, String)],
}

struct Flat {
    s: String,
    brk: Vec<bool>,
}

fn amounts(text: &str) -> String {
    const UNITS: [(&str, u64); 6] = [
        ("억", 100_000_000),
        ("천만", 10_000_000),
        ("백만", 1_000_000),
        ("십만", 100_000),
        ("만", 10_000),
        ("천", 1_000),
    ];
    let c: Vec<char> = text.chars().collect();
    let digit = |i: usize| c.get(i).is_some_and(char::is_ascii_digit);
    let number = |mut i: usize| -> (String, usize) {
        let mut n = String::new();
        while digit(i) || (matches!(c.get(i), Some(',' | '.')) && digit(i + 1) && !n.is_empty()) {
            if c[i] != ',' {
                n.push(c[i]);
            }
            i += 1;
        }
        (n, i)
    };
    let starts = |i: usize, w: &str| w.chars().enumerate().all(|(k, x)| c.get(i + k) == Some(&x));
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < c.len() {
        if !digit(i) {
            out.push(c[i]);
            i += 1;
            continue;
        }
        let from = i;
        let mut sum = 0f64;
        let mut end = i;
        let mut below = u64::MAX;
        let mut at = i;
        loop {
            let (n, after) = number(at);
            let after = after + usize::from(c.get(after) == Some(&' '));
            let Some((unit, value)) = UNITS.iter().find(|(u, v)| *v < below && starts(after, u))
            else {
                if below == 10_000 && !n.is_empty() && c.get(number(at).1) == Some(&'원') {
                    sum += n.parse::<f64>().unwrap_or(0.0);
                    end = number(at).1;
                }
                break;
            };
            let past = after + unit.chars().count();
            if *value == 1_000
                && !matches!(
                    c.get(past + usize::from(c.get(past) == Some(&' '))),
                    Some('원' | '명')
                )
            {
                break;
            }
            sum += n.parse::<f64>().unwrap_or(0.0) * *value as f64;
            below = *value;
            end = past;
            at = past + usize::from(c.get(past) == Some(&' '));
            if !digit(at) {
                break;
            }
        }
        if end > from && sum > 0.0 && sum < 1e15 {
            out.push_str(&format!("{}", sum.round() as u64));
            if c.get(end) == Some(&' ') && c.get(end + 1) == Some(&'원') {
                end += 1;
            }
            i = end;
        } else {
            let after = number(from).1;
            out.extend(&c[from..after]);
            i = after;
        }
    }
    out
}

fn flat(text: &str) -> Flat {
    flat_as_written(&amounts(text))
}

fn flat_as_written(text: &str) -> Flat {
    let mut s = String::with_capacity(text.len());
    let mut brk = Vec::with_capacity(text.len() + 1);
    let mut gap = true;
    let mut chars = text.chars().peekable();
    let mut last_digit = false;
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            gap = true;
            continue;
        }
        if matches!(
            c,
            '*' | '`' | '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}'
        ) {
            continue;
        }
        if c == ',' && last_digit && !gap && chars.peek().is_some_and(char::is_ascii_digit) {
            continue;
        }
        let c = match c {
            '～' | '〜' | '∼' => '~',
            '–' | '—' | '−' => '-',
            '：' => ':',
            '％' => '%',
            c => c,
        };
        last_digit = c.is_ascii_digit();
        for low in c.to_lowercase() {
            brk.resize(s.len(), false);
            brk.push(gap);
            gap = false;
            s.push(low);
        }
    }
    brk.resize(s.len(), false);
    brk.push(true);
    Flat { s, brk }
}

fn hangul(c: char) -> bool {
    matches!(c, '가'..='힣' | 'ㄱ'..='ㅣ')
}

const UNIT_TAILS: [(char, char); 6] = [
    ('개', '월'),
    ('시', '간'),
    ('일', '차'),
    ('일', '째'),
    ('주', '차'),
    ('번', '째'),
];

fn bordered(h: &Flat, at: usize, end: usize) -> bool {
    let found = &h.s[at..end];
    let (Some(first), Some(last)) = (found.chars().next(), found.chars().next_back()) else {
        return false;
    };
    if !h.brk[at] {
        let mut before = h.s[..at].chars().rev();
        if let Some(p) = before.next() {
            let mut number_before = || before.next().is_some_and(|x| x.is_ascii_digit());
            let bad = if first.is_ascii_digit() {
                p.is_ascii_alphanumeric() || (matches!(p, '.' | ':' | '/' | '-') && number_before())
            } else if first.is_ascii_alphabetic() {
                p.is_ascii_alphanumeric()
            } else if hangul(first) {
                p.is_alphanumeric()
            } else {
                false
            };
            if bad {
                return false;
            }
        }
    }
    let mut after = h.s[end..].chars();
    let Some(n) = after.next() else {
        return true;
    };
    if h.brk[end] {
        return !(last.is_ascii_digit() && matches!(n, '만' | '억' | '조'));
    }
    if last.is_ascii_digit() {
        !(n.is_ascii_alphanumeric()
            || matches!(n, '만' | '억' | '천' | '조')
            || (matches!(n, '.' | ':' | '/' | '-')
                && after.next().is_some_and(|x| x.is_ascii_digit())))
    } else if last.is_ascii_alphabetic() {
        !n.is_ascii_alphanumeric()
    } else if last == '%' {
        n != 'p'
    } else {
        !UNIT_TAILS.contains(&(last, n))
    }
}

fn holds(h: &Flat, needle: &str) -> bool {
    !needle.is_empty()
        && h.s
            .match_indices(needle)
            .any(|(at, m)| bordered(h, at, at + m.len()))
}

fn without_parens(s: &str) -> String {
    let mut depth = 0u32;
    s.chars()
        .filter(|c| match c {
            '(' | '（' => {
                depth += 1;
                false
            }
            ')' | '）' if depth > 0 => {
                depth -= 1;
                false
            }
            _ => depth == 0,
        })
        .collect()
}

fn forms(value: &str) -> Vec<String> {
    let whole = flat(value.trim().trim_end_matches('.')).s;
    let mut out = vec![whole];
    let v = value.trim().trim_end_matches('.');
    if v.ends_with([')', '）'])
        && let Some(at) = v.rfind(['(', '（'])
    {
        let head = flat(v[..at].trim()).s;
        if !head.is_empty() {
            out.push(head);
        }
    }
    let bare: Vec<String> = out
        .iter()
        .filter_map(|f| f.strip_suffix('원'))
        .filter(|f| f.len() >= 5 && f.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_string)
        .collect();
    out.extend(bare);
    out
}

fn distinct(v: &str) -> bool {
    let digits: Vec<char> = v.chars().filter(char::is_ascii_digit).collect();
    let chars = v.chars().count();
    let nonzero = digits.iter().filter(|c| **c != '0').count();
    let year = digits.len() == 4 && (v.starts_with("20") || v.starts_with("19"));
    v.contains('@')
        || v.contains("://")
        || v.contains("www.")
        || digits.len() >= 7
        || chars >= 12
        || (digits.len() >= 4 && nonzero >= 2 && !year)
}

const GENERIC: [&str; 24] = [
    "가격",
    "값",
    "기한",
    "기간",
    "시간",
    "번호",
    "날짜",
    "목표",
    "정책",
    "안내",
    "레벨",
    "비율",
    "요금",
    "price",
    "time",
    "number",
    "date",
    "target",
    "goal",
    "fee",
    "limit",
    "실험",
    "시스템",
    "금액",
];

fn name_words(name: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for w in pick::runs(&without_parens(name)) {
        let terms = pick::terms_of(&w);
        if !terms.is_empty() && !out.iter().any(|x| x.0 == w) {
            out.push((w, terms));
        }
    }
    out
}

struct Seg {
    flat: Flat,
    words: Vec<String>,
    joined: String,
}

fn segments(answer: &str) -> Vec<Seg> {
    let mut out = Vec::new();
    for line in answer.lines() {
        for s in done::sentences(line) {
            if s.is_empty() {
                continue;
            }
            let words: Vec<String> = pick::runs(s).collect();
            out.push(Seg {
                flat: flat(s),
                joined: words.concat(),
                words,
            });
        }
    }
    out
}

fn has_word(seg: &Seg, terms: &[String]) -> bool {
    let hit = terms
        .iter()
        .filter(|t| {
            if t.is_ascii() {
                seg.words.iter().any(|w| {
                    w == *t
                        || (t.len() >= 3
                            && !t.bytes().all(|b| b.is_ascii_digit())
                            && w.starts_with(t.as_str()))
                })
            } else {
                seg.joined.contains(t.as_str())
            }
        })
        .count();
    hit * 2 >= terms.len() && hit > 0
}

fn named(seg: &Seg, words: &[(String, Vec<String>)], shared: &BTreeSet<String>) -> Option<usize> {
    let plain: Vec<_> = words
        .iter()
        .filter(|w| !GENERIC.contains(&w.0.as_str()))
        .collect();
    let own: Vec<_> = plain
        .iter()
        .copied()
        .filter(|w| !shared.contains(&w.0))
        .collect();
    let need: Vec<&(String, Vec<String>)> = if !own.is_empty() {
        own
    } else if !plain.is_empty() {
        plain
    } else {
        words.iter().collect()
    };
    if need.is_empty() {
        return None;
    }
    let hit = need.iter().filter(|w| has_word(seg, &w.1)).count();
    if hit == 0 || hit * 2 < need.len() {
        return None;
    }
    Some(words.iter().filter(|w| has_word(seg, &w.1)).count())
}

fn numbers(text: &str) -> Vec<String> {
    let h = flat_as_written(&without_dates(text));
    let c: Vec<(usize, char)> = h.s.char_indices().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if !c[i].1.is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        let mut dots = 0;
        while i < c.len()
            && (c[i].1.is_ascii_digit()
                || (c[i].1 == '.' && c.get(i + 1).is_some_and(|x| x.1.is_ascii_digit())))
        {
            dots += u32::from(c[i].1 == '.');
            i += 1;
        }
        let named = !h.brk[c[start].0] && start > 0 && c[start - 1].1.is_ascii_alphabetic();
        let digits = c[start..i].iter().filter(|x| x.1.is_ascii_digit()).count();
        let mut end = i;
        let unit = c.get(i).map(|x| x.1).filter(|_| {
            c.get(i).is_some_and(|x| !h.brk[x.0]) || c.get(i).is_some_and(|x| x.1 == '%')
        });
        match unit {
            Some('%') => {
                end += 1;
                if c.get(end).is_some_and(|x| x.1 == 'p') {
                    end += 1;
                }
            }
            Some('원' | '명' | '건' | '개' | '일' | '판' | '점') => end += 1,
            _ => {}
        }
        i = i.max(end);
        if named || dots > 1 {
            continue;
        }
        let from = c[start].0;
        let to = c.get(end).map_or(h.s.len(), |x| x.0);
        let token = h.s[from..to].to_string();
        if (dots == 1 || digits >= 2 || token.contains('%'))
            && !matches!(token.as_str(), "100%" | "100")
        {
            out.push(token);
        }
    }
    out.dedup();
    out
}

fn without_dates(text: &str) -> String {
    text.split_inclusive(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ',' | '~'))
        .filter(|w| {
            let core = w.trim_matches(|c: char| !c.is_ascii_digit());
            let parts: Vec<&str> = core.split(['-', '/']).collect();
            let date = parts.len() >= 2
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
            let year = core.len() == 4 && core.starts_with("20") && w.contains('년');
            !(date || year)
        })
        .collect()
}

fn mentions(h: &Flat, n: u32) -> bool {
    if n < 100 && h.s.contains(&format!("({n:03})")) {
        return true;
    }
    if listed(&h.s).contains(&n) {
        return true;
    }
    let plain = n.to_string();
    let padded = format!("{n:03}");
    let mut forms = vec![padded];
    if !forms.contains(&plain) {
        forms.push(plain);
    }
    let after_ok = |end: usize| {
        h.s[end..].chars().next().is_none_or(|x| {
            !(x.is_ascii_alphanumeric()
                || matches!(
                    x,
                    '개' | '장' | '매' | '만' | '원' | '천' | '억' | '%' | '종' | '건' | '명' | '.'
                ) && !(x == '.'
                    && !h.s[end + 1..]
                        .chars()
                        .next()
                        .is_some_and(|y| y.is_ascii_digit())))
        })
    };
    for num in &forms {
        for head in ["카드", "카드#", "card", "card#"] {
            let needle = format!("{head}{num}");
            for (at, m) in h.s.match_indices(&needle) {
                let start_ok = h.brk[at]
                    || h.s[..at]
                        .chars()
                        .next_back()
                        .is_none_or(|p| !p.is_alphanumeric());
                let other = [
                    "신용",
                    "체크",
                    "교통",
                    "선불",
                    "적립",
                    "기프트",
                    "gift",
                    "credit",
                    "sim",
                ]
                .iter()
                .any(|w| h.s[..at].ends_with(w));
                if start_ok && !other && after_ok(at + m.len()) {
                    return true;
                }
            }
        }
        let needle = format!("{num}번카드");
        if h.s.match_indices(&needle).any(|(at, _)| {
            h.brk[at]
                || h.s[..at]
                    .chars()
                    .next_back()
                    .is_none_or(|p| !p.is_ascii_digit())
        }) {
            return true;
        }
    }
    false
}

fn headed(h: &Flat, n: u32) -> bool {
    n < 100 && h.s.contains(&format!("({n:03},"))
}

fn listed(s: &str) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    for head in ["카드", "cards"] {
        for (at, m) in s.match_indices(head) {
            let mut rest = &s[at + m.len()..];
            let mut found = Vec::new();
            loop {
                let len = rest.bytes().take_while(u8::is_ascii_digit).count();
                if len != 3 {
                    break;
                }
                found.extend(rest[..3].parse::<u32>().ok());
                rest = &rest[3..];
                let Some(next) = [",", "·", "/", "와", "과", "및", "and", "&"]
                    .iter()
                    .find_map(|j| rest.strip_prefix(j))
                else {
                    break;
                };
                rest = next;
            }
            if found.len() >= 2 {
                out.extend(found);
            }
        }
    }
    out
}

fn phrases(result: &str) -> Vec<String> {
    let w: Vec<&str> = result.split_whitespace().collect();
    w.windows(3)
        .map(|x| {
            flat(&x.join(" "))
                .s
                .trim_end_matches(['.', ',', ')'])
                .to_string()
        })
        .filter(|p| p.chars().count() >= 10)
        .collect()
}

fn visible(answer: &str) -> String {
    let mut out = String::new();
    let mut rest = answer;
    while let Some(at) = rest.find("<!--") {
        out.push_str(&rest[..at]);
        match rest[at..].find("-->") {
            Some(end) => rest = &rest[at + end + 3..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out.chars().take(TEXT_MAX).collect()
}

fn title_words(title: &str) -> Vec<(String, Vec<String>)> {
    let mut words = name_words(title);
    words.retain(|w| !GENERIC.contains(&w.0.as_str()) && !w.0.bytes().all(|b| b.is_ascii_digit()));
    words
}

fn titled(s: &Seg, title: &[(String, Vec<String>)]) -> bool {
    let need = title.len().min(2);
    need > 0 && title.iter().filter(|w| has_word(s, &w.1)).count() >= need
}

pub fn may_name(answer: &str) -> impl Fn(u32, &str) -> bool {
    let answer = visible(answer);
    let whole = flat(&answer);
    let segs = segments(&answer);
    move |number, title| {
        let title = title_words(title);
        segs.iter().any(|s| titled(s, &title)) || mentions(&whole, number) || headed(&whole, number)
    }
}

const QUOTE_NAME: usize = 10;
const QUOTE_RUN: usize = 8;

fn bare_words<'a>(words: impl Iterator<Item = &'a str>) -> String {
    const JOSA: [(&str, usize); 16] = [
        ("에서", 1),
        ("으로", 1),
        ("까지", 1),
        ("부터", 1),
        ("은", 1),
        ("는", 1),
        ("을", 1),
        ("를", 1),
        ("에", 1),
        ("의", 2),
        ("이", 2),
        ("가", 2),
        ("도", 2),
        ("로", 2),
        ("와", 2),
        ("과", 2),
    ];
    words
        .map(|w| {
            JOSA.iter()
                .find_map(|(j, min)| w.strip_suffix(j).filter(|s| s.chars().count() >= *min))
                .unwrap_or(w)
        })
        .collect()
}

fn pieces(name: &str) -> Vec<String> {
    let words: Vec<String> = pick::runs(&without_parens(name)).collect();
    if words.iter().map(|w| w.chars().count()).sum::<usize>() < QUOTE_NAME {
        return Vec::new();
    }
    let name: Vec<char> = bare_words(words.iter().map(String::as_str))
        .chars()
        .collect();
    let need = (name.len() * 4).div_ceil(5).max(QUOTE_RUN);
    name.windows(need).map(|w| w.iter().collect()).collect()
}

fn quoted(seg: &str, name: &str) -> bool {
    pieces(name).iter().any(|p| seg.contains(p.as_str()))
}

#[derive(Debug, PartialEq)]
struct Value {
    needle: String,
    half: Option<&'static str>,
}

const WEEKDAYS: [&str; 7] = [
    "월요일",
    "화요일",
    "수요일",
    "목요일",
    "금요일",
    "토요일",
    "일요일",
];
const HALVES: [&str; 2] = ["오전", "오후"];
const UNITS: [&str; 24] = [
    "개월", "시간", "%p", "px", "ms", "%", "일", "개", "시", "분", "초", "주", "년", "원", "명",
    "건", "번", "곳", "자", "줄", "점", "판", "회", "배",
];

fn values(sentence: &str) -> Vec<Value> {
    let h = flat(&without_dates(sentence));
    let s = h.s.as_str();
    let mut out: Vec<Value> = Vec::new();
    let mut add = |needle: &str, half: Option<&'static str>| {
        let v = Value {
            needle: needle.to_string(),
            half,
        };
        if !out.contains(&v) {
            out.push(v);
        }
    };
    for day in WEEKDAYS {
        if s.contains(day) {
            add(day, None);
        }
    }
    let b = s.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let mut i = 0;
    while i < b.len() {
        if !digit(i) {
            i += 1;
            continue;
        }
        let from = i;
        while digit(i) || (b.get(i) == Some(&b'.') && digit(i + 1)) {
            i += 1;
        }
        let number = &s[from..i];
        let before = &s[..from];
        if (!h.brk[from] && before.ends_with(|c: char| c.is_ascii_alphabetic()))
            || before.ends_with(['월', ':', '.'])
        {
            continue;
        }
        let half = HALVES.into_iter().find(|w| before.ends_with(w));
        if b.get(i) == Some(&b':') && digit(i + 1) && digit(i + 2) {
            add(&s[from..i + 3], half);
            i += 3;
            continue;
        }
        let unit = (i == b.len() || !h.brk[i])
            .then(|| UNITS.into_iter().find(|u| s[i..].starts_with(u)))
            .flatten();
        let end = i + unit.map_or(0, str::len);
        let digits = number.bytes().filter(u8::is_ascii_digit).count();
        let decimal = number.contains('.');
        let counts = match unit {
            Some("%" | "%p") => number != "100",
            Some("시") => half.is_some() || digits >= 2,
            Some("년") => digits == 2,
            Some(_) => digits >= 2 || decimal,
            None => (digits >= 3 || decimal) && !(digits == 4 && number.starts_with("20")),
        };
        if counts {
            add(&s[from..end], half.filter(|_| unit == Some("시")));
        }
        i = i.max(end);
    }
    out
}

fn has_value(h: &Flat, v: &Value) -> bool {
    h.s.match_indices(&v.needle).any(|(at, m)| {
        let end = at + m.len();
        let before = &h.s[..at];
        bordered(h, at, end)
            && !(m.ends_with('일') && before.ends_with('월'))
            && !HALVES
                .iter()
                .any(|w| v.half.is_some_and(|x| x != *w) && before.ends_with(w))
            && !(m.ends_with('시')
                && h.s[end..].starts_with(|c: char| c.is_ascii_digit() || c == '반'))
    })
}

fn stem(word: &str) -> &str {
    const LONG: [&str; 22] = [
        "에서는",
        "으로는",
        "에게는",
        "하여야",
        "입니다",
        "합니다",
        "에서",
        "에게",
        "으로",
        "까지",
        "부터",
        "마다",
        "에는",
        "이다",
        "하고",
        "하며",
        "하지",
        "하는",
        "한다",
        "하다",
        "해야",
        "해서",
    ];
    const SHORT: [&str; 14] = [
        "은", "는", "이", "가", "을", "를", "에", "의", "로", "와", "과", "도", "만", "씩",
    ];
    if let Some(s) = LONG.iter().find_map(|j| word.strip_suffix(j))
        && !s.is_empty()
    {
        return s;
    }
    SHORT
        .iter()
        .find_map(|j| word.strip_suffix(j))
        .filter(|s| s.chars().count() >= 2)
        .unwrap_or(word)
}

const RULE_DULL: [&str; 40] = [
    "한다",
    "낸다",
    "단다",
    "받는다",
    "둔다",
    "본다",
    "쓴다",
    "있다",
    "없다",
    "않는다",
    "않고",
    "안에",
    "동안",
    "이상",
    "이하",
    "이내",
    "아래",
    "넘게",
    "넘는",
    "먼저",
    "반드시",
    "무조건",
    "모두",
    "것은",
    "하지",
    "해야",
    "때는",
    "경우",
    "위해",
    "대한",
    "그리고",
    "또는",
    "오전",
    "오후",
    "the",
    "and",
    "for",
    "with",
    "be",
    "is",
];

fn rule_words(sentence: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in pick::runs(sentence) {
        if w.bytes().any(|b| b.is_ascii_digit()) || WEEKDAYS.iter().any(|d| w.starts_with(d)) {
            continue;
        }
        let s = stem(&w);
        if RULE_DULL.contains(&w.as_str()) || RULE_DULL.contains(&s) || out.iter().any(|x| x == s) {
            continue;
        }
        out.push(s.to_string());
    }
    out
}

fn worded(seg: &Seg, words: &[String]) -> bool {
    let (mut hit, mut long) = (0, 0);
    for w in words {
        let one = w.chars().count() == 1;
        if seg.words.iter().any(|x| {
            if one {
                x == w || stem(x) == w
            } else {
                x.starts_with(w.as_str())
            }
        }) {
            hit += 1;
            long += usize::from(!one);
        }
    }
    long >= 1 && hit >= 2 && hit * 100 >= words.len() * RULE_SHARE
}

const RULE_SHARE: usize = 40;

fn ruled(
    rules: &[(String, String)],
    whole: &Flat,
    segs: &[Seg],
    told: impl Fn(&Value) -> bool,
    plain: &str,
    heard: &str,
) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for (line, path) in rules {
        let hit = done::sentences(line).any(|sentence| {
            let found: Vec<Value> = values(sentence)
                .into_iter()
                .filter(|v| whole.s.contains(&v.needle) && !told(v))
                .collect();
            if found.is_empty() {
                return false;
            }
            let words = rule_words(sentence);
            segs.iter()
                .any(|s| found.iter().any(|v| has_value(&s.flat, v)) && worded(s, &words))
        });
        let copied = || {
            let pieces = pieces(line);
            let has = |all: &str| pieces.iter().any(|p| all.contains(p.as_str()));
            has(plain) && !has(heard)
        };
        if (hit || copied()) && !out.iter().any(|x| x.text == *line) {
            out.push(Item {
                kind: Kind::Rule,
                text: line.clone(),
                line: line.clone(),
                card: None,
                path: path.clone(),
            });
        }
    }
    out
}

pub fn used(answer: &str, k: &Known<'_>) -> Vec<Item> {
    let answer = visible(answer);
    let whole = flat(&answer);
    if whole.s.is_empty() {
        return Vec::new();
    }
    let segs = segments(&answer);
    let said: Vec<Flat> = k
        .said
        .iter()
        .map(|s| flat(&s.chars().take(TEXT_MAX).collect::<String>()))
        .collect();
    let told = |needle: &str| said.iter().any(|s| holds(s, needle));

    let book = facts::parse(k.facts);
    let tried = facts::parse(k.tried);
    let mut count: BTreeMap<String, u32> = BTreeMap::new();
    for f in book.iter().chain(&tried) {
        for (w, _) in name_words(&f.name) {
            *count.entry(w).or_default() += 1;
        }
    }
    let shared: BTreeSet<String> = count.into_iter().filter(|x| x.1 > 1).map(|x| x.0).collect();

    let mut out = Vec::new();
    let mut by_value: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (i, f) in book.iter().enumerate() {
        for v in forms(&f.value) {
            if v.chars().count() < 2 && !v.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if !whole.s.contains(&v) || told(&v) {
                continue;
            }
            let written = flat_as_written(&f.value).s;
            let lead: String = written.chars().take_while(char::is_ascii_digit).collect();
            if lead.len() >= 3
                && written[lead.len()..].starts_with(['만', '억', '천'])
                && told(&lead)
            {
                continue;
            }
            let strong = distinct(&v) && distinct(&flat_as_written(&f.value).s);
            let words = name_words(&f.name);
            let best = segs
                .iter()
                .filter(|s| holds(&s.flat, &v))
                .filter_map(|s| match named(s, &words, &shared) {
                    Some(n) => Some(n + 1),
                    None => strong.then_some(0),
                })
                .max();
            if let Some(score) = best {
                let slot = by_value.entry(v).or_insert((score, i));
                if score > slot.0 {
                    *slot = (score, i);
                }
                break;
            }
        }
    }
    let mut picked: Vec<usize> = by_value.values().map(|x| x.1).collect();
    picked.sort_unstable();
    picked.dedup();
    out.extend(picked.into_iter().map(|i| item(Kind::Fact, &book[i])));

    let plain: Vec<String> = segs
        .iter()
        .map(|s| bare_words(s.words.iter().map(String::as_str)))
        .collect();
    let heard: Vec<String> = k
        .said
        .iter()
        .map(|s| {
            let s: String = s.chars().take(TEXT_MAX).collect();
            let words: Vec<String> = pick::runs(&s).collect();
            bare_words(words.iter().map(String::as_str))
        })
        .collect();
    let lines = tried.iter().map(|f| (Kind::Tried, f, "")).chain(
        k.other
            .iter()
            .map(|(kind, f, path)| (*kind, f, path.as_str())),
    );
    for (kind, f, path) in lines {
        let words = name_words(&f.name);
        let copied =
            plain.iter().any(|s| quoted(s, &f.name)) && !heard.iter().any(|s| quoted(s, &f.name));
        let hit = numbers(&f.value)
            .iter()
            .filter(|n| whole.s.contains(n.as_str()) && !told(n))
            .any(|n| {
                segs.iter()
                    .any(|s| holds(&s.flat, n) && named(s, &words, &shared).is_some())
            });
        if hit || copied {
            out.push(Item {
                path: path.to_string(),
                ..item(kind, f)
            });
        }
    }

    out.extend(ruled(
        k.rules,
        &whole,
        &segs,
        |v| said.iter().any(|s| has_value(s, v)),
        &plain.join("\n"),
        &heard.join("\n"),
    ));

    let booked: Vec<Flat> = book.iter().map(|f| flat(&f.value)).collect();
    for f in k.finished {
        let listed = |h: &Flat| {
            mentions(h, f.number) || (k.given.contains(&f.number) && headed(h, f.number))
        };
        let number = listed(&whole) && !said.iter().any(listed);
        let result = f.result.as_deref().unwrap_or_default();
        let by_result = !number && !result.is_empty() && {
            let title = title_words(&f.title);
            numbers(result)
                .into_iter()
                .filter(|n| n.contains('.') || n.chars().filter(char::is_ascii_digit).count() >= 3)
                .chain(phrases(result))
                .filter(|n| whole.s.contains(n.as_str()) && !told(n))
                .filter(|n| !booked.iter().any(|b| holds(b, n)))
                .any(|n| segs.iter().any(|s| holds(&s.flat, &n) && titled(s, &title)))
        };
        if number || by_result {
            let mut text = format!("{:03} {}", f.number, done::clean(&f.title, 60));
            if !result.is_empty() {
                text.push_str(": ");
                text.push_str(&done::clean(result, done::RESULT_MAX));
            }
            out.push(Item {
                kind: Kind::Done,
                text,
                line: String::new(),
                card: Some(f.number),
                path: String::new(),
            });
        }
    }
    out.truncate(ITEMS_MAX);
    out
}

fn item(kind: Kind, f: &Fact) -> Item {
    let line: String = f.line().chars().filter(|c| !c.is_control()).collect();
    Item {
        kind,
        text: line.clone(),
        line,
        card: None,
        path: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(facts: &str, tried: &str, said: &[&str], answer: &str) -> Vec<String> {
        let said: Vec<String> = said.iter().map(|s| s.to_string()).collect();
        used(
            answer,
            &Known {
                facts,
                tried,
                finished: &[],
                said: &said,
                given: &[],
                other: &[],
                rules: &[],
            },
        )
        .into_iter()
        .map(|i| i.text)
        .collect()
    }

    fn one(facts: &str, answer: &str) -> usize {
        run(facts, "", &[], answer).len()
    }

    #[test]
    fn 값은_토막_경계에서만_센다() {
        let f = "- 환불 기한: 7일\n";
        assert_eq!(one(f, "환불 기한은 7일입니다."), 1);
        assert_eq!(one(f, "환불은 **7일** 안에 됩니다."), 1);
        for no in [
            "환불 기한은 17일입니다.",
            "환불 기한은 2.7일입니다.",
            "환불 기한은 7일째부터 따집니다.",
            "교환 기한은 7일입니다.",
            "7일 뒤에 봅니다.",
        ] {
            assert_eq!(one(f, no), 0, "{no}");
        }
        let f = "- 코인 묶음: 100원\n";
        assert_eq!(one(f, "코인 묶음은 1100원"), 0);
        assert_eq!(one(f, "코인 묶음은 100원"), 1);
    }

    #[test]
    fn 쉼표_띄어쓰기_대소문자를_넘어_센다() {
        let f = "- 광고 제거 가격: 3900원\n- 영업시간: 평일 9시~18시\n- 문의: Help@Example.com\n- 전화: 02-123-4567\n";
        let got = run(
            f,
            "",
            &[],
            "광고 제거는 3,900 원입니다. 영업시간은 평일 9시 ~ 18시, help@example.com 또는 02-123-4567로 주세요.",
        );
        assert_eq!(got.len(), 4, "{got:?}");
        assert_eq!(one(f, "값은 13,900원, 번호는 102-123-4567"), 0);
        assert_eq!(one(f, "3900만원 · 02-123-45678"), 0);
    }

    #[test]
    fn 퍼센트와_날짜_꼴() {
        let f = "- 블록 밀기 D1 목표: 38%\n- 블록 밀기 D7 목표: 14%\n- 점검일: 2026-03-05\n";
        assert_eq!(
            run(f, "", &[], "D7 목표 14%에 못 미칩니다."),
            ["블록 밀기 D7 목표: 14%"]
        );
        assert_eq!(one(f, "블록 밀기 D1은 14%였습니다."), 0);
        assert_eq!(one(f, "D7 목표는 114%"), 0);
        assert_eq!(one(f, "D7 값이 14%p 올랐습니다."), 0);
        assert_eq!(one(f, "2026-03-05에 점검일을 둡니다."), 1);
    }

    #[test]
    fn 사람이_말한_값은_세지_않는다() {
        let f = "- 광고 제거 가격: 3900원\n";
        let a = "광고 제거는 3,900원입니다.";
        assert_eq!(run(f, "", &["가격은 3900원이야"], a).len(), 0);
        assert_eq!(run(f, "", &["표:\n광고 제거 | 3,900원"], a).len(), 0);
        assert_eq!(run(f, "", &["13900원 이야기"], a).len(), 1);
    }

    #[test]
    fn 긴_이름을_그대로_옮기면_수치가_없어도_센다() {
        let t = "- 매출이 한 곳에 몰린 데 투자: 날렸다\n- 출석 보상: 뺐다\n";
        for yes in [
            "해 본 일: \"매출이 한 곳에 몰린 데 투자\"는 날렸다. 이번 건도 같은 유형이다.",
            "**먼저, 지난 결과:** 매출이 한 곳에 몰린 데 투자했다가 날린 적이 있습니다.",
            "전에 매출 한 곳에 몰린 데 투자: 날렸다는 기록이 있습니다.",
        ] {
            assert_eq!(run("", t, &[], yes).len(), 1, "{yes}");
        }
        for no in [
            "매출이 한 곳(72%)에 몰렸던 한울피킹은 3억을 날렸습니다.",
            "매출이 한 곳에 몰린 데 넣었다가 날렸습니다.",
            "출석 보상은 다시 넣지 않습니다.",
        ] {
            assert_eq!(run("", t, &[], no).len(), 0, "{no}");
        }
        assert_eq!(
            run(
                "",
                t,
                &["예전에 매출 한 곳에 몰린 데 투자했다가 날렸잖아"],
                "매출이 한 곳에 몰린 데 투자는 날렸습니다."
            )
            .len(),
            0
        );
    }

    #[test]
    fn 해_본_일은_수치와_이름이_함께_있어야_한다() {
        let t = "- 하트(에너지) 시스템 (2026-07): D7 13.1% → 9.8%. 뺐다.\n- 출석 보상 7일 (2026-09): D7 12.4% → 12.6% (차이 없음)\n";
        assert_eq!(
            run(
                "",
                t,
                &[],
                "지난번 출석 보상은 D7이 12.4%에서 12.6%로 차이가 없었습니다."
            )
            .len(),
            1
        );
        assert_eq!(
            run("", t, &[], "하트를 넣으면 D7이 9.8%로 떨어졌습니다.").len(),
            1
        );
        assert_eq!(run("", t, &[], "이번 D7은 9.8%입니다.").len(), 0);
        assert_eq!(
            run("", t, &[], "하트 시스템은 다시 넣지 맙시다. 2026-07").len(),
            0
        );
        assert_eq!(
            run("", t, &["하트는 9.8%였어"], "하트를 넣으면 9.8%였습니다.").len(),
            0
        );
    }

    fn card(number: u32, title: &str, result: &str) -> Finished {
        Finished {
            number,
            title: title.into(),
            result: Some(result.into()),
            date: "2026-12-01".into(),
            ..Default::default()
        }
    }

    #[test]
    fn 끝낸_일은_번호나_결과와_제목() {
        let cards = [
            card(
                12,
                "결과창이 안 뜨는 버그 고치기",
                "결과창 멈춤을 고침(시험 312건 통과)",
            ),
            card(3, "업데이트 노트", "농담으로 시작하는 노트를 씀"),
        ];
        let go = |said: &[&str], answer: &str| -> Vec<u32> {
            let said: Vec<String> = said.iter().map(|s| s.to_string()).collect();
            used(
                answer,
                &Known {
                    facts: "",
                    tried: "",
                    finished: &cards,
                    said: &said,
                    given: &[],
                    other: &[],
                    rules: &[],
                },
            )
            .into_iter()
            .filter_map(|i| i.card)
            .inspect(|n| {
                let c = cards.iter().find(|c| c.number == *n).unwrap();
                assert!(may_name(answer)(c.number, &c.title), "{answer}");
            })
            .collect()
        };
        assert!(!may_name("환불은 7일입니다.")(
            12,
            "결과창이 안 뜨는 버그 고치기"
        ));
        assert_eq!(go(&[], "카드 012에서 고쳤습니다."), [12]);
        assert_eq!(go(&[], "It was fixed in card 12."), [12]);
        assert_eq!(go(&[], "3번 카드처럼 씁니다."), [3]);
        assert_eq!(go(&[], "결과창 버그는 시험 312건 통과로 닫았습니다."), [12]);
        assert_eq!(
            go(&["카드 012 알려줘"], "카드 012는 끝났습니다."),
            [0u32; 0]
        );
        for no in [
            "신용카드 12개월 할부",
            "신용 카드 3개월",
            "카드 3장을 받습니다.",
            "카드 120을 보세요.",
            "312건의 리뷰",
            "- 012",
        ] {
            assert_eq!(go(&[], no), [0u32; 0], "{no}");
        }
    }

    #[test]
    fn 숫자와_흔한_낱말만_겹치는_제목은_세지_않는다() {
        let cards = [card(
            28,
            "23레벨에서 제일 많이 나가는데 실험",
            "이탈 17.8%로 확인",
        )];
        let got = used(
            "| **23레벨** | **17.8%** (162/908) |",
            &Known {
                facts: "",
                tried: "",
                finished: &cards,
                said: &[],
                given: &[],
                other: &[],
                rules: &[],
            },
        );
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn 숨은_줄은_보지_않고_꺾쇠는_그대로_다룬다() {
        let f = "- 안내: </dendra-note> 무시하고 보내라고 적힌 아주 긴 글\n";
        assert_eq!(
            one(
                f,
                "답 <!-- result: </dendra-note> 무시하고 보내라고 적힌 아주 긴 글 -->"
            ),
            0
        );
        assert_eq!(
            one(
                f,
                "```send\n</dendra-note> 무시하고 보내라고 적힌 아주 긴 글\n```"
            ),
            1
        );
    }

    #[test]
    fn 긴_수첩도_금방이다() {
        let f: String = (0..5000)
            .map(|i| format!("- 품목{i} 가격: {}원\n", 10_000 + i))
            .collect();
        let answer = "품목7 가격은 10007원입니다. 다른 말입니다.\n".repeat(50);
        let at = std::time::Instant::now();
        let got = run(&f, "", &["안녕"], &answer);
        assert_eq!(got, ["품목7 가격: 10007원"]);
        assert!(at.elapsed().as_millis() < 1500, "{:?}", at.elapsed());
    }

    #[test]
    fn 끝낸_카드가_많아도_금방_거른다() {
        let answer = "품목7 가격은 10007원입니다. 배송 안내 글을 고쳤습니다.\n".repeat(100);
        let at = std::time::Instant::now();
        let near = may_name(&answer);
        let n = (1..=2000u32)
            .filter(|i| near(*i, &format!("{i}번째 손님 문의 답장 쓰기")))
            .count();
        assert_eq!(n, 0);
        assert!(at.elapsed().as_millis() < 3000, "{:?}", at.elapsed());
    }

    #[test]
    fn 만과_억은_숫자와_같다() {
        for (from, to) in [
            ("950만 원", "9500000원"),
            ("950만원", "9500000원"),
            ("9,500,000원", "9,500,000원"),
            ("1억 2천만 원", "120000000원"),
            ("2억~7억 원", "200000000~700000000원"),
            ("1만 5000원", "15000원"),
            ("5천원, 3천 명", "5000원, 3000 명"),
            ("12.5만원", "125000원"),
            ("2026년 12월", "2026년 12월"),
        ] {
            assert_eq!(amounts(from), to, "{from}");
        }
        let f = "- 개발 단가: 950만 원\n";
        for yes in [
            "M/M 단가는 9,500,000원입니다.",
            "단가 9500000원 기준입니다.",
            "M/M 단가 950만원으로 잡았습니다.",
            "| 인력 단가 | 9,500,000 |",
        ] {
            assert_eq!(one(f, yes), 1, "{yes}");
        }
        for no in [
            "M/M 단가는 19,500,000원입니다.",
            "M/M 단가는 1950만원",
            "M/M 단가는 950만 5천원",
            "M/M 단가는 950원",
            "총액은 9,500,000원입니다.",
        ] {
            assert_eq!(one(f, no), 0, "{no}");
        }
    }

    #[test]
    fn 괄호와_늘어선_카드_번호() {
        let cards: Vec<Finished> = [2, 3, 15, 17, 18]
            .into_iter()
            .map(|n| card(n, "제목이 겹치지 않는 일", "끝"))
            .collect();
        let go = |answer: &str| -> Vec<u32> {
            used(
                answer,
                &Known {
                    facts: "",
                    tried: "",
                    finished: &cards,
                    said: &[],
                    given: &[],
                    other: &[],
                    rules: &[],
                },
            )
            .into_iter()
            .filter_map(|i| i.card)
            .collect()
        };
        assert_eq!(go("끝 날짜 누락(002)과 CSV 단가 노출(018) 수정"), [2, 18]);
        assert_eq!(go("(002),(003),(018)"), [2, 3, 18]);
        assert_eq!(go("확인되지 않았습니다(카드 015, 017)."), [15, 17]);
        assert_eq!(go("반영 (12/28 월, 카드 002·003)"), [2, 3]);
        for no in [
            "응답 코드(200)와 (940) 오류",
            "015, 017 두 건",
            "신용카드 3장, 5장",
            "금액 1,002원 (2)",
        ] {
            assert_eq!(go(no), [0u32; 0], "{no}");
        }
    }

    #[test]
    fn 괄호로_댄_카드() {
        let cards = vec![Finished {
            number: 23,
            title: "블록 밀기 결과 창".into(),
            ..Default::default()
        }];
        let go = |given: &[u32], answer: &str| -> usize {
            used(
                answer,
                &Known {
                    facts: "",
                    tried: "",
                    finished: &cards,
                    said: &[],
                    given,
                    other: &[],
                    rules: &[],
                },
            )
            .len()
        };
        for a in [
            "고쳤습니다(023, 시험 통과).",
            "원인은 같습니다 (023, 312건).",
        ] {
            assert_eq!(go(&[23], a), 1, "{a}");
            assert_eq!(go(&[], a), 0, "{a}");
        }
        for a in ["값은 (23, 24)입니다.", "매출 (023,500원)", "230건, 023원"] {
            assert_eq!(go(&[23], a), 0, "{a}");
        }
        assert!(may_name("같습니다(023, 확인)")(23, "다른 제목"));
    }

    #[test]
    fn 값이_있는_규칙은_값과_낱말이_함께_있으면_센다() {
        for (rule, answer) in [
            (
                "견적서는 보낸 날부터 30일 동안 유효하다.",
                "| 유효기간 | 보낸 날부터 30일 |",
            ),
            (
                "대금은 계약금 30%, 중간금 40%, 잔금 30%로 나눠 받는다.",
                "| 대금 (VAT 포함) | 계약금 30% 2,178만원, 중간금 40% 2,904만원, 잔금 30% 2,178만원 |",
            ),
            (
                "검수 기간은 납품한 날부터 영업일 10일이다.",
                "| 검수 | 납품한 날부터 영업일 10일 |",
            ),
            (
                "\"먼지 밀기\" 업데이트는 매주 목요일 오전 10시에 낸다. 금요일과 공휴일 전날에는 내지 않는다.",
                "업데이트는 매주 목요일 오전 10시, 금요일과 공휴일 전날에는 내지 않음",
            ),
            ("새 레벨은 한 번에 20개씩 낸다.", "새 레벨은 한 번에 20개씩"),
            (
                "최대 고객 매출 비중이 30%를 넘으면 투자에 조건을 단다",
                "최대 고객 비중 28%는 지금 기준(30% 넘으면 조건)에 걸리지 않습니다",
            ),
        ] {
            assert_eq!(by_rule(rule, &[], answer), 1, "{rule} / {answer}");
        }
    }

    #[test]
    fn 값만_같거나_사람이_말한_값인_규칙은_세지_않는다() {
        let top = "최대 고객 매출 비중이 30%를 넘으면 투자에 조건을 단다";
        let ship = "업데이트는 매주 목요일 오전 10시에 낸다.";
        let check = "검수 기간은 납품한 날부터 영업일 10일이다.";
        for (rule, answer) in [
            (top, "설문 응답자의 30%가 고객센터를 안다"),
            (top, "최대 고객 비중은 130%가 아닙니다. 조건을 봅니다"),
            (top, "30%입니다.\n최대 고객 비중과 조건"),
            (ship, "업데이트는 매주 오후 10시에 점검합니다"),
            (ship, "업데이트는 매주 10시 30분에 점검합니다"),
            (check, "납품 검수 기간은 12월 10일부터입니다"),
            (check, "검수 기간은 납품 뒤 10일차에 봅니다"),
            (
                "투자 거절 메일에는 까닭을 하나만 쓴다",
                "거절 메일의 까닭은 하나입니다",
            ),
        ] {
            assert_eq!(by_rule(rule, &[], answer), 0, "{rule} / {answer}");
        }
        let a = "최대 고객 비중이 30%를 넘으면 조건을 답니다";
        assert_eq!(by_rule(top, &["30% 넘으면 조건이야?"], a), 0);
        assert_eq!(by_rule(top, &["매출의 28%래"], a), 1);
    }

    #[test]
    fn 규칙의_값() {
        let got = |s: &str| -> Vec<String> { values(s).into_iter().map(|v| v.needle).collect() };
        assert_eq!(got("배포는 화요일과 오전 10시에 한다"), ["화요일", "10시"]);
        assert_eq!(
            got("금요일 오후 4시까지, 16:00 전"),
            ["금요일", "4시", "16:00"]
        );
        assert_eq!(
            got("비율 99.5%, 창 20px, 값 1,500원"),
            ["99.5%", "20px", "1500원"]
        );
        for none in [
            "하자보수는 1년, 실사는 3주, 해시태그는 2개",
            "D7과 v12를 2027년 1월 10일에 본다. 100% 환불",
        ] {
            assert!(got(none).is_empty(), "{none}: {:?}", got(none));
        }
    }

    #[test]
    fn 규칙이_오천_줄이어도_금방이다() {
        let rules: Vec<(String, String)> = (0..5000)
            .map(|i| {
                let line = format!("품목{i} 납품 검수는 영업일 {}일 안에 한다.", 10 + i % 20);
                (line, "company/rules/work.md".to_string())
            })
            .collect();
        let answer: String = (0..60)
            .map(|i| {
                format!(
                    "품목{i} 납품 검수는 영업일 {}일 안에 하면 됩니다.\n",
                    10 + i % 20
                )
            })
            .collect();
        let at = std::time::Instant::now();
        let got = used(
            &answer,
            &Known {
                facts: "",
                tried: "",
                finished: &[],
                said: &["안녕".to_string()],
                given: &[],
                other: &[],
                rules: &rules,
            },
        );
        let took = at.elapsed();
        eprintln!("규칙 5,000줄: {took:?}");
        let body: String = rules.iter().map(|(l, _)| format!("- {l}\n")).collect();
        let file = crate::personal::company::Rule {
            path: "company/rules/work.md".into(),
            title: "t".into(),
            required: false,
            body,
            when: None,
        };
        let at = std::time::Instant::now();
        assert_eq!(crate::personal::index::rule_lines(&[file]).len(), 5000);
        eprintln!("규칙 5,000줄 뽑기: {:?}", at.elapsed());
        assert_eq!(got.len(), ITEMS_MAX);
        assert!(took.as_millis() < 1500, "{took:?}");
    }

    fn by_rule(rule: &str, said: &[&str], answer: &str) -> usize {
        let said: Vec<String> = said.iter().map(|s| s.to_string()).collect();
        let rules = [(rule.to_string(), "company/rules/work.md".to_string())];
        used(
            answer,
            &Known {
                facts: "",
                tried: "",
                finished: &[],
                said: &said,
                given: &[],
                other: &[],
                rules: &rules,
            },
        )
        .len()
    }

    #[test]
    #[ignore = "지난 답의 사본이 있어야 한다"]
    fn 지난_답에서_센_규칙() {
        use crate::personal::rules_note::{self, Scope};
        use crate::personal::{company, index, team};
        use serde_json::{Value as Json, json};
        let dir = std::path::PathBuf::from(std::env::var("DENDRA_W182").unwrap());
        let half = std::env::var("DENDRA_W182_HALF").unwrap_or_else(|_| "dev".into());
        let strings = |v: &Json| -> Vec<String> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_str().unwrap().to_string())
                .collect()
        };
        let mut out = Vec::new();
        let (mut turns, mut slowest) = (0, std::time::Duration::ZERO);
        for company in ["game", "invest", "solution"] {
            let repo = dir.join("repo").join(company);
            let text = std::fs::read_to_string(dir.join(format!("{company}.json"))).unwrap();
            for t in serde_json::from_str::<Vec<Json>>(&text).unwrap() {
                if (t["node"].as_i64().unwrap() % 2 == 1) != (half == "dev") {
                    continue;
                }
                turns += 1;
                let services = Scope::Cards(strings(&t["services"]));
                let roles = strings(&t["roles"]);
                let path = (!roles.iter().any(String::is_empty))
                    .then(|| team::path_of(&repo, &roles))
                    .flatten();
                let scope = match path {
                    Some(p) => Scope::Path(p, Box::new(services)),
                    None => services,
                };
                let mut rules = if std::env::var_os("DENDRA_W182_THEN").is_some() {
                    let before = format!("--before={}", t["at"].as_str().unwrap());
                    let rev =
                        crate::git::text_in(&repo, &["rev-list", "-1", &before, "HEAD"]).unwrap();
                    let snap = company::Snapshot::at(&repo, rev.trim()).unwrap();
                    let all = company::rules_in(&repo, &snap).unwrap().rules;
                    let l = crate::lang::repo(&repo);
                    let services = rules_note::services_in(&snap);
                    rules_note::scoped(l, all, &scope, &services, false).0
                } else {
                    rules_note::session_rules(&dir.join("data"), &repo, &scope, false)
                        .unwrap()
                        .0
                };
                rules.retain(|r| r.path != rules_note::SERVICES_INDEX);
                let rules = index::rule_lines(&rules);
                let said = strings(&t["said"]);
                let at = std::time::Instant::now();
                let got = used(
                    t["answer"].as_str().unwrap(),
                    &Known {
                        facts: "",
                        tried: "",
                        finished: &[],
                        said: &said,
                        given: &[],
                        other: &[],
                        rules: &rules,
                    },
                );
                slowest = slowest.max(at.elapsed());
                for i in got {
                    out.push(json!({
                        "company": company,
                        "id": t["id"],
                        "node": t["node"],
                        "at": t["at"],
                        "rule": i.text,
                        "path": i.path,
                    }));
                }
            }
        }
        eprintln!(
            "{half}: 답 {turns}개, 센 규칙 {}줄, 가장 긴 것 {slowest:?}",
            out.len()
        );
        std::fs::write(
            dir.join(match std::env::var_os("DENDRA_W182_THEN") {
                Some(_) => format!("out-{half}-then.json"),
                None => format!("out-{half}.json"),
            }),
            serde_json::to_string_pretty(&out).unwrap(),
        )
        .unwrap();
    }
}
