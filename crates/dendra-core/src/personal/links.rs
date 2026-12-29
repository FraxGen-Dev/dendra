use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::lang::Lang;
use crate::t_in;

pub use super::names::{folder_words, place_name, said};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Company,
    Team,
    Service,
    Role,
    Job,
}

pub fn level_of(path: &str) -> Option<(Level, Option<String>)> {
    let p = path.replace('\\', "/");
    if !p.ends_with(".md") {
        return None;
    }
    let parts: Vec<&str> = p.split('/').collect();
    let file = *parts.last()?;
    if (file == "README.md" && !p.starts_with("company/style/"))
        || file == "CLAUDE.md"
        || file == "AGENTS.md"
    {
        return None;
    }
    match parts.as_slice() {
        ["company", "tried.md"] => None,
        _ if own_log(&p) => None,
        ["company", d, ..] if *d == "decisions" || *d == "session" => None,
        ["company", ..] => Some((Level::Company, None)),
        ["services", "_template", ..] | ["roles", "_template", ..] => None,
        ["services", s, ..] => Some((Level::Service, Some(s.to_string()))),
        ["roles", r, ..] => Some((Level::Role, Some(r.to_string()))),
        ["skills", ..] => Some((Level::Company, None)),
        ["board", "cards", _] => Some((Level::Job, None)),
        ["drafts", ..] => Some((Level::Job, None)),
        _ => None,
    }
}

fn field<'a>(lines: &[&'a str], names: [&str; 2]) -> Option<&'a str> {
    lines.iter().find_map(|l| {
        let t = l.trim_start_matches("- ").trim();
        names.iter().find_map(|n| t.strip_prefix(n)).map(str::trim)
    })
}

pub fn card_closed(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    field(&lines, ["상태:", "Status:"])
        .and_then(|v| v.split_whitespace().next())
        .and_then(crate::board::State::parse)
        .is_some_and(|s| s.is_closed())
}

fn closed_or_talk(lines: &[&str]) -> bool {
    let state = field(lines, ["상태:", "Status:"])
        .and_then(|v| v.split_whitespace().next())
        .and_then(crate::board::State::parse);
    if state.is_some_and(|s| s.is_closed()) {
        return true;
    }
    let talked = field(lines, ["노드:", "Node:"]).is_some_and(|v| !v.is_empty() && v != "<>");
    let conditions = lines.iter().any(|l| {
        let t = l.trim();
        ["- [ ]", "- [x]", "- [X]"]
            .iter()
            .find_map(|m| t.strip_prefix(m))
            .is_some_and(|c| {
                let c = c.trim();
                !c.is_empty() && !(c.starts_with('<') && c.ends_with('>'))
            })
    });
    talked && !conditions && state == Some(crate::board::State::Waiting)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub line: usize,
    pub raw: String,
    pub from: usize,
    pub level: Level,
    pub scope: Option<String>,
}

impl Entry {
    pub fn text(&self) -> &str {
        self.raw[self.from..].trim_end()
    }

    pub fn with_text(&self, new: &str) -> String {
        format!("{}{new}", &self.raw[..self.from])
    }
}

const FILE_LIMIT: usize = 1_000_000;
const LINE_CHARS: usize = 400;

fn text_at(l: &str) -> usize {
    let body = l.trim_start();
    let mut at = l.len() - body.len();
    let rest = &l[at..];
    for m in ["- ", "* ", "+ "] {
        if rest.starts_with(m) {
            at += m.len();
            break;
        }
    }
    for m in ["[ ] ", "[x] ", "[X] "] {
        if l[at..].starts_with(m) {
            at += m.len();
        }
    }
    at
}

fn said_nothing(t: &str) -> bool {
    let t = t.trim();
    t.is_empty() || t == "<>" || !t.chars().any(char::is_alphanumeric)
}

