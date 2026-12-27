use dendra_core::t;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use dendra_core::git as dgit;
use dendra_core::proto::{Request, Response};
use serde_json::{Value, json};

use super::Source;
use super::http::Req;

const LEDGER_LIMIT: u32 = 100;
const MAX_FILES: usize = 200;
const MAX_LINES: usize = 400;
const LINE_CHARS: usize = 400;
const MAX_BYTES: u64 = 256 * 1024;
const GIT_BUDGET: Duration = Duration::from_secs(10);
const MAX_GIT_OUT: usize = 512 * 1024;

pub(super) type Fail = (u16, String);

pub(super) fn bad(status: u16, why: &str) -> Fail {
    (status, why.to_string())
}

pub fn route(src: &dyn Source, req: &Req) -> Result<Value, Fail> {
    let node: i64 = req
        .query_value("node")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| bad(400, t!("노드 번호(node)가 숫자여야 합니다.")))?;
    let cwd = node_cwd(src, node)?;
    let files = touched(src, node)?;
    if req.path == "/api/changes" {
        return Ok(list(node, cwd.as_deref(), &files));
    }
    let path = req
        .query_value("path")
        .and_then(percent_decode)
        .ok_or_else(|| bad(400, t!("파일 경로(path)가 없거나 읽을 수 없습니다.")))?;
    if !files.iter().any(|(p, _)| *p == path) {
        return Err(bad(404, t!("이 대화가 건드린 파일이 아닙니다.")));
    }
    let cwd = cwd.ok_or_else(|| bad(404, t!("작업 폴더가 없습니다.")))?;
    preview(&cwd, &path)
}

pub(super) fn listed_file(src: &dyn Source, node: i64, path: &str) -> Result<PathBuf, Fail> {
    let cwd = node_cwd(src, node)?;
    if !touched(src, node)?.iter().any(|(p, _)| p == path) {
        return Err(bad(404, t!("이 대화가 건드린 파일이 아닙니다.")));
    }
    let cwd = cwd.ok_or_else(|| bad(404, t!("작업 폴더가 없습니다.")))?;
    if !safe(&cwd, path) {
        return Err(bad(
            403,
            t!("작업 폴더 밖이나 git 속의 파일은 미리 보지 않습니다."),
        ));
    }
    let top =
        dendra_core::paths::final_path(&cwd).map_err(|_| bad(404, t!("작업 폴더가 없습니다.")))?;
    let real =
        dendra_core::paths::inside(std::slice::from_ref(&top), path).map_err(|why| (403, why))?;
    if !real.is_file() {
        return Err(bad(404, t!("지금은 없는 파일입니다.")));
    }
    Ok(real)
}

fn node_cwd(src: &dyn Source, node: i64) -> Result<Option<PathBuf>, Fail> {
    match src.answer(&Request::SessionShow { node_id: node }) {
        Response::Session { info } => Ok(info.node.cwd.map(PathBuf::from)),
        Response::Error { message } => Err((404, message)),
        _ => Err(bad(503, t!("데몬의 응답을 읽지 못했습니다."))),
    }
}

fn touched(src: &dyn Source, node: i64) -> Result<Vec<(String, bool)>, Fail> {
    let entries = ledger(src, Some(node))?;
    let mut ids: Vec<(i64, i64)> = entries.iter().map(|e| (e.id, e.files)).collect();
    ids.sort_by_key(|a| std::cmp::Reverse(a.0));
    let last = ids.first().map(|x| x.0);
    let mut full = Vec::new();
    for (id, n) in ids {
        if n == 0 {
            continue;
        }
        if let Response::LedgerEntry { entry } = src.answer(&Request::LedgerShow { id }) {
            full.push(*entry);
        }
    }
    let others = if full.iter().any(|e| e.files.iter().any(|f| !f.tool)) {
        overlapping(src, node, &full)
    } else {
        Vec::new()
    };
    let cards = full
        .iter()
        .any(|e| e.files.iter().any(|f| card_file(&f.path)))
        && in_knowledge(src, node);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for entry in full {
        for f in entry.files {
            if out.len() >= MAX_FILES {
                break;
            }
            if !f.tool
                && others.iter().any(|(from, to, paths)| {
                    from.as_str() < entry.recorded_at.as_str()
                        && entry.requested_at.as_str() < to.as_str()
                        && paths.contains(&key(&f.path))
                })
            {
                continue;
            }
            if cards && card_file(&f.path) {
                continue;
            }
            if seen.insert(f.path.clone()) {
                out.push((f.path, Some(entry.id) == last));
            }
        }
    }
    Ok(out)
}

