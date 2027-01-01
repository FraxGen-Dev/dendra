use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use dendra_core::board::{Board, Card, State, one_line};
use dendra_core::lang;
use dendra_core::proto::Response;
use dendra_core::store::{LedgerRun, NewLedgerEntry, TouchedFile, WorktreeRecord};
use dendra_core::worktree::{self, putin};
use dendra_core::{t, t_in};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::session::Sessions;

use super::{board_lock, change, open, push_and_reload, recorded_folder};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    repo: String,
    service: String,
    base: String,
    branch: String,
    before: String,
    merge: String,
    tip: String,
    who: String,
    at: String,
    files: Vec<putin::FileChange>,
}

fn key(node: i64) -> String {
    format!("put_in:{node}")
}

fn record_of(sessions: &Sessions, node: i64) -> Option<Record> {
    let v = sessions.store().setting(&key(node)).ok().flatten()?;
    serde_json::from_str(&v).ok()
}

struct Place {
    node: i64,
    service: String,
    repo: PathBuf,
    base: String,
    branch: String,
    folder: Option<PathBuf>,
    worktree: Option<WorktreeRecord>,
    record: Option<Record>,
}

fn place(sessions: &Sessions, card: &Card) -> Result<Option<Place>, String> {
    if card.state != Some(State::Done) {
        return Ok(None);
    }
    let Some(node) = card.node_id else {
        return Ok(None);
    };
    let worktree = sessions.store().worktree(node)?;
    let record = record_of(sessions, node);
    let (service, base, branch) = match (&worktree, &record) {
        (Some(w), _) => (w.service.clone(), w.base.clone(), w.branch.clone()),
        (None, Some(r)) => (r.service.clone(), r.base.clone(), r.branch.clone()),
        (None, None) => return Ok(None),
    };
    if card.service.as_deref() != Some(service.as_str()) {
        return Ok(None);
    }
    let Some(svc) = sessions.store().service(&service)? else {
        return Ok(None);
    };
    let repo = PathBuf::from(svc.repo);
    if !repo.is_dir() {
        return Ok(None);
    }
    let folder = worktree
        .as_ref()
        .map(|w| recorded_folder(sessions, w, card))
        .filter(|d| d.is_dir());
    Ok(Some(Place {
        node,
        service,
        repo,
        base,
        branch,
        folder,
        worktree,
        record,
    }))
}

fn busy(sessions: &Sessions, p: &Place) -> bool {
    sessions.running_nodes().into_iter().any(|id| {
        id == p.node
            || super::works_in(sessions, id, &p.repo)
            || p.folder
                .as_deref()
                .is_some_and(|d| super::works_in(sessions, id, d))
    })
}

fn left(p: &Place) -> Result<Vec<String>, String> {
    let Some(d) = &p.folder else {
        return Ok(Vec::new());
    };
    let mut files = worktree::uncommitted(d)?;
    files.sort();
    Ok(files)
}

fn imported(sessions: &Sessions, p: &Place, tip: &str) -> Result<(), String> {
    let (Some(d), Some(w)) = (&p.folder, &p.worktree) else {
        return Ok(());
    };
    let mine = putin::card_tip(d, &w.branch)?;
    if mine.is_none_or(|m| m == tip) {
        return Ok(());
    }
    let why = sessions.import_card(d);
    Err(why.unwrap_or_else(|| {
        t!("이 일의 마지막 저장을 방금 가져왔습니다. 다시 확인한 뒤 누르십시오.").into()
    }))
}

fn confirmed_by_agent(card: &Card) -> bool {
    card.log
        .iter()
        .rev()
        .find_map(|l| {
            l.split_once("확인: ")
                .or_else(|| l.split_once("Confirmed: "))
        })
        .is_some_and(|(_, who)| {
            let who = who.to_lowercase();
            who.starts_with("노드 ") || who.starts_with("node ")
        })
}

pub(crate) fn view(sessions: &Sessions, number: u32) -> Result<Value, String> {
    putin::sharing(|| view_once(sessions, number))
}

