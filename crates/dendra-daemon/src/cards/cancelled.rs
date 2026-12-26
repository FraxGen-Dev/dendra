use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use dendra_core::board::{Board, Card};
use dendra_core::{lang, paths, t, t_in};

use crate::session::Sessions;

use super::worker_node;

const MAX: u64 = 1024 * 1024;
const LATER: u32 = 500;

pub(crate) fn mark(sessions: &Sessions, board: &Board, card: &Card, notices: &mut Vec<String>) {
    let repo = board.root();
    let mine = drafts_of(sessions, repo, card);
    if mine.is_empty() || super::answered::carried_on(board, card) {
        return;
    }
    let lang = lang::repo(repo);
    let line = t_in!(
        lang,
        "> 접은 일의 초안입니다(카드 {num} 취소). 지금 정한 것으로 쓰지 마십시오.",
        num = format!("{:03}", card.number)
    );
    let dirty = dendra_core::worktree::uncommitted(repo);
    let tracked =
        dendra_core::git::text_in(repo, &["ls-files", "-z", "--", "drafts"]).unwrap_or_default();
    let mut commit = Vec::new();
    let mut marked = 0;
    for rel in mine {
        if !prepend(repo, &rel, &line) {
            continue;
        }
        marked += 1;
        if tracked.split('\0').any(|l| l == rel) && dirty.as_ref().is_ok_and(|d| !d.contains(&rel))
        {
            commit.push(rel);
        }
    }
    if !commit.is_empty()
        && let Err(e) = dendra_core::board::git::commit_paths(
            repo,
            &commit,
            &t_in!(
                lang,
                "카드 {num}: 접은 일의 초안 표시",
                num = format!("{:03}", card.number)
            ),
        )
    {
        notices.push(t!("카드 파일은 바꿨지만 커밋하지 못했습니다: {e}", e = e));
    }
    if marked > 0 {
        notices.push(t!(
            "이 일에서 만든 초안 {n}개에 접은 일이라고 적었습니다. 지우지 않았습니다.",
            n = marked
        ));
    }
}

fn drafts_of(sessions: &Sessions, repo: &Path, card: &Card) -> BTreeSet<String> {
    let mut nodes: Vec<i64> = card.workers.iter().filter_map(|w| worker_node(w)).collect();
    nodes.extend(card.node_id);
    let st = sessions.store();
    let mut mine: BTreeMap<String, i64> = BTreeMap::new();
    let here = |node: i64| {
        st.get_node(node)
            .ok()
            .flatten()
            .and_then(|n| n.cwd)
            .is_some_and(|c| paths::final_path(Path::new(&c)).ok() == paths::final_path(repo).ok())
    };
    for n in &nodes {
        if !here(*n) {
            continue;
        }
        let Ok((rows, _)) = st.ledger_list(Some(*n), None) else {
            continue;
        };
        for r in rows.iter().filter(|r| r.files > 0) {
            if let Ok(Some(e)) = st.ledger_entry(r.id) {
                for f in e.files {
                    let p = f.path.replace('\\', "/");
                    let text = [".md", ".txt"]
                        .iter()
                        .any(|x| p.to_ascii_lowercase().ends_with(x));
                    if p.starts_with("drafts/") && text && !p.split('/').any(|s| s == "..") {
                        mine.insert(p, r.id);
                    }
                }
            }
        }
    }
    let Some(first) = mine.values().min().copied() else {
        return BTreeSet::new();
    };
    if let Ok((rows, _)) = st.ledger_list(None, Some(LATER)) {
        for r in rows
            .iter()
            .filter(|r| r.id > first && r.files > 0 && !nodes.contains(&r.node_id))
        {
            if let Ok(Some(e)) = st.ledger_entry(r.id) {
                for f in e.files {
                    let p = f.path.replace('\\', "/");
                    if mine.get(&p).is_some_and(|at| *at < r.id) {
                        mine.remove(&p);
                    }
                }
            }
        }
    }
    mine.into_keys().collect()
}

fn prepend(repo: &Path, rel: &str, line: &str) -> bool {
    let path = repo.join(paths::native(rel));
    let plain = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX);
    let inside = paths::final_path(repo)
        .ok()
        .zip(paths::final_path(&path).ok())
        .is_some_and(|(root, real)| real.starts_with(root.join("drafts")));
    if !plain || !inside {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
        return false;
    };
    let (bom, body) = match text.strip_prefix('\u{feff}') {
        Some(b) => ("\u{feff}", b),
        None => ("", text.as_str()),
    };
    if body.starts_with(line) {
        return false;
    }
    let nl = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let marked = format!("{bom}{line}{nl}{nl}{body}");
    dendra_core::personal::store::write_atomic(&path, marked.as_bytes()).is_ok()
}
