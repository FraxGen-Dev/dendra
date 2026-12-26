#[derive(Debug, Clone, Copy)]
pub(super) struct Day {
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
    let low = value.to_ascii_lowercase();
    if recurring(&low) {
        return value.to_string();
    }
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
        format!("{head} ({when}부터 {core})")
    } else {
        format!("{head} (from {when}: {core})")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
