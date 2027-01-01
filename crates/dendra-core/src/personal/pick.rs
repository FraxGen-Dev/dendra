use std::collections::BTreeMap;
use std::sync::Arc;

const DULL: [&str; 40] = [
    "으로", "에서", "해줘", "니다", "습니", "합니", "주세", "세요", "하는", "있는", "에게", "까지",
    "부터", "처럼", "보다", "이다", "인데", "하기", "해서", "만들", "써줘", "해주", "줘요", "우리",
    "이번", "대해", "위해", "그리", "리고", "하고", "한다", "된다", "있다", "없다", "같은", "어떻",
    "알려", "the", "and", "for",
];

const DULL_EN: [&str; 16] = [
    "with", "this", "that", "please", "write", "make", "from", "our", "you", "are", "was", "have",
    "what", "how", "about", "need",
];

pub const PASTED: f32 = 0.3;

pub const MATCH: f32 = 2.0;

const ALSO_WEIGHT: f32 = 0.5;

#[derive(Debug, Clone, Default)]
pub struct Hay {
    joined: Arc<str>,
    words: Arc<[String]>,
}

impl Hay {
    pub fn of(line: &str) -> Hay {
        let mut words: Vec<String> = runs(line).collect();
        let joined = words.concat();
        let inner: Vec<String> = words.iter().flat_map(|w| inner_numbers(w)).collect();
        words.extend(inner);
        Hay {
            joined: joined.into(),
            words: words.into(),
        }
    }

    pub(super) fn holds(&self, name: &str) -> bool {
        self.joined.contains(name)
    }

    pub(super) fn begins(&self, name: &str) -> bool {
        self.joined.starts_with(name)
            || self
                .joined
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .starts_with(name)
    }

    pub(super) fn words(&self) -> &[String] {
        &self.words
    }

    fn has(&self, term: &str) -> bool {
        if term.is_ascii() {
            let number = term.bytes().all(|b| b.is_ascii_digit());
            self.words
                .iter()
                .any(|w| w == term || (!number && term.len() >= 3 && w.starts_with(term)))
        } else {
            self.joined.contains(term)
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    terms: BTreeMap<String, f32>,
    said: BTreeMap<String, f32>,
}

pub(super) fn runs(text: &str) -> impl Iterator<Item = String> + '_ {
    let mut out: Vec<String> = Vec::new();
    let mut ascii = false;
    let mut cur = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if !cur.is_empty() && ascii != c.is_ascii() {
            out.push(std::mem::take(&mut cur));
        }
        ascii = c.is_ascii();
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.into_iter()
}

fn inner_numbers(run: &str) -> Vec<String> {
    if !run.is_ascii() || !run.bytes().any(|b| b.is_ascii_alphabetic()) {
        return Vec::new();
    }
    run.split(|c: char| !c.is_ascii_digit())
        .filter(|n| n.len() >= 3)
        .map(str::to_string)
        .collect()
}

pub(super) fn terms_of(run: &str) -> Vec<String> {
    if run.is_ascii() {
        if run.len() < 2 || DULL.contains(&run) || DULL_EN.contains(&run) {
            return Vec::new();
        }
        let stem = match run.strip_suffix('s') {
            Some(s) if run.len() > 3 => s,
            _ => run,
        };
        return vec![stem.to_string()];
    }
    let c: Vec<char> = run.chars().collect();
    c.windows(2)
        .map(|w| w.iter().collect::<String>())
        .filter(|t| !DULL.contains(&t.as_str()))
        .collect()
}

impl Query {
    pub fn all(phrases: &[Query]) -> Query {
        let mut q = Query::default();
        for p in phrases {
            for t in p.terms.keys() {
                *q.terms.entry(t.clone()).or_insert(0.0) += 1.0;
            }
        }
        q
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub(super) fn said(&self) -> impl Iterator<Item = (&str, f32)> {
        self.said.iter().map(|(w, n)| (w.as_str(), *n))
    }

    pub fn add(&mut self, text: &str, weight: f32) {
        for word in super::meaning::words(text) {
            if self.said.len() >= 600 && !self.said.contains_key(&word) {
                continue;
            }
            let w = self.said.entry(word).or_insert(weight);
            *w = w.max(weight);
        }
        for run in runs(text) {
            for t in terms_of(&run).into_iter().chain(inner_numbers(&run)) {
                if self.terms.len() >= 600 && !self.terms.contains_key(&t) {
                    continue;
                }
                let w = self.terms.entry(t).or_insert(weight);
                *w = w.max(weight);
            }
        }
    }

    pub fn add_message(&mut self, message: &str) {
        let lines: Vec<&str> = message.lines().filter(|l| !l.trim().is_empty()).collect();
        let mut fence = false;
        let mut pasted = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            let mark = l.trim_start().starts_with("```");
            let quoted = fence
                || mark
                || l.trim_start().starts_with('>')
                || l.chars().count() > 200
                || (lines.len() > 8 && i >= 3 && i + 3 < lines.len());
            if mark {
                fence = !fence;
            }
            if quoted {
                pasted.push(*l);
            } else {
                self.add(l, 1.0);
            }
        }
        for l in pasted {
            self.add(l, PASTED);
        }
    }

