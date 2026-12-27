use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, Read};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::t;

mod derive;
mod join;

use derive::{Columns, Func, days_between};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spec {
    pub wheres: Vec<String>,
    pub by: Vec<String>,
    pub sum: Vec<String>,
    pub avg: Vec<String>,
    pub min: Vec<String>,
    pub max: Vec<String>,
    pub distinct: Vec<String>,
    pub count: bool,
    pub sort: Option<String>,
    pub top: Option<u32>,
    pub columns: bool,
    #[serde(default)]
    pub more: Vec<String>,
    #[serde(default)]
    pub join: Option<String>,
    #[serde(default)]
    pub on: Vec<String>,
    #[serde(default)]
    pub keep_unmatched: bool,
    #[serde(default)]
    pub days: Vec<String>,
    #[serde(default)]
    pub ratio: Vec<String>,
    #[serde(default)]
    pub percent: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub file: u64,
    pub row: usize,
    pub groups: usize,
    pub distinct: usize,
    pub held: usize,
    pub lines: usize,
    pub time: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            file: 300 * 1024 * 1024,
            row: 1024 * 1024,
            groups: 20_000,
            distinct: 200_000,
            held: 64 * 1024 * 1024,
            lines: 200,
            time: Duration::from_secs(60),
        }
    }
}

const DEFAULT_TOP: usize = 50;
const CELL: usize = 100;
const OUTPUT: usize = 30_000;
const ASKED: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Num {
    pub v: i128,
    pub scale: u32,
}

const MAX_SCALE: u32 = 10;

pub fn number(s: &str) -> Option<(Num, bool)> {
    let mut s = s.trim();
    let mut neg = false;
    if let Some(inner) = s.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
        neg = true;
        s = inner.trim();
    }
    let money = |x: &str| -> String {
        x.trim_start_matches(['₩', '￦', '$'])
            .trim_start()
            .to_string()
    };
    let mut s = money(s);
    if let Some(rest) = s.strip_prefix(['-', '−', '+']) {
        if neg {
            return None;
        }
        neg = !s.starts_with('+');
        s = money(rest.trim_start());
    }
    let percent = s.ends_with('%');
    let s = s
        .strip_suffix('%')
        .or_else(|| s.strip_suffix('원'))
        .unwrap_or(&s)
        .trim_end();
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i, f),
        None => (s, ""),
    };
    let digits = |x: &str| x.bytes().all(|b| b.is_ascii_digit());
    if int.contains(',') {
        let mut groups = int.split(',');
        let first = groups.next()?;
        if first.is_empty()
            || first.len() > 3
            || !digits(first)
            || groups.any(|g| g.len() != 3 || !digits(g))
        {
            return None;
        }
    } else if !digits(int) {
        return None;
    }
    if (int.is_empty() && frac.is_empty()) || !digits(frac) {
        return None;
    }
    let scale = u32::try_from(frac.len()).ok()?;
    let all: String = int
        .chars()
        .filter(|c| *c != ',')
        .chain(frac.chars())
        .collect();
    if scale > MAX_SCALE || all.len() > 30 {
        return None;
    }
    let v: i128 = if all.is_empty() { 0 } else { all.parse().ok()? };
    Some((
        Num {
            v: if neg { -v } else { v },
            scale,
        },
        percent,
    ))
}

fn scaled(n: Num, scale: u32) -> Option<i128> {
    n.v.checked_mul(10i128.checked_pow(scale.checked_sub(n.scale)?)?)
}

fn add(a: Num, b: Num) -> Option<Num> {
    let scale = a.scale.max(b.scale);
    Some(Num {
        v: scaled(a, scale)?.checked_add(scaled(b, scale)?)?,
        scale,
    })
}

fn compare(a: Num, b: Num) -> std::cmp::Ordering {
    let scale = a.scale.max(b.scale);
    match (scaled(a, scale), scaled(b, scale)) {
        (Some(a), Some(b)) => a.cmp(&b),
        _ => approx(a)
            .partial_cmp(&approx(b))
            .unwrap_or(std::cmp::Ordering::Equal),
    }
}

fn approx(n: Num) -> f64 {
    n.v as f64 / 10f64.powi(n.scale as i32)
}

pub fn show(n: Num) -> String {
    let neg = n.v < 0;
    let mut d = n.v.unsigned_abs().to_string();
    let scale = n.scale as usize;
    if scale > 0 {
        if d.len() <= scale {
            d = "0".repeat(scale + 1 - d.len()) + &d;
        }
        d.insert(d.len() - scale, '.');
    }
    if neg {
        d.insert(0, '-');
    }
    d
}

fn average(total: Num, n: u64) -> Option<String> {
    let scale = total.scale.max(4);
    let v = scaled(total, scale)?;
    let n = i128::from(n);
    let q = v / n;
    let r = v % n;
    let q = if r.unsigned_abs() * 2 >= n.unsigned_abs() {
        q + v.signum()
    } else {
        q
    };
    let mut out = show(Num { v: q, scale });
    let keep = total.scale as usize;
    if let Some(dot) = out.find('.') {
        while out.len() - dot - 1 > keep && out.ends_with('0') {
            out.pop();
        }
        if out.ends_with('.') {
            out.pop();
        }
    }
    Some(out)
}

fn code_like(s: &str) -> bool {
    let b = s.trim().trim_start_matches('-').as_bytes();
    b.len() > 1 && b[0] == b'0' && b[1].is_ascii_digit()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Unknown,
    Utf8,
    Cp949,
}

