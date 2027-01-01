use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};

use super::spread;

const DIM: usize = 1024;
const ROW: usize = DIM / 2;
const WORD_CHARS: usize = 100;
const CACHED: usize = 8192;
const EACH: usize = 300;
const TOP: usize = 100;
const SOFT: f32 = 10.0;

const ENDINGS: [&str; 32] = [
    "으로는",
    "에서는",
    "에게는",
    "이라는",
    "라고",
    "으로",
    "에서",
    "에게",
    "한테",
    "까지",
    "부터",
    "이랑",
    "처럼",
    "보다",
    "마다",
    "이나",
    "은",
    "는",
    "이",
    "가",
    "을",
    "를",
    "에",
    "의",
    "로",
    "도",
    "만",
    "와",
    "과",
    "랑",
    "나",
    "요",
];

static TABLES: [&[u8]; 1] = [include_bytes!("meaning/ko-en.bin")];

#[derive(Clone, Copy)]
struct Names<'a> {
    offsets: &'a [u8],
    text: &'a [u8],
}

impl<'a> Names<'a> {
    fn take(data: &mut &'a [u8], n: usize) -> Option<Names<'a>> {
        let offsets = cut(data, n.checked_add(1)?.checked_mul(4)?)?;
        let text = cut(data, u32_at(offsets, n)?)?;
        Some(Names { offsets, text })
    }

    fn find(&self, piece: &[u8]) -> Option<usize> {
        let (mut low, mut high) = (0, (self.offsets.len() / 4).saturating_sub(1));
        while low < high {
            let mid = low + (high - low) / 2;
            let name = self
                .text
                .get(u32_at(self.offsets, mid)?..u32_at(self.offsets, mid + 1)?)?;
            match name.cmp(piece) {
                std::cmp::Ordering::Less => low = mid + 1,
                std::cmp::Ordering::Greater => high = mid,
                std::cmp::Ordering::Equal => return Some(mid),
            }
        }
        None
    }
}

fn cut<'a>(data: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, rest) = data.split_at_checked(n)?;
    *data = rest;
    Some(head)
}

fn u32_at(data: &[u8], n: usize) -> Option<usize> {
    let at = n.checked_mul(4)?;
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
}

struct Table<'a> {
    known: Names<'a>,
    bare: Names<'a>,
    longest: usize,
    scales: &'a [u8],
    rows: &'a [u8],
}

