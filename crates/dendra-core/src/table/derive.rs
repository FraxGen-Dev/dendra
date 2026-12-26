use crate::t;

use super::{Num, cell, scaled};

pub(super) fn date(s: &str) -> Option<(u32, u32, u32)> {
    let b = s.trim().as_bytes();
    let digits = |from: usize, to: usize| -> Option<u32> {
        b.get(from..to)?.iter().try_fold(0u32, |n, c| {
            c.is_ascii_digit().then(|| n * 10 + u32::from(c - b'0'))
        })
    };
    let ends = |at: usize| b.len() == at || matches!(b[at], b' ' | b'T');
    let (y, m, d) = match *b.get(4)? {
        sep @ (b'-' | b'/' | b'.') if b.len() >= 10 && b[7] == sep && ends(10) => {
            (digits(0, 4)?, digits(5, 7)?, digits(8, 10)?)
        }
        _ if b.len() >= 8 && ends(8) => (digits(0, 4)?, digits(4, 6)?, digits(6, 8)?),
        _ => return None,
    };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let last = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u32::from(leap),
        _ => return None,
    };
    ((1900..2200).contains(&y) && (1..=last).contains(&d)).then_some((y, m, d))
}

fn day_number((y, m, d): (u32, u32, u32)) -> i64 {
    let (y, m, d) = (i64::from(y), i64::from(m), i64::from(d));
    let y = y - i64::from(m < 3);
    let m = (m + 9) % 12;
    365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d
}

pub(super) fn days_between(later: &str, earlier: &str) -> Option<i64> {
    Some(day_number(date(later)?) - day_number(date(earlier)?))
}

#[derive(Default)]
pub(super) struct Columns {
    pub first: Vec<String>,
    pub second: Vec<String>,
    pub same_keys: Vec<String>,
    pub derived: Vec<String>,
}

fn position(header: &[String], name: &str) -> Option<usize> {
    header.iter().position(|h| h == name).or_else(|| {
        let low = name.to_lowercase();
        header.iter().position(|h| h.to_lowercase() == low)
    })
}

impl Columns {
    pub fn width(&self) -> usize {
        self.first.len() + self.second.len() + self.derived.len()
    }

    pub fn shown(&self) -> Vec<String> {
        let both = |h: &String, other: &[String]| position(other, h).is_some();
        let first =
            self.first.iter().map(
                |h| match both(h, &self.second) && !both(h, &self.same_keys) {
                    true => format!("1.{h}"),
                    false => h.clone(),
                },
            );
        let second = self.second.iter().map(|h| match both(h, &self.first) {
            true => format!("2.{h}"),
            false => h.clone(),
        });
        first.chain(second).chain(self.derived.clone()).collect()
    }

