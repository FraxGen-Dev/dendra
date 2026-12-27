use std::collections::HashSet;

pub const OTHERS: usize = 8;
const LIKE: f32 = 0.3;
const LOOK: usize = 1000;

fn of(text: &str) -> HashSet<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut out = String::new();
            for c in w.chars() {
                if !c.is_ascii_digit() {
                    out.push(c);
                } else if !out.ends_with('#') {
                    out.push('#');
                }
            }
            out
        })
        .collect()
}

pub fn others<'a>(ranked: &[usize], n: usize, text: impl Fn(usize) -> &'a str) -> Vec<usize> {
    let mut seen: Vec<HashSet<String>> = ranked.iter().take(n).map(|i| of(text(*i))).collect();
    let mut out = Vec::new();
    for i in ranked.iter().skip(n).take(LOOK) {
        if out.len() == OTHERS {
            break;
        }
        let a = of(text(*i));
        let same = seen
            .iter()
            .any(|b| a.intersection(b).count() as f32 >= LIKE * a.len().max(b.len()) as f32);
        if !same {
            seen.push(a);
            out.push(*i);
        }
    }
    out
}
