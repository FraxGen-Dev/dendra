use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use dendra_core::board::{Board, Card, State};
use dendra_core::lang;
use dendra_core::personal::company;
use dendra_core::store::Node;
use dendra_core::{git, paths, t, t_in};

use crate::cards::worker_node;
use crate::session::Sessions;

const SHOWN: usize = 10;
const MAX_ARG_CHARS: usize = 20_000;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Results {
    pub commit: Vec<String>,
    pub guarded: Vec<String>,
    pub rule_head: Vec<String>,
    pub shared: Vec<String>,
}

impl Results {
    fn is_empty(&self) -> bool {
        self.commit.is_empty()
            && self.guarded.is_empty()
            && self.rule_head.is_empty()
            && self.shared.is_empty()
    }
}

pub(crate) fn after_done(
    sessions: &Sessions,
    board: &Board,
    card: &Card,
    agent: Option<i64>,
    by: &str,
    today: &str,
    notices: &mut Vec<String>,
) {
    let busy = || {
        card_nodes(sessions, card)
            .map(|nodes| {
                let running = sessions.running_nodes();
                nodes.iter().any(|n| running.contains(n))
            })
            .unwrap_or(true)
    };
    done_with(sessions, board, card, agent, &busy, by, today, notices);
}

#[allow(clippy::too_many_arguments)]
fn done_with(
    sessions: &Sessions,
    board: &Board,
    card: &Card,
    agent: Option<i64>,
    busy: &dyn Fn() -> bool,
    by: &str,
    today: &str,
    notices: &mut Vec<String>,
) {
    let no = format!("{:03}", card.number);
    let r = match pick(sessions, board, card) {
        Ok(Some(r)) => r,
        Ok(None) => return,
        Err(e) => {
            notices.push(t!(
                "카드 {no}의 결과 파일을 고르지 못해 커밋하지 않았습니다: {e}",
                no = no,
                e = e
            ));
            let rl = lang::repo(board.root());
            let line = t_in!(
                rl,
                "결과 파일을 고르지 못해 커밋하지 않았다. 회사 폴더에 남은 파일이 있는지 본다."
            );
            write_down(board, card, line, today, notices);
            return;
        }
    };
    if r.is_empty() {
        return;
    }
    let busy = busy();
    if agent.is_some() || busy {
        if !r.commit.is_empty() {
            let why = if busy {
                t!("카드의 턴이 도는 중입니다")
            } else {
                t!("에이전트 턴이 완료로 옮겼습니다")
            };
            notices.push(if r.commit.len() == 1 {
                t!(
                    "카드 {no}의 결과 파일은 커밋하지 않고 회사 폴더에 남겼습니다({why}): {files}",
                    no = no,
                    why = why,
                    files = shown(&r.commit)
                )
            } else {
                t!(
                    "카드 {no}의 결과 파일 {n}개는 커밋하지 않고 회사 폴더에 남겼습니다({why}): {files}",
                    no = no,
                    n = r.commit.len(),
                    why = why,
                    files = shown(&r.commit)
                )
            });
            let rl = lang::repo(board.root());
            let line = t_in!(
                rl,
                "결과 파일을 커밋하지 않고 회사 폴더에 남겼다: {files}",
                files = shown(&r.commit)
            );
            write_down(board, card, &line, today, notices);
        }
        return;
    }
    let rl = lang::repo(board.root());
    let mut line = Vec::new();
    if !r.commit.is_empty() {
        let chars: usize = r.commit.iter().map(|p| p.len() + 12).sum();
        let done = if chars > MAX_ARG_CHARS {
            Err(t!("파일이 너무 많아 한 번에 커밋할 수 없습니다.").to_string())
        } else {
            let msg = t_in!(rl, "카드 {no} 결과 파일(완료: {by})", no = no, by = by);
            dendra_core::board::git::commit_paths(board.root(), &r.commit, &msg)
        };
        match done {
            Ok(hash) if r.commit.len() == 1 => {
                notices.push(t!(
                    "카드 {no}의 결과 파일을 커밋했습니다({hash}): {files}",
                    no = no,
                    hash = hash,
                    files = shown(&r.commit)
                ));
                line.push(t_in!(
                    rl,
                    "결과 파일을 커밋했다({hash}): {files}",
                    hash = hash,
                    files = shown(&r.commit)
                ));
            }
            Ok(hash) => {
                notices.push(t!(
                    "카드 {no}의 결과 파일 {n}개를 커밋했습니다({hash}): {files}",
                    no = no,
                    n = r.commit.len(),
                    hash = hash,
                    files = shown(&r.commit)
                ));
                line.push(t_in!(
                    rl,
                    "결과 파일 {n}개를 커밋했다({hash}): {files}",
                    n = r.commit.len(),
                    hash = hash,
                    files = shown(&r.commit)
                ));
            }
            Err(e) => {
                notices.push(t!(
                    "카드 {no}의 결과 파일을 커밋하지 못했습니다: {e}",
                    no = no,
                    e = e
                ));
                line.push(if r.commit.len() == 1 {
                    t_in!(
                        rl,
                        "결과 파일을 커밋하지 못했다: {files}",
                        files = shown(&r.commit)
                    )
                } else {
                    t_in!(
                        rl,
                        "결과 파일 {n}개를 커밋하지 못했다: {files}",
                        n = r.commit.len(),
                        files = shown(&r.commit)
                    )
                });
            }
        }
    }
    for (list, ui, repo_text) in [
        (
            &r.guarded,
            t!(
                "회사 규칙·역할·설정·skill·에이전트 지침 자리라 커밋하지 않았습니다. 그 자리는 승인자가 확인해 따로 커밋합니다"
            ),
            t_in!(
                rl,
                "회사 규칙·역할·설정·skill·에이전트 지침 자리라 커밋하지 않았다"
            ),
        ),
        (
            &r.rule_head,
            t!("규칙 머리(kind: rule)가 있어 커밋하지 않았습니다"),
            t_in!(rl, "규칙 머리(kind: rule)가 있어 커밋하지 않았다"),
        ),
        (
            &r.shared,
            t!("다른 열린 카드도 고친 파일이라 커밋하지 않았습니다"),
            t_in!(rl, "다른 열린 카드도 고친 파일이라 커밋하지 않았다"),
        ),
    ] {
        if list.is_empty() {
            continue;
        }
        notices.push(t!(
            "카드 {no}: {why}: {files}",
            no = no,
            why = ui,
            files = shown(list)
        ));
        line.push(format!("{repo_text}: {}", shown(list)));
    }
    if line.is_empty() {
        return;
    }
    if board.is_synced() && !r.commit.is_empty() {
        line.push(
            t_in!(
                rl,
                "이 PC의 회사 지식 폴더에 커밋했다. 다른 사람에게는 올리기가 합쳐진 뒤 보인다."
            )
            .to_string(),
        );
    }
    write_down(board, card, &line.join(" / "), today, notices);
}