    pub fn words(words: &str) -> Query {
        let mut q = Query::default();
        q.add(words, 1.0);
        for run in runs(words) {
            if run.chars().count() == 1 && !run.is_ascii() {
                q.terms.insert(run, 1.0);
            }
        }
        q
    }

    pub fn scores(&self, lines: &[String]) -> Vec<f32> {
        self.scores_in(&lines.iter().map(|l| Hay::of(l)).collect::<Vec<_>>())
    }

    pub fn scores_in(&self, hay: &[Hay]) -> Vec<f32> {
        self.scores_also(hay, &[])
    }

    pub fn scores_also(&self, hay: &[Hay], also: &[Hay]) -> Vec<f32> {
        let mut out = vec![0.0; hay.len()];
        for (term, weight) in &self.terms {
            let found: Vec<(usize, f32)> = hay
                .iter()
                .enumerate()
                .filter_map(|(i, h)| {
                    let main = if h.has(term) { 1.0 } else { 0.0 };
                    let other = if also.get(i).is_some_and(|a| a.has(term)) {
                        ALSO_WEIGHT
                    } else {
                        0.0
                    };
                    (main + other > 0.0).then_some((i, main + other))
                })
                .collect();
            if found.is_empty() {
                continue;
            }
            let rare = ((hay.len() + 1) as f32 / found.len() as f32).ln();
            for (i, share) in found {
                out[i] += weight * rare * share;
            }
        }
        out
    }

    pub fn shares(&self, hay: &[Hay]) -> Vec<f32> {
        let n = (hay.len() + 1) as f32;
        let whole: f32 = self
            .terms
            .iter()
            .map(|(t, w)| w * (n / hay.iter().filter(|h| h.has(t)).count().max(1) as f32).ln())
            .sum();
        let mut out = self.scores_in(hay);
        for s in &mut out {
            *s = if whole > 0.0 { *s / whole } else { 0.0 };
        }
        out
    }

    pub fn order(&self, lines: &[String]) -> Vec<usize> {
        let s = self.scores(lines);
        let mut at: Vec<usize> = (0..lines.len()).collect();
        at.sort_by(|a, b| s[*b].total_cmp(&s[*a]));
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn best(q: &str, l: &[String]) -> usize {
        let mut query = Query::default();
        query.add_message(q);
        query.order(l)[0]
    }

    #[test]
    fn 조사와_빈칸_영어를_넘어_겹친다() {
        let l = lines(&[
            "일본 코인 묶음 가격: 1200원",
            "유럽 서버 정기 점검: 매주 수요일 04:10",
            "결과 창 단추: 네 글자",
            "Refund policy: servers in EU, 7 days",
        ]);
        assert_eq!(best("유럽서버 점검을 알리는 공지 써줘", &l), 1);
        assert_eq!(best("결과창의 단추 글", &l), 2);
        assert_eq!(best("how does the server refund work", &l), 3);
        let mut q = Query::default();
        q.add_message("내일 날씨");
        assert!(q.scores(&l).iter().all(|s| *s == 0.0));
        assert_eq!(q.order(&l), [0, 1, 2, 3]);
    }

    #[test]
    fn 영문에_붙은_번호는_번호만으로도_찾는다() {
        let l = lines(&[
            "316 계열은 절삭유를 진하게 탄다",
            "SUS316L은 이송을 낮춘다",
            "점검은 31일과 16일에 한다",
            "주문 3160번은 취소했다",
        ]);
        for q in ["SUS316", "316", "sus316l"] {
            let s = Query::words(q).scores(&l);
            assert!(s[0] > 0.0 && s[1] > 0.0, "{q}: {s:?}");
            assert!(s[2] == 0.0 && s[3] == 0.0, "{q}: {s:?}");
        }
        let s = Query::words("M12").scores(&lines(&["12일에 쉰다", "M12 볼트를 쓴다"]));
        assert!(s[0] == 0.0 && s[1] > 0.0, "{s:?}");
    }

    #[test]
    fn 붙인_글은_가볍게_센다() {
        let l = lines(&["하트 시스템: 뺐다", "점검 시간: 수요일"]);
        assert_eq!(
            best("점검 시간 알려줘\n> 하트 시스템 하트 시스템 이야기", &l),
            1
        );
    }
}