pub fn entries(path: &str, text: &str) -> Vec<Entry> {
    let Some((level, mut scope)) = level_of(path) else {
        return Vec::new();
    };
    if text.len() > FILE_LIMIT {
        return Vec::new();
    }
    let card = path.replace('\\', "/").starts_with("board/");
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    if card {
        if closed_or_talk(&lines) {
            return Vec::new();
        }
        scope = lines
            .iter()
            .take(12)
            .find_map(|l| {
                let t = l.trim_start_matches("- ");
                let v = t
                    .strip_prefix("서비스 / 기능:")
                    .or_else(|| t.strip_prefix("Service / feature:"))?;
                Some(v.split('/').next().unwrap_or("").trim().to_string())
            })
            .filter(|s| !s.is_empty() && s != "<>");
    }
    let mut out = Vec::new();
    let mut fence = false;
    let mut comment = false;
    let mut section = "";
    let mut head = lines.first().is_some_and(|l| l.trim() == "---");
    for (k, l) in lines.iter().enumerate() {
        let t = l.trim();
        if head {
            if k > 0 && t == "---" {
                head = false;
            }
            continue;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        if comment || t.starts_with("<!--") {
            comment = !t.contains("-->");
            continue;
        }
        let mut from = text_at(l);
        if t.starts_with('#') {
            if let Some(h) = t.strip_prefix("## ") {
                section = h.trim();
            }
            if !(card && t.starts_with("# ")) {
                continue;
            }
            from = l.find('#').unwrap_or(0) + 2;
            let digits = l[from..].chars().take_while(char::is_ascii_digit).count();
            from += digits;
            from += l[from..].len() - l[from..].trim_start().len();
        } else if card {
            let todo = ["할 일", "To do", "To-do"].contains(&section);
            let done = ["완료 조건", "Done when", "Done conditions"].contains(&section);
            if !(todo || done) || t.starts_with("- [x]") || t.starts_with("- [X]") {
                continue;
            }
        }
        if t.starts_with('|') && t.chars().all(|c| "|-: ".contains(c)) {
            continue;
        }
        if (t.starts_with('[') && t.ends_with(']'))
            || said_nothing(&l[from..])
            || l[from..].trim_end().ends_with("<>")
            || l[from..].chars().count() > LINE_CHARS
        {
            continue;
        }
        out.push(Entry {
            path: path.to_string(),
            line: k,
            raw: l.to_string(),
            from,
            level,
            scope: scope.clone(),
        });
    }
    out
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    pub at: (usize, usize),
    pub number: String,
    pub unit: &'static str,
}

impl Value {
    pub fn same(&self, o: &Value) -> bool {
        self.number == o.number
            && (self.unit == o.unit
                || ((self.unit.is_empty() || o.unit.is_empty())
                    && self.number.split('.').next().unwrap_or("").len() >= 5))
    }
}

fn times(rest: &str) -> Option<(usize, u128)> {
    [
        ("천만", 10_000_000),
        ("억", 100_000_000),
        ("만", 10_000),
        ("천", 1_000),
    ]
    .iter()
    .find(|(w, _)| rest.starts_with(w))
    .map(|(w, m)| (w.len(), *m))
}

const MICRO: u128 = 1_000_000;

fn micro(number: &str) -> Option<u128> {
    let (a, b) = number.split_once('.').unwrap_or((number, ""));
    if a.len() > 15 || b.contains('.') {
        return None;
    }
    let frac: String = b.chars().chain(std::iter::repeat('0')).take(6).collect();
    Some(a.parse::<u128>().ok()? * MICRO + frac.parse::<u128>().ok()?)
}

fn plain(n: u128) -> String {
    let (a, b) = (n / MICRO, n % MICRO);
    if b == 0 {
        a.to_string()
    } else {
        format!("{a}.{}", format!("{b:06}").trim_end_matches('0'))
    }
}

fn scaled(text: &str, at: usize, number: &str, money_sign: bool) -> Option<(usize, String, bool)> {
    let rest = &text[at..];
    if let Some(m) = [('M', 1_000_000), ('k', 1_000), ('K', 1_000)]
        .iter()
        .find_map(|(c, m)| rest.starts_with(*c).then_some(*m))
    {
        let after = &rest[1..];
        let won = ["원", " 원", " won", " KRW", " USD"]
            .iter()
            .any(|w| after.starts_with(w));
        if (money_sign || won) && !after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/')
        {
            return Some((at + 1, plain(micro(number)?.checked_mul(m)?), false));
        }
        return None;
    }
    let (len, m) = times(rest)?;
    let mut total = micro(number)?.checked_mul(m)?;
    let mut end = at + len;
    let mut eok = m == 100_000_000;
    let mut last = m;
    loop {
        let tail = &text[end..];
        let tail_at = end + (tail.len() - tail.strip_prefix(' ').unwrap_or(tail).len());
        let digits: String = text[tail_at..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == ',')
            .collect();
        let next = times(&text[tail_at + digits.len()..]);
        match next {
            Some((len, m)) if !digits.is_empty() && m < last => {
                total = total.checked_add(micro(&digits.replace(',', ""))?.checked_mul(m)?)?;
                end = tail_at + digits.len() + len;
                eok |= m == 100_000_000;
                last = m;
            }
            _ => break,
        }
    }
    Some((end, plain(total), eok))
}

const UNITS: [(&str, &str); 46] = [
    ("개월차", "개월차"),
    ("년차", "년차"),
    ("일차", "일차"),
    ("주차", "주차"),
    ("회차", "회차"),
    ("개월", "개월"),
    ("시간", "시간"),
    ("레벨", "레벨"),
    ("영업일", "영업일"),
    ("원", "원"),
    ("%", "%"),
    ("퍼센트", "%"),
    ("일", "일"),
    ("년", "년"),
    ("주", "주"),
    ("월", "월"),
    ("시", "시"),
    ("분", "분"),
    ("초", "초"),
    ("명", "명"),
    ("개", "개"),
    ("건", "건"),
    ("번", "번"),
    ("회", "회"),
    ("판", "판"),
    ("곳", "곳"),
    ("살", "살"),
    ("배", "배"),
    ("단계", "단계"),
    (" business days", "영업일"),
    (" days", "일"),
    (" day", "일"),
    ("-day", "일"),
    (" weeks", "주"),
    (" week", "주"),
    (" hours", "시간"),
    (" hour", "시간"),
    (" minutes", "분"),
    (" months", "개월"),
    (" month", "개월"),
    (" years", "년"),
    (" year", "년"),
    (" percent", "%"),
    (" won", "원"),
    (" KRW", "원"),
    (" 원", "원"),
];

fn hex_after_hash(b: &[u8]) -> Option<usize> {
    let rest = b.strip_prefix(b"#")?;
    let n = rest
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric())
        .count();
    ([3, 4, 6, 8].contains(&n) && rest[..n].iter().all(u8::is_ascii_hexdigit)).then_some(n)
}

pub fn colors(text: &str) -> BTreeSet<String> {
    let b = text.as_bytes();
    (0..b.len())
        .filter_map(|i| {
            let n = hex_after_hash(&b[i..])?;
            let c = text[i + 1..=i + n].to_ascii_lowercase();
            (n >= 6 || c.bytes().any(|x| x.is_ascii_alphabetic())).then_some(c)
        })
        .collect()
}

const SPANS: [(&str, &str, &str); 12] = [
    ("하루", "1", "일"),
    ("이틀", "2", "일"),
    ("사흘", "3", "일"),
    ("나흘", "4", "일"),
    ("닷새", "5", "일"),
    ("엿새", "6", "일"),
    ("여드레", "8", "일"),
    ("아흐레", "9", "일"),
    ("열흘", "10", "일"),
    ("보름", "15", "일"),
    ("일주일", "7", "일"),
    ("반년", "6", "개월"),
];
const COUNTS: [(&str, &str); 14] = [
    ("한", "1"),
    ("두", "2"),
    ("세", "3"),
    ("석", "3"),
    ("네", "4"),
    ("넉", "4"),
    ("다섯", "5"),
    ("여섯", "6"),
    ("일곱", "7"),
    ("여덟", "8"),
    ("아홉", "9"),
    ("열두", "12"),
    ("열한", "11"),
    ("열", "10"),
];
const COUNTED: [(&str, &str, bool); 12] = [
    ("개월", "개월", true),
    ("달", "개월", true),
    ("시간", "시간", true),
    ("번", "번", true),
    ("명", "명", true),
    ("판", "판", false),
    ("곳", "곳", false),
    ("건", "건", false),
    ("개", "개", false),
    ("주", "주", false),
    ("배", "배", false),
    ("회", "회", false),
];
const COUNTS_EN: [(&str, &str); 12] = [
    ("one", "1"),
    ("two", "2"),
    ("three", "3"),
    ("four", "4"),
    ("five", "5"),
    ("six", "6"),
    ("seven", "7"),
    ("eight", "8"),
    ("nine", "9"),
    ("ten", "10"),
    ("eleven", "11"),
    ("twelve", "12"),
];
const TAILS: [&str; 24] = [
    "안",
    "안에",
    "안으로",
    "이내",
    "이내에",
    "내",
    "내에",
    "뒤",
    "뒤에",
    "후",
    "후에",
    "전",
    "전에",
    "이상",
    "만",
    "만에",
    "마다",
    "씩",
    "짜리",
    "치",
    "정도",
    "쯤",
    "동안",
    "까지만",
];
const CLOSES: [&str; 12] = [
    "이다",
    "입니다",
    "이며",
    "이고",
    "이면",
    "이나",
    "이라",
    "이라서",
    "이라고",
    "이에요",
    "이야",
    "이었다",
];