fn in_knowledge(src: &dyn Source, node: i64) -> bool {
    let Response::Knowledge {
        path: Some(repo), ..
    } = src.answer(&Request::KnowledgeShow)
    else {
        return false;
    };
    let real = |p: &Path| dendra_core::paths::final_path(p).ok();
    matches!(
        (node_cwd(src, node), real(Path::new(&repo))),
        (Ok(Some(cwd)), Some(repo)) if real(&cwd).is_some_and(|c| c == repo)
    )
}

fn card_file(path: &str) -> bool {
    let p = path.replace('\\', "/").to_lowercase();
    p.strip_prefix(&format!("{}/", dendra_core::board::CARDS_DIR))
        .is_some_and(|rest| rest.ends_with(".md") && !rest.contains('/'))
}

fn ledger(
    src: &dyn Source,
    node: Option<i64>,
) -> Result<Vec<dendra_core::store::LedgerSummary>, Fail> {
    match src.answer(&Request::LedgerList {
        node_id: node,
        limit: Some(LEDGER_LIMIT),
    }) {
        Response::Ledger { entries, .. } => Ok(entries),
        Response::Error { message } => Err((503, message)),
        _ => Err(bad(503, t!("데몬의 응답을 읽지 못했습니다."))),
    }
}

fn overlapping(
    src: &dyn Source,
    node: i64,
    mine: &[dendra_core::store::LedgerEntry],
) -> Vec<(String, String, HashSet<String>)> {
    let Some(end) = mine.iter().map(|e| e.recorded_at.as_str()).max() else {
        return Vec::new();
    };
    let Ok(all) = ledger(src, None) else {
        return Vec::new();
    };
    all.iter()
        .filter(|e| e.node_id != node && e.files > 0 && e.requested_at.as_str() < end)
        .filter_map(|e| match src.answer(&Request::LedgerShow { id: e.id }) {
            Response::LedgerEntry { entry } => {
                let paths: HashSet<String> = entry
                    .files
                    .iter()
                    .filter(|f| f.tool)
                    .map(|f| key(&f.path))
                    .collect();
                (!paths.is_empty()).then_some((entry.requested_at, entry.recorded_at, paths))
            }
            _ => None,
        })
        .collect()
}