#[cfg(windows)]
fn cp949(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{MB_ERR_INVALID_CHARS, MultiByteToWideChar};
    let len = i32::try_from(bytes.len()).ok()?;
    let mut wide = vec![0u16; bytes.len()];
    let n = unsafe {
        MultiByteToWideChar(
            949,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            len,
            wide.as_mut_ptr(),
            len,
        )
    };
    if n <= 0 {
        return None;
    }
    String::from_utf16(&wide[..n as usize]).ok()
}

#[cfg(not(windows))]
fn cp949(_: &[u8]) -> Option<String> {
    None
}

struct Rows<R> {
    input: R,
    encoding: Encoding,
    delim: Option<char>,
    line: u64,
    limit: usize,
}

impl<R: BufRead> Rows<R> {
    fn physical(&mut self) -> Result<Option<String>, String> {
        let mut buf = Vec::new();
        let n = (&mut self.input)
            .take(self.limit as u64 + 1)
            .read_until(b'\n', &mut buf)
            .map_err(|e| t!("파일을 읽지 못했습니다: {e}", e = e))?;
        if n == 0 {
            return Ok(None);
        }
        self.line += 1;
        if buf.len() > self.limit {
            return Err(t!(
                "{line}번째 줄이 한 줄 한도(1MB)를 넘어 멈췄습니다.",
                line = self.line
            ));
        }
        if self.line == 1 {
            if buf.starts_with(&[0xff, 0xfe]) || buf.starts_with(&[0xfe, 0xff]) {
                return Err(t!("UTF-16 파일은 읽지 못합니다. UTF-8로 저장해 주십시오.").into());
            }
            if buf.starts_with(&[0xef, 0xbb, 0xbf]) {
                buf.drain(..3);
                self.encoding = Encoding::Utf8;
            }
        }
        if buf.contains(&0) {
            return Err(t!("글자 파일이 아닙니다(CSV나 TSV만 읽습니다).").into());
        }
        if self.encoding != Encoding::Cp949 {
            match std::str::from_utf8(&buf) {
                Ok(s) => {
                    if !buf.is_ascii() {
                        self.encoding = Encoding::Utf8;
                    }
                    return Ok(Some(s.to_string()));
                }
                Err(_) if self.encoding == Encoding::Unknown => self.encoding = Encoding::Cp949,
                Err(_) => return Err(self.bad_bytes()),
            }
        }
        cp949(&buf).map(Some).ok_or_else(|| self.bad_bytes())
    }

    fn bad_bytes(&self) -> String {
        t!(
            "{line}번째 줄의 글자를 읽지 못했습니다. UTF-8이나 CP949(Windows)로 저장해 주십시오.",
            line = self.line
        )
    }

    fn next(&mut self) -> Result<Option<Vec<String>>, String> {
        let mut fields = Vec::new();
        let mut field = String::new();
        let mut quoted = false;
        let mut bytes = 0usize;
        loop {
            let Some(line) = self.physical()? else {
                if quoted {
                    return Err(t!("따옴표가 닫히지 않은 채 파일이 끝났습니다.").into());
                }
                return Ok(None);
            };
            bytes += line.len();
            if bytes > self.limit {
                return Err(t!(
                    "{line}번째 줄 앞의 한 행이 1MB를 넘어 멈췄습니다(닫히지 않은 따옴표일 수 있습니다).",
                    line = self.line
                ));
            }
            let delim = *self.delim.get_or_insert_with(|| guess(&line));
            let mut chars = line.chars().peekable();
            while let Some(c) = chars.next() {
                if quoted {
                    if c != '"' {
                        field.push(c);
                    } else if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        quoted = false;
                    }
                } else if c == '"' && field.is_empty() {
                    quoted = true;
                } else if c == delim {
                    fields.push(std::mem::take(&mut field));
                } else if c == '\n' || c == '\r' && chars.peek() == Some(&'\n') {
                    break;
                } else {
                    field.push(c);
                }
            }
            if !quoted {
                fields.push(field);
                return Ok(Some(fields));
            }
        }
    }
}

fn guess(line: &str) -> char {
    let mut n = [0usize; 3];
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => n[0] += 1,
            '\t' if !quoted => n[1] += 1,
            ';' if !quoted => n[2] += 1,
            _ => {}
        }
    }
    if n[1] > n[0] && n[1] >= n[2] {
        '\t'
    } else if n[2] > n[0] {
        ';'
    } else {
        ','
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Has,
}

struct Where {
    column: usize,
    op: Op,
    text: String,
    num: Option<Num>,
}

fn split_where(w: &str) -> Result<(&str, Op, &str), String> {
    let bad = || t!("--where는 \"열=값\" 꼴입니다(= != < <= > >= ~): {w}", w = w);
    let at = w.find(['=', '!', '<', '>', '~']).ok_or_else(bad)?;
    let (column, rest) = w.split_at(at);
    let (op, len) = [
        ("!=", Op::Ne),
        ("<=", Op::Le),
        (">=", Op::Ge),
        ("=", Op::Eq),
        ("<", Op::Lt),
        (">", Op::Gt),
        ("~", Op::Has),
    ]
    .iter()
    .find(|(s, _)| rest.starts_with(s))
    .map(|(s, op)| (*op, s.len()))
    .ok_or_else(bad)?;
    if column.trim().is_empty() {
        return Err(bad());
    }
    Ok((column.trim(), op, rest[len..].trim()))
}