impl<'a> Table<'a> {
    fn open(mut data: &'a [u8]) -> Option<Table<'a>> {
        let data = &mut data;
        if cut(data, 4)? != b"DNMT" {
            return None;
        }
        let head = cut(data, 16)?;
        if u32_at(head, 0)? != 1 {
            return None;
        }
        let (n, bare, longest) = (u32_at(head, 1)?, u32_at(head, 2)?, u32_at(head, 3)?);
        let known = Names::take(data, n)?;
        let bare = Names::take(data, bare)?;
        let scales = cut(data, n.checked_mul(4)?)?;
        let rows = cut(data, n.checked_mul(ROW)?)?;
        data.is_empty().then_some(Table {
            known,
            bare,
            longest: longest.min(WORD_CHARS),
            scales,
            rows,
        })
    }

    fn add(&self, n: usize, into: &mut [f32]) {
        let row = self.rows.get(n * ROW..(n + 1) * ROW);
        let scale = self.scales.get(n * 4..(n + 1) * 4);
        let (Some(row), Some(Ok(scale))) = (row, scale.map(<[u8; 4]>::try_from)) else {
            return;
        };
        let step = f32::from_le_bytes(scale) / 7.0;
        if !step.is_finite() {
            return;
        }
        for (into, row) in into
            .as_chunks_mut::<LANE>()
            .0
            .iter_mut()
            .zip(row.as_chunks::<{ LANE / 2 }>().0)
        {
            let mut cell = [0i32; LANE];
            for (pair, b) in cell.as_chunks_mut::<2>().0.iter_mut().zip(row) {
                *pair = [i32::from(b & 15) - 8, i32::from(b >> 4) - 8];
            }
            for (a, c) in into.iter_mut().zip(cell) {
                *a += c as f32 * step;
            }
        }
    }
}

fn plain(c: char) -> Option<char> {
    Some(match c {
        '\u{300}'..='\u{36f}' => return None,
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' => 'h',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    })
}

fn decomposed(word: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(word.len());
    for c in word.chars() {
        let at = (c as u32).wrapping_sub(0xac00);
        if at < 11_172 {
            let jamo = |n: u32| char::from_u32(n).unwrap_or(c);
            out.push(jamo(0x1100 + at / 588));
            out.push(jamo(0x1161 + at % 588 / 28));
            if !at.is_multiple_of(28) {
                out.push(jamo(0x11a7 + at % 28));
            }
        } else {
            out.extend(plain(c));
        }
    }
    out
}

fn han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

fn pieces(tables: &[Table], word: &str) -> Vec<(usize, usize)> {
    let chars = decomposed(word);
    let mut out = Vec::new();
    let mut key = String::new();
    let mut rest = &chars[..];
    while let Some(first) = rest.first() {
        let n = if han(*first) {
            1
        } else {
            rest.iter().position(|c| han(*c)).unwrap_or(rest.len())
        };
        let (run, tail) = rest.split_at(n);
        rest = tail;
        if run.len() > WORD_CHARS {
            continue;
        }
        let (start, mut at) = (out.len(), 0);
        while at < run.len() {
            let found = tables.iter().enumerate().find_map(|(t, table)| {
                let longest = (run.len() - at).min(table.longest);
                (1..=longest).rev().find_map(|n| {
                    key.clear();
                    if at > 0 {
                        key.push_str("##");
                    }
                    key.extend(&run[at..at + n]);
                    let row = table.known.find(key.as_bytes());
                    (row.is_some() || table.bare.find(key.as_bytes()).is_some())
                        .then(|| (n, row.map(|r| (t, r))))
                })
            });
            let Some((n, row)) = found else {
                out.truncate(start);
                break;
            };
            out.extend(row);
            at += n;
        }
    }
    out
}

pub(super) fn bare(w: &str) -> &str {
    let korean = w.chars().any(|c| ('가'..='힣').contains(&c));
    if !korean || w.chars().count() <= 2 {
        return w;
    }
    match ENDINGS.iter().find_map(|e| w.strip_suffix(e)) {
        Some(b) if !b.is_empty() => b,
        _ => w,
    }
}

pub(super) fn words(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .filter_map(|w| {
            let w = bare(w);
            (w.chars().count() <= WORD_CHARS && seen.insert(w)).then(|| w.to_string())
        })
        .collect()
}

const LANE: usize = 16;

fn far(v: &[f32]) -> f32 {
    let mut most = [0.0f32; LANE];
    for v in v.as_chunks::<LANE>().0 {
        for (m, x) in most.iter_mut().zip(v) {
            let x = x.abs();
            *m = if x > *m { x } else { *m };
        }
    }
    most.iter().fold(0.0, |m, x| m.max(*x))
}

fn whole(x: f32) -> i8 {
    let low = x as i32;
    let rest = x - low as f32;
    (low + i32::from(rest >= 0.5) - i32::from(rest <= -0.5)) as i8
}

fn unit(v: &mut [f32]) -> bool {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if !(n > 0.0 && n.is_finite()) {
        v.fill(0.0);
        return false;
    }
    v.iter_mut().for_each(|x| *x /= n);
    true
}

fn add(into: &mut [f32], v: &[f32], weight: f32) {
    into.iter_mut().zip(v).for_each(|(a, b)| *a += weight * b);
}

fn vector(tables: &[Table], word: &str) -> Option<Box<[f32]>> {
    let found = pieces(tables, word);
    if found.is_empty() {
        return None;
    }
    let mut v = vec![0.0f32; DIM].into_boxed_slice();
    for (t, n) in found {
        tables[t].add(n, &mut v);
    }
    unit(&mut v).then_some(v)
}

fn key(word: &str) -> u64 {
    BuildHasherDefault::<DefaultHasher>::default().hash_one(word)
}

const PART: usize = 512;

fn rare(lines: usize, found: u32) -> f32 {
    (1.0 + lines as f32 / (1.0 + found as f32)).ln()
}

#[derive(Clone, Copy, Default)]
struct Line {
    step: f32,
    norm: f32,
}

#[derive(Default)]
pub(super) struct Meaning {
    found: HashMap<u64, u32>,
    mean: Vec<f32>,
    lines: Vec<Line>,
    cells: Vec<i8>,
}

impl std::fmt::Debug for Meaning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Meaning({} lines)", self.lines.len())
    }
}

fn tables() -> Vec<Table<'static>> {
    TABLES.iter().filter_map(|d| Table::open(d)).collect()
}