fn inside(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with(['\\', '/'])
        && !rel.contains(':')
        && rel
            .split(['\\', '/'])
            .all(|seg| seg != ".." && !git_segment(seg))
        && Path::new(rel)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

fn git_segment(seg: &str) -> bool {
    seg.trim_end_matches(['.', ' '])
        .eq_ignore_ascii_case(".git")
}

fn safe(cwd: &Path, rel: &str) -> bool {
    if !inside(rel) || dendra_core::isolate::not_moved(cwd).is_err() {
        return false;
    }
    let Ok(top) = dendra_core::paths::final_path(cwd) else {
        return false;
    };
    let Ok(real) = dendra_core::paths::inside(std::slice::from_ref(&top), rel) else {
        return false;
    };
    real.strip_prefix(&top).is_ok_and(|r| {
        r.components().all(|c| match c {
            Component::Normal(n) => !git_segment(&n.to_string_lossy()),
            _ => false,
        })
    })
}

fn git_out(dir: &Path, args: &[&str]) -> Option<(Vec<u8>, bool)> {
    let opts = dgit::Opts::new(GIT_BUDGET)
        .read_only()
        .max_stdout(MAX_GIT_OUT);
    match dgit::run(dir, args, &opts) {
        Ok(o) if o.cut => Some((o.stdout, true)),
        Ok(o) if o.success => Some((o.stdout, false)),
        _ => None,
    }
}

fn git(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    git_out(dir, args).map(|(o, _)| o)
}

fn is_git(cwd: &Path) -> bool {
    git(cwd, &["rev-parse", "--is-inside-work-tree"]).is_some_and(|o| o.starts_with(b"true"))
}

fn key(p: &str) -> String {
    p.replace('\\', "/")
}

fn list(node: i64, cwd: Option<&Path>, files: &[(String, bool)]) -> Value {
    let cwd = cwd.filter(|c| c.is_dir());
    let ok: Vec<bool> = files
        .iter()
        .map(|(p, _)| cwd.map_or_else(|| inside(p), |c| safe(c, p)))
        .collect();
    let rels: Vec<String> = files
        .iter()
        .zip(&ok)
        .filter(|(_, ok)| **ok)
        .map(|((p, _), _)| key(p))
        .collect();
    let mut counts: std::collections::HashMap<String, (Option<u64>, Option<u64>)> =
        Default::default();
    let mut tracked: HashSet<String> = HashSet::new();
    let mut git_ok = false;
    if let (false, Some(cwd)) = (rels.is_empty(), cwd) {
        let mut a = vec![
            "--literal-pathspecs",
            "diff",
            "--numstat",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "HEAD",
            "--",
        ];
        a.extend(rels.iter().map(String::as_str));
        let diff = git(cwd, &a);
        git_ok = diff.is_some() || is_git(cwd);
        if let Some(out) = diff {
            for rec in out.split(|b| *b == 0).filter(|r| !r.is_empty()) {
                let t = String::from_utf8_lossy(rec);
                let mut it = t.splitn(3, '\t');
                let (Some(ad), Some(rm), Some(p)) = (it.next(), it.next(), it.next()) else {
                    continue;
                };
                counts.insert(key(p), (ad.parse().ok(), rm.parse().ok()));
            }
        }
        let mut a = vec!["--literal-pathspecs", "ls-files", "-z", "--"];
        a.extend(rels.iter().map(String::as_str));
        let rest = git_ok && rels.iter().any(|r| !counts.contains_key(r));
        if let Some(out) = rest.then(|| git(cwd, &a)).flatten() {
            for rec in out.split(|b| *b == 0).filter(|r| !r.is_empty()) {
                tracked.insert(key(&String::from_utf8_lossy(rec)));
            }
        }
    }
    let rows: Vec<Value> = files
        .iter()
        .zip(&ok)
        .map(|((p, last), ok)| {
            if !ok {
                return json!({ "path": p, "last": last, "state": "outside" });
            }
            let full = cwd.map(|c| c.join(p));
            let exists = full.as_ref().is_some_and(|f| f.is_file());
            let k = key(p);
            let (state, added, removed) = if !git_ok {
                (if exists { "file" } else { "gone" }, None, None)
            } else if let Some((a, r)) = counts.get(&k) {
                (if exists { "changed" } else { "gone" }, *a, *r)
            } else if tracked.contains(&k) {
                ("saved", None, None)
            } else if exists {
                let n = full
                    .as_ref()
                    .and_then(|f| read_text(f).ok())
                    .map(|t| t.lines().count() as u64);
                ("new", n, Some(0))
            } else {
                ("gone", None, None)
            };
            json!({ "path": p, "last": last, "state": state, "added": added, "removed": removed })
        })
        .collect();
    json!({ "type": "changes", "node_id": node, "git": git_ok, "files": rows })
}

fn read_text(f: &Path) -> Result<String, &'static str> {
    let meta = std::fs::metadata(f).map_err(|_| t!("파일을 읽을 수 없습니다."))?;
    if meta.len() > MAX_BYTES {
        return Err(t!("파일이 커서 미리 보지 않습니다."));
    }
    let bytes = std::fs::read(f).map_err(|_| t!("파일을 읽을 수 없습니다."))?;
    if bytes.contains(&0) {
        return Err(t!("글이 아닌 파일이라 미리 보지 않습니다."));
    }
    String::from_utf8(bytes).map_err(|_| t!("UTF-8 글이 아니라 미리 보지 않습니다."))
}