fn worded(text: &str) -> Option<(usize, &'static str, &'static str)> {
    let run = |s: &str| -> usize { s.find(|c: char| !c.is_alphanumeric()).unwrap_or(s.len()) };
    if text.starts_with(|c: char| c.is_ascii_alphabetic()) {
        let n = run(text);
        let (_, number) = COUNTS_EN
            .iter()
            .find(|(w, _)| text[..n].eq_ignore_ascii_case(w))?;
        let rest = &text[n..];
        let (u, unit) = UNITS.iter().find(|(u, _)| {
            u.starts_with(' ')
                && u.is_ascii()
                && rest.starts_with(u)
                && !rest[u.len()..].starts_with(|c: char| c.is_alphanumeric())
        })?;
        return Some((n + u.len(), number, unit));
    }
    let ends = |rest: &str| {
        let tail = &rest[..run(rest)];
        let whole = |t: &str| t.is_empty() || JOSA.contains(&t) || TAILS.contains(&t);
        whole(tail)
            || CLOSES
                .iter()
                .chain(&["다"])
                .filter_map(|c| tail.strip_suffix(c))
                .any(|t| whole(t) && (!t.is_empty() || tail != "다"))
    };
    let counted = |text: &str| -> Option<(usize, &'static str, &'static str)> {
        let (w, number) = COUNTS.iter().find(|(w, _)| text.starts_with(w))?;
        let rest = &text[w.len()..];
        let spaced = rest.starts_with(' ');
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        let (u, unit, _) = COUNTED.iter().find(|(u, unit, close)| {
            rest.starts_with(u)
                && (spaced || *close)
                && (*w != "한" || matches!(*unit, "개월" | "시간"))
                && ends(&rest[u.len()..])
        })?;
        Some((w.len() + usize::from(spaced) + u.len(), number, unit))
    };
    let (len, number, unit) = match SPANS.iter().find(|(w, ..)| text.starts_with(w)) {
        Some((w, n, u)) => (w.len(), *n, *u),
        None => counted(text)?,
    };
    let rest = &text[len..];
    if !ends(rest) {
        return None;
    }
    if matches!(unit, "일" | "개월") {
        let tail = &rest[..run(rest)];
        let next = rest[tail.len()..].trim_start_matches(' ');
        let often = tail == "에"
            || (tail.is_empty()
                && (next.starts_with(|c: char| c.is_ascii_digit()) || counted(next).is_some()));
        let loose = text.starts_with("하루")
            && tail.is_empty()
            && !next.is_empty()
            && next.starts_with(|c: char| c.is_alphanumeric())
            && !TAILS.contains(&&next[..run(next)]);
        if often || loose {
            return None;
        }
    }
    Some((len, number, unit))
}

pub fn values(text: &str) -> Vec<Value> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if text[i..].starts_with("말일") {
            out.push(Value {
                at: (i, i + "말일".len()),
                number: "말".into(),
                unit: "일",
            });
            i += "말일".len();
            continue;
        }
        if let Some(n) = hex_after_hash(&b[i..]) {
            i += n + 1;
            continue;
        }
        if !b[i].is_ascii_digit() {
            if !text[..i].ends_with(char::is_alphanumeric)
                && let Some((len, number, unit)) = worded(&text[i..])
            {
                out.push(Value {
                    at: (i, i + len),
                    number: number.into(),
                    unit,
                });
                i += len;
                continue;
            }
            i += text[i..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let start = i;
        let mut number = String::new();
        while i < b.len()
            && (b[i].is_ascii_digit()
                || ((b[i] == b',' || b[i] == b'.') && b.get(i + 1).is_some_and(u8::is_ascii_digit)))
        {
            if b[i] != b',' {
                number.push(b[i] as char);
            }
            i += 1;
        }
        let big = scaled(text, i, &number, text[..start].ends_with(['$', '₩']));
        if let Some((end, n, _)) = &big {
            i = *end;
            number = n.clone();
        }
        let rest = &text[i..];
        let unit = UNITS.iter().find(|(u, _)| {
            rest.starts_with(u)
                && (!u.ends_with(|c: char| c.is_ascii_alphabetic())
                    || !rest[u.len()..].starts_with(|c: char| c.is_ascii_alphabetic()))
        });
        let (len, unit) = unit.map_or((0, ""), |(u, k)| (u.len(), *k));
        let before = &text[..start];
        let unit = if !unit.is_empty() {
            unit
        } else if before.ends_with('$') {
            "$"
        } else if before.ends_with('₩') || big.is_some_and(|(_, _, eok)| eok) {
            "원"
        } else {
            unit
        };
        i += len;
        out.push(Value {
            at: (start, i),
            number,
            unit,
        });
    }
    out
}

pub fn squeeze(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '%')
        .collect()
}

const STOP: [&str; 44] = [
    "우리",
    "회사",
    "것",
    "등",
    "때",
    "수",
    "더",
    "꼭",
    "항상",
    "늘",
    "모든",
    "앞으로",
    "지금",
    "안",
    "않는다",
    "한다",
    "하고",
    "해",
    "본다",
    "쓴다",
    "a",
    "an",
    "the",
    "to",
    "of",
    "in",
    "on",
    "at",
    "for",
    "and",
    "or",
    "with",
    "is",
    "are",
    "be",
    "we",
    "our",
    "do",
    "not",
    "no",
    "by",
    "it",
    "within",
    "after",
];

const JOSA: [&str; 24] = [
    "에게는",
    "한테는",
    "에서는",
    "으로는",
    "까지는",
    "에게",
    "한테",
    "에서",
    "에는",
    "으로",
    "까지",
    "부터",
    "처럼",
    "보다",
    "은",
    "는",
    "을",
    "를",
    "이",
    "가",
    "에",
    "로",
    "의",
    "도",
];

pub fn terms(text: &str) -> BTreeSet<String> {
    let mut plain = String::new();
    let mut at = 0;
    for v in values(text) {
        plain.push_str(&text[at..v.at.0]);
        plain.push(' ');
        at = v.at.1;
    }
    plain.push_str(&text[at..]);
    let mut out = BTreeSet::new();
    for w in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        if w.len() >= 2
            && w.starts_with(|c: char| c.is_ascii_alphabetic())
            && w.contains(|c: char| c.is_ascii_digit())
        {
            out.insert(w.to_lowercase());
        }
    }
    for w in plain.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
        if w.is_empty() || STOP.contains(&w) {
            continue;
        }
        let stem = if w.is_ascii() {
            if w.len() < 3 {
                continue;
            }
            w.strip_suffix('s').filter(|s| s.len() >= 3).unwrap_or(w)
        } else {
            let s = JOSA
                .iter()
                .find_map(|j| w.strip_suffix(j).filter(|s| s.chars().count() >= 2))
                .unwrap_or(w);
            let ends = |l: &[&str]| l.iter().any(|e| s.ends_with(e));
            let verb = ends(&["다", "면"])
                || (s.chars().count() >= 3
                    && ends(&["고", "며", "서", "게", "는", "한", "할", "해", "된", "될"]));
            if s.chars().count() < 2 || verb {
                continue;
            }
            s
        };
        if !STOP.contains(&stem) {
            out.insert(stem.to_string());
        }
    }
    out
}