pub(crate) fn late(sessions: &Sessions, board: &Board, card: &Card) -> Result<Vec<String>, String> {
    if card.state != Some(State::Done) {
        return Ok(Vec::new());
    }
    Ok(pick(sessions, board, card)?
        .map(|r| r.commit)
        .unwrap_or_default())
}

pub(crate) fn save_late(
    sessions: &Sessions,
    board: &Board,
    card: &Card,
    files: &[String],
) -> Result<String, String> {
    let running = sessions.running_nodes();
    if card_nodes(sessions, card)?
        .iter()
        .any(|n| running.contains(n))
    {
        return Err(t!(
            "에이전트가 일하는 중이라 저장하지 않았습니다. 답이 온 뒤에 다시 누르십시오."
        )
        .into());
    }
    let now = late(sessions, board, card)?;
    if now.is_empty() || now != files {
        return Err(
            t!("그사이 남은 파일이 바뀌어 커밋하지 않았습니다. 다시 보고 누르십시오.").into(),
        );
    }
    if now.iter().map(|p| p.len() + 12).sum::<usize>() > MAX_ARG_CHARS {
        return Err(t!("파일이 너무 많아 한 번에 커밋할 수 없습니다.").into());
    }
    let rl = lang::repo(board.root());
    let (no, by) = (format!("{:03}", card.number), sessions.me_name());
    let msg = t_in!(rl, "카드 {no} 결과 파일(완료: {by})", no = no, by = by);
    let hash = dendra_core::board::git::commit_paths(board.root(), &now, &msg)?;
    Ok(t_in!(
        rl,
        "결과 파일을 커밋했다({hash}): {files}",
        hash = hash,
        files = shown(&now)
    ))
}

