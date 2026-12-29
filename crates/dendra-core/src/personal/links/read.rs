use std::collections::{HashMap, HashSet};

use super::{Change, closed_or_talk};

pub const READ_CHARS: usize = 40_000;
const PIECE_CHARS: usize = 3_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Piece {
    pub path: String,
    pub rows: Vec<(usize, String, bool)>,
}

impl Piece {
    fn size(&self) -> usize {
        self.path.chars().count()
            + self
                .rows
                .iter()
                .map(|r| r.1.chars().count() + 7)
                .sum::<usize>()
    }
}

fn pieces(path: &str, text: &str) -> Vec<Piece> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    if path.starts_with("board/") && closed_or_talk(&lines) {
        return Vec::new();
    }
    let mut out: Vec<Piece> = Vec::new();
    let mut now = Piece {
        path: path.to_string(),
        rows: Vec::new(),
    };
    let mut head = lines.first().is_some_and(|l| l.trim() == "---");
    let mut fence = false;
    let mut size = 0;
    for (k, l) in lines.iter().enumerate() {
        let t = l.trim();
        if t.is_empty() {
            continue;
        }
        let mut can = true;
        if head {
            can = false;
            head = k == 0 || t != "---";
        } else if t.starts_with("```") || t.starts_with("~~~") {
            can = false;
            fence = !fence;
        } else if fence || (t.starts_with('|') && t.chars().all(|c| "|-: ".contains(c))) {
            can = false;
        }
        let title = !fence && can && t.starts_with('#');
        let body = now.rows.iter().any(|r| !r.1.trim_start().starts_with('#'));
        if (title && body) || size > PIECE_CHARS {
            out.push(std::mem::replace(
                &mut now,
                Piece {
                    path: path.to_string(),
                    rows: Vec::new(),
                },
            ));
            size = 0;
        }
        size += l.chars().count() + 7;
        now.rows.push((k, l.to_string(), can));
    }
    if !now.rows.is_empty() {
        out.push(now);
    }
    out
}

fn grams(s: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let hangul = |c: char| ('가'..='힣').contains(&c);
    let kind = |c: char| match c {
        c if hangul(c) => 1,
        c if c.is_ascii_digit() => 2,
        c if c.is_alphanumeric() => 3,
        _ => 0,
    };
    let chars: Vec<char> = s.to_lowercase().chars().collect();
    for run in chars.chunk_by(|a, b| kind(*a) == kind(*b)) {
        match kind(run[0]) {
            0 => {}
            1 if run.len() > 1 => out.extend(run.windows(2).map(|w| w.iter().collect::<String>())),
            _ => {
                out.insert(run.iter().collect());
            }
        }
    }
    out
}

pub fn read_over(
    files: &[(String, String)],
    changes: &[Change],
    must: &[(&str, usize)],
    most: usize,
) -> Vec<Piece> {
    let all: Vec<Piece> = files.iter().flat_map(|(p, t)| pieces(p, t)).collect();
    if all.iter().map(Piece::size).sum::<usize>() <= most {
        return all;
    }
    let titles: HashMap<&str, &str> = files
        .iter()
        .filter_map(|(p, t)| Some((p.as_str(), t.lines().find(|l| l.starts_with("# "))?)))
        .collect();
    let read: Vec<(HashSet<String>, Vec<HashSet<String>>)> = all
        .iter()
        .map(|p| {
            let rows: Vec<_> = p.rows.iter().map(|r| grams(&r.1)).collect();
            let mut whole = grams(&format!(
                "{} {}",
                p.path,
                titles.get(p.path.as_str()).unwrap_or(&"")
            ));
            whole.extend(rows.iter().flatten().cloned());
            (whole, rows)
        })
        .collect();
    let mut count: HashMap<&str, usize> = HashMap::new();
    for g in read.iter().flat_map(|r| &r.0) {
        *count.entry(g).or_default() += 1;
    }
    let rare = |g: &str| {
        count.get(g).map_or(0.0, |n| {
            ((all.len() + 1) as f64 / (*n as f64 + 0.5)).ln().max(0.0)
        })
    };
    let weigh = |q: &HashSet<String>, of: &HashSet<String>| -> f64 {
        q.intersection(of).map(|g| rare(g)).sum()
    };
    let mut score = vec![0.0f64; all.len()];
    for c in changes {
        let said = grams(&format!("{} {}", c.old, c.new));
        let around: HashSet<String> = grams(&format!(
            "{} {}",
            titles.get(c.path.as_str()).unwrap_or(&""),
            heading_of(files, c)
        ))
        .difference(&said)
        .cloned()
        .collect();
        for (s, (whole, rows)) in score.iter_mut().zip(&read) {
            let best = rows.iter().map(|r| weigh(&said, r)).fold(0.0, f64::max);
            let long = 1.0 + 0.3 * (1.0 + whole.len() as f64 / 60.0).ln();
            *s = s.max((weigh(&said, whole) + 0.4 * weigh(&around, whole) + best) / long);
        }
    }
    let mut order: Vec<usize> = (0..all.len()).collect();
    let first = |k: usize| {
        all[k]
            .rows
            .iter()
            .any(|r| must.contains(&(all[k].path.as_str(), r.0)))
    };
    order.sort_by(|a, b| {
        first(*b)
            .cmp(&first(*a))
            .then(score[*b].total_cmp(&score[*a]))
            .then(a.cmp(b))
    });
    let mut left = most;
    let mut keep = vec![false; all.len()];
    for k in order {
        let n = all[k].size();
        if n <= left {
            left -= n;
            keep[k] = true;
        }
    }
    all.into_iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(p))
        .collect()
}