fn same_word(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if a.is_ascii() || b.is_ascii() {
        return false;
    }
    let (s, l) = if a.len() < b.len() { (a, b) } else { (b, a) };
    l.strip_prefix(s)
        .is_some_and(|rest| match s.chars().count() {
            0 | 1 => false,
            2 => rest.starts_with([
                '하', '해', '한', '할', '했', '함', '된', '될', '됨', '되', '들',
            ]),
            _ => true,
        })
}

fn has(set: &BTreeSet<String>, w: &str) -> bool {
    set.iter().any(|x| same_word(x, w))
}

pub fn negations(s: &str) -> usize {
    let low = s.to_lowercase().replace('’', "'");
    let inside: usize = [
        "않", "지 마", "지 말", "말고", "마라", "없", "못", "금지", "아니", "n't",
    ]
    .iter()
    .map(|w| low.matches(w).count())
    .sum();
    inside.saturating_sub(low.matches("지 말고").count())
        + low
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| matches!(*w, "안" | "not" | "never" | "no" | "without"))
            .count()
}

fn dated(s: &str) -> bool {
    let low = s.to_lowercase();
    [
        "부터",
        "이번 달",
        "이번달",
        "다음 달",
        "다음달",
        "올해",
        "내년",
        "당분간",
        "starting",
        "from next",
        "until",
        " since ",
    ]
    .iter()
    .any(|w| low.contains(w))
        || values(s)
            .iter()
            .any(|v| v.unit == "월" || (v.unit == "년" && v.number.len() == 4))
}

fn one_off(s: &str) -> bool {
    let low = s.to_lowercase();
    [
        "이번만",
        "이번에만",
        "이번 한 번",
        "이번 한번",
        "just this once",
        "this time only",
        "one-off",
    ]
    .iter()
    .any(|w| low.contains(w))
}

fn hearsay(s: &str) -> bool {
    past(s)
        && (s.contains("말했")
            || s.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| matches!(w, "said" | "told")))
}

pub fn stale_line(line: &str, c: &Change) -> bool {
    let (olds, news) = value_delta(&c.old, &c.new);
    let subject = terms(c.old.split([':', '：']).next().unwrap_or(&c.old));
    let here = values(line);
    let low = line.to_lowercase();
    let (had, has_now) = (colors(&c.old), colors(&c.new));
    let painted = colors(line);
    let old_color = painted
        .iter()
        .any(|p| had.contains(p) && !has_now.contains(p))
        && !painted
            .iter()
            .any(|p| has_now.contains(p) && !had.contains(p));
    let old_value = subject.iter().any(|w| low.contains(w.as_str()))
        && olds.iter().any(|o| here.iter().any(|v| v.same(o)))
        && !news.iter().any(|n| here.iter().any(|v| v.same(n)));
    (old_color || old_value) && (!one_off(line) || one_off(&c.old)) && !hearsay(line)
}

fn excepted(s: &str) -> bool {
    let low = s.to_lowercase();
    one_off(s)
        || [
            "예외",
            "이번 한",
            "한 번만",
            "한번만",
            "특별히",
            "만 따로",
            "except",
            "exception",
            "only for",
            "just this",
        ]
        .iter()
        .any(|w| low.contains(w))
}

const ORG: [&str; 14] = [
    "식품",
    "포장",
    "상사",
    "정밀",
    "전자",
    "산업",
    "물산",
    "테크",
    "제조",
    "유통",
    "㈜",
    "주식회사",
    " inc",
    " ltd",
];

// ---------------------------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct Index {
    pub entries: Vec<Entry>,
    words: Vec<BTreeSet<String>>,
    read: Vec<(String, Vec<Value>)>,
    seen: HashMap<String, usize>,
    names: BTreeSet<String>,
    above: HashMap<String, Vec<String>>,
}

fn above_of(files: &[(String, String)]) -> HashMap<String, Vec<String>> {
    let roles: Vec<(&str, &str)> = files
        .iter()
        .filter_map(|(p, t)| {
            let dir = p.strip_prefix("roles/")?.strip_suffix("/role.md")?;
            Some((dir, t.as_str()))
        })
        .collect();
    let find = |name: &str| {
        let key = squeeze(name);
        roles
            .iter()
            .find(|(d, t)| {
                squeeze(d) == key
                    || t.lines()
                        .find_map(|l| l.strip_prefix("# "))
                        .is_some_and(|h| squeeze(h) == key)
            })
            .map(|(d, _)| *d)
    };
    let up = |text: &str| {
        text.lines()
            .take_while(|l| !l.starts_with("## "))
            .find_map(|l| {
                [super::team::BUILDS_ON.0, super::team::BUILDS_ON.1]
                    .iter()
                    .find_map(|n| l.strip_prefix("- ")?.strip_prefix(n)?.strip_prefix(':'))
            })
            .and_then(|v| find(v.trim()))
    };
    let mut out = HashMap::new();
    for (dir, text) in &roles {
        let mut chain: Vec<String> = Vec::new();
        let mut next = up(text);
        while let Some(p) = next {
            if p == *dir || chain.iter().any(|c| c == p) || chain.len() >= super::team::DEPTH - 1 {
                break;
            }
            chain.push(p.to_string());
            next = roles.iter().find(|(d, _)| *d == p).and_then(|(_, t)| up(t));
        }
        out.insert(dir.to_string(), chain);
    }
    out
}

impl Index {
    pub fn new(files: &[(String, String)]) -> Index {
        let mut x = Index {
            above: above_of(files),
            ..Index::default()
        };
        for (path, text) in files {
            x.entries.extend(entries(path, text));
        }
        for e in &x.entries {
            let w = terms(e.text());
            for t in &w {
                *x.seen.entry(t.clone()).or_default() += 1;
            }
            x.words.push(w);
            x.read.push((squeeze(e.text()), values(e.text())));
            if let Some(s) = &e.scope
                && e.level == Level::Service
            {
                x.names.insert(s.to_lowercase());
            }
            if e.path == "company/people.md" {
                let first = e.text().trim_start_matches('|').split(['|', ':']).next();
                if let Some(n) = first
                    .map(str::trim)
                    .filter(|n| (2..=12).contains(&n.chars().count()))
                {
                    x.names.insert(n.to_lowercase());
                }
            }
        }
        for w in x.words.iter().flatten() {
            if ORG
                .iter()
                .any(|o| w.ends_with(o.trim()) && w.chars().count() > o.trim().chars().count())
            {
                x.names.insert(w.clone());
            }
        }
        x
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }

