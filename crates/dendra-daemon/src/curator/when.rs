#[derive(Debug, Clone, Copy)]
pub(crate) struct Day {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Day {
    /// `YYYY-MM-DD`.
    pub fn parse(s: &str) -> Option<Day> {
        let mut p = s.get(..10)?.split('-');
        let year = p.next()?.parse().ok()?;
        let month = p.next()?.parse().ok().filter(|m| (1..=12).contains(m))?;
        let day = p.next()?.parse().ok().filter(|d| (1..=31).contains(d))?;
        Some(Day { year, month, day })
    }

    fn months(self, n: i32) -> (i32, u32) {
        let all = self.year * 12 + self.month as i32 - 1 + n;
        (all.div_euclid(12), all.rem_euclid(12) as u32 + 1)
    }

    fn next(self) -> Day {
        let leap = self.year % 4 == 0 && (self.year % 100 != 0 || self.year % 400 == 0);
        let last = match self.month {
            4 | 6 | 9 | 11 => 30,
            2 => 28 + u32::from(leap),
            _ => 31,
        };
        if self.day < last {
            return Day {
                day: self.day + 1,
                ..self
            };
        }
        let (year, month) = self.months(1);
        Day {
            year,
            month,
            day: 1,
        }
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn recurring(low: &str) -> bool {
    [
        "매달", "매월", "매년", "매주", "마다", "익월", "every ", "each ", "monthly", "yearly",
    ]
    .iter()
    .any(|w| low.contains(w))
}

fn bounded(rest: &str) -> bool {
    let r = rest.trim_start();
    let r = r.trim_start_matches(|c: char| c.is_ascii_digit());
    let r = ["일", "말일", "말", "초", "중순"]
        .iter()
        .find_map(|p| r.strip_prefix(p))
        .unwrap_or(r)
        .trim_start();
    r.starts_with("부터") || r.starts_with("까지")
}

fn swap(text: &str, from: &str, to: &str, ok: impl Fn(&str, &str) -> bool) -> String {
    let low = text.to_ascii_lowercase();
    let mut out = String::new();
    let mut last = 0;
    for (at, m) in low.match_indices(from) {
        let end = at + m.len();
        if at >= last && ok(&low[..at], &low[end..]) {
            out.push_str(&text[last..at]);
            out.push_str(to);
            last = end;
        }
    }
    out.push_str(&text[last..]);
    out
}

pub(super) fn dated(value: &str, today: Day) -> String {
    if recurring(&value.to_ascii_lowercase()) {
        return value.to_string();
    }
    reckoned(value, today)
}

pub(super) fn settled(rule: &str, today: Day) -> String {
    let from_then = |_: &str, after: &str| {
        let r = after
            .strip_prefix("부터")
            .map(|r| r.strip_prefix('는').unwrap_or(r).trim_start());
        r.is_some_and(|r| {
            let unit = r.trim_start_matches(|c: char| c.is_ascii_digit());
            let long = ["일", "개월", "달", "주", "년", "시간", "영업일"];
            unit.len() == r.len() || !long.iter().any(|u| unit.trim_start().starts_with(u))
        })
    };
    let day = format!("{}년 {}월 {}일", today.year, today.month, today.day);
    let v = swap(rule, "오늘", &day, from_then);
    let year = today.year + i32::from(today.month > 2);
    swap(&v, "새해", &format!("{year}년 1월"), from_then)
}

pub(super) fn reckoned(value: &str, today: Day) -> String {
    let ym = |n: i32| {
        let (y, m) = today.months(n);
        format!("{y}년 {m}월")
    };
    let mut v = value.to_string();
    for (words, n) in [
        (["다다음 달", "다다음달"], 2),
        (["다음 달", "다음달"], 1),
        (["이번 달", "이번달"], 0),
    ] {
        for w in words {
            v = swap(&v, w, &ym(n), |before, after| {
                !before.ends_with('다') && bounded(after)
            });
        }
    }
    for (w, n) in [("내년", 1), ("올해", 0)] {
        v = swap(&v, w, &format!("{}년", today.year + n), |_, after| {
            let r = after.trim_start();
            let month = r.trim_start_matches(|c: char| c.is_ascii_digit());
            (month.len() < r.len() && month.starts_with('월')) || bounded(after)
        });
    }
    let to = format!("{}년 {}월 {}일", today.year, today.month, today.day);
    v = swap(&v, "오늘", &to, |_, after| bounded(after));
    let new_year = today.year + i32::from(today.month > 2);
    v = swap(&v, "새해", &format!("{new_year}년 1월"), |_, after| {
        bounded(after)
    });
    let mut day = today;
    for w in ["내일", "모레"] {
        day = day.next();
        let to = format!("{}년 {}월 {}일", day.year, day.month, day.day);
        v = swap(&v, w, &to, |_, after| bounded(after));
    }
    let word = |before: &str, after: &str| {
        !before.ends_with(|c: char| c.is_ascii_alphanumeric())
            && !after.starts_with(|c: char| c.is_ascii_alphanumeric())
            && !before.ends_with("of ")
            && !before.ends_with("the ")
    };
    for (w, n) in [("next month", 1), ("this month", 0)] {
        let (y, m) = today.months(n);
        v = swap(&v, w, &format!("{} {y}", MONTHS[m as usize - 1]), word);
    }
    for (i, name) in MONTHS.iter().enumerate() {
        let year = today.year + i32::from((i as u32) < today.month);
        let w = format!("next {}", name.to_ascii_lowercase());
        v = swap(&v, &w, &format!("{name} {year}"), word);
    }
    v = swap(&v, "next year", &(today.year + 1).to_string(), word);
    v
}

pub(super) fn undated(value: &str, said: &str, today: Day) -> String {
    let mut v = value.to_string();
    let mut left = said.to_ascii_lowercase();
    let mut day = today;
    for w in ["오늘", "방금", "today"] {
        if left.contains(w) {
            v = cut_day(&v, today);
        }
    }
    for w in ["내일", "모레"] {
        day = day.next();
        if left.contains(w) {
            v = cut_day(&v, day);
        }
    }
    if ["다음 주", "다음주", "담주", "next week"]
        .iter()
        .any(|w| left.contains(w))
    {
        let mut d = today;
        for _ in 0..13 {
            d = d.next();
            v = cut_day(&v, d);
        }
    }
    for w in [
        "다다음 달",
        "다다음달",
        "다음 달",
        "다음달",
        "이번 달",
        "이번달",
        "새해",
        "내년",
        "올해",
    ] {
        if left.contains(w) {
            left = left.replace(w, " ");
            let to = reckoned(&format!("{w}부터"), today);
            if let Some((_, _, _, y, m, _)) = since(&to, today) {
                let (py, pm) = Day {
                    year: y,
                    month: m,
                    day: 1,
                }
                .months(-1);
                let last = (28..=31)
                    .rev()
                    .find(|d| {
                        let day = Day {
                            year: py,
                            month: pm,
                            day: *d,
                        };
                        day.next().day == 1
                    })
                    .unwrap_or(31);
                v = cut_day(
                    &v,
                    Day {
                        year: py,
                        month: pm,
                        day: last,
                    },
                );
                v = v.replace(&format!("{py}년 {pm}월"), " ");
                v = cut_day(
                    &v,
                    Day {
                        year: y,
                        month: m,
                        day: 1,
                    },
                );
            }
            v = v.replace(to.trim_end_matches("부터"), " ");
        }
    }
    for w in ["next month", "this month", "next year"] {
        if left.contains(w) {
            v = v.replace(&reckoned(w, today), " ");
        }
    }
    for y in [today.year, today.year + 1] {
        let y = format!("{y}년 ");
        v = swap(&v, &y, "", |_, after| {
            let n = after.trim_start_matches(|c: char| c.is_ascii_digit());
            n.len() < after.len() && n.starts_with('월')
        });
    }
    v
}

fn cut_day(text: &str, d: Day) -> String {
    let (y, m, n) = (d.year, d.month, d.day);
    [
        format!("{y}년 {m}월 {n}일"),
        format!("{y}-{m:02}-{n:02}"),
        format!("{y}.{m}.{n}"),
        format!("{m}월 {n}일"),
    ]
    .iter()
    .fold(text.to_string(), |t, w| t.replace(w.as_str(), " "))
}

fn since(value: &str, today: Day) -> Option<(usize, usize, String, i32, u32, u32)> {
    if let Some(end) = value.find("부터") {
        let head = &value[..end];
        let start = head
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_ascii_digit() || " 년월일".contains(*c))
            .last()
            .map(|(i, _)| i)?;
        let when = head[start..].trim();
        let number = |mark: char| -> Option<u32> {
            let at = when.find(mark)?;
            let digits: String = when[..at]
                .chars()
                .rev()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.chars().rev().collect::<String>().parse().ok()
        };
        let month = number('월').filter(|m| (1..=12).contains(m))?;
        let year = number('년').map_or(today.year + i32::from(month < today.month), |y| y as i32);
        let day = number('일').unwrap_or(1);
        let start = start + head[start..].len() - head[start..].trim_start().len();
        return Some((
            start,
            end + "부터".len(),
            when.to_string(),
            year,
            month,
            day,
        ));
    }
    let low = value.to_ascii_lowercase();
    for lead in ["from ", "starting ", "as of "] {
        for (at, _) in low.match_indices(lead) {
            let rest = &low[at + lead.len()..];
            let Some((i, name)) = MONTHS
                .iter()
                .enumerate()
                .find(|(_, n)| rest.starts_with(&n.to_ascii_lowercase()))
            else {
                continue;
            };
            let tail = &rest[name.len()..];
            let digits: String = tail
                .trim_start()
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            let month = i as u32 + 1;
            let (year, len) = match digits.parse::<i32>() {
                Ok(y) if digits.len() == 4 => (y, tail.len() - tail.trim_start().len() + 4),
                _ => (today.year + i32::from(month < today.month), 0),
            };
            let end = at + lead.len() + name.len() + len;
            let when = value[at + lead.len()..end].to_string();
            return Some((at, end, when, year, month, 1));
        }
    }
    None
}

pub(super) fn keep_current(old: &str, new: &str, today: Day) -> Option<String> {
    let (start, end, when, year, month, day) = since(new, today)?;
    if (year, month, day) <= (today.year, today.month, today.day) {
        return None;
    }
    let head = match old.rfind(['(', '（']) {
        Some(at)
            if old[at..].contains("부터") || old[at..].to_ascii_lowercase().contains("from ") =>
        {
            old[..at].trim()
        }
        _ => old.trim(),
    };
    if head.is_empty() || new.starts_with(head) {
        return None;
    }
    let rest = format!("{} {}", &new[..start], &new[end..]);
    let core = rest
        .replace("()", " ")
        .replace("( )", " ")
        .replace("（）", " ");
    let core = core
        .trim()
        .trim_matches(|c: char| " ,:;·()（）".contains(c))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let core = core.replace("( ", "(").replace(" )", ")");
    if core.is_empty() || core == head {
        return None;
    }
    Some(if new.contains("부터") {
        let when = if when.contains('년') {
            when
        } else {
            format!("{year}년 {when}")
        };
        format!("{head} ({when}부터 {core})")
    } else {
        format!("{head} (from {when}: {core})")
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Turned {
    pub now: String,
    pub new: String,
    pub when: String,
}

const NOT_VALUE: [&str; 9] = [
    "적용",
    "시행",
    "유효",
    "사용",
    "변경",
    "예정",
    "바뀜",
    "바뀐",
    "그대로",
];

fn date_head(s: &str) -> Option<(Option<i32>, u32, Option<u32>, &str)> {
    let mut rest = s.trim();
    let mut take = |mark: char| -> Option<u32> {
        let n = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let digits = &rest[..rest.len() - n.len()];
        let after = n.strip_prefix(mark)?;
        let v = digits.parse().ok()?;
        rest = after.trim_start();
        Some(v)
    };
    let year = take('년');
    let month = take('월');
    let day = month.and_then(|_| take('일'));
    let month = month.or(year.map(|_| 1))?;
    ((1..=12).contains(&month) && day.is_none_or(|d| (1..=31).contains(&d))).then_some((
        year.map(|y| y as i32),
        month,
        day,
        rest,
    ))
}

fn reached(year: Option<i32>, month: u32, day: u32, today: Day) -> bool {
    match year {
        Some(y) => (y, month, day) <= (today.year, today.month, today.day),
        None => match (today.month + 12 - month) % 12 {
            0 => day <= today.day,
            n => n <= 2,
        },
    }
}

pub(crate) fn turned(value: &str, today: Day) -> Option<Turned> {
    if recurring(&value.to_ascii_lowercase()) || value.contains("까지") {
        return None;
    }
    let now = value[..value.find('(')?].trim();
    if now.is_empty() {
        return None;
    }
    let mut at = 0;
    while let Some(a) = value[at..].find('(').map(|i| at + i) {
        let b = a + value[a..].find(')')?;
        at = b + 1;
        let Some((when, scope, due, body)) = later(&value[a + 1..b], today) else {
            continue;
        };
        if !due {
            return None;
        }
        let (core, note) = body
            .split_once(", ")
            .map_or((body, ""), |(c, n)| (c.trim(), n.trim()));
        if core.is_empty() || core == now || NOT_VALUE.iter().any(|w| core.starts_with(w)) {
            return None;
        }
        let mut new = core.to_string();
        if scope {
            new.push_str(&format!(" ({when}부터)"));
        }
        if !note.is_empty() {
            new.push_str(&format!(" ({note})"));
        }
        for other in [value[now.len()..a].trim(), value[at..].trim()] {
            if !other.is_empty() {
                new.push(' ');
                new.push_str(other);
            }
        }
        return Some(Turned {
            now: now.to_string(),
            new,
            when,
        });
    }
    None
}

fn later(inside: &str, today: Day) -> Option<(String, bool, bool, &str)> {
    if let Some((w, body)) = inside.split_once("부터") {
        let (year, month, day, scope) = date_head(w)?;
        if scope.contains([',', '.', ';', ':']) || scope.chars().count() > 12 {
            return None;
        }
        return Some((
            w.trim().to_string(),
            !scope.is_empty(),
            reached(year, month, day.unwrap_or(1), today),
            body.trim(),
        ));
    }
    let (start, end, when, year, month, day) = since(inside, today)?;
    if start != 0 {
        return None;
    }
    let body = inside[end..].trim_start_matches([':', ',', ' ']).trim();
    let year = when.chars().any(|c| c.is_ascii_digit()).then_some(year);
    Some((when, false, reached(year, month, day, today), body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 규칙의_오늘부터는_실제_날로_적는다() {
        let d = Day::parse("2026-12-29").unwrap();
        for (a, b) in [
            (
                "가위는 오늘부터 서랍에 둔다",
                "가위는 2026년 12월 29일부터 서랍에 둔다",
            ),
            (
                "택배 마감은 오늘부터 4시다",
                "택배 마감은 2026년 12월 29일부터 4시다",
            ),
            (
                "점검은 새해부터 화요일에 한다",
                "점검은 2027년 1월부터 화요일에 한다",
            ),
        ] {
            assert_eq!(settled(a, d), b);
        }
        for same in [
            "가입한 다음 달부터 요금을 받는다",
            "접수한 건은 내일부터 처리한다",
            "반납은 오늘부터 3일 안에 받는다",
            "오늘까지 온 문의는 오늘 답한다",
            "오늘의 할 일은 아침에 적는다",
        ] {
            assert_eq!(settled(same, d), same);
        }
    }

    #[test]
    fn 때가_된_값을_새_값으로_쓴다() {
        let day = |s| Day::parse(s).unwrap();
        for (value, today, new) in [
            (
                "25일 (2027년 1월부터 20일, 12월 마감은 그대로 25일)",
                "2027-01-01",
                Some("20일 (12월 마감은 그대로 25일)"),
            ),
            (
                "1000만원 (2027년 1월 견적부터 1,100만원) (이미 나간 견적은 그대로)",
                "2027-01-04",
                Some("1,100만원 (2027년 1월 견적부터) (이미 나간 견적은 그대로)"),
            ),
            ("38% (2월부터 40%)", "2027-02-01", Some("40%")),
            ("38% (2월부터 40%)", "2027-04-30", Some("40%")),
            (
                "월세 (임대) (2027년부터 전세)",
                "2027-01-01",
                Some("전세 (임대)"),
            ),
            (
                "25th (from January 2027: month end)",
                "2027-01-02",
                Some("month end"),
            ),
            ("$30 (from March: $40)", "2027-03-01", Some("$40")),
            ("38% (2월부터 40%)", "2026-12-27", None),
            ("$30 (from March: $40)", "2026-12-27", None),
            ("25일 (2027년 1월부터 20일)", "2026-12-31", None),
            ("25일 (2027년 1월 15일부터 20일)", "2027-01-14", None),
            ("38% (2월부터 40%)", "2027-06-01", None),
            ("9만원 (2027년 1월부터 적용)", "2027-02-01", None),
            ("1,100만원 (2027년 1월 견적부터)", "2027-02-01", None),
            ("10시 (3월부터 10월까지 9시)", "2027-03-02", None),
            ("10시 (매년 3월부터 9시)", "2027-03-02", None),
            ("2027년 1월 5일(화)부터 격주 화요일", "2027-02-01", None),
            (
                "1100만원 (단가와 따로이며, 처음부터 1,100만원)",
                "2027-02-01",
                None,
            ),
            ("7일", "2027-02-01", None),
        ] {
            assert_eq!(
                turned(value, day(today)).map(|t| t.new).as_deref(),
                new,
                "{value} {today}"
            );
        }
        let once = turned(
            "1000만원 (2027년 1월 견적부터 1,100만원)",
            day("2027-01-04"),
        )
        .unwrap();
        assert_eq!(
            (once.now.as_str(), once.when.as_str()),
            ("1000만원", "2027년 1월 견적")
        );
        assert_eq!(turned(&once.new, day("2027-01-04")), None);
        assert_eq!(
            keep_current("38%", "2월부터 40%", DAY).as_deref(),
            Some("38% (2027년 2월부터 40%)")
        );
    }

    const DAY: Day = Day {
        year: 2026,
        month: 12,
        day: 24,
    };

    #[test]
    fn 때를_실제_달로() {
        for (from, to) in [
            ("말일 (다음달부터)", "말일 (2027년 1월부터)"),
            ("다음 달부터 말일", "2027년 1월부터 말일"),
            ("내년 1월부터 말일", "2027년 1월부터 말일"),
            ("950만 원 (이번 달부터)", "950만 원 (2026년 12월부터)"),
            ("다음 달 15일부터 새 가격", "2027년 1월 15일부터 새 가격"),
            ("올해까지 무료", "2026년까지 무료"),
            ("내일부터 휴무", "2026년 12월 25일부터 휴무"),
            ("month end from next month", "month end from January 2027"),
            ("starting next March", "starting March 2027"),
            ("until next year", "until 2027"),
            ("다음 달 10일 지급", "다음 달 10일 지급"),
            ("매달 다음 달부터", "매달 다음 달부터"),
            ("조만간 인상", "조만간 인상"),
            ("새해부터 오후 3시", "2027년 1월부터 오후 3시"),
            ("새해 인사", "새해 인사"),
            ("오늘 받는 예약", "오늘 받는 예약"),
            (
                "paid on the 10th of next month",
                "paid on the 10th of next month",
            ),
            ("내년 목표 매출", "내년 목표 매출"),
        ] {
            assert_eq!(dated(from, DAY), to, "{from}");
        }
    }

    #[test]
    fn 앞날의_값은_지금_값을_남긴다() {
        for new in ["말일 (다음달부터)", "다음 달부터 말일", "내년 1월부터 말일"]
        {
            let v = dated(new, DAY);
            assert_eq!(
                keep_current("25일", &v, DAY).as_deref(),
                Some("25일 (2027년 1월부터 말일)"),
                "{new}"
            );
        }
        assert_eq!(
            keep_current("25일 (2027년 1월부터 말일)", "2027년 2월부터 20일", DAY).as_deref(),
            Some("25일 (2027년 2월부터 20일)")
        );
        assert_eq!(
            keep_current("25th", "month end from January 2027", DAY).as_deref(),
            Some("25th (from January 2027: month end)")
        );
        for new in [
            "950만 원 (2026년 12월부터, 이미 나간 견적은 900만 원 그대로)",
            "말일",
            "25일 (2027년 1월부터 말일)",
        ] {
            assert_eq!(keep_current("25일", new, DAY), None, "{new}");
        }
    }
}