fn view_once(sessions: &Sessions, number: u32) -> Result<Value, String> {
    let _g = board_lock();
    let (board, _) = open(sessions)?;
    let card = board.get(number)?;
    let Some(p) = place(sessions, &card)? else {
        return Ok(json!({ "type": "putin", "state": "none" }));
    };
    let mut v = json!({
        "type": "putin",
        "service": p.service,
        "base": putin::short(&p.base),
    });
    let looked = putin::preview(&p.repo, &p.base, &p.branch);
    let put = p
        .record
        .as_ref()
        .filter(|r| putin::contains(&p.repo, &r.base, &r.merge));
    match looked {
        Ok(putin::Preview {
            look: putin::Look::Ready(plan),
            blocked: folder,
            remote,
        }) => {
            let left = left(&p);
            let blocked = if busy(sessions, &p) {
                Some(t!("에이전트가 일하는 중입니다. 답이 온 뒤에 다시 확인하십시오.").to_string())
            } else {
                left.as_ref()
                    .err()
                    .cloned()
                    .or_else(|| imported(sessions, &p, &plan.tip).err())
                    .or(folder)
            };
            merge_into(
                &mut v,
                json!({
                    "state": "ready",
                    "base_id": plan.base_id,
                    "tip": plan.tip,
                    "commits": plan.commits,
                    "files": plan.changes,
                    "runs": plan.runs,
                    "remote": remote,
                    "left": left.unwrap_or_default(),
                    "blocked": blocked,
                    "by_agent": confirmed_by_agent(&card),
                }),
            );
        }
        other => {
            if let Some(r) = put {
                let undo = putin::can_undo(r.repo.as_ref(), &r.base, &r.merge, &r.before);
                merge_into(
                    &mut v,
                    json!({
                        "state": "in",
                        "who": r.who,
                        "at": r.at,
                        "files": r.files,
                        "merge": r.merge,
                        "why": undo.err(),
                    }),
                );
            } else {
                match other.map(|o| o.look) {
                    Ok(putin::Look::Conflict(files)) => {
                        let overlap = overlapping(sessions, &board, &p, &card, &files);
                        let mut f = dendra_core::personal::done::Finished {
                            result: dendra_core::personal::done::logged(&card.log).map(|x| x.1),
                            ..Default::default()
                        };
                        super::say_result(sessions, &card, &mut f);
                        merge_into(
                            &mut v,
                            json!({ "state": "conflict", "conflicts": files, "result": f.result, "overlap": overlap }),
                        );
                    }
                    Err(why) => merge_into(&mut v, json!({ "state": "refused", "why": why })),
                    _ => merge_into(&mut v, json!({ "state": "none" })),
                }
            }
        }
    }
    Ok(v)
}

fn overlapping(
    sessions: &Sessions,
    board: &Board,
    p: &Place,
    card: &Card,
    files: &[String],
) -> Vec<Value> {
    let Ok((cards, _)) = board.list() else {
        return Vec::new();
    };
    let mine = format!("refs/heads/{}", p.branch);
    let Ok(news) = putin::only_in(&p.repo, &p.base, &mine) else {
        return Vec::new();
    };
    let mut put: Vec<(usize, &Card, Record)> = cards
        .iter()
        .filter(|c| c.number != card.number)
        .filter_map(|c| Some((c, record_of(sessions, c.node_id?)?)))
        .filter(|(_, r)| r.service == p.service && r.base == p.base)
        .filter_map(|(c, r)| Some((news.iter().position(|n| *n == r.merge)?, c, r)))
        .collect();
    put.sort_by_key(|(at, ..)| *at);
    let mut found: Vec<&Card> = Vec::new();
    for file in files {
        let last = put
            .iter()
            .find(|(_, _, r)| r.files.iter().any(|f| &f.path == file));
        if let Some((_, c, _)) = last
            && !found.iter().any(|x| x.number == c.number)
        {
            found.push(c);
        }
    }
    found
        .iter()
        .map(|c| json!({ "number": c.number, "title": c.title }))
        .collect()
}

fn merge_into(to: &mut Value, from: Value) {
    if let (Some(to), Value::Object(from)) = (to.as_object_mut(), from) {
        to.extend(from);
    }
}

#[allow(clippy::too_many_arguments)]
fn write_down(
    sessions: &Sessions,
    board: &Board,
    number: u32,
    node: i64,
    who: &str,
    today: &str,
    request: String,
    line: String,
    action: &str,
    files: &[putin::FileChange],
) -> (Response, Vec<i64>) {
    let mut notices = Vec::new();
    let mut ch = match board.note(number, &line, action, today) {
        Ok(ch) => ch,
        Err(e) => {
            notices.push(t!(
                "원본은 바꿨지만 카드 기록에 적지 못했습니다: {e}",
                e = e
            ));
            dendra_core::board::Change::none()
        }
    };
    ch.action = format!(
        "{}: {action}",
        t!("카드 {num}", num = format!("{number:03}"))
    );
    let entry = {
        let st = sessions.store();
        st.now().and_then(|at| {
            st.add_ledger(&NewLedgerEntry {
                requested_at: at,
                request,
                requester: who.to_string(),
                node_id: node,
                turn_id: None,
                session_id: None,
                duration_ms: None,
                wall_ms: 0,
                usage: None,
                cost_usd: None,
                cost_base_usd: None,
                cost_base_unread: false,
                files: files
                    .iter()
                    .map(|f| TouchedFile {
                        path: f.path.clone(),
                        tool: false,
                        git: true,
                    })
                    .collect(),
                git_checked: true,
                outcome: "completed".into(),
                is_error: false,
                result_text: line,
                run: LedgerRun {
                    cause_ref: Some("put-in".into()),
                    ..LedgerRun::default()
                },
                card_actions: Vec::new(),
            })
        })
    };
    if let Err(e) = entry {
        notices.push(t!(
            "원본은 바꿨지만 작업 대장에 적지 못했습니다: {e}",
            e = e
        ));
    }
    ch.notices.splice(0..0, notices);
    let ids = crate::board_sync::peek_last();
    (change(ch), ids)
}