    fn rare(&self, w: &str) -> bool {
        let most = (self.entries.len() / 50).max(3);
        self.seen.get(w).is_some_and(|n| *n <= most)
    }

    fn other_name(&self, e: &str, source: &str) -> bool {
        let (e, s) = (e.to_lowercase(), source.to_lowercase());
        self.names
            .iter()
            .any(|n| e.contains(n.as_str()) && !s.contains(n.as_str()))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub old: String,
    pub new: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Certain,
    Read,
    Apart,
    Upper,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub at: usize,
    pub kind: Kind,
    pub new_raw: Option<String>,
    pub has_old: bool,
    score: usize,
}

pub fn value_delta(old: &str, new: &str) -> (Vec<Value>, Vec<Value>) {
    let only = |a: &str, b: &str| {
        let mut left = values(b);
        values(a)
            .into_iter()
            .filter(|v| match left.iter().position(|o| o.same(v)) {
                Some(k) => {
                    left.remove(k);
                    false
                }
                None => true,
            })
            .collect::<Vec<_>>()
    };
    (only(old, new), only(new, old))
}

fn old_word(c: &Change) -> Option<String> {
    let (olds, news) = value_delta(&c.old, &c.new);
    if c.old.is_empty() || !olds.is_empty() || !news.is_empty() {
        return None;
    }
    let w = match (pair(&c.old), pair(&c.new)) {
        (Some((a, o)), Some((b, n)))
            if c.path == "company/facts.md" && squeeze(a) == squeeze(b) =>
        {
            (squeeze(o) != squeeze(n)).then(|| o.to_string())?
        }
        _ => {
            let (a, b) = (terms(&c.old), terms(&c.new));
            let gone: Vec<&String> = a.iter().filter(|w| !has(&b, w)).collect();
            let came = b.iter().filter(|w| !has(&a, w)).count();
            match gone[..] {
                [w] if came == 1 => w.clone(),
                _ => return None,
            }
        }
    };
    (w.chars().count() >= 2).then_some(w)
}

fn holds(text: &str, word: &str) -> bool {
    let word = word.to_lowercase();
    let text = text.to_lowercase();
    text.match_indices(&word).any(|(at, _)| {
        !word.is_ascii()
            || (!text[..at].ends_with(|c: char| c.is_ascii_alphanumeric())
                && !text[at + word.len()..].starts_with(|c: char| c.is_ascii_alphanumeric()))
    })
}

pub fn left_behind(c: &Change, was: &str, now: &str, today: &str) -> bool {
    let (olds, _) = value_delta(&c.old, &c.new);
    let kept = values(&c.new);
    let new_colors = colors(&c.new);
    let named = pair(&c.old)
        .zip(pair(&c.new))
        .filter(|((a, _), (b, _))| {
            c.path == "company/facts.md" && olds.is_empty() && squeeze(a) == squeeze(b)
        })
        .map(|((_, o), _)| o.to_string())
        .filter(|o| o.chars().count() >= 2);
    let word = named.or_else(|| old_word(c)).filter(|w| !holds(&c.new, w));
    let stays = |count: &dyn Fn(&str) -> usize| count(was) >= 2 && count(now) >= 1;
    let left = olds
        .iter()
        .filter(|o| !kept.iter().any(|k| k.same(o)))
        .any(|o| stays(&|s| values(s).iter().filter(|v| v.same(o)).count()))
        || colors(&c.old)
            .difference(&new_colors)
            .any(|h| stays(&|s| s.to_lowercase().matches(&format!("#{h}")).count()))
        || word.is_some_and(|w| {
            let w = w.to_lowercase();
            stays(&|s| s.to_lowercase().matches(&w).count())
        });
    left && !(starts_later(&c.new, today) && squeeze(&without_later(now, &c.new)) == squeeze(was))
}

fn without_later(text: &str, new: &str) -> String {
    let value = pair(new).map_or(new, |(_, v)| v);
    let value = value.split_once("부터").map_or(value, |(_, v)| v);
    let (nums, word) = (values(value), squeeze(value));
    let mut out = String::new();
    let mut rest = text;
    while let Some(a) = rest.find('(') {
        let Some(b) = rest[a..].find(')').map(|b| a + b) else {
            break;
        };
        let inside = &rest[a + 1..b];
        let says_new = if nums.is_empty() {
            !word.is_empty() && squeeze(inside).contains(&word)
        } else {
            let here = values(inside);
            nums.iter().all(|n| here.iter().any(|v| v.same(n)))
        };
        out.push_str(&rest[..a]);
        if !(start_of(inside).is_some() && says_new) {
            out.push_str(&rest[a..=b]);
        }
        rest = &rest[b + 1..];
    }
    out + rest
}

fn start_of(s: &str) -> Option<String> {
    let low = s.to_lowercase();
    if let Some((head, _)) = low.split_once("부터") {
        return Some(head.to_string());
    }
    ["starting ", "from "]
        .iter()
        .find_map(|w| low.split_once(w).map(|(_, t)| t.to_string()))
}

fn starts_later(s: &str, today: &str) -> bool {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let Some(when) = start_of(s) else {
        return false;
    };
    let mut t = today.split('-').map(|x| x.parse::<i64>().ok());
    let (Some(Some(y)), Some(Some(m)), Some(Some(d))) = (t.next(), t.next(), t.next()) else {
        return false;
    };
    if past(&when)
        || ["지난", "작년", "어제", "last "]
            .iter()
            .any(|w| when.contains(w))
    {
        return false;
    }
    if [
        "다음 달",
        "다음달",
        "다음 주",
        "다음주",
        "내년",
        "내일",
        "모레",
        "next ",
        "tomorrow",
    ]
    .iter()
    .any(|w| when.contains(w))
    {
        return true;
    }
    let found = values(&when);
    let of = |unit: &str| {
        found
            .iter()
            .find(|v| v.unit == unit)
            .and_then(|v| v.number.parse::<i64>().ok())
    };
    let first = when.split_whitespace().next().unwrap_or_default();
    let month = of("월").or_else(|| {
        MONTHS
            .iter()
            .position(|n| *n == first.trim_matches(|c: char| !c.is_alphabetic()))
            .map(|k| k as i64 + 1)
    });
    let year = of("년").or_else(|| {
        when.split(|c: char| !c.is_ascii_digit())
            .find(|w| w.len() == 4)
            .and_then(|w| w.parse().ok())
    });
    match (year, month) {
        (Some(yy), Some(mm)) if (yy, mm) == (y, m) => of("일").is_some_and(|dd| dd > d),
        (Some(yy), Some(mm)) => (yy, mm) > (y, m),
        (Some(yy), None) => yy > y,
        (None, Some(mm)) => (1..=6).contains(&(mm - m).rem_euclid(12)),
        (None, None) => false,
    }
}

fn pair(s: &str) -> Option<(&str, &str)> {
    let (n, v) = s.split_once([':', '：'])?;
    (!n.trim().is_empty() && !v.trim().is_empty()).then(|| (n.trim(), v.trim()))
}

fn josa_breaks(old: &str, new: &str, after: &str) -> bool {
    let batchim = |s: &str| {
        s.chars()
            .last()
            .filter(|c| ('가'..='힣').contains(c))
            .map(|c| !(c as u32 - '가' as u32).is_multiple_of(28))
    };
    batchim(old) != batchim(new)
        && after.starts_with(['은', '는', '이', '가', '을', '를', '과', '와', '로', '으'])
}

fn past(s: &str) -> bool {
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        let ss = ('가'..='힣').contains(&c) && (c as u32 - '가' as u32) % 28 == 20;
        if ss
            && !matches!(c, '있' | '겠')
            && matches!(
                it.peek(),
                Some('다' | '던' | '음' | '으' | '는' | '고' | '지')
            )
        {
            return true;
        }
    }
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| matches!(w, "was" | "were" | "had"))
}