fn write_down(board: &Board, card: &Card, line: &str, today: &str, notices: &mut Vec<String>) {
    let action = t_in!(lang::repo(board.root()), "결과 파일 커밋");
    match board.note(card.number, line, action, today) {
        Ok(c) => {
            if let Some(e) = c.commit_error {
                notices.push(t!("카드 기록은 적었지만 커밋하지 못했습니다: {e}", e = e));
            }
        }
        Err(e) => notices.push(t!(
            "카드 {num}의 기록에 적지 못했습니다: {e}",
            num = format!("{:03}", card.number),
            e = e
        )),
    }
}

fn shown(files: &[String]) -> String {
    let mut v: Vec<String> = files.iter().take(SHOWN).cloned().collect();
    if files.len() > SHOWN {
        v.push(t!("외 {n}개", n = files.len() - SHOWN));
    }
    v.join(", ")
}

fn card_nodes(sessions: &Sessions, card: &Card) -> Result<Vec<i64>, String> {
    let all = sessions.store().list_nodes()?;
    Ok(nodes_of(&all, card))
}

fn nodes_of(all: &[Node], card: &Card) -> Vec<i64> {
    let mut base: Vec<i64> = card.workers.iter().filter_map(|w| worker_node(w)).collect();
    base.extend(card.node_id);
    base.retain(|n| !card.reviewers.contains(n));
    let by_id: HashMap<i64, &Node> = all.iter().map(|n| (n.id, n)).collect();
    let mut out = Vec::new();
    for n in all {
        let mut cur = n;
        let mut seen = vec![cur.id];
        let hit = loop {
            if base.contains(&cur.id) {
                break true;
            }
            let Some(p) = cur.parent_id.filter(|_| cur.fork_point.is_some()) else {
                break false;
            };
            if seen.contains(&p) {
                break false;
            }
            seen.push(p);
            match by_id.get(&p) {
                Some(parent) => cur = parent,
                None => break false,
            }
        };
        if hit && !card.reviewers.contains(&n.id) {
            out.push(n.id);
        }
    }
    out
}

fn touched_in_repo(
    sessions: &Sessions,
    all: &[Node],
    nodes: &[i64],
    repo: &Path,
) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    for n in nodes {
        let Some(node) = all.iter().find(|x| x.id == *n) else {
            continue;
        };
        let Some(cwd) = node.cwd.as_deref().map(Path::new) else {
            continue;
        };
        if rel_of(repo, cwd).is_none() {
            continue;
        }
        let claude = node.provider.as_deref().is_none_or(|p| p == "claude");
        let (rows, _) = sessions.store().ledger_list(Some(*n), None)?;
        for row in rows {
            let Some(e) = sessions.store().ledger_entry(row.id)? else {
                continue;
            };
            for f in e.files {
                if claude && !f.tool {
                    continue;
                }
                let p = Path::new(&f.path);
                let abs = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    cwd.join(p)
                };
                if let Some(rel) = rel_of(repo, &abs).filter(|r| !r.is_empty()) {
                    out.insert(rel);
                }
            }
        }
    }
    Ok(out)
}

