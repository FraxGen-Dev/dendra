use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::company::Snapshot;
use super::index::{self, Index};
use crate::lang::Lang;
use crate::t_in;

const FILES: usize = 600;
const FILE_BYTES: usize = 256 * 1024;
const TABLE_BYTES: usize = 1024 * 1024;
const ROWS: usize = 200;
pub const SHOWN: usize = 12;
const QUOTED: usize = 5;
const LINES: usize = 2;
pub const SHARE: f32 = 0.1;
const KEEP: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paper {
    pub service: String,
    pub path: String,
    pub lines: Vec<String>,
}

fn reads(path: &str) -> bool {
    let low = path.to_lowercase();
    (low.ends_with(".md") || low.ends_with(".txt") || is_table(path))
        && !path
            .split('/')
            .any(|s| s.starts_with('.') || crate::reading::sensitive_name(s))
}

fn is_table(path: &str) -> bool {
    let low = path.to_lowercase();
    low.ends_with(".csv") || low.ends_with(".tsv")
}

fn table_text(l: Lang, bytes: &[u8]) -> Option<String> {
    let one = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (head, rows, whole) = crate::table::head_rows(bytes, ROWS)?;
    let head: Vec<String> = head.iter().map(|h| one(h)).collect();
    if !whole {
        return Some(t_in!(l, "큰 표의 열: {columns}", columns = head.join(", ")));
    }
    let line = |r: &Vec<String>| {
        head.iter()
            .zip(r)
            .map(|(h, v)| (h, one(v)))
            .filter(|(_, v)| !v.is_empty())
            .map(|(h, v)| format!("{h} {v}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Some(rows.iter().map(line).collect::<Vec<_>>().join("\n"))
}

fn read(l: Lang, name: &str, repo: &Path) -> Result<Vec<(String, String, String)>, String> {
    let snap = Snapshot::of(repo)?;
    let picked: Vec<_> = snap
        .entries
        .iter()
        .filter(|e| reads(&e.path))
        .take(FILES)
        .collect();
    let most = |p: &str| {
        if is_table(p) { TABLE_BYTES } else { FILE_BYTES }
    };
    let texts = snap.read_once(repo, &picked, most)?;
    Ok(picked
        .iter()
        .zip(texts)
        .filter_map(|(e, b)| {
            let text = if is_table(&e.path) {
                table_text(l, &b?)?
            } else {
                String::from_utf8(b?).ok()?
            };
            Some((name.to_string(), e.path.clone(), text))
        })
        .collect())
}

type Key = (Lang, Vec<(String, PathBuf, Option<String>)>);

pub fn of(l: Lang, services: &[(String, PathBuf)]) -> Arc<Index> {
    static KEPT: Mutex<Vec<(Key, Arc<Index>)>> = Mutex::new(Vec::new());
    static MAKING: Mutex<()> = Mutex::new(());
    let kept = || KEPT.lock().unwrap_or_else(|p| p.into_inner());
    let at: Vec<(String, PathBuf, Option<String>)> = services
        .iter()
        .filter_map(|(n, r)| Some((n.clone(), r.clone(), Some(Snapshot::head(r).ok()??))))
        .collect();
    let key = (l, at);
    let ready = || {
        kept()
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, x)| x.clone())
    };
    if let Some(x) = ready() {
        return x;
    }
    let _making = MAKING.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(x) = ready() {
        return x;
    }
    let mut files = Vec::new();
    for got in super::spread::few(&key.1, |(name, repo, _)| read(l, name, repo)) {
        match got {
            Ok(f) => files.extend(f),
            Err(e) => eprintln!("dndr daemon: {e}"),
        }
    }
    let x = Arc::new(index::of_papers(l, &files));
    let mut kept = kept();
    kept.insert(0, (key, x.clone()));
    kept.truncate(KEEP);
    x
}

fn bare(x: &index::Item) -> String {
    x.text
        .strip_prefix(&x.name)
        .map_or(x.text.as_str(), |t| t.trim_start_matches([' ', '·', ':']))
        .to_string()
}

pub fn find(x: &Index, words: &[String], open: impl FnMut(&str, &str) -> bool) -> Vec<Paper> {
    find_with(x, words, open, (SHARE, SHOWN))
}

pub fn find_with(
    x: &Index,
    words: &[String],
    mut open: impl FnMut(&str, &str) -> bool,
    (least, most): (f32, usize),
) -> Vec<Paper> {
    let mut out: Vec<Paper> = Vec::new();
    let mut shut: Vec<(&str, &str)> = Vec::new();
    for (i, share) in x.ranked(words) {
        if share < least {
            continue;
        }
        let it = &x.items[i];
        let service = it.service.as_deref().unwrap_or_default();
        if let Some(p) = out
            .iter_mut()
            .find(|p| p.path == it.path && p.service == service)
        {
            let line = bare(it);
            if (1..LINES).contains(&p.lines.len()) && !p.lines.contains(&line) {
                p.lines.push(line);
            }
            continue;
        }
        if out.len() >= most || shut.contains(&(service, &it.path)) {
            continue;
        }
        if !open(service, &it.path) {
            shut.push((service, &it.path));
            continue;
        }
        out.push(Paper {
            service: service.to_string(),
            path: it.path.clone(),
            lines: if out.len() < QUOTED {
                vec![bare(it)]
            } else {
                Vec::new()
            },
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(files: &[(&str, &str, &str)]) -> Index {
        let files: Vec<_> = files
            .iter()
            .map(|(s, p, t)| (s.to_string(), p.to_string(), t.to_string()))
            .collect();
        index::of_papers(Lang::Ko, &files)
    }

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn 파일_이름과_제목으로도_찾는다() {
        let x = index(&[
            ("자료", "월보/11월/가온.txt", "매출 4,000만원\n현금 2억"),
            ("자료", "월보/11월/나래.txt", "매출 1,000만원\n현금 9억"),
            (
                "자료",
                "배포.md",
                "# 배포\n\n## 되돌리기\n- 백업을 되살린다\n",
            ),
        ]);
        let p = find(&x, &words(&["나래 매출"]), |_, _| true);
        assert_eq!(p[0].path, "월보/11월/나래.txt");
        assert_eq!(p[0].lines[0], "매출 1,000만원");
        let p = find(&x, &words(&["되돌리기"]), |_, _| true);
        assert_eq!(p[0].lines, ["되돌리기: 백업을 되살린다"]);
    }

    #[test]
    fn 열_수_없는_문서와_상관없는_문서는_보이지_않는다() {
        let x = index(&[
            ("가", "하나.md", "환불은 7일 안에 받는다"),
            ("나", "하나.md", "환불은 14일 안에 받는다"),
            ("나", "둘.md", "회의실 예약"),
        ]);
        let p = find(&x, &words(&["환불 기한"]), |s, _| s == "가");
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!(
            (p[0].service.as_str(), p[0].path.as_str()),
            ("가", "하나.md")
        );
        assert!(find(&x, &words(&["zebra"]), |_, _| true).is_empty());
    }

    #[test]
    fn 표는_행마다_무엇의_값인지_붙인다() {
        let small = "항목,단위,단가\n\"현장, 교육\",1일,800000\n설치,,500000\n";
        assert_eq!(
            table_text(Lang::Ko, small.as_bytes()).unwrap(),
            "항목 현장, 교육, 단위 1일, 단가 800000\n항목 설치, 단가 500000"
        );
        let big = format!("날짜,금액\n{}", "1,2\n".repeat(ROWS + 1));
        assert_eq!(
            table_text(Lang::Ko, big.as_bytes()).unwrap(),
            "큰 표의 열: 날짜, 금액"
        );
        let text = table_text(Lang::Ko, small.as_bytes()).unwrap();
        let x = index(&[("자료", "단가표.csv", &text), ("자료", "a.md", "교육 안내")]);
        let p = find(&x, &words(&["현장 교육 단가"]), |_, _| true);
        assert_eq!(p[0].path, "단가표.csv");
    }

    #[test]
    fn 비밀_같은_이름과_문서가_아닌_것은_읽지_않는다() {
        for p in ["a.md", "초안/b.txt", "월보/2026-11/가온.TXT"] {
            assert!(reads(p), "{p}");
        }
        for p in [
            "a.xlsx",
            "src/a.py",
            ".claude/x.md",
            "secrets/a.md",
            "계정.txt",
            "api_k.txt",
            "api_key.md",
            "비밀번호.csv",
        ] {
            assert!(!reads(p), "{p}");
        }
    }
}