struct Swap {
    old: String,
    new: String,
    value: Option<Value>,
    subject: BTreeSet<String>,
    all: bool,
}

fn swap_of(c: &Change) -> Option<Swap> {
    if c.old.is_empty() || dated(&c.new) || dated(&c.old) || excepted(&c.new) || excepted(&c.old) {
        return None;
    }
    if negations(&c.old) != negations(&c.new) {
        return None;
    }
    let named = (c.path == "company/facts.md")
        .then(|| Some((pair(&c.old)?, pair(&c.new)?)))
        .flatten()
        .filter(|((a, _), (b, _))| squeeze(a) == squeeze(b));
    let (olds, news) = value_delta(&c.old, &c.new);
    let (subject, all) = match named {
        Some(((name, _), _)) => (terms(name), true),
        None => {
            let (a, b) = (terms(&c.old), terms(&c.new));
            if a.iter().any(|w| !has(&b, w)) || b.iter().any(|w| !has(&a, w)) {
                return None;
            }
            (a, false)
        }
    };
    if subject.is_empty() {
        return None;
    }
    if let ([o], [n]) = (olds.as_slice(), news.as_slice())
        && o.unit == n.unit
        && (!o.unit.is_empty() || o.number.len() >= 3)
    {
        return Some(Swap {
            old: c.old[o.at.0..o.at.1].to_string(),
            new: c.new[n.at.0..n.at.1].to_string(),
            value: Some(o.clone()),
            subject,
            all,
        });
    }
    let ((_, o), (_, n)) = named?;
    (olds.is_empty() && news.is_empty() && o.chars().count() >= 2 && squeeze(o) != squeeze(n)).then(
        || Swap {
            old: o.to_string(),
            new: n.to_string(),
            value: None,
            subject,
            all,
        },
    )
}

fn spot(text: &str, s: &Swap) -> Option<(usize, usize)> {
    match &s.value {
        Some(v) => {
            let hits: Vec<_> = values(text).into_iter().filter(|x| x.same(v)).collect();
            match hits.as_slice() {
                [x] if squeeze(&text[x.at.0..x.at.1]) == squeeze(&s.old) => Some(x.at),
                _ => None,
            }
        }
        None => {
            let mut all = text.match_indices(s.old.as_str());
            let (a, _) = all.next()?;
            all.next().is_none().then_some((a, a + s.old.len()))
        }
    }
}

