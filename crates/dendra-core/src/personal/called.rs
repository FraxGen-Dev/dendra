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

fn fits_past_one(short: &[char], words: &[String]) -> Option<usize> {
    let (mut at, mut past) = (0, 0);
    for (n, w) in words.iter().take(NAME_WORDS).enumerate() {
        let next = short.get(at);
        let deep = at > 0 && short.len() > 2 && w.chars().any(|c| next == Some(&c));
        if next == w.chars().next().as_ref() || deep {
            for c in w.chars() {
                if short.get(at) == Some(&c) {
                    at += 1;
                }
            }
            if at == short.len() {
                return (n > 0).then_some(n + 1);
            }
        } else {
            past += 1;
            if past > 1 {
                return None;
            }
        }
    }
    None
}

fn loose_names(short: &str, hay: &[Hay]) -> Vec<String> {
    let chars: Vec<char> = short.chars().collect();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for h in hay {
        let words = h.words();
        let inside = |w: &String| {
            chars.len() > 2 && w.contains(short) && !w.starts_with(short) && !w.ends_with(short)
        };
        let n = if words.first().is_some_and(inside) {
            1
        } else {
            match fits_past_one(&chars, words) {
                Some(n) => n,
                None => continue,
            }
        };
        let mut name = words[..n].to_vec();
        if let Some(last) = name.last_mut() {
            *last = meaning::bare(last).to_string();
        }
        *seen.entry(name.join(" ")).or_default() += 1;
    }
    let mut all: Vec<(String, usize)> = seen.into_iter().filter(|x| x.1 >= NAME_LINES).collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    if all.len() > NAMES {
        return Vec::new();
    }
    all.into_iter().map(|x| x.0).collect()
}

fn middle_name(short: &str, whole: bool, hay: &[Hay]) -> Option<String> {
    let cuts: Vec<(&str, &str)> = short
        .char_indices()
        .skip(2)
        .map(|(i, _)| short.split_at(i))
        .collect();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for h in hay {
        let Some(name) = h.words().first().map(|w| meaning::bare(w)) else {
            continue;
        };
        let cut = cuts.iter().any(|(a, b)| {
            name.find(a)
                .is_some_and(|i| i > 0 && name[i + a.len()..].contains(b))
        });
        if (cut && !name.ends_with(short)) || (whole && name.contains(short)) {
            *seen.entry(name).or_default() += 1;
        }
    }
    let mut all = seen.into_iter().filter(|x| x.1 >= NAME_LINES);
    let one = all.next()?;
    all.next().is_none().then(|| one.0.to_string())
}

fn uncalled(word: &str) -> Option<&str> {
    ["님", "네", "측"]
        .iter()
        .find_map(|x| word.strip_suffix(x))
        .filter(|w| w.chars().count() > 1)
}

pub fn joined(text: &str) -> String {
    text.split_whitespace().collect::<String>().to_lowercase()
}

pub fn bare_words(phrase: &str) -> Vec<String> {
    runs(phrase)
        .map(|w| meaning::bare(&w).to_lowercase())
        .filter(|w| w.chars().count() > 1)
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
                    for w in [&word, &first] {
                        if SHORT.contains(&w.chars().count()) {
                            let found = loose_names(w, hay);
                            if !found.is_empty() {
                                return Some(Called::Short(w.clone(), found));
                            }
                        }
                    }
                    if SHORT.contains(&word.chars().count())
                        && let Some(name) = middle_name(&word, false, hay)
                    {
                        return Some(Called::Short(word.clone(), vec![name]));
                    }
                    if let Some(w) = uncalled(&word) {
                        if let Some(name) = middle_name(w, true, hay) {
                            return Some(Called::Short(word.clone(), vec![name]));
                        }
                        if known(w) {
                            return None;
                        }
                    }
                    (!hay.iter().any(|h| h.holds(&word))).then(|| Called::Unknown(word.clone()))
                })
                .clone()
        })
        .collect()
}

pub fn spelled(phrases: &[String], called: &[Option<Called>]) -> Vec<String> {
    phrases
        .iter()
        .zip(called)
        .map(|(p, c)| match c {
            Some(Called::Short(w, names)) => p.replacen(w.as_str(), &names.join(", "), 1),
            _ => p.clone(),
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

    #[test]
    fn a_short_name_may_pass_over_one_word_of_the_name() {
        let h = hay(&[
            "세트 상품 구성 담당자: 김하나",
            "세트 상품 구성 결과: 8건 줄었다",
            "세트 상품 구성 끄는 법",
            "출입증 카드 프린터 청소: 붓으로 쓴다",
            "출입증 카드 프린터 수리: 가온물산",
            "출입증 카드 프린터는 2층에 있다",
            "큰바람결제약 결제일: 25일",
            "큰바람결제약 담당자: 이두리",
            "큰바람결제약은 메일로 연락한다",
            "가온정밀 결제일: 1일",
            "가온정밀 담당자: 박세찬",
            "가온정밀 주소: 2층",
            "나래정밀 결제일: 2일",
            "나래정밀 담당자: 최마루",
            "나래정밀 주소: 3층",
        ]);
        let full = |s: &str, n: &str| Some(Called::Short(s.into(), vec![n.into()]));
        assert_eq!(one("세구 결과", &h), full("세구", "세트 상품 구성"));
        assert_eq!(one("카프 청소", &h), full("카프", "출입증 카드 프린터"));
        assert_eq!(one("바람결 결제일", &h), full("바람결", "큰바람결제약"));
        assert_eq!(one("정밀 담당자", &h), None);
        assert_eq!(one("트성 결과", &h), Some(Called::Unknown("트성".into())));
    }

    #[test]
    fn a_short_name_may_come_from_the_middle_of_the_name() {
        let mut lines: Vec<String> = Vec::new();
        for name in [
            "새물길상공인공제",
            "수레국화번역쎈터",
            "표가람 작곡가",
            "먹물상표",
            "한들꽃농원",
            "두들꽃농원",
        ] {
            for item in ["담당자: 김하나", "결제일: 25일", "주소: 2층"] {
                lines.push(format!("{name} {item}"));
            }
        }
        let h = hay(&lines.iter().map(String::as_str).collect::<Vec<_>>());
        let full = |s: &str, n: &str| Some(Called::Short(s.into(), vec![n.into()]));
        assert_eq!(
            one("물길공제 결제일", &h),
            full("물길공제", "새물길상공인공제")
        );
        assert_eq!(one("국화쎈 담당자", &h), full("국화쎈", "수레국화번역쎈터"));
        assert_eq!(one("가람님 주소", &h), full("가람님", "표가람"));
        assert_eq!(one("먹물네 담당자", &h), full("먹물네", "먹물상표"));
        assert_eq!(one("담당자님 주소", &h), None);
        assert_eq!(
            one("들꽃원 주소", &h),
            Some(Called::Unknown("들꽃원".into()))
        );
    }

    #[test]
    fn a_short_name_is_spelled_out_for_the_model() {
        let ask: Vec<String> = ["무조각 접속 불가", "비상 동작"].map(String::from).into();
        let called = [
            Some(Called::Short("무조각".into(), vec!["무지개 조각".into()])),
            Some(Called::Unknown("비상".into())),
        ];
        assert_eq!(
            spelled(&ask, &called),
            ["무지개 조각 접속 불가", "비상 동작"]
        );
    }
}