    pub fn find(&self, name: &str) -> Result<usize, String> {
        let name = name.trim();
        let n = self.first.len();
        if let Some(i) = position(&self.derived, name) {
            return Ok(n + self.second.len() + i);
        }
        match (position(&self.first, name), position(&self.second, name)) {
            (Some(i), None) => return Ok(i),
            (None, Some(j)) => return Ok(n + j),
            (Some(i), Some(_)) => {
                if position(&self.same_keys, name).is_some() {
                    return Ok(i);
                }
                return Err(t!(
                    "두 표에 모두 있는 열입니다: {name}. 첫 표는 1.{name}, 둘째 표는 2.{name}로 적어 주십시오.",
                    name = name
                ));
            }
            (None, None) => {}
        }
        if !self.second.is_empty() {
            let found = match name.split_once('.') {
                Some(("1", rest)) => position(&self.first, rest),
                Some(("2", rest)) => position(&self.second, rest).map(|j| n + j),
                _ => None,
            };
            if let Some(i) = found {
                return Ok(i);
            }
        }
        Err(t!(
            "그런 열이 없습니다: {name}. 있는 열: {columns}",
            name = name,
            columns = self
                .shown()
                .iter()
                .map(|h| cell(h))
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }

    pub fn days(&self, text: &str) -> Result<(String, usize, usize), String> {
        let bad = || {
            t!(
                "--days는 \"이름=나중 날짜 열-먼저 날짜 열\" 꼴입니다: {text}",
                text = text
            )
        };
        let (name, rest) = match text.split_once('=') {
            Some((n, r)) => (n.trim(), r),
            None => ("days", text),
        };
        if name.is_empty() {
            return Err(bad());
        }
        let mut why = None;
        for (at, _) in rest.match_indices('-') {
            match (self.find(&rest[..at]), self.find(&rest[at + 1..])) {
                (Ok(a), Ok(b)) => return Ok((name.to_string(), a, b)),
                (Err(e), _) | (_, Err(e)) => why = Some(e),
            }
        }
        Err(why.unwrap_or_else(bad))
    }
}

pub(super) struct Term<'a> {
    pub func: Func,
    pub column: Option<&'a str>,
    pub wheres: Vec<&'a str>,
    pub text: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Func {
    Sum,
    Count,
    Distinct,
}

fn bad_ratio(text: &str) -> String {
    t!(
        "--ratio와 --percent는 \"이름=셈/셈\" 꼴이고 셈은 sum(열), distinct(열), count()입니다. 괄호 안에 쉼표로 조건을 \
         붙입니다(예: D1=distinct(user,days=1)/distinct(user)): {text}",
        text = text
    )
}

fn split_top(s: &str, by: char) -> Vec<&str> {
    let (mut depth, mut from, mut out) = (0i32, 0, Vec::new());
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == by && depth == 0 => {
                out.push(&s[from..i]);
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

fn term<'a>(s: &'a str, whole: &str) -> Result<Term<'a>, String> {
    let s = s.trim();
    let (name, inner) = s
        .strip_suffix(')')
        .and_then(|x| x.split_once('('))
        .ok_or_else(|| bad_ratio(whole))?;
    let func = match name.trim() {
        "sum" => Func::Sum,
        "count" => Func::Count,
        "distinct" => Func::Distinct,
        _ => return Err(bad_ratio(whole)),
    };
    let mut args: Vec<&str> = split_top(inner, ',')
        .into_iter()
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .collect();
    let column = match func {
        Func::Count => None,
        _ if args.is_empty() => return Err(bad_ratio(whole)),
        _ => Some(args.remove(0)),
    };
    Ok(Term {
        func,
        column,
        wheres: args,
        text: s,
    })
}

pub(super) fn ratio(text: &str) -> Result<(&str, Term<'_>, Term<'_>), String> {
    let open = text.find('(').ok_or_else(|| bad_ratio(text))?;
    let (label, rest) = match text[..open].split_once('=') {
        Some((label, _)) => (label.trim(), &text[label.len() + 1..]),
        None => (text.trim(), text),
    };
    let sides = split_top(rest, '/');
    let [top, bottom] = sides[..] else {
        return Err(bad_ratio(text));
    };
    Ok((label, term(top, text)?, term(bottom, text)?))
}

pub(super) fn divide(a: Num, b: Num, percent: bool) -> Option<(String, f64)> {
    let scale = a.scale.max(b.scale);
    let (a, b) = (scaled(a, scale)?, scaled(b, scale)?);
    if b == 0 {
        return None;
    }
    let (top, bottom) = (a.unsigned_abs().checked_mul(10_000)?, b.unsigned_abs());
    let mut q = top / bottom;
    if top % bottom >= bottom - top % bottom {
        q += 1;
    }
    let v = i128::try_from(q).ok()?;
    let v = if (a < 0) != (b < 0) { -v } else { v };
    let n = Num {
        v,
        scale: if percent { 2 } else { 4 },
    };
    let mut text = super::show(n);
    let order = super::approx(n);
    if percent {
        text.push('%');
    }
    Some((text, order))
}