pub fn find(x: &Index, c: &Change) -> Vec<Hit> {
    let Some((level, scope)) = level_of(&c.path) else {
        return Vec::new();
    };
    let old_key = squeeze(&c.old);
    let new_key = squeeze(&c.new);
    let swap = swap_of(c);
    let new_terms = terms(&c.new);
    let word = old_word(c);
    let subject: BTreeSet<String> =
        match (&swap, pair(&c.old).filter(|_| c.path == "company/facts.md")) {
            (Some(s), _) => s.subject.clone(),
            (None, Some((name, _))) => terms(name),
            (None, None) if c.old.is_empty() => new_terms.clone(),
            (None, None) => terms(&c.old),
        };
    let (olds, news) = value_delta(&c.old, &c.new);
    let new_colors = colors(&c.new);
    let gone_colors: BTreeSet<String> = colors(&c.old)
        .into_iter()
        .filter(|x| !new_colors.contains(x))
        .collect();
    let changed_units: BTreeSet<&str> = olds
        .iter()
        .chain(&news)
        .map(|v| v.unit)
        .filter(|u| !u.is_empty())
        .collect();
    let kept: Vec<Value> = values(&c.new)
        .into_iter()
        .filter(|n| values(&c.old).iter().any(|o| o.same(n)))
        .collect();
    let mut own_done = false;
    let mut out = Vec::new();
    for (k, e) in x.entries.iter().enumerate() {
        let (key, values_here) = &x.read[k];
        let key = key.as_str();
        if e.path == c.path
            && !own_done
            && ((!old_key.is_empty() && key == old_key) || key == new_key)
        {
            own_done = true;
            continue;
        }
        if key == new_key && old_key != new_key {
            continue;
        }
        let heir = super::team::role_of(&c.path).is_some()
            && super::team::role_of(&e.path)
                .zip(scope.as_ref())
                .is_some_and(|(r, s)| x.above.get(r).is_some_and(|v| v.contains(s)));
        if level == Level::Role && e.level == Level::Role && e.scope != scope && !heir {
            continue;
        }
        if level == Level::Service
            && e.scope.is_some()
            && e.level != Level::Role
            && e.scope != scope
        {
            continue;
        }
        let words = &x.words[k];
        let shared = subject.iter().filter(|w| has(words, w)).count();
        let cover = shared * 100 / subject.len().max(1);
        let has_old = olds.iter().any(|o| values_here.iter().any(|v| v.same(o)));
        let has_new = news.iter().any(|n| values_here.iter().any(|v| v.same(n)));
        let word_here = word.as_ref().is_some_and(|w| {
            holds(e.text(), w)
                && subject
                    .iter()
                    .any(|s| !same_word(s, &w.to_lowercase()) && has(words, s))
        });
        let same_unit = values_here.iter().any(|v| changed_units.contains(v.unit));
        let identical = !old_key.is_empty() && key == old_key;
        let about = match &swap {
            Some(s) if s.all => shared == subject.len() && !subject.is_empty(),
            _ => shared >= 2 && cover >= 60,
        };
        let rare = subject
            .iter()
            .chain(&new_terms)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|w| x.rare(w) && has(words, w))
            .count();
        let quoted = c
            .old
            .split(['\'', '"', '‘', '’', '“', '”'])
            .skip(1)
            .step_by(2)
            .any(|q| q.trim().chars().count() >= 2 && e.text().contains(q.trim()));
        let added = c.old.is_empty() && has_new && shared >= 1;
        let draft = e.level == Level::Job && e.path.starts_with("drafts/");
        let beside = draft
            && e.raw.trim_start().starts_with('|')
            && has_old
            && values_here.iter().any(|v| {
                kept.iter().any(|k| {
                    k.number == v.number && (k.unit == v.unit || k.unit.is_empty() && v.unit == "%")
                })
            });
        let color_here =
            !gone_colors.is_empty() && colors(e.text()).iter().any(|x| gone_colors.contains(x));
        if !gone_colors.is_empty()
            && olds.is_empty()
            && !color_here
            && !identical
            && !quoted
            && !values_here.is_empty()
        {
            continue;
        }
        let linked = identical
            || color_here
            || beside
            || word_here
            || added
            || (has_old && shared >= 1)
            || about
            || rare >= 2
            || quoted
            || (same_unit && cover >= 50);
        if !linked || (has_new && !has_old && !identical && !added) {
            continue;
        }
        if draft && has_new && has_old && !identical {
            continue;
        }
        let upper = e.level < level;
        let elsewhere = level == Level::Service
            && e.scope.as_ref() != scope.as_ref()
            && !scope
                .as_ref()
                .is_some_and(|s| e.text().contains(s.as_str()));
        let own_value =
            e.level != Level::Job && same_unit && !has_old && (about || cover >= 50) && !identical;
        let (kind, new_raw) = if upper {
            (Kind::Upper, None)
        } else if identical {
            (
                Kind::Certain,
                (!c.new.is_empty()).then(|| e.with_text(&c.new)),
            )
        } else if own_value
            || (excepted(e.text()) && shared >= 1)
            || (x.other_name(e.text(), &c.old) && about && !word_here)
        {
            (Kind::Apart, None)
        } else {
            let sure = swap.as_ref().filter(|_| {
                about
                    && !elsewhere
                    && !(word_here && x.other_name(e.text(), &c.old))
                    && !dated(e.text())
                    && negations(e.text()) == negations(&c.old)
                    && !e.text().trim_end().ends_with(['?', '？'])
                    && !past(e.text())
                    && !e.raw.starts_with('#')
            });
            match sure.and_then(|s| spot(e.text(), s).map(|at| (s, at))) {
                Some((s, (a, b))) if !josa_breaks(&s.old, &s.new, &e.text()[b..]) => {
                    let t = e.text();
                    let new = format!("{}{}{}", &t[..a], s.new, &t[b..]);
                    (Kind::Certain, Some(e.with_text(&new)))
                }
                _ => (Kind::Read, None),
            }
        };
        let score = usize::from(identical) * 100 + usize::from(has_old) * 40 + cover / 5 + rare * 5;
        let has_old = has_old || identical || word_here || color_here;
        out.push(Hit {
            at: k,
            kind,
            new_raw: new_raw.filter(|_| kind == Kind::Certain),
            has_old,
            score,
        });
    }
    let seeded: BTreeSet<&str> = out
        .iter()
        .filter(|h| h.has_old)
        .map(|h| x.entries[h.at].path.as_str())
        .filter(|p| p.starts_with("drafts/"))
        .collect();
    let rows: Vec<usize> = x
        .entries
        .iter()
        .enumerate()
        .filter(|(k, e)| {
            seeded.contains(e.path.as_str())
                && e.raw.trim_start().starts_with('|')
                && !out.iter().any(|h| h.at == *k)
                && olds.iter().any(|o| {
                    !matches!(o.unit, "" | "원" | "%" | "$")
                        && x.read[*k].1.iter().any(|v| v.same(o))
                })
                && !news.iter().any(|n| x.read[*k].1.iter().any(|v| v.same(n)))
        })
        .map(|(k, _)| k)
        .collect();
    out.extend(rows.into_iter().map(|at| Hit {
        at,
        kind: Kind::Read,
        new_raw: None,
        has_old: true,
        score: 0,
    }));
    out.sort_by(|a, b| b.score.cmp(&a.score).then(a.at.cmp(&b.at)));
    out
}

pub fn dropped<'a>(
    old: &str,
    new: &str,
    said: &str,
    names: impl Iterator<Item = &'a str>,
) -> Option<(Vec<String>, Option<String>)> {
    let (olds, mut news) = value_delta(old, new);
    let spoken = values(said);
    let mut swaps = Vec::new();
    let mut gone = Vec::new();
    for o in olds {
        match news.iter().position(|n| n.unit == o.unit) {
            Some(k) => swaps.push((o.at, news.remove(k).at)),
            None if !spoken.iter().any(|v| v.same(&o)) => gone.push(o),
            None => {}
        }
    }
    let low = (old.to_lowercase(), new.to_lowercase(), said.to_lowercase());
    let lost_names: Vec<&str> = names
        .filter(|n| squeeze(&low.0) != squeeze(n))
        .filter(|n| low.0.contains(n) && !low.1.contains(n) && !low.2.contains(n))
        .collect();
    let mut clauses = Vec::new();
    let mut from = 0;
    let marks: Vec<usize> = old
        .char_indices()
        .filter(|(k, c)| {
            matches!(c, '(' | ')' | '.' | ';')
                && !(*c == '.' && old[k + 1..].starts_with(|c: char| c.is_ascii_digit()))
                || (*c == ',' && !old[k + 1..].starts_with(|c: char| c.is_ascii_digit()))
        })
        .map(|(k, _)| k)
        .chain([old.len()])
        .collect();
    for to in marks {
        let part = old[from..to].trim();
        let here = gone.iter().any(|v| v.at.0 >= from && v.at.1 <= to)
            || lost_names.iter().any(|n| part.to_lowercase().contains(n));
        if here && !part.is_empty() {
            clauses.push(part.to_string());
        }
        from = to + old[to..].chars().next().map_or(0, char::len_utf8);
    }
    if clauses.is_empty() {
        return None;
    }
    let kept = (!swaps.is_empty()).then(|| {
        swaps.sort_by_key(|(o, _)| std::cmp::Reverse(o.0));
        let mut t = old.to_string();
        for (o, n) in &swaps {
            t.replace_range(o.0..o.1, &new[n.0..n.1]);
        }
        t
    });
    Some((clauses, kept))
}

// ---------------------------------------------------------------------------------------------

pub const CHANGES_PATH: &str = "company/changes.md";

pub fn own_log(path: &str) -> bool {
    path == CHANGES_PATH || path == super::suspect::CHECKED_PATH
}

