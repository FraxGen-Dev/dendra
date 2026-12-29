use dendra_core::personal::links::values;

#[derive(Debug, Clone, Copy)]
pub(super) struct Clock {
    pub at: (usize, usize),
    hour: u32,
    minute: u32,
    sure: bool,
}

impl Clock {
    pub fn same(&self, o: &Clock) -> bool {
        self.minute == o.minute
            && if self.sure && o.sure {
                self.hour % 24 == o.hour % 24
            } else {
                self.hour % 12 == o.hour % 12
            }
    }
}

const UNITS: [(&str, u32); 14] = [
    ("하나", 1),
    ("한", 1),
    ("두", 2),
    ("세", 3),
    ("석", 3),
    ("네", 4),
    ("넉", 4),
    ("다섯", 5),
    ("여섯", 6),
    ("일곱", 7),
    ("여덟", 8),
    ("아홉", 9),
    ("둘", 2),
    ("셋", 3),
];
const TENS: [(&str, u32); 10] = [
    ("열", 10),
    ("스물", 20),
    ("스무", 20),
    ("서른", 30),
    ("마흔", 40),
    ("쉰", 50),
    ("예순", 60),
    ("일흔", 70),
    ("여든", 80),
    ("아흔", 90),
];

fn worded(text: &str) -> Option<(usize, u32)> {
    let (tl, t) = TENS
        .iter()
        .find(|(w, _)| text.starts_with(w))
        .map_or((0, 0), |(w, n)| (w.len(), *n));
    let (ul, u) = UNITS
        .iter()
        .find(|(w, _)| text[tl..].starts_with(w))
        .map_or((0, 0), |(w, n)| (w.len(), *n));
    (t + u > 0).then_some((tl + ul, t + u))
}

fn starts(text: &str, i: usize) -> bool {
    text.is_char_boundary(i) && !text[..i].ends_with(|c: char| c.is_alphanumeric())
}

pub(super) fn clocks(text: &str) -> Vec<Clock> {
    let mut out = Vec::new();
    let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    for (i, c) in text.char_indices() {
        let part = ["오전", "오후", "새벽", "아침", "저녁", "밤", "낮"]
            .iter()
            .find(|p| text[..i].trim_end().ends_with(**p));
        if !starts(text, i) && !(c.is_ascii_digit() && part.is_some()) {
            continue;
        }
        let rest = &text[i..];
        let n = digits(rest);
        let (len, hour) = match n {
            0 => match worded(rest) {
                Some((l, h)) => (l + usize::from(rest[l..].starts_with(' ')), h),
                None => continue,
            },
            1 | 2 => (n, rest[..n].parse().unwrap_or(99)),
            _ => continue,
        };
        let tail = &rest[len..];
        let (end, minute, coded) = if n > 0
            && let Some(m) = tail.strip_prefix(':')
            && digits(m) == 2
            && !m[2..].starts_with(':')
        {
            (len + 3, m[..2].parse().unwrap_or(99), true)
        } else if let Some(m) = tail.strip_prefix('시')
            && !m.starts_with('간')
        {
            let gap = usize::from(m.starts_with(' '));
            let (after, k) = (&m[gap..], digits(&m[gap..]));
            let used = len + '시'.len_utf8();
            if after.starts_with('반') {
                (used + gap + '반'.len_utf8(), 30, false)
            } else if (1..=2).contains(&k) && after[k..].starts_with('분') {
                let m = after[..k].parse().unwrap_or(99);
                (used + gap + k + '분'.len_utf8(), m, false)
            } else {
                (used, 0, false)
            }
        } else {
            continue;
        };
        if hour > 24 || minute > 59 {
            continue;
        }
        let late = part.is_some_and(|p| ["오후", "저녁", "밤", "낮"].contains(p));
        out.push(Clock {
            at: (i, i + end),
            hour: if late && hour < 12 { hour + 12 } else { hour },
            minute,
            sure: part.is_some() || hour > 12 || (coded && rest.starts_with('0')),
        });
    }
    out
}

