use std::collections::HashMap;

use super::meaning;
use super::pick::{Hay, runs};

const SHORT: std::ops::RangeInclusive<usize> = 2..=4;
const NAME_WORDS: usize = 4;
const NAME_LINES: usize = 3;
const SECOND: f32 = 0.5;
const NAMES: usize = 2;

#[derive(Debug, Clone, PartialEq)]
pub enum Called {
    Short(String, Vec<String>),
    Unknown(String),
}

fn korean(w: &str) -> bool {
    w.chars().all(|c| ('가'..='힣').contains(&c))
}

fn fits(short: &[char], words: &[String]) -> Option<usize> {
    let mut at = 0;
    for (n, w) in words.iter().take(NAME_WORDS).enumerate() {
        let before = at;
        for c in w.chars() {
            if short.get(at) == Some(&c) {
                at += 1;
            }
        }
        if at == before || (n == 0 && !w.starts_with(short[0])) {
            return None;
        }
        if at == short.len() {
            return Some(n + 1);
        }
    }
    None
}

fn names(short: &str, hay: &[Hay]) -> Vec<String> {
    let chars: Vec<char> = short.chars().collect();
    let mut seen: HashMap<String, (usize, bool)> = HashMap::new();
    for h in hay {
        let words = h.words();
        let mut here: Vec<(String, bool)> = Vec::new();
        for i in 0..words.len() {
            if !words[i].starts_with(chars[0]) {
                continue;
            }
            if let Some(n) = fits(&chars, &words[i..]) {
                let mut name = words[i..i + n].to_vec();
                if let Some(last) = name.last_mut() {
                    *last = meaning::bare(last).to_string();
                }
                let name = name.join(" ");
                match here.iter_mut().find(|x| x.0 == name) {
                    Some(x) => x.1 |= i == 0,
                    None => here.push((name, i == 0)),
                }
            }
        }
        for (name, first) in here {
            let n = seen.entry(name).or_default();
            n.0 += 1;
            n.1 |= first;
        }
    }
    let mut all: Vec<(String, usize)> = seen
        .into_iter()
        .filter(|(_, (n, first))| *n >= NAME_LINES && *first)
        .map(|(name, (n, _))| (name, n))
        .collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let most = all.first().map_or(0, |x| x.1) as f32;
    all.into_iter()
        .take_while(|x| x.1 as f32 >= most * SECOND)
        .take(NAMES)
        .map(|x| x.0)
        .collect()
}

pub fn look(phrases: &[String], hay: &[Hay]) -> Vec<Option<Called>> {
    let mut done: HashMap<String, Option<Called>> = HashMap::new();
    phrases
        .iter()
        .map(|p| {
            let first = runs(p).next().filter(|w| korean(w))?;
            let word = meaning::bare(&first).to_string();
            if word.chars().count() < 2 {
                return None;
            }
            done.entry(word.clone())
                .or_insert_with(|| {
                    let known = |w: &str| {
                        hay.iter()
                            .any(|h| h.words().iter().any(|x| x.starts_with(w)))
                    };
                    if known(&word) || known(&first) {
                        return None;
                    }
                    for w in [&word, &first] {
                        if SHORT.contains(&w.chars().count()) {
                            let found = names(w, hay);
                            if !found.is_empty() {
                                return Some(Called::Short(w.clone(), found));
                            }
                        }
                    }
                    (!hay.iter().any(|h| h.holds(&word))).then(|| Called::Unknown(word.clone()))
                })
                .clone()
        })
        .collect()
}

const SUBJECT_LINES: usize = 3;

pub fn subjects(phrases: &[String], hay: &[Hay]) -> Vec<Vec<usize>> {
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<Vec<usize>> = Vec::new();
    for p in phrases {
        let words: Vec<String> = runs(p).take(NAME_WORDS).collect();
        for n in (1..=words.len()).rev() {
            let mut name = words[..n].concat();
            let last = meaning::bare(&words[n - 1]);
            name.truncate(name.len() - (words[n - 1].len() - last.len()));
            if name.chars().count() < 2 || name.is_ascii() {
                continue;
            }
            let heads = hay.iter().filter(|h| h.begins(&name)).count();
            if heads < SUBJECT_LINES {
                continue;
            }
            if !seen.contains(&name) {
                let at: Vec<usize> = (0..hay.len()).filter(|i| hay[*i].holds(&name)).collect();
                if at.len() * 20 <= hay.len().max(200) {
                    out.push(at);
                }
                seen.push(name);
            }
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hay(lines: &[&str]) -> Vec<Hay> {
        lines.iter().map(|l| Hay::of(l)).collect()
    }

    fn one(p: &str, hay: &[Hay]) -> Option<Called> {
        look(&[p.to_string()], hay).remove(0)
    }

    #[test]
    fn a_short_name_finds_the_full_one_and_an_unknown_name_is_told() {
        let h = hay(&[
            "월간 보고 알림 보내는 시각: 아침 9시",
            "월간 보고 알림은 금요일에 보낸다",
            "결정: 월간 보고 알림의 글자를 키운다",
            "가온물산 담당자: 김하나",
            "가온물산 결제일: 25일",
            "가온물산은 전화로 연락한다",
            "전화는 오전에 한다",
        ]);
        let full = |s: &str| Some(Called::Short(s.into(), vec!["월간 보고 알림".into()]));
        assert_eq!(one("월보알 시각", &h), full("월보알"));
        assert_eq!(one("월보알은 언제", &h), full("월보알"));
        assert_eq!(one("가온 담당자", &h), None);
        assert_eq!(one("물산 담당자", &h), None);
        assert_eq!(
            one("가람물산 담당자", &h),
            Some(Called::Unknown("가람물산".into()))
        );
        assert_eq!(one("전오", &h), Some(Called::Unknown("전오".into())));
    }
}