pub fn changes_head(l: Lang) -> &'static str {
    t_in!(
        l,
        "# 바뀐 기록\n\n무엇이 언제 바뀌었는지 한 줄씩 남는다. 지난 결정과 끝낸 일은 고쳐 쓰지 않는다.\n\n"
    )
}

pub fn change_line(date: &str, old: &str, new: &str, by: &str) -> String {
    let short = |s: &str| {
        let s: String = s
            .chars()
            .map(|c| {
                if c == '|' || c == '→' || c.is_control() {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        let mut t: String = s.trim().chars().take(80).collect();
        if s.trim().chars().count() > 80 {
            t.push('…');
        }
        t
    };
    format!("- {date} | {} → {} | {}", short(old), short(new), short(by))
}

pub fn past_changes(text: &str) -> Vec<Change> {
    text.lines()
        .filter_map(|l| {
            let mut p = l.strip_prefix("- ")?.split(" | ");
            let (_, what) = (p.next()?, p.next()?);
            let (old, new) = what.split_once(" → ")?;
            Some(Change {
                path: String::new(),
                old: old.into(),
                new: new.into(),
            })
        })
        .collect()
}

pub fn still_old(past: &[Change]) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::new();
    for (i, c) in past.iter().enumerate() {
        let mut now = &c.new;
        for later in &past[i + 1..] {
            if later.old == *now {
                now = &later.new;
            }
        }
        let c = Change {
            path: String::new(),
            old: c.old.clone(),
            new: now.clone(),
        };
        let gone =
            !value_delta(&c.old, &c.new).0.is_empty() || !colors(&c.old).is_subset(&colors(&c.new));
        let covers = |a: &Change, b: &Change| {
            let (a_old, b_old) = (value_delta(&a.old, &a.new).0, value_delta(&b.old, &b.new).0);
            a.new == b.new
                && colors(&b.old).is_subset(&colors(&a.old))
                && b_old.iter().all(|v| a_old.iter().any(|w| w.same(v)))
        };
        if gone && !out.iter().any(|o| covers(o, &c)) {
            out.retain(|o| !covers(&c, o));
            out.push(c);
        }
    }
    out
}

pub fn past_paper(file: &str, today: &str) -> bool {
    let low = file.to_lowercase();
    if low.contains("changelog") {
        return true;
    }
    let digit = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let this = today.get(..7).unwrap_or("");
    low.char_indices().any(|(i, _)| {
        low.get(i..i + 7).is_some_and(|m| {
            m.is_ascii()
                && digit(&m[..4])
                && m.as_bytes()[4] == b'-'
                && digit(&m[5..])
                && ("2000".."2100").contains(&&m[..4])
                && ("01"..="12").contains(&&m[5..])
                && !low[..i].ends_with(|c: char| c.is_ascii_digit())
                && m < this
        })
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paper {
    pub place: String,
    pub file: String,
    pub lines: Vec<usize>,
}

pub fn papers_note(l: Lang, found: &[(Change, Vec<Paper>)]) -> String {
    if found.iter().all(|(_, p)| p.is_empty()) {
        return String::new();
    }
    let mut out = t_in!(
        l,
        "이 대화의 앞 답이 말한 값이 그 뒤 바뀌었고, 옛 값이 아직 남은 문서(글자만 보고 찾았다. 그때의 기록이거나 다른 뜻일 수 있다). \
         물은 것의 답을 빠짐없이 먼저 쓴다. 그다음 이번 물음이 이 값과 이어질 때만, 열어 보고 정말 고칠 곳을 맨 끝에 한두 줄로 짚는다:\n"
    )
    .to_string();
    for (c, papers) in found.iter().filter(|(_, p)| !p.is_empty()) {
        out.push_str(&format!(
            "- {} → {}\n",
            super::done::clean(&c.old, 90),
            super::done::clean(&c.new, 90)
        ));
        for p in papers {
            let at: Vec<String> = p.lines.iter().map(usize::to_string).collect();
            out.push_str(&t_in!(
                l,
                "  - {place} `{file}` {lines}줄\n",
                place = p.place,
                file = super::done::clean(&p.file, 160),
                lines = at.join(", ")
            ));
        }
    }
    out
}

const MARK_MAX: usize = 60;

pub fn mark(l: Lang, line: &str, past: &[Change]) -> Option<String> {
    Past::of(past).mark(l, line)
}

pub struct Past<'a>(Vec<(&'a Change, Value, Value)>);

impl<'a> Past<'a> {
    pub fn of(past: &'a [Change]) -> Past<'a> {
        Past(
            past.iter()
                .rev()
                .filter_map(|c| {
                    let (olds, news) = value_delta(&c.old, &c.new);
                    let (Ok([o]), Ok([n])) =
                        (<[Value; 1]>::try_from(olds), <[Value; 1]>::try_from(news))
                    else {
                        return None;
                    };
                    Some((c, o, n))
                })
                .collect(),
        )
    }

    pub fn mark(&self, l: Lang, line: &str) -> Option<String> {
        if self.0.is_empty() {
            return None;
        }
        let have = values(line);
        self.0
            .iter()
            .find_map(|(c, o, n)| marked_by(l, line, &have, c, o, n))
    }
}

fn marked_by(
    l: Lang,
    line: &str,
    have: &[Value],
    c: &Change,
    o: &Value,
    n: &Value,
) -> Option<String> {
    if !have.iter().any(|v| v.same(o)) || have.iter().any(|v| v.same(n)) {
        return None;
    }
    let words = terms(line);
    let subject = terms(&c.old);
    let shared: Vec<&String> = subject.iter().filter(|w| has(&words, w)).collect();
    if shared.is_empty() || shared.len() * 100 / subject.len() < 50 {
        return None;
    }
    let what = pair(&c.new).map_or_else(
        || {
            shared
                .iter()
                .take(2)
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        },
        |(name, _)| name.to_string(),
    );
    let value = &c.new[n.at.0..n.at.1];
    let mark = t_in!(
        l,
        "[그 뒤 바뀜: {what} {value}]",
        what = what,
        value = value
    );
    Some(if mark.chars().count() > MARK_MAX {
        t_in!(l, "[그 뒤 바뀜: {what} {value}]", what = "", value = value)
    } else {
        mark
    })
}

pub fn marked(l: Lang, text: &str, changes: &str) -> String {
    let past = past_changes(changes);
    if past.is_empty() {
        return text.to_string();
    }
    let past = Past::of(&past);
    text.split_inclusive('\n')
        .map(|line| {
            let body = line.trim_end_matches(['\r', '\n']);
            match past.mark(l, body).filter(|_| body.starts_with("- ")) {
                Some(m) => format!("{body} {m}{}", &line[body.len()..]),
                None => line.to_string(),
            }
        })
        .collect()
}

pub mod read;
#[cfg(test)]
mod tests;