fn cut(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() && c != '\t' { ' ' } else { c })
        .collect();
    if s.chars().count() > LINE_CHARS {
        s.chars().take(LINE_CHARS).collect::<String>() + "…"
    } else {
        s
    }
}

fn diff_lines(out: &str) -> (Vec<Value>, bool, bool) {
    let mut lines = Vec::new();
    let (mut binary, mut truncated) = (false, false);
    let mut in_hunk = false;
    for l in out.lines() {
        if l.starts_with("Binary files ") {
            binary = true;
            continue;
        }
        if l.starts_with("diff --git ") {
            in_hunk = false;
            continue;
        }
        let (k, s) = if l.starts_with("@@") {
            in_hunk = true;
            ("@", String::new())
        } else if !in_hunk || l.starts_with('\\') {
            continue;
        } else if let Some(r) = l.strip_prefix('+') {
            ("+", cut(r))
        } else if let Some(r) = l.strip_prefix('-') {
            ("-", cut(r))
        } else {
            (" ", cut(l.strip_prefix(' ').unwrap_or(l)))
        };
        if lines.len() >= MAX_LINES {
            truncated = true;
            continue;
        }
        lines.push(json!({ "k": k, "s": s }));
    }
    (lines, binary, truncated)
}

fn file_view(
    path: &str,
    kind: &str,
    lines: Vec<Value>,
    truncated: bool,
    note: Option<&str>,
) -> Value {
    let added = lines.iter().filter(|l| l["k"] == "+").count();
    let removed = lines.iter().filter(|l| l["k"] == "-").count();
    json!({ "type": "file", "path": path, "kind": kind, "lines": lines, "truncated": truncated,
            "added": added, "removed": removed, "note": note })
}

fn preview(cwd: &Path, path: &str) -> Result<Value, Fail> {
    if !safe(cwd, path) {
        return Err(bad(
            403,
            t!("작업 폴더 밖이나 git 속의 파일은 미리 보지 않습니다."),
        ));
    }
    let full = cwd.join(path);
    let rel = path.replace('\\', "/");
    let diff = git_out(
        cwd,
        &[
            "--literal-pathspecs",
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "-U3",
            "HEAD",
            "--",
            rel.as_str(),
        ],
    );
    let git_ok = diff.is_some() || is_git(cwd);
    if git_ok {
        if let Some((out, cut_off)) = diff.filter(|(o, _)| !o.is_empty()) {
            let (lines, binary, truncated) = diff_lines(&String::from_utf8_lossy(&out));
            let truncated = truncated || cut_off;
            if binary {
                return Ok(file_view(
                    path,
                    "binary",
                    Vec::new(),
                    false,
                    Some(t!("글이 아닌 파일이라 미리 보지 않습니다.")),
                ));
            }
            let kind = if full.exists() { "diff" } else { "gone" };
            return Ok(file_view(path, kind, lines, truncated, None));
        }
        let tracked = git(
            cwd,
            &["--literal-pathspecs", "ls-files", "-z", "--", rel.as_str()],
        )
        .is_some_and(|o| !o.is_empty());
        if tracked {
            let log = [
                "--literal-pathspecs",
                "log",
                "-1",
                "-p",
                "--format=",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--",
                rel.as_str(),
            ];
            let (out, cut_off) = git_out(cwd, &log).unwrap_or_default();
            let (lines, binary, truncated) = diff_lines(&String::from_utf8_lossy(&out));
            let truncated = truncated || cut_off;
            if binary {
                return Ok(file_view(
                    path,
                    "binary",
                    Vec::new(),
                    false,
                    Some(t!("글이 아닌 파일이라 미리 보지 않습니다.")),
                ));
            }
            return Ok(file_view(
                path,
                "saved",
                lines,
                truncated,
                Some(t!("마지막 기록(커밋)의 바뀜입니다.")),
            ));
        }
    }
    if !full.is_file() {
        return Ok(file_view(
            path,
            "gone",
            Vec::new(),
            false,
            Some(t!("지금은 없는 파일입니다.")),
        ));
    }
    match read_text(&full) {
        Ok(text) => {
            let mut lines = Vec::new();
            let mut truncated = false;
            for l in text.lines() {
                if lines.len() >= MAX_LINES {
                    truncated = true;
                    break;
                }
                lines.push(json!({ "k": if git_ok { "+" } else { " " }, "s": cut(l) }));
            }
            let (kind, note) = if git_ok {
                ("new", None)
            } else {
                (
                    "text",
                    Some(t!("앞 내용과 견줄 기록(git)이 없어 지금 내용만 보입니다.")),
                )
            };
            Ok(file_view(path, kind, lines, truncated, note))
        }
        Err(why) => Ok(file_view(path, "binary", Vec::new(), false, Some(why))),
    }
}