impl Where {
    fn test(&self, cell: &str) -> Option<bool> {
        use std::cmp::Ordering;
        let cell = cell.trim();
        if self.op == Op::Has {
            return Some(cell.to_lowercase().contains(&self.text.to_lowercase()));
        }
        let cell_num = number(cell).map(|(n, _)| n);
        let numeric = match (cell_num, self.num) {
            (Some(a), Some(b)) if !code_like(cell) && !code_like(&self.text) => Some(compare(a, b)),
            _ => None,
        };
        match self.op {
            Op::Eq => Some(numeric.map_or(cell == self.text, |o| o == Ordering::Equal)),
            Op::Ne => Some(numeric.map_or(cell != self.text, |o| o != Ordering::Equal)),
            _ => {
                let order = match numeric {
                    Some(o) => o,
                    None if self.num.is_some() && cell_num.is_none() => return None,
                    None => cell.cmp(self.text.as_str()),
                };
                Some(match self.op {
                    Op::Lt => order == Ordering::Less,
                    Op::Le => order != Ordering::Greater,
                    Op::Gt => order == Ordering::Greater,
                    _ => order != Ordering::Less,
                })
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sum,
    Avg,
    Min,
    Max,
    Distinct,
    Count,
}

struct Want {
    kind: Kind,
    column: Option<usize>,
    wheres: Vec<Where>,
    label: String,
    hidden: bool,
}

struct Ratio {
    label: String,
    top: usize,
    bottom: usize,
    percent: bool,
}

#[derive(Default)]
struct Acc {
    total: Option<Num>,
    numbers: u64,
    bad: u64,
    best: Option<Num>,
    best_text: Option<String>,
    seen: HashSet<String>,
}

#[derive(Default)]
struct Notes {
    wrong_fields: u64,
    blank: u64,
    uncomparable: u64,
    ratio_uncomparable: u64,
    bad_date: u64,
    bad_days: u64,
    skipped: BTreeMap<usize, (u64, u64, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Whole,
    Year,
    Month,
    Day,
}

struct Group {
    rows: u64,
    acc: Vec<Acc>,
}

fn fresh(wants: &[Want]) -> Group {
    Group {
        rows: 0,
        acc: wants.iter().map(|_| Acc::default()).collect(),
    }
}

#[derive(Clone)]
struct Shown {
    text: String,
    num: Option<f64>,
}

fn cell(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(CELL)
        .collect();
    if s.chars().count() > CELL {
        out.push('…');
    }
    out
}

fn too_much(limits: Limits) -> String {
    t!(
        "들고 있을 글이 {max}MB를 넘어 멈췄습니다. 조건을 좁히거나 다른 열을 고르십시오.",
        max = limits.held / 1024 / 1024
    )
}

fn out_of_time(limits: Limits) -> String {
    t!(
        "시간 한도({secs}초)를 넘어 멈췄습니다. 조건을 좁히거나 파일을 나눠 주십시오.",
        secs = limits.time.as_secs()
    )
}

fn filter(columns: &Columns, w: &str) -> Result<Where, String> {
    let (column, op, text) = split_where(w)?;
    Ok(Where {
        column: columns.find(column)?,
        op,
        text: text.to_string(),
        num: number(text).map(|(n, _)| n),
    })
}

struct Tally {
    wheres: Vec<Where>,
    by: Vec<(usize, Part, String)>,
    wants: Vec<Want>,
    limits: Limits,
    columns_mode: bool,
    listing: bool,
    sort_column: Option<(usize, bool)>,
    shown_top: usize,
    notes: Notes,
    groups: BTreeMap<Vec<String>, Group>,
    listed: Vec<Vec<String>>,
    first: Vec<Vec<String>>,
    kinds: Vec<([u64; 4], Vec<String>)>,
    matched: u64,
    distinct: usize,
    held: usize,
    base: usize,
}

fn bytes(row: &[String]) -> usize {
    row.iter().map(String::len).sum()
}

impl Tally {
    fn hold(&mut self, more: usize) -> Result<(), String> {
        self.held += more;
        if self.held + self.base > self.limits.held {
            return Err(too_much(self.limits));
        }
        Ok(())
    }

    fn row(&mut self, row: &[String]) -> Result<(), String> {
        for w in &self.wheres {
            match w.test(&row[w.column]) {
                Some(true) => {}
                Some(false) => return Ok(()),
                None => {
                    self.notes.uncomparable += 1;
                    return Ok(());
                }
            }
        }
        self.matched += 1;
        if self.columns_mode {
            if self.first.len() < 3 {
                self.first.push(row.to_vec());
            }
            for (i, v) in row.iter().enumerate() {
                let v = v.trim();
                let k = if v.is_empty() {
                    0
                } else if number(v).is_some() && !code_like(v) {
                    1
                } else if derive::date(v).is_some() {
                    2
                } else {
                    3
                };
                self.kinds[i].0[k] += 1;
                let seen = &mut self.kinds[i].1;
                if k != 0 && seen.len() < 6 && !seen.iter().any(|x| x == v) {
                    seen.push(v.to_string());
                }
            }
            return Ok(());
        }
        if self.listing {
            self.hold(bytes(row))?;
            self.listed.push(row.to_vec());
            if let Some((column, desc)) = self.sort_column {
                if self.listed.len() > self.shown_top * 4 {
                    sort_rows(&mut self.listed, column, desc);
                    self.listed.truncate(self.shown_top);
                    self.held = self.listed.iter().map(|r| bytes(r)).sum();
                }
            } else if self.listed.len() > self.shown_top {
                self.held -= self.listed.pop().map_or(0, |r| bytes(&r));
            }
            return Ok(());
        }
        let notes = &mut self.notes;
        let key: Vec<String> = self
            .by
            .iter()
            .map(|(i, part, _)| {
                let v = row[*i].trim();
                if *part == Part::Whole {
                    return v.to_string();
                }
                match derive::date(v) {
                    Some((y, m, d)) => match part {
                        Part::Year => format!("{y:04}"),
                        Part::Month => format!("{y:04}-{m:02}"),
                        _ => format!("{y:04}-{m:02}-{d:02}"),
                    },
                    None => {
                        notes.bad_date += 1;
                        t!("(날짜 아님)").to_string()
                    }
                }
            })
            .collect();
        if !self.groups.contains_key(&key) {
            if self.groups.len() >= self.limits.groups {
                return Err(t!(
                    "묶음이 {max}개를 넘어 멈췄습니다. 다른 열로 묶거나 조건을 좁히십시오.",
                    max = self.limits.groups
                ));
            }
            self.hold(bytes(&key) + self.wants.len() * std::mem::size_of::<Acc>())?;
        }
        let g = self.groups.entry(key).or_insert_with(|| fresh(&self.wants));
        g.rows += 1;
        let mut more = 0;
        'wants: for (i, w) in self.wants.iter().enumerate() {
            for f in &w.wheres {
                match f.test(&row[f.column]) {
                    Some(true) => {}
                    Some(false) => continue 'wants,
                    None => {
                        self.notes.ratio_uncomparable += 1;
                        continue 'wants;
                    }
                }
            }
            let acc = &mut g.acc[i];
            let Some(column) = w.column else {
                acc.numbers += 1;
                continue;
            };
            let v = row[column].trim();
            let skipped = self.notes.skipped.entry(i).or_default();
            if v.is_empty() {
                skipped.0 += 1;
                continue;
            }
            if w.kind == Kind::Distinct {
                if !acc.seen.contains(v) {
                    self.distinct += 1;
                    if self.distinct > self.limits.distinct {
                        return Err(t!(
                            "서로 다른 값이 {max}개를 넘어 멈췄습니다.",
                            max = self.limits.distinct
                        ));
                    }
                    more += v.len();
                    acc.seen.insert(v.to_string());
                }
                continue;
            }
            let n = number(v).map(|(n, _)| n);
            if matches!(w.kind, Kind::Min | Kind::Max) {
                let want = if w.kind == Kind::Min {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                };
                let v: String = v.chars().take(CELL + 1).collect();
                if acc.best_text.as_ref().is_none_or(|b| v.cmp(b) == want) {
                    acc.best_text = Some(v);
                }
                if let Some(n) = n
                    && acc.best.is_none_or(|b| compare(n, b) == want)
                {
                    acc.best = Some(n);
                }
                if n.is_some() {
                    acc.numbers += 1;
                } else {
                    skipped.1 += 1;
                }
                continue;
            }
            let Some(n) = n else {
                skipped.1 += 1;
                acc.bad += 1;
                continue;
            };
            match add(acc.total.unwrap_or(Num { v: 0, scale: 0 }), n) {
                Some(sum) => {
                    acc.total = Some(sum);
                    acc.numbers += 1;
                }
                None => {
                    skipped.2 += 1;
                    acc.bad += 1;
                }
            }
        }
        self.hold(more)
    }
}

fn side(kind: Kind, a: &Acc) -> Option<Num> {
    let whole = |v: u64| {
        Some(Num {
            v: v.into(),
            scale: 0,
        })
    };
    match kind {
        Kind::Distinct => whole(a.seen.len() as u64),
        Kind::Count => whole(a.numbers),
        _ => a
            .total
            .or_else(|| (a.bad == 0).then_some(Num { v: 0, scale: 0 })),
    }
}

fn header<R: BufRead>(rows: &mut Rows<R>) -> Result<Vec<String>, String> {
    let header: Vec<String> = loop {
        match rows.next()? {
            None => return Err(t!("빈 파일입니다.").into()),
            Some(r) if r.len() == 1 && r[0].trim().is_empty() => continue,
            Some(r) => break r,
        }
    };
    Ok(header
        .iter()
        .enumerate()
        .map(|(i, h)| match h.trim() {
            "" => t!("열{n}", n = i + 1),
            h => h.to_string(),
        })
        .collect())
}

pub fn head_rows(bytes: &[u8], most: usize) -> Option<(Vec<String>, Vec<Vec<String>>, bool)> {
    let mut rows = Rows {
        input: bytes,
        encoding: Encoding::Unknown,
        delim: None,
        line: 0,
        limit: Limits::default().row,
    };
    let head = header(&mut rows).ok()?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().ok()? {
        if out.len() == most {
            return Some((head, out, false));
        }
        out.push(r);
    }
    Some((head, out, true))
}

pub struct Source<R> {
    pub input: R,
    pub size: u64,
}

fn too_big(size: u64, limits: Limits) -> Result<(), String> {
    if size > limits.file {
        return Err(t!(
            "파일이 너무 커서 읽지 않습니다({size}MB, 한도 {max}MB).",
            size = size / 1024 / 1024,
            max = limits.file / 1024 / 1024
        ));
    }
    Ok(())
}

pub fn run(input: impl BufRead, size: u64, spec: &Spec, limits: Limits) -> Result<String, String> {
    run_files(vec![Source { input, size }], None, spec, limits)
}

pub fn run_files<R: BufRead>(
    first: Vec<Source<R>>,
    second: Option<Source<R>>,
    spec: &Spec,
    limits: Limits,
) -> Result<String, String> {
    let started = Instant::now();
    too_big(first.iter().map(|f| f.size).sum(), limits)?;
    let open = |input| Rows {
        input,
        encoding: Encoding::Unknown,
        delim: None,
        line: 0,
        limit: limits.row,
    };
    let mut files = first.into_iter();
    let mut rows = open(files.next().ok_or_else(|| t!("빈 파일입니다."))?.input);
    let mut columns = Columns {
        first: header(&mut rows)?,
        ..Columns::default()
    };

    let mut second = match second {
        Some(s) => {
            too_big(s.size, limits)?;
            let mut rows = open(s.input);
            columns.second = header(&mut rows)?;
            Some(rows)
        }
        None => None,
    };
    let (mut on_first, mut on_second) = (Vec::new(), Vec::new());
    if second.is_some() {
        let one = |header: &[String], name: &str| {
            Columns {
                first: header.to_vec(),
                ..Columns::default()
            }
            .find(name)
        };
        for (a, b) in join::pairs(&spec.on)? {
            let i = one(&columns.first, &a)?;
            let j = one(&columns.second, &b)?;
            if columns.first[i].to_lowercase() == columns.second[j].to_lowercase() {
                columns.same_keys.push(columns.first[i].clone());
            }
            on_first.push(i);
            on_second.push(j);
        }
    } else if !spec.on.is_empty() || spec.keep_unmatched {
        return Err(t!("--on과 --keep-unmatched는 --join과 함께 씁니다.").into());
    }

    if spec.days.len() > ASKED {
        return Err(t!(
            "한 번에 셈하는 열이 너무 많습니다(한도 {max}개).",
            max = ASKED
        ));
    }
    let mut days = Vec::new();
    for text in &spec.days {
        let (name, later, earlier) = columns.days(text)?;
        if columns.find(&name).is_ok() {
            return Err(t!(
                "--days의 이름이 이미 있는 열입니다: {name}",
                name = name
            ));
        }
        columns.derived.push(name);
        days.push((later, earlier));
    }
    let shown_names = columns.shown();

    let wheres = spec
        .wheres
        .iter()
        .map(|w| filter(&columns, w))
        .collect::<Result<Vec<_>, String>>()?;

    let mut by: Vec<(usize, Part, String)> = Vec::new();
    for b in &spec.by {
        for name in b.split(',').filter(|n| !n.trim().is_empty()) {
            let found = columns.find(name).map(|i| (i, Part::Whole));
            let (i, part) = match (found, name.rsplit_once(':')) {
                (Ok(x), _) => x,
                (Err(e), Some((column, part))) => {
                    let part = match part.trim() {
                        "year" => Part::Year,
                        "month" => Part::Month,
                        "day" => Part::Day,
                        _ => return Err(e),
                    };
                    (columns.find(column)?, part)
                }
                (Err(e), None) => return Err(e),
            };
            by.push((i, part, name.trim().to_string()));
        }
    }

    let mut wants = Vec::new();
    for (kind, names) in [
        (Kind::Sum, &spec.sum),
        (Kind::Avg, &spec.avg),
        (Kind::Min, &spec.min),
        (Kind::Max, &spec.max),
        (Kind::Distinct, &spec.distinct),
    ] {
        for name in names {
            let column = columns.find(name)?;
            let c = &shown_names[column];
            let label = match kind {
                Kind::Sum => t!("합({c})", c = c),
                Kind::Avg => t!("평균({c})", c = c),
                Kind::Min => t!("최소({c})", c = c),
                Kind::Max => t!("최대({c})", c = c),
                _ => t!("종류 수({c})", c = c),
            };
            wants.push(Want {
                kind,
                column: Some(column),
                wheres: Vec::new(),
                label,
                hidden: false,
            });
        }
    }
    let mut ratios = Vec::new();
    for (percent, texts) in [(false, &spec.ratio), (true, &spec.percent)] {
        for text in texts {
            let (label, top, bottom) = derive::ratio(text)?;
            let mut want = |term: derive::Term<'_>| -> Result<usize, String> {
                if let Some(i) = wants.iter().position(|w| w.hidden && w.label == term.text) {
                    return Ok(i);
                }
                if wants.len() >= ASKED * 2 {
                    return Err(t!(
                        "한 번에 셈하는 열이 너무 많습니다(한도 {max}개).",
                        max = ASKED
                    ));
                }
                wants.push(Want {
                    kind: match term.func {
                        Func::Sum => Kind::Sum,
                        Func::Count => Kind::Count,
                        Func::Distinct => Kind::Distinct,
                    },
                    column: term.column.map(|c| columns.find(c)).transpose()?,
                    wheres: term
                        .wheres
                        .iter()
                        .map(|w| filter(&columns, w))
                        .collect::<Result<_, _>>()?,
                    label: term.text.to_string(),
                    hidden: true,
                });
                Ok(wants.len() - 1)
            };
            let top = want(top)?;
            let bottom = want(bottom)?;
            ratios.push(Ratio {
                label: label.to_string(),
                top,
                bottom,
                percent,
            });
        }
    }

    let asked = by.len() + wants.iter().filter(|w| !w.hidden).count() + ratios.len();
    let many = wheres.len() > ASKED || wants.iter().any(|w| w.wheres.len() > ASKED);
    if asked > ASKED || many {
        return Err(t!(
            "한 번에 셈하는 열이 너무 많습니다(한도 {max}개).",
            max = ASKED
        ));
    }
    let grouped = !by.is_empty() || !wants.is_empty() || spec.count;
    let listing = !grouped && !spec.columns && (!wheres.is_empty() || spec.sort.is_some());
    let columns_mode = spec.columns || (!grouped && !listing);

    let top = spec.top.map_or(DEFAULT_TOP, |t| t as usize).max(1);
    let shown_top = top.min(limits.lines);
    let sort_column = match (&spec.sort, listing) {
        (Some(s), true) => Some(sort_spec(s, |name| columns.find(name).ok())?),
        _ => None,
    };

    let width = columns.width();
    let (n1, n2) = (columns.first.len(), columns.second.len());
    let mut tally = Tally {
        wheres,
        by,
        wants,
        limits,
        columns_mode,
        listing,
        sort_column,
        shown_top,
        notes: Notes::default(),
        groups: BTreeMap::new(),
        listed: Vec::new(),
        first: Vec::new(),
        kinds: vec![Default::default(); width],
        matched: 0,
        distinct: 0,
        held: 0,
        base: 0,
    };

    let kept: Vec<usize> = if columns_mode || listing {
        (0..n2).collect()
    } else {
        let used: HashSet<usize> = tally
            .wheres
            .iter()
            .chain(tally.wants.iter().flat_map(|w| &w.wheres))
            .map(|w| w.column)
            .chain(tally.by.iter().map(|b| b.0))
            .chain(tally.wants.iter().filter_map(|w| w.column))
            .chain(days.iter().flat_map(|(a, b)| [*a, *b]))
            .collect();
        (0..n2).filter(|j| used.contains(&(n1 + j))).collect()
    };
    let mut encodings_cp949 = false;
    let table = match second.take() {
        Some(mut rows) => {
            let table = join::load(&mut rows, n2, &kept, &on_second, limits, started)?;
            encodings_cp949 = rows.encoding == Encoding::Cp949;
            Some(table)
        }
        None => None,
    };
    tally.base = table.as_ref().map_or(0, |t| t.held);

    let (mut total, mut joined, mut unmatched, mut no_key, mut multi) =
        (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut full: Vec<String> = vec![String::new(); width];
    let mut last_day: Vec<Option<(u32, u32, u32)>> = vec![None; days.len()];
    loop {
        while let Some(row) = rows.next()? {
            if total.is_multiple_of(1000) && started.elapsed() > limits.time {
                return Err(out_of_time(limits));
            }
            if row.len() == 1 && row[0].trim().is_empty() && n1 > 1 {
                tally.notes.blank += 1;
                continue;
            }
            if row.len() != n1 {
                tally.notes.wrong_fields += 1;
                continue;
            }
            total += 1;
            let found: Option<&[u32]> = table.as_ref().and_then(|t| {
                let k = join::key(&row, &on_first);
                if k.is_none() {
                    no_key += 1;
                }
                k.and_then(|k| t.index.get(&k)).map(Vec::as_slice)
            });
            for (to, from) in full.iter_mut().zip(row) {
                *to = from;
            }
            let mut finish = |full: &mut Vec<String>| -> Result<(), String> {
                for (at, (later, earlier)) in days.iter().enumerate() {
                    let n = days_between(&full[*later], &full[*earlier]);
                    if n.is_none() {
                        tally.notes.bad_days += 1;
                    } else {
                        last_day[at] = last_day[at].max(derive::date(&full[*later]));
                    }
                    full[n1 + n2 + at] = n.map(|n| n.to_string()).unwrap_or_default();
                }
                tally.row(full)
            };
            let Some(t) = &table else {
                finish(&mut full)?;
                continue;
            };
            let Some(found) = found else {
                unmatched += 1;
                if spec.keep_unmatched {
                    for j in &kept {
                        full[n1 + j].clear();
                    }
                    joined += 1;
                    finish(&mut full)?;
                }
                continue;
            };
            if found.len() > 1 {
                multi += 1;
            }
            for at in found {
                if joined.is_multiple_of(1000) && started.elapsed() > limits.time {
                    return Err(out_of_time(limits));
                }
                for (j, v) in kept.iter().zip(&t.rows[*at as usize]) {
                    full[n1 + j].clone_from(v);
                }
                joined += 1;
                finish(&mut full)?;
            }
        }
        encodings_cp949 |= rows.encoding == Encoding::Cp949;
        let Some(next) = files.next() else {
            break;
        };
        rows = open(next.input);
        if header(&mut rows)? != columns.first {
            return Err(t!(
                "이어 읽는 파일의 머리글이 첫 파일과 다릅니다. 열이 같은 파일만 함께 셉니다."
            )
            .into());
        }
    }
    let Tally {
        by,
        wants,
        notes,
        mut groups,
        mut listed,
        first,
        kinds,
        matched,
        ..
    } = tally;

    let mut out = match &table {
        None => t!(
            "자료 {total}줄(머리글 빼고), 조건에 맞는 줄 {matched}",
            total = total,
            matched = matched
        ),
        Some(_) => t!(
            "자료 {total}줄(머리글 빼고), 이은 줄 {joined}, 조건에 맞는 줄 {matched}",
            total = total,
            joined = joined,
            matched = matched
        ),
    };
    if encodings_cp949 {
        out.push_str(" · CP949");
    }
    out.push('\n');
    if let Some(t) = &table {
        out.push_str(&t!(
            "잇기: 둘째 표에 짝이 없는 줄 {unmatched}, 여러 줄과 맞은 줄 {multi}, 둘째 표에서 뺀 줄(빈 줄, 열 수 다름) {dropped}\n",
            unmatched = unmatched,
            multi = multi,
            dropped = t.dropped
        ));
        if unmatched > 0 {
            out.push_str(&if spec.keep_unmatched {
                t!(
                    "알림: 짝 없는 줄은 둘째 표의 칸을 비워 남겼습니다(그 가운데 열쇠가 빈 줄 {n}).\n",
                    n = no_key
                )
            } else {
                t!(
                    "알림: 짝 없는 줄은 뺐습니다(그 가운데 열쇠가 빈 줄 {n}). 남기려면 --keep-unmatched.\n",
                    n = no_key
                )
            });
        }
        if multi > 0 {
            out.push_str(t!(
                "알림: 여러 줄과 맞은 줄은 맞은 수만큼 여러 번 셉니다. 합과 수가 실제보다 커질 수 있습니다.\n"
            ));
        }
    }

    for (name, last) in columns.derived.iter().zip(&last_day) {
        if let Some((y, m, d)) = last {
            out.push_str(&t!(
                "알림: {name}의 나중 날짜는 {day}까지 있습니다. 그 뒤라 아직 모르는 날도 0으로 나올 수 있습니다.\n",
                name = cell(name),
                day = format!("{y:04}-{m:02}-{d:02}")
            ));
        }
    }

    if columns_mode {
        out.push_str(t!("열(종류: 숫자/날짜/글/빈 칸 수, 처음 본 값):\n"));
        for (name, (k, examples)) in shown_names.iter().zip(&kinds) {
            out.push_str(&format!(
                "- {}: {}/{}/{}/{} · {}\n",
                cell(name),
                k[1],
                k[2],
                k[3],
                k[0],
                examples
                    .iter()
                    .map(|e| cell(e))
                    .collect::<Vec<_>>()
                    .join(" | ")
            ));
        }
        out.push_str(t!("처음 줄:\n"));
        push_line(&mut out, shown_names.iter().map(|h| cell(h)));
        for row in &first {
            push_line(&mut out, row.iter().map(|v| cell(v)));
        }
    } else if listing {
        if let Some((column, desc)) = sort_column {
            sort_rows(&mut listed, column, desc);
        }
        listed.truncate(shown_top);
        push_line(&mut out, shown_names.iter().map(|h| cell(h)));
        for row in &listed {
            push_line(&mut out, row.iter().map(|v| cell(v)));
        }
        if matched > listed.len() as u64 {
            out.push_str(&t!(
                "(맞는 줄 {matched}개 가운데 {n}개만 보임)\n",
                matched = matched,
                n = listed.len()
            ));
        }
    } else {
        if by.is_empty() && groups.is_empty() {
            groups.insert(Vec::new(), fresh(&wants));
        }
        let visible = wants.iter().filter(|w| !w.hidden).count();
        let with_count = spec.count || (visible == 0 && ratios.is_empty());
        let mut labels: Vec<String> = by.iter().map(|(_, _, n)| cell(n)).collect();
        if with_count {
            labels.push(t!("수").to_string());
        }
        labels.extend(wants.iter().filter(|w| !w.hidden).map(|w| cell(&w.label)));
        labels.extend(ratios.iter().map(|r| cell(&r.label)));
        let mut lines: Vec<Vec<Shown>> = groups
            .iter()
            .map(|(key, g)| {
                let mut line: Vec<Shown> = key
                    .iter()
                    .map(|k| Shown {
                        text: cell(k),
                        num: number(k).map(|(n, _)| approx(n)),
                    })
                    .collect();
                if with_count {
                    line.push(Shown {
                        text: g.rows.to_string(),
                        num: Some(g.rows as f64),
                    });
                }
                for (w, a) in wants.iter().zip(&g.acc) {
                    if !w.hidden {
                        line.push(shown(w.kind, a));
                    }
                }
                for r in &ratios {
                    let value = |i: usize| side(wants[i].kind, &g.acc[i]);
                    let got = value(r.top)
                        .zip(value(r.bottom))
                        .and_then(|(a, b)| derive::divide(a, b, r.percent));
                    line.push(match got {
                        Some((text, num)) => Shown {
                            text,
                            num: Some(num),
                        },
                        None => Shown {
                            text: "-".into(),
                            num: None,
                        },
                    });
                }
                line
            })
            .collect();
        let keys = by.len();
        if let Some(s) = &spec.sort {
            let (column, desc) = sort_spec(s, |name| {
                let at = |label: &str| labels.iter().position(|l| l == label);
                at(name)
                    .or_else(|| (name == "count").then(|| at(t!("수"))).flatten())
                    .or_else(|| {
                        let c = columns.find(name).ok()?;
                        let skip = keys + usize::from(with_count);
                        wants
                            .iter()
                            .filter(|w| !w.hidden)
                            .position(|w| w.column == Some(c))
                            .map(|i| skip + i)
                            .or_else(|| by.iter().position(|(i, _, _)| *i == c))
                    })
            })?;
            let desc = if s.ends_with(":asc") || s.ends_with(":desc") || s.starts_with('-') {
                desc
            } else {
                column >= keys
            };
            lines.sort_by(|a, b| {
                let (a, b) = (&a[column], &b[column]);
                let o = match (a.num, b.num) {
                    (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal),
                    _ => a.text.cmp(&b.text),
                };
                if desc { o.reverse() } else { o }
            });
        } else if by.iter().any(|b| b.0 >= n1 + n2) {
            lines.sort_by(|a, b| {
                a.iter()
                    .zip(b)
                    .take(keys)
                    .map(|(a, b)| match (a.num, b.num) {
                        (Some(a), Some(b)) => {
                            a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
                        }
                        _ => a.text.cmp(&b.text),
                    })
                    .find(|o| o.is_ne())
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        let all = lines.len();
        lines.truncate(shown_top);
        push_line(&mut out, labels.into_iter());
        for line in lines {
            push_line(&mut out, line.into_iter().map(|s| s.text));
        }
        if all > shown_top {
            out.push_str(&t!(
                "(묶음 {all}개 가운데 {n}개만 보임. --top으로 늘리거나 --sort로 고른다)\n",
                all = all,
                n = shown_top
            ));
        }
    }

    if notes.wrong_fields > 0 {
        out.push_str(&t!(
            "알림: 열 수가 머리글과 다른 줄 {n}개를 뺐습니다.\n",
            n = notes.wrong_fields
        ));
    }
    if notes.blank > 0 {
        out.push_str(&t!("알림: 빈 줄 {n}개를 뺐습니다.\n", n = notes.blank));
    }
    if notes.uncomparable > 0 {
        out.push_str(&t!(
            "알림: 숫자와 견줄 수 없는 칸이 있는 줄 {n}개는 조건에 맞지 않는 것으로 뺐습니다.\n",
            n = notes.uncomparable
        ));
    }
    if notes.ratio_uncomparable > 0 {
        out.push_str(&t!(
            "알림: 비율의 조건에서 숫자와 견줄 수 없어 그 셈에서 뺀 것이 {n}번 있습니다.\n",
            n = notes.ratio_uncomparable
        ));
    }
    if notes.bad_days > 0 {
        out.push_str(&t!(
            "알림: 날짜가 비었거나 읽지 못해 날 수를 내지 못한 줄 {n}개(그 열은 빈 칸).\n",
            n = notes.bad_days
        ));
    }
    if notes.bad_date > 0 {
        out.push_str(&t!(
            "알림: 날짜(YYYY-MM-DD)가 아닌 칸 {n}개는 \"(날짜 아님)\"으로 묶었습니다.\n",
            n = notes.bad_date
        ));
    }
    for (i, (empty, other, over)) in notes.skipped {
        let w = &wants[i];
        let text_only = matches!(w.kind, Kind::Min | Kind::Max)
            && groups.values().all(|g| g.acc[i].numbers == 0);
        let other = if text_only || w.kind == Kind::Distinct {
            0
        } else {
            other
        };
        if empty + other + over > 0 {
            out.push_str(&t!(
                "알림: {label}에서 뺀 칸: 빈 칸 {empty}, 숫자가 아님 {other}, 너무 큼 {over}\n",
                label = w.label,
                empty = empty,
                other = other,
                over = over
            ));
        }
    }
    if out.chars().count() > OUTPUT {
        out = out.chars().take(OUTPUT).collect();
        out.push_str(t!("\n(답이 길어 여기서 잘랐습니다)"));
    }
    Ok(out)
}

fn shown(kind: Kind, a: &Acc) -> Shown {
    let none = || Shown {
        text: "-".into(),
        num: None,
    };
    let num = |n: Num| Shown {
        text: show(n),
        num: Some(approx(n)),
    };
    match kind {
        Kind::Count => Shown {
            text: a.numbers.to_string(),
            num: Some(a.numbers as f64),
        },
        Kind::Sum => a.total.map_or_else(none, num),
        Kind::Avg => a
            .total
            .filter(|_| a.numbers > 0)
            .and_then(|t| average(t, a.numbers))
            .map_or_else(none, |text| Shown {
                num: text.parse().ok(),
                text,
            }),
        Kind::Min | Kind::Max => match (a.best, &a.best_text) {
            (Some(n), _) => num(n),
            (None, Some(t)) => Shown {
                text: cell(t),
                num: None,
            },
            _ => none(),
        },
        Kind::Distinct => Shown {
            text: a.seen.len().to_string(),
            num: Some(a.seen.len() as f64),
        },
    }
}

fn sort_spec(s: &str, find: impl Fn(&str) -> Option<usize>) -> Result<(usize, bool), String> {
    let (name, desc) = if let Some(n) = s.strip_suffix(":desc") {
        (n, true)
    } else if let Some(n) = s.strip_suffix(":asc") {
        (n, false)
    } else if let Some(n) = s.strip_prefix('-') {
        (n, true)
    } else {
        (s, false)
    };
    find(name.trim())
        .map(|i| (i, desc))
        .ok_or_else(|| t!("--sort에 쓸 수 없는 열입니다: {name}", name = name))
}

fn sort_rows(rows: &mut [Vec<String>], column: usize, desc: bool) {
    rows.sort_by(|a, b| {
        let (a, b) = (a[column].trim(), b[column].trim());
        let o = match (number(a), number(b)) {
            (Some((a, _)), Some((b, _))) => compare(a, b),
            _ => a.cmp(b),
        };
        if desc { o.reverse() } else { o }
    });
}

fn push_line(out: &mut String, cells: impl Iterator<Item = String>) {
    out.push_str(&cells.collect::<Vec<_>>().join("\t"));
    out.push('\n');
}

#[cfg(test)]
mod tests;
