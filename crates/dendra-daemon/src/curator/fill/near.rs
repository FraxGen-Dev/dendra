use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::super::rules;

const WITH_NUMBERS: f64 = 0.5;
const WITHOUT_NUMBERS: f64 = 0.6;
const BOTH_WITH: f64 = 0.3;
const BOTH_WITHOUT: f64 = 0.45;

const COMMON: [&str; 86] = [
    "바꾸", "바꾼", "바뀌", "바뀐", "변경", "확대", "인상", "올린", "올렸", "올리", "올려", "내린",
    "내렸", "낮춘", "낮췄", "높인", "늘린", "늘리", "줄인", "줄이", "옮긴", "옮겼", "옮기", "옮김",
    "정한", "정했", "정하", "새로", "이제", "다음", "지금", "기준", "규칙", "있", "있다", "없",
    "없다", "된다", "한다", "하", "받는", "받", "준다", "모두", "먼저", "바로", "아래", "위",
    "이상", "이하", "안", "뒤", "앞", "동안", "매달", "하루", "달", "해", "으로", "둔다", "연다",
    "끝낸", "쓴다", "들어", "넘기", "달라", "decid", "decided", "change", "changed", "chang",
    "now", "new", "월요", "화요", "수요", "목요", "금요", "토요", "일요", "부터", "까지", "앞으",
    "내년", "올해", "from",
];

const ATTRIBUTES: [&str; 48] = [
    "주기", "시점", "기간", "시간", "시각", "날짜", "위치", "자리", "이사", "요금", "가격", "값",
    "번호", "전화", "업체", "구성", "버전", "방식", "도구", "기한", "마감", "한도", "횟수", "금액",
    "비용", "개편", "조정", "인하", "지급", "처리", "창", "내용", "사항", "조건", "일정", "방법",
    "연락", "담당", "상한", "하한", "window", "price", "fee", "period", "hour", "time", "number",
    "limit",
];

pub(super) fn key(term: &str) -> String {
    if term.is_ascii() {
        term.to_string()
    } else {
        term.chars().take(2).collect()
    }
}

fn words(text: &str) -> BTreeSet<String> {
    rules::terms(&without_phones(text).0)
        .iter()
        .filter(|t| !t.starts_with(|c: char| c.is_ascii_digit()))
        .map(|t| key(t))
        .filter(|k| !COMMON.contains(&k.as_str()))
        .collect()
}

fn without_phones(text: &str) -> (String, BTreeSet<String>) {
    let mut found = BTreeSet::new();
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    for c in text.chars().chain(std::iter::once('\n')) {
        if c.is_ascii_digit() || (c == '-' && !run.is_empty()) {
            run.push(c);
            continue;
        }
        if !run.is_empty() {
            let parts: Vec<usize> = run.split('-').map(str::len).collect();
            if matches!(parts[..], [2..=4, 3..=4, 4]) {
                found.insert(std::mem::take(&mut run));
                out.push(' ');
            } else {
                out.push_str(&std::mem::take(&mut run));
            }
        }
        out.push(c);
    }
    (out, found)
}

type Units = BTreeMap<String, BTreeSet<String>>;