pub(super) fn day_runs(text: &str) -> Vec<String> {
    let c: Vec<char> = text.chars().collect();
    let day = |i: usize| c.get(i).is_some_and(|x| "월화수목금토일".contains(*x));
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if !day(i) || i > 0 && c[i - 1].is_alphanumeric() {
            i += 1;
            continue;
        }
        let (mut run, mut k) = (String::from(c[i]), i + 1);
        loop {
            let next = if day(k) {
                k
            } else if c.get(k).is_some_and(|x| "·,/~".contains(*x)) {
                k + 1 + usize::from(c.get(k + 1) == Some(&' '))
            } else {
                break;
            };
            if !day(next) {
                break;
            }
            run.push(c[next]);
            k = next + 1;
        }
        let named =
            c.get(k) == Some(&'욜') || c.get(k) == Some(&'요') && c.get(k + 1) == Some(&'일');
        let ends = c
            .get(k)
            .is_none_or(|x| !x.is_alphanumeric() || "만은는이에엔도로을를".contains(*x));
        let split = c[i..k].iter().any(|x| "·,/~".contains(*x));
        if named || run.chars().count() > 1 && (split || ends) {
            out.push(run);
        }
        i = k.max(i + 1);
    }
    out
}

fn counted(text: &str) -> Vec<String> {
    const NAMES: [&str; 27] = [
        "묶음", "켤레", "자리", "장", "개", "명", "번", "권", "칸", "줄", "팀", "살", "시간", "달",
        "병", "봉", "통", "대", "벌", "분", "곳", "건", "판", "회", "배", "주", "상자",
    ];
    text.char_indices()
        .filter(|(i, _)| starts(text, *i))
        .filter_map(|(i, _)| {
            let (len, n) = worded(&text[i..])?;
            let rest = text[i + len..].trim_start_matches(' ');
            let name = NAMES.iter().find(|w| rest.starts_with(**w))?;
            Some(format!("{n}{name}"))
        })
        .collect()
}

pub(super) fn said_as(said: &str, value: &str) -> Vec<String> {
    let own = values(said);
    let mut out: Vec<String> = values(value)
        .iter()
        .filter(|v| own.iter().any(|o| o.same(v)))
        .map(|v| value[v.at.0..v.at.1].to_string())
        .collect();
    let own = clocks(said);
    out.extend(
        clocks(value)
            .iter()
            .filter(|c| own.iter().any(|o| o.same(c)))
            .map(|c| value[c.at.0..c.at.1].to_string()),
    );
    out.extend(counted(said).into_iter().filter(|w| {
        value
            .match_indices(w.as_str())
            .any(|(i, _)| !value[..i].ends_with(|c: char| c.is_ascii_digit()))
    }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 꼴이_다른_시각과_수를_알아본다() {
        let same = |a: &str, b: &str| {
            let (x, y) = (clocks(a), clocks(b));
            assert!(x.len() == 1 && y.len() == 1, "{a} {x:?} / {b} {y:?}");
            x[0].same(&y[0])
        };
        for (a, b) in [
            ("오후 3시에 닫는다", "15시"),
            ("오후 세 시 반", "15:30"),
            ("1시라", "13:00"),
            ("12시부터", "12:00"),
            ("아침 9시 5분", "09:05"),
        ] {
            assert!(same(a, b), "{a} {b}");
        }
        for (a, b) in [
            ("오전 3시", "15시"),
            ("오후 3시", "15:30"),
            ("4시", "15:00"),
        ] {
            assert!(!same(a, b), "{a} {b}");
        }
        assert!(clocks("세 시간 걸린다. 3시간. 1.5배").is_empty());
        let said = "열다섯 장씩 묶고 스물두 개는 남겨. 오후 1시에 닫아";
        assert_eq!(
            said_as(said, "15장 한 묶음, 22개, 13:00, 13명, 115장"),
            ["13:00", "15장", "22개"]
        );
    }
}