pub fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(h, 16).ok()?);
                i += 3;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 주소의_글자를_푼다() {
        assert_eq!(
            percent_decode("%EB%A9%94%EB%AA%A8%5C%EC%83%88%20%ED%8C%8C%EC%9D%BC.txt").as_deref(),
            Some(r"메모\새 파일.txt")
        );
        assert_eq!(percent_decode("a%2"), None);
        assert_eq!(percent_decode("%FF"), None);
    }

    #[cfg(windows)]
    #[test]
    fn 카드_폴더가_정션으로_바뀌면_그_너머를_보지_않는다() {
        use dendra_core::isolate;
        let tmp = crate::scratch::Scratch::new("바뀐 파일 정션");
        let (wt, other) = (tmp.join("카드"), tmp.join("다른 폴더"));
        for d in [&wt, &other] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("메모.txt"), "글\n").unwrap();
        }
        let g = isolate::GitDirs {
            admin: tmp.join("없음"),
            common: tmp.join("없음"),
            service: tmp.join("없음"),
        };
        isolate::remember(&wt, g);
        assert!(safe(&wt, "메모.txt"));
        std::fs::remove_dir_all(&wt).unwrap();
        let out = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&wt)
            .arg(&other)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(wt.join("메모.txt").is_file());
        assert!(!safe(&wt, "메모.txt"));
        isolate::forget(&wt);
    }

    #[test]
    fn 카드_파일만_결과에서_뺀다() {
        for p in [r"board\cards\001-회신.md", "Board/Cards/002.md"] {
            assert!(card_file(p), "{p}");
        }
        for p in [
            "board/cards/첨부/001.md",
            "board/cards/메모.txt",
            "board/flow.md",
            "회신.md",
            "내/board/cards/001.md",
        ] {
            assert!(!card_file(p), "{p}");
        }
    }

    #[test]
    fn 작업_폴더_안의_상대_경로만_본다() {
        assert!(inside(r"메모\새 파일.txt"));
        assert!(inside("README.md"));
        for p in [
            "",
            r"..\밖.txt",
            "a/../../b",
            r"C:\밖\x.txt",
            r"\\서버\공유\x",
            "/etc/passwd",
            r"\x",
            r".git\config",
            r".GIT\config",
            r".git.\config",
            r".git \config",
            r".Git. .\hooks\pre-commit",
            "하위/.git/config",
            ".git",
        ] {
            assert!(!inside(p), "{p}");
        }
    }

    #[test]
    fn diff_출력을_줄로_바꾼다() {
        let out = "diff --git a/가.md b/가.md\nindex 1..2 100644\n--- a/가.md\n+++ b/가.md\n@@ -1,2 +1,2 @@\n 같음\n-옛 줄\n+새 줄\n\\ No newline at end of file\n";
        let (lines, binary, truncated) = diff_lines(out);
        assert!(!binary && !truncated);
        let ks: Vec<(&str, &str)> = lines
            .iter()
            .map(|l| (l["k"].as_str().unwrap(), l["s"].as_str().unwrap()))
            .collect();
        assert_eq!(
            ks,
            [("@", ""), (" ", "같음"), ("-", "옛 줄"), ("+", "새 줄")]
        );
        let (_, binary, _) = diff_lines("diff --git a/x b/x\nBinary files a/x and b/x differ\n");
        assert!(binary);
    }
}