fn heading_of<'a>(files: &'a [(String, String)], c: &Change) -> &'a str {
    let Some((_, text)) = files.iter().find(|(p, _)| *p == c.path) else {
        return "";
    };
    let first = |s: &'a str, of: &str| -> Option<&'a str> {
        let want = of.lines().find(|l| !l.trim().is_empty())?.trim();
        let mut head = "";
        for l in s.lines() {
            if l.starts_with('#') {
                head = l;
            }
            if l.contains(want) {
                return Some(head);
            }
        }
        None
    };
    first(text, &c.new)
        .or_else(|| first(text, &c.old))
        .unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(p: &str, t: &str) -> (String, String) {
        (p.into(), t.into())
    }

    #[test]
    fn 작은_회사는_다_보이고_큰_회사는_가까운_토막부터_담는다() {
        let mut files = vec![
            file(
                "services/가온/README2.md",
                "---\nname: x\n---\n# 가온\n\n## 배송\n- 택배는 오후 세 시에 넘긴다\n\n```\n- 명령\n```\n## 표\n| 가 | 나 |\n|---|---|\n| 1 | 2 |\n",
            ),
            file(
                "board/cards/001-끝난-일.md",
                "# 001 끝난 일\n\n- 상태: 완료\n",
            ),
        ];
        let c = [Change {
            path: "company/rules/work.md".into(),
            old: "택배는 15시에 넘긴다".into(),
            new: "택배는 14시에 넘긴다".into(),
        }];
        let all = read_over(&files, &c, &[], READ_CHARS);
        let text: Vec<(&str, bool)> = all
            .iter()
            .flat_map(|p| p.rows.iter().map(|r| (r.1.as_str(), r.2)))
            .collect();
        assert!(text.contains(&("- 택배는 오후 세 시에 넘긴다", true)));
        assert!(text.contains(&("- 명령", false)) && text.contains(&("name: x", false)));
        assert!(text.contains(&("|---|---|", false)) && text.contains(&("| 1 | 2 |", true)));
        assert!(!text.iter().any(|t| t.0.contains("끝난 일")));
        for n in 0..200 {
            files.push(file(
                &format!("services/s{n}/notes.md"),
                &format!(
                    "# 서비스 {n}\n- 화면의 글자 크기는 {n}포인트로 둔다\n- 색은 회사 색을 쓴다\n"
                ),
            ));
        }
        let some = read_over(&files, &c, &[("services/s7/notes.md", 1)], 2_000);
        assert!(some.iter().any(|p| p.path == "services/s7/notes.md"));
        assert!(some.iter().map(Piece::size).sum::<usize>() <= 2_000);
        assert!(
            some.iter()
                .any(|p| p.path.contains("가온")
                    && p.rows.iter().any(|r| r.1.contains("오후 세 시")))
        );
    }

    #[test]
    fn 제목이_없는_긴_글도_나뉜다() {
        let long: String = (0..300)
            .map(|n| format!("- {n}번째 줄에 적은 긴 설명입니다\n"))
            .collect();
        let p = pieces("company/facts.md", &long);
        assert!(p.len() > 1 && p.iter().map(|p| p.rows.len()).sum::<usize>() == 300);
    }
}