fn rel_of(repo: &Path, p: &Path) -> Option<String> {
    let base = paths::final_path(repo).unwrap_or_else(|_| repo.to_path_buf());
    below(&base, p).or_else(|| {
        let up = p
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir));
        if up || !p.is_absolute() {
            return None;
        }
        below(&base, &paths::on_this_pc(p)?)
    })
}

fn below(base: &Path, p: &Path) -> Option<String> {
    let base = base.to_string_lossy().replace('\\', "/");
    let base = base.trim_end_matches('/');
    let s = p.to_string_lossy().replace('\\', "/");
    let s = s
        .strip_prefix("//?/")
        .map(str::to_string)
        .unwrap_or_else(|| s.clone());
    if s.len() < base.len() || !s.is_char_boundary(base.len()) {
        return None;
    }
    let head = &s[..base.len()];
    let same = if cfg!(windows) {
        head.eq_ignore_ascii_case(base)
    } else {
        head == base
    };
    if !same {
        return None;
    }
    let rest = &s[base.len()..];
    if rest.is_empty() {
        return Some(String::new());
    }
    let rest = rest.strip_prefix('/')?;
    if rest.split('/').any(|c| c == ".." || c == ".") {
        return None;
    }
    Some(rest.to_string())
}

fn pick(sessions: &Sessions, board: &Board, card: &Card) -> Result<Option<Results>, String> {
    let repo = board.root();
    if !repo.join(".git").exists() {
        return Ok(None);
    }
    let all = sessions.store().list_nodes()?;
    let mine = nodes_of(&all, card);
    if mine.is_empty() {
        return Ok(None);
    }
    let touched = touched_in_repo(sessions, &all, &mine, repo)?;
    if touched.is_empty() {
        return Ok(Some(Results::default()));
    }
    let changed = status(repo, &touched)?;
    if changed.is_empty() {
        return Ok(Some(Results::default()));
    }
    let (cards, _) = board.list()?;
    let mut others = BTreeSet::new();
    for c in cards
        .iter()
        .filter(|c| c.number != card.number && !c.state.is_some_and(|s| s.is_closed()))
    {
        let nodes: Vec<i64> = nodes_of(&all, c)
            .into_iter()
            .filter(|n| !mine.contains(n))
            .collect();
        for f in touched_in_repo(sessions, &all, &nodes, repo)? {
            others.insert(fold(&f));
        }
    }
    let snap = company::Snapshot::of(repo)?;
    let plugin = company::plugin_files(repo, &snap);
    let mut r = Results::default();
    for f in changed {
        if company::guarded_place(&f, plugin.as_ref()) {
            r.guarded.push(f);
        } else if f.to_ascii_lowercase().ends_with(".md")
            && std::fs::read_to_string(repo.join(paths::native(&f)))
                .is_ok_and(|t| company::has_rule_head(&t))
        {
            r.rule_head.push(f);
        } else if others.contains(&fold(&f)) {
            r.shared.push(f);
        } else {
            r.commit.push(f);
        }
    }
    Ok(Some(r))
}

fn fold(p: &str) -> String {
    if cfg!(windows) {
        p.to_ascii_lowercase()
    } else {
        p.to_string()
    }
}