impl Meaning {
    pub(super) fn of<'a>(texts: impl Iterator<Item = &'a str>) -> Meaning {
        Meaning::with(&tables(), texts)
    }

    fn with<'a>(tables: &[Table], texts: impl Iterator<Item = &'a str>) -> Meaning {
        if tables.is_empty() {
            return Meaning::default();
        }
        let texts: Vec<&str> = texts.collect();
        let said: Vec<Vec<String>> = spread::map(&texts, |t| words(t));
        let n = said.len();
        let mut count: HashMap<&str, u32> = HashMap::new();
        for w in said.iter().flatten() {
            *count.entry(w.as_str()).or_default() += 1;
        }
        let mut often: Vec<(&str, u32)> = count
            .iter()
            .filter(|x| *x.1 > 1)
            .map(|(w, c)| (*w, *c))
            .collect();
        often.sort_by_key(|(w, c)| (Reverse(*c), *w));
        often.truncate(CACHED);
        let cache: HashMap<&str, Option<Box<[f32]>>> =
            spread::map(&often, |(w, _)| (*w, vector(tables, w)))
                .into_iter()
                .collect();
        let mut lines = vec![Line::default(); n];
        let mut cells = vec![0i8; n * DIM];
        type Part<'a> = ((&'a [Vec<String>], &'a mut [Line]), &'a mut [i8]);
        let count_part = |((said, lines), cells): Part<'_>| {
            let mut mean = vec![0.0f32; DIM];
            let mut sum = vec![0.0f32; DIM];
            for ((words, line), out) in said.iter().zip(lines).zip(cells.as_chunks_mut::<DIM>().0) {
                sum.fill(0.0);
                for w in words {
                    let weight = rare(n, count[w.as_str()]);
                    match cache.get(w.as_str()) {
                        Some(v) => v.iter().for_each(|v| add(&mut sum, v, weight)),
                        None => {
                            if let Some(v) = vector(tables, w) {
                                add(&mut sum, &v, weight);
                            }
                        }
                    }
                }
                if !unit(&mut sum) {
                    continue;
                }
                add(&mut mean, &sum, 1.0 / n as f32);
                line.step = far(&sum) / 127.0;
                out.iter_mut()
                    .zip(&sum)
                    .for_each(|(o, x)| *o = whole(x / line.step));
            }
            mean
        };
        let mut parts: Vec<(usize, Part<'_>)> = said
            .chunks(PART)
            .zip(lines.chunks_mut(PART))
            .zip(cells.chunks_mut(PART * DIM))
            .enumerate()
            .collect();
        let each = parts.len().div_ceil(spread::threads(n)).max(1);
        let mut means: Vec<(usize, Vec<f32>)> = std::thread::scope(|s| {
            let mut run = Vec::new();
            while !parts.is_empty() {
                let some = parts.split_off(parts.len().saturating_sub(each));
                let count_part = &count_part;
                run.push(s.spawn(move || {
                    some.into_iter()
                        .map(|(at, p)| (at, count_part(p)))
                        .collect::<Vec<_>>()
                }));
            }
            run.into_iter()
                .flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
                .collect()
        });
        means.sort_by_key(|(at, _)| *at);
        let mut mean = vec![0.0f32; DIM];
        means.iter().for_each(|(_, m)| add(&mut mean, m, 1.0));
        let at: Vec<(&Line, &[i8; DIM])> = lines.iter().zip(cells.as_chunks::<DIM>().0).collect();
        let norms = spread::map(&at, |(line, x)| {
            if line.step <= 0.0 {
                return 0.0;
            }
            let square: f32 = x
                .iter()
                .zip(&mean)
                .map(|(x, m)| (f32::from(*x) * line.step - m).powi(2))
                .sum();
            if square > 1e-6 { square.sqrt() } else { 0.0 }
        });
        for (line, norm) in lines.iter_mut().zip(norms) {
            line.norm = norm;
        }
        let found = count.into_iter().map(|(w, c)| (key(w), c)).collect();
        drop((often, cache));
        if spread::threads(n) > 1 {
            std::thread::spawn(move || drop(said));
        }
        Meaning {
            found,
            mean,
            lines,
            cells,
        }
    }

    fn near<'a>(
        &self,
        tables: &[Table],
        said: impl Iterator<Item = (&'a str, f32)>,
        open: &dyn Fn(usize) -> bool,
    ) -> Vec<usize> {
        let mut q = vec![0.0f32; DIM];
        for (w, weight) in said {
            if let Some(v) = vector(tables, w) {
                let found = self.found.get(&key(w)).copied().unwrap_or(0);
                add(&mut q, &v, weight * rare(self.lines.len(), found));
            }
        }
        if self.mean.len() != DIM || !unit(&mut q) {
            return Vec::new();
        }
        add(&mut q, &self.mean, -1.0);
        if !unit(&mut q) {
            return Vec::new();
        }
        let shift: f32 = q.iter().zip(&self.mean).map(|(a, b)| a * b).sum();
        let big = q.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let whole: Vec<i16> = q
            .iter()
            .map(|x| (x / big * 8191.0).round() as i16)
            .collect();
        let mut at: Vec<(f32, usize)> = self
            .lines
            .iter()
            .zip(self.cells.as_chunks::<DIM>().0)
            .enumerate()
            .filter(|(i, (line, _))| line.norm > 0.0 && open(*i))
            .filter_map(|(i, (line, x))| {
                let dot: i32 = x
                    .iter()
                    .zip(&whole)
                    .map(|(a, b)| i32::from(*a) * i32::from(*b))
                    .sum();
                let score = (dot as f32 * (big / 8191.0) * line.step - shift) / line.norm;
                (score > 0.0).then_some((score, i))
            })
            .collect();
        at.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        at.truncate(EACH);
        at.into_iter().map(|x| x.1).collect()
    }

    pub(super) fn rank<'a, W>(
        &self,
        phrases: impl Iterator<Item = W>,
        open: &dyn Fn(usize) -> bool,
    ) -> Vec<usize>
    where
        W: Iterator<Item = (&'a str, f32)>,
    {
        let tables = tables();
        let mut sum: HashMap<usize, f32> = HashMap::new();
        for said in phrases {
            for (n, i) in self.near(&tables, said, open).into_iter().enumerate() {
                *sum.entry(i).or_default() += 1.0 / (SOFT + n as f32);
            }
        }
        let mut at: Vec<(usize, f32)> = sum.into_iter().collect();
        at.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));
        at.truncate(TOP);
        at.into_iter().map(|x| x.0).collect()
    }
}

#[cfg(test)]
#[path = "meaning_tests.rs"]
mod tests;