fn units(text: &str) -> Units {
    let mut out = Units::new();
    let (text, phones) = without_phones(text);
    if !phones.is_empty() {
        out.insert("전화".into(), phones);
    }
    let c: Vec<char> = text.to_lowercase().chars().collect();
    for w in c.windows(3) {
        if w[1] == '요' && w[2] == '일' && "월화수목금토일".contains(w[0]) {
            out.entry("요일".into()).or_default().insert(w[0].into());
        }
    }
    let letters = |from: usize| -> String {
        c[from.min(c.len())..]
            .iter()
            .take_while(|x| x.is_alphabetic())
            .collect()
    };
    let gap = |mut at: usize| {
        while c.get(at).is_some_and(|x| *x == ' ') {
            at += 1;
        }
        at
    };
    let mut i = 0;
    while i < c.len() {
        if !c[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        let mut n = String::new();
        while i < c.len()
            && (c[i].is_ascii_digit()
                || (matches!(c[i], ',' | '.') && c.get(i + 1).is_some_and(char::is_ascii_digit)))
        {
            if c[i] != ',' {
                n.push(c[i]);
            }
            i += 1;
        }
        let mut at = gap(i);
        let mut unit = letters(at);
        if let Some((big, zeros)) = [('천', 3), ('만', 4), ('억', 8)]
            .into_iter()
            .find(|(b, _)| unit.starts_with(*b))
            && !n.contains('.')
        {
            let _ = big;
            n.push_str(&"0".repeat(zeros));
            at += 1;
            at = gap(at);
            unit = letters(at);
        }
        let name = if start > 0 && c[start - 1] == '$' {
            "$".to_string()
        } else if c.get(at) == Some(&'%') {
            "%".to_string()
        } else if unit.is_ascii() && !unit.is_empty() {
            unit.strip_suffix('s').unwrap_or(&unit).to_string()
        } else if let Some(u) = ["시간", "개월", "번째", "일째"]
            .iter()
            .find(|u| unit.starts_with(**u))
        {
            (*u).to_string()
        } else {
            match unit.chars().next() {
                Some(u) if !"은는이가을를로으과와에의".contains(u) => u.to_string(),
                _ => {
                    let before: String = c[..start].iter().collect();
                    match before.trim_end().split(' ').next_back() {
                        Some(w)
                            if before.ends_with(' ')
                                && !w.is_empty()
                                && w.chars().all(char::is_alphabetic) =>
                        {
                            format!("#{}", key(w))
                        }
                        _ => continue,
                    }
                }
            }
        };
        out.entry(name).or_default().insert(n);
    }
    out
}

pub(super) struct Sense {
    full: BTreeSet<String>,
    value: BTreeSet<String>,
    units: Units,
    name: Option<BTreeSet<String>>,
}

impl Sense {
    pub(super) fn of(name: Option<&str>, value: &str) -> Sense {
        let value_words = words(value);
        let name = name.map(words);
        let mut full = value_words.clone();
        full.extend(name.iter().flatten().cloned());
        Sense {
            full,
            value: value_words,
            units: units(value),
            name,
        }
    }
}

#[derive(Default)]
pub(super) struct Lines {
    all: Vec<Sense>,
    seen: HashMap<String, Vec<u32>>,
}

impl Lines {
    pub(super) fn push(&mut self, s: Sense) {
        let at = self.all.len() as u32;
        for w in &s.full {
            self.seen.entry(w.clone()).or_default().push(at);
        }
        self.all.push(s);
    }

    fn weight(&self, word: &str) -> f64 {
        let n = self.seen.get(word).map_or(0, Vec::len) as f64;
        ((self.all.len() as f64 + 1.0) / (n + 0.5)).ln().max(0.0)
    }

    fn sum<'a>(&self, words: impl Iterator<Item = &'a String>) -> f64 {
        words.map(|w| self.weight(w)).sum()
    }

    pub(super) fn changed(&self, new: &Sense) -> Option<usize> {
        let mut near: Vec<u32> = new
            .full
            .iter()
            .filter_map(|w| self.seen.get(w))
            .flatten()
            .copied()
            .collect();
        near.sort_unstable();
        near.dedup();
        let mut best: Option<(f64, usize)> = None;
        for at in near {
            let at = at as usize;
            if let Some(score) = self.score(new, &self.all[at])
                && best.is_none_or(|(b, _)| score > b)
            {
                best = Some((score, at));
            }
        }
        best.map(|(_, at)| at)
    }

    fn score(&self, new: &Sense, old: &Sense) -> Option<f64> {
        let mut shared = new
            .units
            .iter()
            .filter_map(|(u, n)| Some((n, old.units.get(u)?)));
        let any = shared.clone().next().is_some();
        let numbers = shared.any(|(n, o)| !n.is_subset(o));
        if any && !numbers {
            return None;
        }
        if let (Some(a), Some(b)) = (&new.name, &old.name) {
            let own = |a: &BTreeSet<String>, other: &BTreeSet<String>| {
                a.iter()
                    .any(|w| !other.contains(w) && !ATTRIBUTES.contains(&w.as_str()))
            };
            if own(a, &old.full) && own(b, &new.full) {
                return None;
            }
        }
        let (mut short, mut both) = (0.0, 0.0);
        for a in [&new.full, &new.value] {
            for b in [&old.full, &old.value] {
                let (x, y) = (self.sum(a.iter()), self.sum(b.iter()));
                if x <= 0.0 || y <= 0.0 {
                    continue;
                }
                let met = self.sum(a.intersection(b));
                let dice = 2.0 * met / (x + y);
                if dice > both {
                    (short, both) = (met / x.min(y), dice);
                }
            }
        }
        let enough = if numbers {
            short >= WITH_NUMBERS && both >= BOTH_WITH
        } else {
            short >= WITHOUT_NUMBERS
                && both >= BOTH_WITHOUT
                && new.full.intersection(&old.full).count() >= 2
        };
        enough.then_some(both + if numbers { 0.15 } else { 0.0 })
    }
}