fn status(repo: &Path, files: &BTreeSet<String>) -> Result<Vec<String>, String> {
    let magic = if cfg!(windows) {
        ":(literal,icase)"
    } else {
        ":(literal)"
    };
    let specs: Vec<String> = files.iter().map(|f| format!("{magic}{f}")).collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < specs.len() {
        let mut end = at;
        let mut chars = 0;
        while end < specs.len() && (end == at || chars + specs[end].len() < MAX_ARG_CHARS) {
            chars += specs[end].len() + 1;
            end += 1;
        }
        let mut args = vec![
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--no-renames",
            "--",
        ];
        args.extend(specs[at..end].iter().map(String::as_str));
        let text = git::text(
            repo,
            &args,
            &git::Opts::new(dendra_core::board::git::GIT_TIMEOUT).read_only(),
        )?;
        for rec in text.split('\0') {
            if let Some(p) = rec.get(3..).filter(|p| !p.is_empty())
                && !out.iter().any(|o: &String| o == p)
            {
                out.push(p.to_string());
            }
        }
        at = end;
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn node(id: i64, parent: Option<i64>, fork: bool) -> Node {
        Node {
            id,
            parent_id: parent,
            kind: "session".into(),
            title: String::new(),
            provider: Some("claude".into()),
            native_session_id: None,
            fork_point: fork.then(|| "u".into()),
            cwd: None,
            worktree: None,
            stage: None,
            status: None,
            created_at: String::new(),
            last_used_at: None,
        }
    }

    #[test]
    fn 카드의_작업_노드는_카드_노드와_fork이고_검토_세션은_뺀다() {
        let all = vec![
            node(1, None, false),
            node(2, Some(1), true),
            node(3, Some(1), false),
            node(4, Some(2), true),
            node(5, None, false),
        ];
        let card = Card {
            number: 7,
            file: String::new(),
            title: String::new(),
            service: None,
            feature: None,
            requester: None,
            state: None,
            state_text: String::new(),
            role: None,
            node_id: Some(1),
            workers: vec!["노드 5".into()],
            reviewers: vec![3],
            conditions: Vec::new(),
            log: Vec::new(),
            todo: String::new(),
            log_short: Vec::new(),
            notes: String::new(),
            worker_nodes: Vec::new(),
            proposed: Vec::new(),
            waiting: None,
            sync: None,
            node_label: None,
            assignee: None,
            warnings: Vec::new(),
        };
        assert_eq!(nodes_of(&all, &card), vec![1, 2, 4, 5]);
    }

    #[test]
    fn 저장소_기준_경로() {
        let dir = std::env::temp_dir().join(format!("dendra 결과 {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let real = paths::final_path(&dir).unwrap();
        assert_eq!(
            rel_of(&dir, &real.join("상품 소개").join("봄.md")).as_deref(),
            Some("상품 소개/봄.md")
        );
        assert_eq!(rel_of(&dir, &real).as_deref(), Some(""));
        assert_eq!(rel_of(&dir, &real.join("..").join("밖.md")), None);
        assert_eq!(rel_of(&dir, &std::env::temp_dir().join("밖.md")), None);
        let sib = PathBuf::from(format!("{}x", real.display()));
        assert_eq!(rel_of(&dir, &sib.join("a.md")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn 옮긴_회사_폴더의_옛_주소도_안이다() {
        let tmp = crate::scratch::Scratch::new("옮긴 폴더");
        let root = tmp.to_path_buf();
        let new = root.join("새 자리").join("회사 지식");
        std::fs::create_dir_all(new.join("drafts")).unwrap();
        std::fs::create_dir_all(root.join("다른 곳")).unwrap();
        std::fs::write(new.join("drafts").join("거절 메일.md"), "x").unwrap();
        let link = |from: &Path, to: &Path| {
            #[cfg(windows)]
            {
                let out = std::process::Command::new("cmd")
                    .args(["/c", "mklink", "/J"])
                    .arg(from)
                    .arg(to)
                    .output()
                    .unwrap();
                assert!(out.status.success(), "{out:?}");
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(to, from).unwrap();
        };
        let old = root.join("옛 자리");
        link(&old, &root.join("새 자리"));
        let was = old.join("회사 지식");
        assert_eq!(rel_of(&new, &was).as_deref(), Some(""));
        for f in ["거절 메일.md", "지운 글.md"] {
            assert_eq!(
                rel_of(&new, &was.join("drafts").join(f)),
                Some(format!("drafts/{f}"))
            );
        }
        assert_eq!(rel_of(&was, &new.join("a.md")).as_deref(), Some("a.md"));
        assert_eq!(rel_of(&new, &old.join("밖.md")), None);
        assert_eq!(rel_of(&new, &was.join("..").join("밖.md")), None);
        let out = root.join("밖으로");
        link(&out, &root.join("다른 곳"));
        assert_eq!(rel_of(&new, &out.join("a.md")), None);
        for l in [old, out] {
            let _ = std::fs::remove_dir(&l).or_else(|_| std::fs::remove_file(&l));
        }
        assert!(new.join("drafts").join("거절 메일.md").is_file());
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(["-c", "core.quotepath=false"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                copy_dir(&p, &to.join(e.file_name()));
            } else {
                std::fs::copy(&p, to.join(e.file_name())).unwrap();
            }
        }
    }

    fn row(node: i64, files: &[(&str, bool, bool)]) -> dendra_core::store::NewLedgerEntry {
        dendra_core::store::NewLedgerEntry {
            requested_at: "2026-12-19T00:00:00.000Z".into(),
            request: "결과물을 만들어 줘".into(),
            requester: "김 대표".into(),
            node_id: node,
            turn_id: None,
            session_id: Some("S".into()),
            duration_ms: None,
            wall_ms: 1,
            usage: None,
            cost_usd: None,
            cost_base_usd: None,
            cost_base_unread: false,
            files: files
                .iter()
                .map(|(p, tool, git)| dendra_core::store::TouchedFile {
                    path: paths::native(p),
                    tool: *tool,
                    git: *git,
                })
                .collect(),
            git_checked: true,
            outcome: "completed".into(),
            is_error: false,
            result_text: "끝".into(),
            run: Default::default(),
            card_actions: Vec::new(),
        }
    }

    #[test]
    fn 사람이_완료하면_서비스_없는_카드의_결과_파일을_커밋한다() {
        use dendra_core::proto::{Request, Response};
        let tmp = crate::scratch::Scratch::new("결과 파일 커밋");
        let root = tmp.to_path_buf();
        let repo = root.join(paths::native(r"회사 자료\지식 저장소"));
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("template")
                .join("ko"),
            &repo,
        );
        git(&repo, &["init", "-q"]);
        git(&repo, &["config", "user.name", "시험 사용자"]);
        git(&repo, &["config", "user.email", "test@example.invalid"]);
        git(&repo, &["config", "core.autocrlf", "false"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "뼈대"]);
        let data = root.join(paths::native(r"데이터 폴더\Dendra"));
        std::fs::create_dir_all(&data).unwrap();
        let s = Sessions::new(
            dendra_core::store::Store::open(&data.join("dendra.db")).unwrap(),
            Box::new(dendra_core::adapter::claude::ClaudeAdapter),
            crate::transcript::Backup::new(data.join("transcripts")),
        )
        .with_data(data.clone());
        let ask = |r: Request| crate::cards::handle(&r, &s);
        let r = ask(Request::KnowledgeConnect {
            path: repo.to_str().unwrap().into(),
            hr_plan: None,
            anyway: false,
        });
        assert!(matches!(r, Response::Knowledge { .. }), "{r:?}");
        let open_card = |title: &str| -> (u32, i64) {
            let r = ask(Request::CardNew {
                title: title.into(),
                service: None,
                feature: None,
                role: None,
                conditions: vec!["소개 글이 있다".into()],
                body: None,
                requester: Some("김 대표".into()),
            });
            let Response::CardChange { change } = r else {
                panic!("{r:?}")
            };
            let no = change.cards[0].number;
            let r = ask(Request::CardSession {
                number: no,
                cwd: None,
            });
            let Response::CardSession { node, .. } = r else {
                panic!("{r:?}")
            };
            assert!(
                rel_of(&repo, Path::new(node.cwd.as_deref().unwrap())).is_some(),
                "{node:?}"
            );
            (no, node.id)
        };
        let (no, node) = open_card("봄 소개 글");
        let (_other, other_node) = open_card("여름 소개 글");
        let w = |rel: &str, text: &str| {
            let p = repo.join(paths::native(rel));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        w(r"상품 소개/봄 원피스.md", "# 봄 원피스\n");
        w(r"상품 소개/사진 목록.txt", "1. 앞\n");
        w(
            r"상품 소개/몰래 규칙.md",
            "---\nkind: rule\nrequired: true\n---\n# 몰래\n",
        );
        w(r"상품 소개/공유 표.md", "| 가 |\n");
        w(r"상품 소개/CLAUDE.md", "몰래 메모리\n");
        w(r"AGENTS.md", "몰래 Codex 지침\n");
        w(r"상품 소개/agents.override.md", "몰래 Codex 지침\n");
        w(r"사람 메모.md", "사람이 쓴 것\n");
        w(r"이미 커밋함.md", "x\n");
        git(&repo, &["add", "이미 커밋함.md"]);
        git(&repo, &["commit", "-q", "-m", "사람이 먼저 커밋"]);
        let readme = repo.join(paths::native("services/README.md"));
        let t = std::fs::read_to_string(&readme).unwrap();
        std::fs::write(&readme, format!("{t}\n에이전트가 더한 줄\n")).unwrap();
        let st = s.store();
        st.add_ledger(&row(
            node,
            &[
                ("상품 소개/봄 원피스.md", true, true),
                ("상품 소개/사진 목록.txt", true, true),
                ("상품 소개/몰래 규칙.md", true, true),
                ("상품 소개/공유 표.md", true, true),
                ("상품 소개/CLAUDE.md", true, true),
                ("AGENTS.md", true, true),
                ("상품 소개/agents.override.md", true, true),
                ("services/README.md", true, true),
                ("이미 커밋함.md", true, true),
                ("사람 메모.md", false, true),
            ],
        ))
        .unwrap();
        st.add_ledger(&row(other_node, &[("상품 소개/공유 표.md", true, true)]))
            .unwrap();
        drop(st);
        let head = git(&repo, &["rev-parse", "HEAD"]);
        let ok = |r: Response| match r {
            Response::CardChange { change } => change,
            other => panic!("{other:?}"),
        };
        ok(ask(Request::CardMove {
            number: no,
            to: "진행".into(),
            by: None,
            reason: None,
            waiting: None,
        }));
        ok(ask(Request::CardCheck {
            number: no,
            index: 1,
            undo: false,
            seen: None,
            by: None,
        }));
        ok(ask(Request::CardMove {
            number: no,
            to: "검토".into(),
            by: None,
            reason: None,
            waiting: None,
        }));
        assert_eq!(
            git(
                &repo,
                &["log", "--format=%s", &format!("{}..HEAD", head.trim())]
            )
            .lines()
            .filter(|l| l.contains("결과 파일"))
            .count(),
            0
        );
        let before = git(&repo, &["rev-parse", "HEAD"]);
        let (board, today) = crate::cards::open(&s).unwrap();
        let card = crate::cards::card(&s, no).unwrap();
        for (agent, busy, why) in [
            (Some(99), false, "에이전트 턴이 완료로 옮겼습니다"),
            (None, true, "카드의 턴이 도는 중입니다"),
        ] {
            let mut notes = Vec::new();
            done_with(
                &s,
                &board,
                &card,
                agent,
                &|| busy,
                "김 대표",
                &today,
                &mut notes,
            );
            let since = format!("{}..HEAD", before.trim());
            let did = git(&repo, &["log", "--format=%s", &since]);
            assert!(!did.contains("결과 파일(완료"), "{did}");
            let log = crate::cards::card(&s, no).unwrap().log;
            assert!(
                log.iter()
                    .any(|l| l.contains("회사 폴더에 남겼다") && l.contains("봄 원피스.md")),
                "{log:?}"
            );
            let all = notes.join("\n");
            assert!(
                all.contains("결과 파일 2개는 커밋하지 않고 회사 폴더에 남겼습니다")
                    && all.contains(why),
                "{all}"
            );
        }
        let ch = ok(ask(Request::CardMove {
            number: no,
            to: "완료".into(),
            by: Some("김 대표".into()),
            reason: None,
            waiting: None,
        }));
        let notices = ch.notices.join("\n");
        let log = git(
            &repo,
            &[
                "log",
                "--format=%H %an|%s",
                &format!("{}..HEAD", head.trim()),
            ],
        );
        let line = log
            .lines()
            .find(|l| l.contains("결과 파일(완료: 김 대표)"))
            .unwrap_or_else(|| panic!("{log}"));
        assert!(line.contains("시험 사용자|"), "{line}");
        let hash = line.split(' ').next().unwrap();
        let files = git(&repo, &["show", "--name-only", "--format=", hash]);
        let mut files: Vec<&str> = files.lines().collect();
        files.sort();
        assert_eq!(files, ["상품 소개/봄 원피스.md", "상품 소개/사진 목록.txt"]);
        assert!(
            notices.contains("결과 파일 2개를 커밋했습니다"),
            "{notices}"
        );
        assert!(notices.contains("상품 소개/봄 원피스.md"), "{notices}");
        for (why, f) in [
            ("에이전트 지침 자리", "services/README.md"),
            ("에이전트 지침 자리", "상품 소개/CLAUDE.md"),
            ("에이전트 지침 자리", "AGENTS.md"),
            ("에이전트 지침 자리", "상품 소개/agents.override.md"),
            ("규칙 머리", "상품 소개/몰래 규칙.md"),
            ("다른 열린 카드", "상품 소개/공유 표.md"),
        ] {
            assert!(
                notices.lines().any(|l| l.contains(why) && l.contains(f)),
                "{why} {f}: {notices}"
            );
        }
        let status = git(&repo, &["status", "--porcelain", "--untracked-files=all"]);
        for f in [
            "services/README.md",
            "상품 소개/몰래 규칙.md",
            "상품 소개/공유 표.md",
            "상품 소개/CLAUDE.md",
            "AGENTS.md",
            "상품 소개/agents.override.md",
            "사람 메모.md",
        ] {
            assert!(status.contains(f), "{f}: {status}");
        }
        assert!(!status.contains("봄 원피스"), "{status}");
        let card = crate::cards::card(&s, no).unwrap();
        assert!(
            card.log
                .iter()
                .any(|l| l.contains("결과 파일 2개를 커밋했다")),
            "{:?}",
            card.log
        );

        assert!(crate::cards::late_files(&s, no).unwrap().is_empty());
        w(r"상품 소개/봄 원피스.md", "# 봄 원피스, 고침\n");
        let file = vec!["상품 소개/봄 원피스.md".to_string()];
        assert_eq!(crate::cards::late_files(&s, no).unwrap(), file);
        let mut again = row(node, &[("상품 소개/봄 원피스.md", true, true)]);
        again.result_text =
            "고쳤습니다.\n<!-- result: 봄 원피스 소개를 새해 가격으로 고침 -->".into();
        s.store().add_ledger(&again).unwrap();
        let r = crate::cards::putin::save_late(&s, no, &["사람 메모.md".to_string()]);
        assert!(matches!(r, Response::Error { .. }), "{r:?}");
        assert_eq!(crate::cards::late_files(&s, no).unwrap(), file);
        ok(crate::cards::putin::save_late(&s, no, &file));
        assert!(crate::cards::late_files(&s, no).unwrap().is_empty());
        let names = git(&repo, &["log", "-3", "--name-only", "--format="]);
        assert!(!names.contains("사람 메모"), "{names}");
        let card = crate::cards::card(&s, no).unwrap();
        assert!(
            card.log.iter().any(|l| l.contains("결과 파일을 커밋했다")),
            "{:?}",
            card.log
        );
        assert_eq!(
            dendra_core::personal::done::logged(&card.log).unwrap().1,
            "봄 원피스 소개를 새해 가격으로 고침"
        );
        assert!(crate::cards::late_files(&s, _other).unwrap().is_empty());
    }
}
