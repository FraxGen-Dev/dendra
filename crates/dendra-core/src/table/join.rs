use std::collections::HashMap;
use std::io::BufRead;
use std::time::Instant;

use crate::t;

use super::{Limits, Rows, out_of_time, too_much};

pub(super) fn pairs(on: &[String]) -> Result<Vec<(String, String)>, String> {
    let pairs: Vec<(String, String)> = on
        .iter()
        .flat_map(|o| o.split(','))
        .filter(|o| !o.trim().is_empty())
        .map(|o| {
            let (a, b) = o.split_once('=').unwrap_or((o, o));
            (a.trim().to_string(), b.trim().to_string())
        })
        .collect();
    if pairs.is_empty() {
        return Err(t!("--join에는 --on 열(또는 --on 첫표열=둘째표열)이 필요합니다.").into());
    }
    Ok(pairs)
}

pub(super) fn key(row: &[String], columns: &[usize]) -> Option<String> {
    let mut out = String::new();
    for (i, c) in columns.iter().enumerate() {
        let v = row[*c].trim();
        if v.is_empty() {
            return None;
        }
        if i > 0 {
            out.push('\u{1f}');
        }
        out.push_str(v);
    }
    Some(out)
}

#[derive(Default)]
pub(super) struct Second {
    pub rows: Vec<Vec<String>>,
    pub index: HashMap<String, Vec<u32>>,
    pub held: usize,
    pub dropped: u64,
}

pub(super) fn load<R: BufRead>(
    rows: &mut Rows<R>,
    width: usize,
    kept: &[usize],
    on: &[usize],
    limits: Limits,
    started: Instant,
) -> Result<Second, String> {
    let mut s = Second::default();
    let mut read = 0u64;
    while let Some(row) = rows.next()? {
        if read.is_multiple_of(1000) && started.elapsed() > limits.time {
            return Err(out_of_time(limits));
        }
        read += 1;
        if row.len() != width || (width > 1 && row.len() == 1 && row[0].trim().is_empty()) {
            s.dropped += 1;
            continue;
        }
        let Some(k) = key(&row, on) else {
            continue;
        };
        let line: Vec<String> = kept.iter().map(|c| row[*c].clone()).collect();
        s.held += line.iter().map(|v| v.len() + 24).sum::<usize>() + 32;
        let at = u32::try_from(s.rows.len()).map_err(|_| too_much(limits))?;
        s.rows.push(line);
        let entry = s.index.entry(k);
        if let std::collections::hash_map::Entry::Vacant(v) = &entry {
            s.held += v.key().len() + 64;
        }
        entry.or_default().push(at);
        if s.held > limits.held {
            return Err(too_much(limits));
        }
    }
    Ok(s)
}