pub(super) fn numbers_differ(a: &str, b: &str) -> bool {
    let (a, b) = (units(a), units(b));
    a.iter().any(|(u, n)| b.get(u).is_some_and(|m| m != n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "DENDRA_PAIRS를 주고 손으로 돌린다"]
    fn 바뀐_값_알아보기_재기() {
        let text = std::fs::read_to_string(std::env::var("DENDRA_PAIRS").unwrap()).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let sense = |x: &serde_json::Value| {
            let name = (x["kind"] != "rule").then(|| x["name"].as_str().unwrap());
            Sense::of(name, x["value"].as_str().unwrap())
        };
        let known: Vec<_> = v["known"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|x| x["kind"] != "tried")
            .collect();
        let place = |n: u64| {
            let x = &v["known"][n as usize];
            known.iter().position(|k| *k == x)
        };
        let mut lines = Lines::default();
        known.iter().for_each(|x| lines.push(sense(x)));
        let (mut hit, mut other, mut missed, mut false_) = (0, 0, 0, 0);
        for c in v["cands"].as_array().unwrap() {
            let got = lines.changed(&sense(c));
            let truth: Vec<_> = c["truth"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| place(t.as_u64().unwrap()))
                .collect();
            match got {
                _ if truth.is_empty() => {
                    false_ += usize::from(got.is_some());
                    if let Some(g) = got {
                        println!("헛표시 | {} | {}", c["value"], known[g]["value"]);
                    }
                }
                Some(_) if truth.contains(&got) => hit += 1,
                Some(g) => {
                    other += 1;
                    println!("딴 줄 | {} | {}", c["value"], known[g]["value"]);
                }
                None => {
                    missed += 1;
                    println!("놓침 | {}", c["value"]);
                }
            }
        }
        println!("맞음 {hit} 딴 줄 {other} 놓침 {missed} 헛표시 {false_}");
        let t = std::time::Instant::now();
        let mut between = 0;
        for (i, k) in known.iter().enumerate() {
            let mut rest = Lines::default();
            known
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .for_each(|(_, x)| rest.push(sense(x)));
            between += usize::from(rest.changed(&sense(k)).is_some());
        }
        println!(
            "서로 어긋나지 않는 {}줄 사이 헛표시 {between} ({:?})",
            known.len(),
            t.elapsed()
        );
    }

    #[test]
    fn 같은_단위의_수만_견준다() {
        assert!(numbers_differ("환불은 7일 안", "환불은 14일 안"));
        assert!(!numbers_differ("30만 원까지", "300,000원까지"));
        assert!(!numbers_differ("7일 안", "3만 원까지"));
        assert!(numbers_differ("화요일과 목요일", "월요일"));
        assert!(numbers_differ("02-555-0142", "02-555-0199"));
        assert!(numbers_differ(
            "PostgreSQL 16이다",
            "PostgreSQL 17로 올렸다"
        ));
        assert!(numbers_differ("$39 a month", "$45 a month"));
        assert!(!numbers_differ("1.5%", "1.5% 그대로"));
    }

    #[test]
    fn 갈래가_달라도_바뀐_값을_알아보고_이웃한_줄은_지나친다() {
        let mut l = Lines::default();
        for (name, value) in [
            (Some("환불 기간"), "결제하고 7일 안"),
            (Some("물때 시작 요금"), "월 19,000원"),
            (Some("물때 기본 요금"), "월 49,000원"),
            (None, "장애 문의는 30분 안에 첫 답을 한다"),
            (None, "법인카드는 한 번에 30만 원까지 쓴다"),
            (Some("사무실 위치"), "성수동 4층"),
        ] {
            l.push(Sense::of(name, value));
        }
        let at = |name: Option<&str>, value: &str| l.changed(&Sense::of(name, value));
        assert_eq!(at(None, "환불은 결제하고 14일 안에 해 준다"), Some(0));
        assert_eq!(at(Some("물때 시작 요금"), "월 21,000원"), Some(1));
        assert_eq!(
            at(Some("장애 답변"), "장애 문의는 10분 안에 답한다"),
            Some(3)
        );
        assert_eq!(at(None, "법인카드는 한 번에 500,000원까지 쓴다"), Some(4));
        assert_eq!(at(None, "환불은 결제하고 7일 안에 해 준다"), None);
        assert_eq!(at(None, "법인카드를 잃어버리면 바로 알린다"), None);
        assert_eq!(at(Some("회의실"), "30분 단위로 예약한다"), None);
    }
}