fn names(files: &[putin::FileChange]) -> String {
    let all: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let mut s = all[..all.len().min(20)].join(", ");
    if all.len() > 20 {
        s.push_str(&format!(" (+{})", all.len() - 20));
    }
    s
}

fn short_id(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

pub(crate) fn put(
    sessions: &Sessions,
    number: u32,
    base_id: &str,
    tip: &str,
    seen_left: &[String],
) -> Response {
    finish(
        sessions,
        |board, card, today| {
            let p = place(sessions, card)?.ok_or(t!("넣을 것이 없습니다."))?;
            if busy(sessions, &p) {
                return Err(
                    t!("에이전트가 일하는 중입니다. 답이 온 뒤에 다시 확인하십시오.").into(),
                );
            }
            if left(&p)? != seen_left {
                return Err(t!(
                    "그사이 작업 폴더에 남은 파일이 바뀌었습니다. 다시 보고 누르십시오."
                )
                .into());
            }
            imported(sessions, &p, tip)?;
            let rl = lang::repo(board.root());
            let who = sessions.me_name();
            let no = format!("{number:03}");
            let message = t_in!(
                rl,
                "카드 {no} 넣음: {title}",
                no = no,
                title = short_title(&card.title)
            );
            let done = putin::put_in(
                &p.repo,
                &p.base,
                &p.branch,
                base_id,
                tip,
                &who,
                &message,
                putin::Inject::None,
            )?;
            let record = Record {
                repo: p.repo.display().to_string(),
                service: p.service.clone(),
                base: p.base.clone(),
                branch: p.branch.clone(),
                before: done.before.clone(),
                merge: done.merge.clone(),
                tip: done.tip.clone(),
                who: who.clone(),
                at: today.to_string(),
                files: done.changes.clone(),
            };
            let saved = serde_json::to_string(&record)
                .map_err(|e| e.to_string())
                .and_then(|v| sessions.store().set_setting(&key(p.node), &v));
            let line = t_in!(
                rl,
                "회사 자료에 넣음: 지금부터 회사 원본 폴더에 들어 있다(앞의 '부모 브랜치에 없는 커밋' 줄은 넣기 전 이야기다). \
                 {who}, 커밋 {hash}, 파일 {files}",
                who = who,
                hash = short_id(&done.merge),
                files = names(&done.changes)
            );
            let (mut r, ids) = write_down(
                sessions,
                board,
                number,
                p.node,
                &who,
                today,
                t_in!(rl, "카드 {no}: 회사 자료에 넣기", no = no),
                line,
                t_in!(rl, "회사 자료에 넣음"),
                &done.changes,
            );
            if let (Err(e), Response::CardChange { change }) = (saved, &mut r) {
                change.notices.push(t!(
                    "넣었지만 되돌리기에 필요한 기록을 적지 못했습니다: {e}",
                    e = e
                ));
            }
            Ok((r, ids))
        },
        number,
    )
}

pub(crate) fn undo(sessions: &Sessions, number: u32, merge: &str) -> Response {
    finish(
        sessions,
        |board, card, today| {
            let p = place(sessions, card)?.ok_or(t!("되돌릴 것이 없습니다."))?;
            let Some(r) = p.record.clone().filter(|r| r.merge == merge) else {
                return Err(t!("되돌릴 것이 없습니다.").into());
            };
            if busy(sessions, &p) {
                return Err(
                    t!("에이전트가 일하는 중입니다. 답이 온 뒤에 다시 확인하십시오.").into(),
                );
            }
            putin::undo(
                Path::new(&r.repo),
                &r.base,
                &r.branch,
                &r.tip,
                &r.merge,
                &r.before,
                putin::Inject::None,
            )?;
            let rl = lang::repo(board.root());
            let who = sessions.me_name();
            let no = format!("{number:03}");
            let line = t_in!(
                rl,
                "회사 자료에 넣은 것을 되돌림: 원본에서 다시 뺐고 지금 회사 원본 폴더에는 이 일이 없다. {who}, 커밋 {hash}",
                who = who,
                hash = short_id(&r.merge)
            );
            Ok(write_down(
                sessions,
                board,
                number,
                p.node,
                &who,
                today,
                t_in!(rl, "카드 {no}: 회사 자료에 넣기 되돌리기", no = no),
                line,
                t_in!(rl, "넣은 것 되돌림"),
                &r.files,
            ))
        },
        number,
    )
}

pub(crate) fn seen(sessions: &Sessions, number: u32, text: &str) -> Response {
    finish(
        sessions,
        |board, card, today| {
            if card.node_id.is_none() || matches!(card.state, Some(State::Cancelled | State::Ended))
            {
                return Err(t!("이 카드에는 남길 수 없습니다.").into());
            }
            let text = one_line(t!("확인한 것"), text)?;
            if text.chars().count() > SEEN_MAX {
                return Err(t!("확인한 것은 {n}자까지입니다.", n = SEEN_MAX));
            }
            let rl = lang::repo(board.root());
            let who = sessions.me_name();
            let line = t_in!(rl, "사람이 확인함: {text} ({who})", text = text, who = who);
            let mut ch = board.note(number, &line, t_in!(rl, "확인한 것 기록"), today)?;
            ch.action = format!(
                "{}: {}",
                t!("카드 {num}", num = format!("{number:03}")),
                ch.action
            );
            Ok((change(ch), crate::board_sync::peek_last()))
        },
        number,
    )
}

const SEEN_MAX: usize = 200;

pub(crate) fn save_late(sessions: &Sessions, number: u32, files: &[String]) -> Response {
    finish(
        sessions,
        |board, card, today| {
            let line = crate::results::save_late(sessions, board, card, files)?;
            let action = t_in!(lang::repo(board.root()), "결과 파일 커밋");
            let mut ch = board.note(number, &line, action, today)?;
            ch.action = t!(
                "카드 {num}: 파일 {n}개를 저장했습니다",
                num = format!("{number:03}"),
                n = files.len()
            );
            super::renew_result(sessions, board, card, today, &mut ch.notices);
            Ok((change(ch), crate::board_sync::peek_last()))
        },
        number,
    )
}

fn finish(
    sessions: &Sessions,
    work: impl FnOnce(&Board, &Card, &str) -> Result<(Response, Vec<i64>), String>,
    number: u32,
) -> Response {
    crate::board_sync::take_last();
    let done = {
        let _g = board_lock();
        open(sessions).and_then(|(board, today)| {
            let card = board.get(number)?;
            work(&board, &card, &today)
        })
    };
    match done {
        Ok((mut r, _)) => {
            push_and_reload(sessions, &mut r);
            sessions.notify_change();
            r
        }
        Err(message) => Response::Error { message },
    }
}

fn short_title(title: &str) -> String {
    let first = title.lines().next().unwrap_or_default().trim();
    if first.chars().count() <= 50 {
        return first.to_string();
    }
    let cut: String = first.chars().take(50).collect();
    format!("{}…", cut.trim_end())
}

pub(crate) fn waiting(sessions: &Sessions) -> Result<Value, String> {
    let cards = {
        let _g = board_lock();
        open(sessions)?.0.list()?.0
    };
    let records = sessions.store().worktrees()?;
    let mut seen: HashMap<(String, String), HashSet<String>> = HashMap::new();
    let mut out = Vec::new();
    for card in cards {
        if card.state != Some(State::Done) {
            continue;
        }
        let Some(w) = records.iter().find(|w| Some(w.node_id) == card.node_id) else {
            continue;
        };
        if card.service.as_deref() != Some(w.service.as_str()) {
            continue;
        }
        let key = (w.service.clone(), w.base.clone());
        if !seen.contains_key(&key) {
            let svc = sessions.store().service(&w.service)?;
            let left = svc
                .and_then(|s| putin::not_in(Path::new(&s.repo), &w.base).ok())
                .unwrap_or_default();
            seen.insert(key.clone(), left);
        }
        if seen[&key].contains(&w.branch) {
            out.push(json!({ "number": card.number, "title": card.title }));
        }
    }
    Ok(json!({ "type": "putin_waiting", "cards": out }))
}

#[cfg(test)]
#[path = "putin_tests.rs"]
mod tests;
