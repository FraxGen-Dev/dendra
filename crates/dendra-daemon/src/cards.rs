use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::web::Left;
use dendra_core::adapter::TurnOptions;
use dendra_core::agent::Side;
use dendra_core::board::{self, Board, Card, Change, Move, NewCard, State, one_line};
use dendra_core::lang::{self, Lang};
use dendra_core::paths;
use dendra_core::proto::{Request, Response};
use dendra_core::store::{NewNode, Node, SETTING_HR_PLAN, SETTING_KNOWLEDGE_REPO, WorktreeRecord};
use dendra_core::worktree::{self, Ensured, Target};
use dendra_core::{t, t_in};

use crate::session::{Sessions, os_user};

#[cfg(test)]
pub(crate) mod finish_tests;
#[cfg(all(test, windows))]
mod held_tests;
#[cfg(test)]
mod other_pc_tests;

pub(crate) mod answered;
mod cancelled;
pub(crate) mod putin;
pub(crate) mod service;

static BOARD: Mutex<()> = Mutex::new(());

pub(crate) fn board_lock() -> MutexGuard<'static, ()> {
    BOARD.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn handle(req: &Request, sessions: &Sessions) -> Response {
    handle_as(req, sessions, None)
}

pub fn handle_as(req: &Request, sessions: &Sessions, agent: Option<i64>) -> Response {
    let _turn = crate::board_sync::TurnScope::enter(agent);
    crate::board_sync::take_last();
    let mut push_now = agent.is_none()
        && matches!(
            req,
            Request::CardCheck { .. }
                | Request::CardNote { .. }
                | Request::CardRole { .. }
                | Request::CardEdit { .. }
                | Request::CardAssign { .. }
                | Request::CardComment { .. }
                | Request::CardMove { .. }
                | Request::ServiceEnd { yes: true, .. }
        );
    let r = match req {
        Request::KnowledgeConnect {
            path,
            hr_plan,
            anyway,
        } => {
            let _g = board_lock();
            match unfamiliar(sessions, path) {
                Some(p) if !anyway => Ok(Response::ConnectAsk { path: p }),
                _ => connect(sessions, path, hr_plan.as_deref()).map(|p| Response::Knowledge {
                    path: Some(p),
                    hr: None,
                    stale: false,
                }),
            }
        }
        Request::KnowledgeShow => sessions
            .store()
            .setting(SETTING_KNOWLEDGE_REPO)
            .map(|path| Response::Knowledge {
                path,
                hr: None,
                stale: false,
            }),
        Request::CardNew {
            title,
            service,
            feature,
            role,
            conditions,
            body,
            requester,
        } => (|| {
            let (role, note) = match role.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
                Some(_) => (role.clone(), None),
                None => pick_role(
                    sessions,
                    &format!("{title}\n{}", body.as_deref().unwrap_or_default()),
                ),
            };
            let new = NewCard {
                title: title.clone(),
                service: service.clone(),
                feature: feature.clone(),
                role,
                conditions: conditions.clone(),
                body: body.clone(),
                requester: requester.clone().unwrap_or_else(|| sessions.me_name()),
            };
            dendra_core::board::check_new_limits(&new)?;
            let g = board_lock();
            let (board, today) = open(sessions)?;
            let mut ch = board.create(&new, &today)?;
            drop(g);
            ch.notices.extend(note);
            if board.is_synced() && agent.is_none() {
                let ids = crate::board_sync::take_last();
                crate::board_sync::settle_create(sessions, &mut ch, &ids);
            }
            Ok(change(ch))
        })(),
        Request::CardList { state } => (|| {
            let want = match state {
                Some(s) => Some(State::parse(s).ok_or_else(|| {
                    t!(
                        "알 수 없는 상태입니다: '{s}'. 대기, 진행, 검토, 막힘, 완료, 취소, 종료 중 하나입니다.",
                        s = s
                    )
                })?),
                None => None,
            };
            let (board, _) = open(sessions)?;
            let (mut cards, problems) = board.list()?;
            if let Some(w) = want {
                cards.retain(|c| c.state == Some(w));
            }
            fill_proposed(sessions, &mut cards);
            for c in &mut cards {
                c.todo.clear();
                c.notes.clear();
            }
            crate::board_sync::fill(sessions, &mut cards, false);
            let unrecorded = board.unrecorded();
            Ok(Response::Cards {
                cards,
                problems,
                unrecorded,
            })
        })(),
        Request::CardFind { word } => (|| {
            let (board, _) = open(sessions)?;
            let lines = find_finished(sessions, &board, word)?;
            Ok(Response::CardFound { lines })
        })(),
        Request::CardShow { number } => (|| {
            let (board, _) = open(sessions)?;
            let mut card = board.get(*number)?;
            fill_proposed(sessions, std::slice::from_mut(&mut card));
            crate::board_sync::fill(sessions, std::slice::from_mut(&mut card), true);
            Ok(Response::Card {
                card: Box::new(card),
            })
        })(),
        Request::CardMove {
            number,
            to,
            by,
            reason,
            waiting,
        } => (|| {
            let mv = Move {
                to: to.clone(),
                by: by.clone(),
                reason: reason.clone(),
                waiting: waiting.clone(),
            };
            let mut times = Times::start();
            let g = board_lock();
            times.mark(dendra_core::ko!("잠금"));
            let (board, today) = open(sessions)?;
            let lineage = |id: i64| fork_lineage(sessions, id);
            let mut ch = board.move_card_as(*number, &mv, &today, &lineage, agent)?;
            times.mark(dendra_core::ko!("카드 옮기기"));
            if let Some(n) = agent {
                sessions.note_card_action(n, agent_text(&ch.action, agent));
            }
            let to = State::parse(to);
            let card = ch.cards.first().cloned();
            if to == Some(State::Done) {
                done_tail(
                    sessions,
                    &board,
                    card,
                    &today,
                    agent,
                    by.clone(),
                    g,
                    &mut ch,
                );
                times.mark(dendra_core::ko!("완료 뒤 일"));
            } else {
                if let Some(card) = card.as_ref() {
                    match to {
                        Some(State::Doing) => {
                            after_doing(sessions, &board, card, &today, &mut ch.notices)
                        }
                        Some(s) if s.is_closed() => {
                            if s == State::Cancelled {
                                cancelled::mark(sessions, &board, card, &mut ch.notices);
                            }
                            after_close(sessions, &board, card, &today, &mut ch.notices);
                            times.mark(dendra_core::ko!("작업 사본 정리"));
                        }
                        _ => {}
                    }
                }
                drop(g);
            }
            times.report(*number);
            Ok(change(ch))
        })(),
        Request::CardCheck {
            number,
            index,
            undo,
            seen,
            by,
        } => (|| {
            let _g = board_lock();
            let (board, today) = open(sessions)?;
            let by = match (agent, by) {
                (None, Some(b)) => Some(dendra_core::board::Who::parse(b)?),
                _ => None,
            };
            let ch = board.check_seen(
                *number,
                *index,
                !undo,
                &today,
                agent,
                seen.as_deref(),
                by.as_ref(),
            )?;
            if let Some(n) = agent {
                sessions.note_card_action(n, agent_text(&ch.action, agent));
            }
            Ok(change(ch))
        })(),
        Request::CardNote { number, text, by } => (|| {
            let _g = board_lock();
            let (board, today) = open(sessions)?;
            let joined = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" / ");
            let text_in = text.trim();
            let text = one_line(t!("기록할 글"), &joined)?;
            let card = board.get(*number)?;
            if let Some(n) = agent.filter(|n| card.reviewers.contains(n)) {
                sessions.note_review(n, strip_review_head(text_in).to_string());
            }
            let rl = lang::repo(board.root());
            let suffix = dendra_core::board::agent_action_in(rl, agent);
            let (line, action) = match agent {
                Some(n) if card.reviewers.contains(&n) => (
                    t_in!(
                        rl,
                        "검토 결과(검토 세션 노드 {n}의 에이전트): {text}",
                        n = n,
                        text = strip_review_head(&text)
                    ),
                    format!("{}{suffix}", t_in!(rl, "검토 결과 기록")),
                ),
                Some(n) => (
                    t_in!(rl, "기록(노드 {n}의 에이전트): {text}", n = n, text = text),
                    format!("{}{suffix}", t_in!(rl, "기록")),
                ),
                None => (
                    t_in!(
                        rl,
                        "기록({who}): {text}",
                        who = by.clone().unwrap_or_else(|| sessions.me_name()),
                        text = text
                    ),
                    t_in!(rl, "기록").to_string(),
                ),
            };
            let ch = board.note(*number, &line, &action, &today)?;
            if let Some(n) = agent {
                sessions.note_card_action(
                    n,
                    t_in!(
                        rl,
                        "카드 {no}: {action}",
                        no = format!("{number:03}"),
                        action = action
                    ),
                );
            }
            Ok(change(ch))
        })(),
        Request::CardRole { number, role, by } => (|| {
            let _g = board_lock();
            let (board, today) = open(sessions)?;
            let who = by.clone().unwrap_or_else(|| sessions.me_name());
            board
                .set_role(*number, role.as_deref(), &who, &today)
                .map(change)
        })(),
        Request::CardEdit {
            number,
            title,
            conditions,
            by,
            seen,
        } => {
            let mut started = false;
            let r = (|| {
                let _g = board_lock();
                let (board, today) = open(sessions)?;
                let who = by.clone().unwrap_or_else(|| sessions.me_name());
                let was_empty = board.get(*number).is_ok_and(|c| c.conditions.is_empty());
                let mut ch = match board.edit_seen(
                    *number,
                    title.as_deref(),
                    conditions.as_deref(),
                    &seen.clone().unwrap_or_default(),
                    &who,
                    &today,
                )? {
                    Ok(ch) => ch,
                    Err(clash) => return Ok(Response::CardClash { clash }),
                };
                if ch.cards.first().is_some_and(|c| !c.conditions.is_empty()) {
                    forget_proposal(sessions, *number);
                }
                if agent.is_none()
                    && was_empty
                    && let Some(card) = ch.cards.first().cloned()
                {
                    started = start_on_conditions(sessions, &board, &card, &today, &mut ch);
                }
                Ok(change(ch))
            })();
            if started {
                sessions.notify_change();
            }
            r
        }
        Request::CardPropose { number, conditions } => (|| {
            let _g = board_lock();
            let (board, _) = open(sessions)?;
            let mut card = board.get(*number)?;
            if card.state.is_some_and(State::is_closed) {
                return Err(t!(
                    "카드 {no}은(는) 닫혀 완료 조건을 제안하지 않습니다.",
                    no = format!("{number:03}")
                ));
            }
            if !card.conditions.is_empty() {
                return Err(t!(
                    "카드 {no}에는 이미 완료 조건이 있습니다. 제안은 조건이 빈 카드에만 합니다. 조건을 바꾸려면 사람에게 화면에서 고쳐 달라고 하십시오.",
                    no = format!("{number:03}")
                ));
            }
            let list = proposal_list(conditions)?;
            save_proposal(sessions, *number, &list)?;
            card.proposed = list.clone();
            let n = list.len();
            if let Some(a) = agent {
                sessions.note_card_action(
                    a,
                    t_in!(
                        lang::repo(board.root()),
                        "카드 {no}: 완료 조건 {n}개 제안",
                        no = format!("{number:03}"),
                        n = n
                    ),
                );
            }
            Ok(change(Change {
                cards: vec![card],
                notices: vec![t!(
                    "카드 {no}에 완료 조건 {n}개를 제안했습니다. 사람이 화면에서 받아들이면 조건이 됩니다.",
                    no = format!("{number:03}"),
                    n = n
                )],
                ..Change::none()
            }))
        })(),
        Request::CardSession { number, cwd } => card_session(sessions, *number, cwd.as_deref()),
        Request::CardReview {
            number,
            fresh,
            role,
        } => card_review(sessions, *number, *fresh, role.as_deref()),
        Request::CardSave { message, node } => save_work(sessions, *node, message),
        Request::CardCleanup { number } => (|| {
            let _g = board_lock();
            let (board, today) = open(sessions)?;
            let card = board.get(*number)?;
            if !card.state.is_some_and(State::is_closed) {
                return Err(t!(
                    "카드 {no}은(는) 닫히지 않았습니다({state}). worktree는 카드가 완료, 취소, 종료될 때 정리합니다.",
                    no = format!("{number:03}"),
                    state = card.state_text
                ));
            }
            let mut notices = Vec::new();
            if !after_close(sessions, &board, &card, &today, &mut notices) {
                return Err(t!(
                    "카드 {no}에는 Dendra가 만든 worktree가 없습니다.",
                    no = format!("{number:03}")
                ));
            }
            let mut ch = Change {
                cards: vec![board.get(*number)?],
                ..Change::none()
            };
            ch.notices = notices;
            Ok(change(ch))
        })(),
        Request::ServiceAdd { name, repo } => {
            let _g = board_lock();
            service_add(sessions, name, repo)
        }
        Request::ServiceList => sessions
            .store()
            .services()
            .map(|services| Response::Services {
                services,
                notices: Vec::new(),
            }),
        Request::ServiceEnd {
            service,
            feature,
            by,
            yes,
        } => (|| {
            let _g = board_lock();
            let (board, today) = open(sessions)?;
            if !yes {
                let (scope, cards) = board.end_preview(service, feature.as_deref())?;
                return Ok(Response::EndPreview { scope, cards });
            }
            let mut ch = board.end_scope(service, feature.as_deref(), by, &today)?;
            let cards = ch.cards.clone();
            for card in &cards {
                after_close(sessions, &board, card, &today, &mut ch.notices);
            }
            Ok(change(ch))
        })(),
        Request::CardAssign {
            number,
            to,
            by,
            note,
        } => (|| {
            let _g = board_lock();
            let (board, today) = open(sessions)?;
            let who = by.clone().unwrap_or_else(|| person(&board));
            let to = to.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if let Some(to) = to {
                one_line(t!("맡은 사람"), to)?;
            }
            let mut ch = board.assign(*number, to, &who, &today)?;
            if let Some(note) = note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let (c, _) = comment_on(sessions, &board, *number, &who, note)?;
                ch.notices.extend(c.notices);
            }
            Ok(change(ch))
        })(),
        Request::CardComment { number, body, by } => (|| {
            let _g = board_lock();
            let (board, _) = open(sessions)?;
            let who = by.clone().unwrap_or_else(|| person(&board));
            let (mut ch, _) = comment_on(sessions, &board, *number, &who, body)?;
            let mut card = board.get(*number)?;
            crate::board_sync::fill(sessions, std::slice::from_mut(&mut card), true);
            ch.cards = vec![card];
            Ok(change(ch))
        })(),
        Request::BoardSync { op } => {
            push_now = false;
            Ok(crate::board_sync::handle(sessions, op))
        }
        other => Err(t!(
            "카드 요청이 아닙니다: {req}",
            req = format!("{other:?}")
        )),
    };
    let mut r = r.unwrap_or_else(|message| Response::Error { message });
    if push_now && !matches!(r, Response::Error { .. }) {
        push_and_reload(sessions, &mut r);
    }
    r
}

fn finished_cards(
    board: &Board,
) -> Result<Vec<(Card, dendra_core::personal::done::Finished)>, String> {
    use dendra_core::personal::done;
    let (cards, _) = board.list_with_log()?;
    let mut out: Vec<(Card, done::Finished)> = cards
        .into_iter()
        .filter(|c| c.state == Some(State::Done))
        .map(|c| {
            let logged = done::logged(&c.log);
            let date = logged.as_ref().map(|x| x.0.clone()).unwrap_or_else(|| {
                c.log
                    .last()
                    .and_then(|l| l.trim_start_matches("- ").split_once(':'))
                    .map(|x| x.0.to_string())
                    .filter(|d| d.len() == 10 && d.starts_with("20"))
                    .unwrap_or_default()
            });
            let f = done::Finished {
                number: c.number,
                title: c.title.clone(),
                result: logged.map(|x| x.1),
                date,
                put: done::put_state(&c.log),
                seen: done::seen_line(&c.log),
                service: c.service.clone(),
                told: None,
            };
            (c, f)
        })
        .collect();
    out.sort_by(|a, b| (&b.1.date, b.1.number).cmp(&(&a.1.date, a.1.number)));
    Ok(out)
}

fn mark_merged(sessions: &Sessions, cards: &mut [(Card, dendra_core::personal::done::Finished)]) {
    use std::collections::{HashMap, HashSet};
    let mut records = None;
    let mut seen: HashMap<(String, String), HashSet<String>> = HashMap::new();
    for (card, f) in cards {
        if f.put.as_ref().is_some_and(|p| p.0) {
            continue;
        }
        let noted = |branch: &str| {
            card.log.iter().any(|l| {
                l.contains(branch)
                    && (l.contains("에 없는 커밋 ") || l.contains(" not in parent branch "))
            })
        };
        if !card.log.iter().any(|l| l.contains("dendra/")) {
            continue;
        }
        let records =
            records.get_or_insert_with(|| sessions.store().worktrees().unwrap_or_default());
        let Some(w) = records.iter().find(|w| Some(w.node_id) == card.node_id) else {
            continue;
        };
        if card.service.as_deref() != Some(w.service.as_str()) || !noted(&w.branch) {
            continue;
        }
        let merged = seen
            .entry((w.service.clone(), w.base.clone()))
            .or_insert_with(|| {
                let repo = sessions.store().service(&w.service).ok().flatten();
                repo.and_then(|s| worktree::putin::merged_in(Path::new(&s.repo), &w.base).ok())
                    .unwrap_or_default()
            });
        if merged.contains(&w.branch) {
            f.put = Some((true, String::new()));
        }
    }
}

fn say_result(sessions: &Sessions, card: &Card, f: &mut dendra_core::personal::done::Finished) {
    if f.result.is_some() {
        return;
    }
    let key = (card.number, card.log.len());
    let kept = sessions
        .done_said
        .lock()
        .ok()
        .and_then(|m| m.get(&key).cloned());
    let said = kept.unwrap_or_else(|| {
        let said = from_answers(sessions, card, |t| {
            use dendra_core::personal::done;
            done::result_line(t)
                .or_else(|| done::first_sentence(t))
                .filter(|s| !crate::curator::facts::unfit_result(s))
        });
        if let Ok(mut m) = sessions.done_said.lock() {
            m.insert(key, said.clone());
        }
        said
    });
    f.result = said;
}

fn say_told(sessions: &Sessions, card: &Card, f: &mut dendra_core::personal::done::Finished) {
    const LAST: u32 = 12;
    let mut nodes: Vec<i64> = card.workers.iter().filter_map(|w| worker_node(w)).collect();
    nodes.extend(card.node_id);
    nodes.retain(|n| !card.reviewers.contains(n));
    nodes.sort_unstable();
    nodes.dedup();
    let mut said: Vec<(i64, String)> = Vec::new();
    {
        let store = sessions.store();
        for n in nodes {
            let mut rows = store
                .person_requests_before(n, i64::MAX, LAST)
                .unwrap_or_default();
            if rows.len() < LAST as usize {
                rows.pop();
            }
            said.extend(rows);
        }
    }
    said.sort_by_key(|(id, _)| std::cmp::Reverse(*id));
    let said: Vec<String> = said
        .into_iter()
        .map(|(_, t)| t)
        .filter(|t| !crate::curator::facts::unfit_result(t))
        .collect();
    let head = format!("{} {}", f.title, f.result.as_deref().unwrap_or_default());
    f.told = dendra_core::personal::done::told(&said, &head);
}

const FIND_MAX: usize = 20;

fn find_finished(sessions: &Sessions, board: &Board, word: &str) -> Result<Vec<String>, String> {
    use dendra_core::personal::done;
    let rl = lang::repo(board.root());
    let words = word.split_whitespace().count();
    let mut hits = Vec::new();
    let mut all = finished_cards(board)?;
    mark_merged(sessions, &mut all);
    for (card, mut f) in all {
        say_result(sessions, &card, &mut f);
        say_told(sessions, &card, &mut f);
        let mut score = 0;
        let mut why = None;
        if words > 0 {
            let conds: Vec<&str> = card.conditions.iter().map(|c| c.text.as_str()).collect();
            let mut parts: Vec<(&str, &str)> =
                conds.iter().map(|c| (t_in!(rl, "완료 조건"), *c)).collect();
            parts.extend(card.todo.lines().map(|l| (t_in!(rl, "할 일"), l)));
            parts.extend(card.log.iter().map(|l| (t_in!(rl, "기록"), l.as_str())));
            parts.extend(f.told.iter().map(|t| (t_in!(rl, "사람의 말"), t.as_str())));
            let Some((n, w)) = done::score(&f, &parts, word) else {
                continue;
            };
            score = n;
            why = w;
        }
        let mut line = done::found_line(rl, &f);
        if let Some((name, text)) = why {
            line.push_str(&format!(" [{name}: {text}]"));
        }
        hits.push((score, line));
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    let more = hits.len().saturating_sub(FIND_MAX);
    let mut lines: Vec<String> = hits.into_iter().take(FIND_MAX).map(|h| h.1).collect();
    if more > 0 {
        lines.push(t_in!(
            rl,
            "… 그 밖에 {n}건. 낱말을 붙여 좁혀 찾는다.",
            n = more
        ));
    }
    Ok(lines)
}

pub(crate) fn role_work(
    sessions: &Sessions,
    repo: &std::path::Path,
) -> Vec<dendra_core::personal::team::Work> {
    use dendra_core::personal::team;
    let cards = open(sessions)
        .ok()
        .and_then(|(board, _)| board.list().ok())
        .map(|(c, _)| c)
        .unwrap_or_default();
    team::members(repo)
        .into_iter()
        .filter(|m| !m.base)
        .map(|m| {
            let done = cards
                .iter()
                .filter(|c| {
                    c.state == Some(dendra_core::board::State::Done)
                        && c.role
                            .as_deref()
                            .is_some_and(|r| dendra_core::law::role(repo, r).dir() == Some(&m.dir))
                })
                .map(|c| c.title.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            team::Work {
                name: format!("{} {}", m.dir, m.title),
                duty: m.duty,
                done,
                dir: m.dir,
            }
        })
        .collect()
}

pub(crate) fn pick_role(sessions: &Sessions, text: &str) -> (Option<String>, Option<String>) {
    use dendra_core::law::NodeLaw;
    use dendra_core::personal::team;
    let Some(repo) = sessions.knowledge_repo().ok().flatten() else {
        return (None, None);
    };
    let work = role_work(sessions, &repo);
    let Some(dir) = team::named(text, &work) else {
        return (None, None);
    };
    let role = dendra_core::law::role(&repo, dir);
    let (g, base) = (role.parsed.grants, NodeLaw::no_role().grants);
    if g == base {
        let note = t!(
            "{name}(이)가 맡습니다. 카드에서 바꿀 수 있습니다.",
            name = role.shown()
        );
        (Some(dir.to_string()), Some(note))
    } else {
        let note = t!(
            "{name}의 일로 보입니다. 권한이 보통 일과 달라 자동으로 맡기지 않았습니다. 맡기려면 카드에서 담당 역할을 고르십시오.",
            name = role.shown()
        );
        (None, Some(note))
    }
}

pub(crate) fn service_scope(
    sessions: &Sessions,
    node: i64,
) -> dendra_core::personal::rules_note::Scope {
    use dendra_core::personal::rules_note::Scope;
    let Ok((board, _)) = open(sessions) else {
        return Scope::All;
    };
    let Ok((cards, problems)) = board.list() else {
        return Scope::All;
    };
    if !problems.is_empty() {
        return Scope::All;
    }
    let mine: Vec<_> = cards
        .iter()
        .filter(|c| c.reviewers.contains(&node) || worked_by(sessions, c, node))
        .collect();
    let mut services: Vec<String> = mine
        .iter()
        .filter_map(|c| c.service.clone())
        .filter(|s| !s.trim().is_empty())
        .collect();
    services.sort();
    services.dedup();
    let roles: Option<Vec<String>> = mine
        .iter()
        .map(|c| c.role.clone().filter(|r| !r.trim().is_empty()))
        .collect();
    let path = sessions
        .knowledge_repo()
        .ok()
        .flatten()
        .zip(roles)
        .and_then(|(repo, roles)| dendra_core::personal::team::path_of(&repo, &roles));
    match path {
        Some(p) => Scope::Path(p, Box::new(Scope::Cards(services))),
        None => Scope::Cards(services),
    }
}

pub(crate) fn finished_for(
    sessions: &Sessions,
    node: i64,
    job: &dendra_core::personal::pick::Query,
) -> Vec<dendra_core::personal::done::Finished> {
    finished_chosen(sessions, node, |open_to| {
        let titles: Vec<String> = open_to
            .iter()
            .map(|(_, f)| format!("{} {}", f.title, f.result.as_deref().unwrap_or_default()))
            .collect();
        let score = job.scores(&titles);
        let mut at: Vec<usize> = (0..open_to.len()).collect();
        at.sort_by_key(|i| score[*i] < dendra_core::personal::pick::MATCH);
        at.truncate(dendra_core::personal::done::NOTE_CARDS);
        let mut taken: Vec<Option<_>> = open_to.into_iter().map(Some).collect();
        at.into_iter().filter_map(|i| taken[i].take()).collect()
    })
}

pub(crate) fn finished_numbers(
    sessions: &Sessions,
    node: i64,
    numbers: &[u32],
    ranked: &[u32],
    again: bool,
    since: &Since,
) -> GivenDone {
    let mut all = Vec::new();
    let mut news = std::collections::HashSet::new();
    let mut left = 0;
    let chosen = finished_chosen(sessions, node, |mut open_to| {
        all = open_to.iter().map(|(_, f)| f.number).collect();
        let mut fresh: Vec<u32> = open_to
            .iter()
            .filter(|(_, f)| match since {
                Since::Start => false,
                Since::Known(k) => !k.contains(&f.number),
                Since::After(day, known) => {
                    f.date.as_str() > day.as_str()
                        || known.as_ref().is_some_and(|k| !k.contains(&f.number))
                }
            })
            .map(|(_, f)| f.number)
            .collect();
        fresh.retain(|n| !(again && numbers.contains(n)));
        let mut titles = std::collections::HashSet::new();
        let repeats: Vec<u32> = open_to
            .iter()
            .filter(|(_, f)| f.result.is_some())
            .filter(|(_, f)| {
                dendra_core::personal::done::repeat_key(&f.title)
                    .is_some_and(|k| !titles.insert((k, f.service.clone())))
            })
            .map(|(_, f)| f.number)
            .collect();
        fresh.retain(|n| !repeats.contains(n));
        news.extend(ranked.iter().filter(|n| fresh.contains(n)).take(NEWS_EACH));
        for n in &fresh {
            if news.len() >= NEWS_EACH * 2 {
                break;
            }
            news.insert(*n);
        }
        left = fresh.len() - news.len();
        open_to.retain(|(_, f)| numbers.contains(&f.number) || news.contains(&f.number));
        open_to
    });
    GivenDone {
        given: chosen
            .iter()
            .filter(|f| numbers.contains(&f.number))
            .cloned()
            .collect(),
        news: chosen
            .into_iter()
            .filter(|f| news.contains(&f.number))
            .collect(),
        left,
        all,
    }
}

pub(crate) fn waiting_for(
    sessions: &Sessions,
    node: i64,
    job: &dendra_core::personal::pick::Query,
    told: &std::collections::HashSet<i64>,
) -> Vec<(i64, dendra_core::personal::done::Finished)> {
    use dendra_core::personal::{done, pick};
    let Ok((board, _)) = open(sessions) else {
        return Vec::new();
    };
    let own = own_cards(sessions, &board, node);
    let mine: Vec<u32> = own.iter().map(|c| c.number).collect();
    let service = own.into_iter().find_map(|c| c.service);
    let seen = |s: &Option<String>| service.is_none() || s.is_none() || *s == service;
    let Ok((cards, _)) = board.list() else {
        return Vec::new();
    };
    let mut found: Vec<(i64, done::Finished)> = cards
        .iter()
        .filter(|c| c.state.is_some_and(|s| !s.is_closed()))
        .filter(|c| !mine.contains(&c.number) && seen(&c.service))
        .filter_map(|c| {
            let (id, day, line) = last_result(sessions, c)?;
            let mut f = done::Finished {
                number: c.number,
                title: c.title.clone(),
                result: Some(line),
                date: day,
                service: c.service.clone(),
                ..Default::default()
            };
            say_told(sessions, c, &mut f);
            Some((id, f))
        })
        .collect();
    if found.is_empty() {
        return found;
    }
    found.sort_by_key(|(id, _)| std::cmp::Reverse(*id));
    let text = |f: &done::Finished| format!("{} {}", f.title, f.result.as_deref().unwrap_or(""));
    let mut lines: Vec<String> = found.iter().map(|(_, f)| text(f)).collect();
    lines.extend(
        finished_cards(&board)
            .unwrap_or_default()
            .iter()
            .map(|(_, f)| text(f)),
    );
    let score = job.scores(&lines);
    let mut near: Vec<usize> = (0..found.len())
        .filter(|i| score[*i] >= pick::MATCH)
        .collect();
    near.sort_by(|a, b| score[*b].total_cmp(&score[*a]));
    near.truncate(NEWS_EACH);
    let new = (0..found.len()).filter(|i| !near.contains(i));
    let mut at: Vec<usize> = near.iter().copied().chain(new.take(2)).collect();
    at.retain(|i| !told.contains(&found[*i].0));
    let mut found: Vec<Option<_>> = found.into_iter().map(Some).collect();
    at.into_iter().filter_map(|i| found[i].take()).collect()
}

fn last_result(sessions: &Sessions, card: &Card) -> Option<(i64, String, String)> {
    let mut nodes: Vec<i64> = card.workers.iter().filter_map(|w| worker_node(w)).collect();
    nodes.extend(card.node_id);
    nodes.retain(|n| !card.reviewers.contains(n));
    let store = sessions.store();
    let last = nodes
        .iter()
        .filter_map(|n| store.ledger_list(Some(*n), Some(5)).ok())
        .flat_map(|(rows, _)| rows)
        .filter(|r| !r.is_error)
        .max_by_key(|r| r.id)?;
    let e = store.ledger_entry(last.id).ok().flatten()?;
    let line = dendra_core::personal::done::result_line(&e.result_text)
        .filter(|s| !crate::curator::facts::unfit_result(s))?;
    Some((last.id, last.requested_at.chars().take(10).collect(), line))
}

const NEWS_EACH: usize = 3;

pub(crate) enum Since {
    Start,
    Known(std::collections::HashSet<u32>),
    After(String, Option<std::collections::HashSet<u32>>),
}

pub(crate) struct GivenDone {
    pub given: Vec<dendra_core::personal::done::Finished>,
    pub news: Vec<dendra_core::personal::done::Finished>,
    pub left: usize,
    pub all: Vec<u32>,
}

fn own_cards(sessions: &Sessions, board: &Board, node: i64) -> Vec<Card> {
    let nodes = fork_lineage(sessions, node).unwrap_or_else(|_| vec![node]);
    let mut own: Vec<Card> = board
        .list()
        .map(|(cards, _)| cards)
        .unwrap_or_default()
        .into_iter()
        .filter(|c| {
            nodes.iter().any(|n| {
                c.node_id == Some(*n) || c.workers.iter().any(|w| worker_node(w) == Some(*n))
            })
        })
        .collect();
    own.sort_by_key(|c| c.state.is_none_or(|s| s.is_closed()));
    own
}

pub(crate) fn titles_of(sessions: &Sessions, node: i64) -> Vec<String> {
    open(sessions)
        .map(|(board, _)| own_cards(sessions, &board, node))
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.title)
        .collect()
}

pub(crate) fn mine_of(sessions: &Sessions, node: i64) -> (Vec<u32>, Option<String>) {
    let own = open(sessions)
        .map(|(board, _)| own_cards(sessions, &board, node))
        .unwrap_or_default();
    (
        own.iter().map(|c| c.number).collect(),
        own.into_iter().find_map(|c| c.service),
    )
}

pub(crate) fn services_of(sessions: &Sessions, node: i64) -> Vec<String> {
    let mut out: Vec<String> = open(sessions)
        .map(|(board, _)| own_cards(sessions, &board, node))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| c.service)
        .collect();
    out.sort();
    out.dedup();
    out
}

pub(crate) fn behind(sessions: &Sessions, node: i64) -> Option<(String, u64)> {
    let nodes = fork_lineage(sessions, node).ok()?;
    let (rec, repo) = {
        let store = sessions.store();
        let rec = nodes
            .iter()
            .find_map(|n| store.worktree(*n).ok().flatten())?;
        let repo = store.service(&rec.service).ok().flatten()?.repo;
        (rec, repo)
    };
    let n = worktree::missing_from(Path::new(&repo), &rec.branch, &rec.base)?;
    (n > 0).then_some((repo, n))
}

type Done = (Card, dendra_core::personal::done::Finished);

fn finished_chosen(
    sessions: &Sessions,
    node: i64,
    choose: impl FnOnce(Vec<Done>) -> Vec<Done>,
) -> Vec<dendra_core::personal::done::Finished> {
    let Ok((board, _)) = open(sessions) else {
        return Vec::new();
    };
    let own = own_cards(sessions, &board, node);
    let mine: Vec<u32> = own.iter().map(|c| c.number).collect();
    let service = own.into_iter().find_map(|c| c.service);
    let Ok(all) = finished_cards(&board) else {
        return Vec::new();
    };
    let open_to: Vec<_> = all
        .into_iter()
        .filter(|(c, f)| {
            !mine.contains(&f.number)
                && (service.is_none()
                    || c.service.is_none()
                    || c.service.as_deref() == service.as_deref())
        })
        .collect();
    let mut chosen = choose(open_to);
    mark_merged(sessions, &mut chosen);
    let (l, past) = sessions
        .knowledge_repo()
        .ok()
        .flatten()
        .map(|r| {
            use dendra_core::personal::{facts, links};
            let t = facts::committed_at(&r, links::CHANGES_PATH);
            (dendra_core::lang::repo(&r), links::past_changes(&t))
        })
        .unwrap_or((dendra_core::lang::ui(), Vec::new()));
    chosen
        .into_iter()
        .map(|(c, mut f)| {
            say_result(sessions, &c, &mut f);
            say_told(sessions, &c, &mut f);
            if let Some(r) = &f.result
                && let Some(m) =
                    dendra_core::personal::links::mark(l, &format!("{} {r}", f.title), &past)
            {
                f.result = Some(format!("{m} {r}"));
            }
            f
        })
        .collect()
}

pub(crate) fn finished_elsewhere(
    sessions: &Sessions,
    node: i64,
    keep: impl Fn(u32, &str) -> bool,
) -> Vec<dendra_core::personal::done::Finished> {
    let Ok((board, _)) = open(sessions) else {
        return Vec::new();
    };
    let Ok(all) = finished_cards(&board) else {
        return Vec::new();
    };
    let mut nodes = lineage(sessions, node).unwrap_or_default();
    nodes.push(node);
    let mut chosen: Vec<_> = all
        .into_iter()
        .filter(|(c, _)| keep(c.number, &c.title))
        .filter(|(c, _)| {
            !nodes.iter().any(|n| {
                c.node_id == Some(*n) || c.reviewers.contains(n) || worked_by(sessions, c, *n)
            })
        })
        .collect();
    mark_merged(sessions, &mut chosen);
    chosen
        .into_iter()
        .map(|(c, mut f)| {
            say_result(sessions, &c, &mut f);
            f
        })
        .collect()
}

pub(crate) fn conditions_of(sessions: &Sessions, node: i64) -> Vec<String> {
    let works = roles_of(sessions, node).0;
    works_conditions(sessions, &works)
        .into_iter()
        .flat_map(|(_, c)| c.into_iter().map(|c| c.text))
        .collect()
}

fn from_answers<T>(
    sessions: &Sessions,
    card: &Card,
    pick: impl Fn(&str) -> Option<T>,
) -> Option<T> {
    let mut nodes: Vec<i64> = card.workers.iter().filter_map(|w| worker_node(w)).collect();
    nodes.extend(card.node_id);
    nodes.retain(|n| !card.reviewers.contains(n));
    nodes.sort_unstable();
    nodes.dedup();
    let mut ids: Vec<i64> = Vec::new();
    for n in nodes {
        if let Ok((rows, _)) = sessions.store().ledger_list(Some(n), Some(20)) {
            ids.extend(rows.iter().map(|r| r.id));
        }
    }
    ids.sort_unstable_by(|a, b| b.cmp(a));
    ids.into_iter().find_map(|id| {
        let e = sessions.store().ledger_entry(id).ok().flatten()?;
        (!e.is_error).then(|| pick(&e.result_text)).flatten()
    })
}

pub(crate) fn no_role_of(sessions: &Sessions, card: &Card) -> Option<String> {
    from_answers(sessions, card, |t| {
        dendra_core::personal::done::no_role_line(t)
            .filter(|s| !crate::curator::facts::unfit_result(s))
    })
}

pub(crate) fn no_role_said(sessions: &Sessions, number: u32) -> Option<String> {
    let (board, _) = open(sessions).ok()?;
    no_role_of(sessions, &board.get(number).ok()?)
}

fn no_role_key(repo: &Path, number: u32) -> String {
    format!("norole_done:{}:{number}", repo.display())
}

pub(crate) fn no_role_note(sessions: &Sessions, number: u32) -> Result<Option<String>, String> {
    let (board, _) = open(sessions)?;
    if sessions
        .store()
        .setting(&no_role_key(board.root(), number))?
        .is_some()
    {
        return Ok(None);
    }
    let card = board.get(number)?;
    if card.role.is_none() || card.state.is_some_and(State::is_closed) {
        return Ok(None);
    }
    Ok(no_role_of(sessions, &card))
}

pub(crate) fn no_role_seen(sessions: &Sessions, number: u32) -> Result<(), String> {
    let (board, _) = open(sessions)?;
    sessions
        .store()
        .set_setting(&no_role_key(board.root(), number), "1")
}

pub(crate) fn last_answer(sessions: &Sessions, card: &Card) -> Option<String> {
    from_answers(sessions, card, |t| {
        (!t.trim().is_empty()).then(|| t.to_string())
    })
}

fn record_result(
    sessions: &Sessions,
    board: &Board,
    card: &Card,
    today: &str,
    notices: &mut Vec<String>,
) {
    use dendra_core::personal::done;
    if done::logged(&card.log).is_some() {
        return;
    }
    let Some(line) = from_answers(sessions, card, done::result_line) else {
        return;
    };
    write_result(board, card, &line, today, notices);
}

fn renew_result(
    sessions: &Sessions,
    board: &Board,
    card: &Card,
    today: &str,
    notices: &mut Vec<String>,
) {
    let Some((_, _, line)) = last_result(sessions, card) else {
        return;
    };
    if dendra_core::personal::done::logged(&card.log).is_none_or(|x| x.1 != line) {
        write_result(board, card, &line, today, notices);
    }
}

fn write_result(board: &Board, card: &Card, line: &str, today: &str, notices: &mut Vec<String>) {
    use dendra_core::personal::done;
    if crate::curator::facts::unfit_result(line) {
        return;
    }
    let rl = lang::repo(board.root());
    let head = match rl {
        dendra_core::lang::Lang::En => done::LOG_EN,
        _ => done::LOG_KO,
    };
    match board.note(
        card.number,
        &format!("{head}{line}"),
        t_in!(rl, "결과 한 줄"),
        today,
    ) {
        Ok(ch) => {
            if let Some(e) = ch.commit_error {
                notices.push(t!("카드 파일은 바꿨지만 커밋하지 못했습니다: {e}", e = e));
            }
        }
        Err(e) => eprintln!("dndr daemon: {e}"),
    }
}

#[allow(clippy::too_many_arguments)]
fn done_tail(
    sessions: &Sessions,
    board: &Board,
    card: Option<Card>,
    today: &str,
    agent: Option<i64>,
    by: Option<String>,
    g: MutexGuard<'static, ()>,
    ch: &mut Change,
) {
    if board.is_synced() {
        let ids = crate::board_sync::take_last();
        crate::board_sync::defer_done(sessions, &ids);
        ch.notices.push(
            t!("완료의 뒤 일(결과 파일 커밋, worktree 정리, 넘기기)은 완료가 회사 작업판에 올라간 뒤에 합니다.")
                .to_string(),
        );
        return;
    }
    let Some(card) = card else {
        return;
    };
    if agent.is_none() {
        record_result(sessions, board, &card, today, &mut ch.notices);
    }
    after_close(sessions, board, &card, today, &mut ch.notices);
    let who = by.unwrap_or_else(|| sessions.me_name());
    crate::results::after_done(sessions, board, &card, agent, &who, today, &mut ch.notices);
    drop(g);
    crate::handoff::after_done(sessions, &card, &mut ch.notices);
}

pub(crate) fn finish(
    sessions: &Sessions,
    number: u32,
    node: i64,
    seen: i64,
    left: Option<&Left>,
) -> Response {
    crate::board_sync::take_last();
    let mut ids = Vec::new();
    let r = (|| {
        let g = board_lock();
        let (board, today) = open(sessions)?;
        let card = board.get(number)?;
        check_answer(sessions, &card, node, seen)?;
        let settled = settle_in(sessions, &board, &card, &today, left)?;
        let who = sessions.me_name();
        let mut ch = board.finish(number, &who, &today)?;
        ch.notices.splice(0..0, settled);
        forget_proposal(sessions, number);
        let card = ch.cards.first().cloned();
        ids = crate::board_sync::peek_last();
        done_tail(sessions, &board, card, &today, None, Some(who), g, &mut ch);
        Ok::<_, String>(change(ch))
    })();
    let mut r = r.unwrap_or_else(|message| Response::Error { message });
    if !matches!(r, Response::Error { .. }) {
        push_and_reload(sessions, &mut r);
        say_if_not_shared(sessions, number, &ids, &mut r);
        sessions.notify_change();
    }
    r
}

fn say_if_not_shared(sessions: &Sessions, number: u32, ids: &[i64], r: &mut Response) {
    let states: Vec<String> = ids
        .iter()
        .filter_map(|id| sessions.store().board_op(*id).ok().flatten())
        .map(|o| o.state)
        .collect();
    let Response::CardChange { change } = r else {
        return;
    };
    let num = format!("{number:03}");
    if states.iter().any(|s| s == "dropped") {
        change.action = t!("카드 {num}: 끝내기를 회사 작업판에 넣지 못함", num = num);
    } else if states.iter().any(|s| s != "pushed") {
        change.action = t!(
            "카드 {num}: 이 PC에서 끝냄, 회사 작업판에는 아직",
            num = num
        );
    }
}

fn left_of(sessions: &Sessions, card: &Card) -> Result<Option<(PathBuf, Vec<String>)>, String> {
    let Some(node) = card.node_id else {
        return Ok(None);
    };
    let Some(rec) = sessions.store().worktree(node)? else {
        return Ok(None);
    };
    let dir = recorded_folder(sessions, &rec, card);
    if !dir.is_dir() {
        return Ok(None);
    }
    let mut files = worktree::uncommitted(&dir)?;
    files.sort();
    Ok((!files.is_empty()).then_some((dir, files)))
}

pub(crate) fn left_files(sessions: &Sessions, number: u32) -> Result<Vec<String>, String> {
    let _g = board_lock();
    let (board, _) = open(sessions)?;
    let card = board.get(number)?;
    Ok(left_of(sessions, &card)?.map(|x| x.1).unwrap_or_default())
}

pub(crate) fn late_files(sessions: &Sessions, number: u32) -> Result<Vec<String>, String> {
    let _g = board_lock();
    let (board, _) = open(sessions)?;
    let card = board.get(number)?;
    crate::results::late(sessions, &board, &card)
}

pub(crate) fn code_place(sessions: &Sessions, number: u32) -> Option<serde_json::Value> {
    let _g = board_lock();
    let (board, _) = open(sessions).ok()?;
    let card = board.get(number).ok()?;
    let node = card.node_id?;
    let rec = sessions.store().worktree(node).ok().flatten()?;
    let repo = sessions.store().service(&rec.service).ok().flatten()?.repo;
    let ahead = worktree::not_in_base(Path::new(&repo), &rec.branch, &rec.base).unwrap_or(0);
    let base = rec
        .base
        .strip_prefix("refs/heads/")
        .or_else(|| rec.base.strip_prefix("refs/remotes/"))
        .unwrap_or(&rec.base)
        .to_string();
    Some(serde_json::json!({
        "ahead": ahead,
        "branch": rec.branch,
        "base": base,
        "repo": repo,
        "folder": recorded_folder(sessions, &rec, &card).display().to_string(),
    }))
}

pub(crate) fn settle_left(
    sessions: &Sessions,
    number: u32,
    left: Option<&Left>,
) -> Result<Vec<String>, String> {
    let _g = board_lock();
    let (board, today) = open(sessions)?;
    let card = board.get(number)?;
    settle_in(sessions, &board, &card, &today, left)
}

fn settle_in(
    sessions: &Sessions,
    board: &Board,
    card: &Card,
    today: &str,
    left: Option<&Left>,
) -> Result<Vec<String>, String> {
    let leave = left.is_some_and(|l| !l.commit);
    let (dir, files) = match left_of(sessions, card) {
        Ok(Some(x)) => x,
        Ok(None) => return Ok(Vec::new()),
        Err(_) if leave => return Ok(Vec::new()),
        Err(e) => {
            return Err(t!(
                "작업 폴더에 남은 파일을 확인하지 못해 끝내지 않았습니다: {e}",
                e = e
            ));
        }
    };
    let Some(left) = left else {
        return Err(t!(
            "저장하지 않은 파일 {n}개가 작업 폴더에 남아 끝내지 않았습니다. 화면을 다시 읽고 \"저장하고 끝내기\"나 \
             \"저장 없이 끝내기\"를 고르십시오.",
            n = files.len()
        ));
    };
    if !left.commit {
        return Ok(Vec::new());
    }
    if left.files != files {
        return Err(
            t!("그사이 남은 파일이 바뀌어 커밋하지 않았습니다. 다시 보고 누르십시오.").into(),
        );
    }
    let busy = sessions
        .running_nodes()
        .into_iter()
        .any(|id| works_in(sessions, id, &dir));
    if busy {
        return Err(t!(
            "에이전트가 일하는 중이라 끝내지 않았습니다. 답이 온 뒤에 다시 누르십시오."
        )
        .into());
    }
    let (held, take): (Vec<String>, Vec<String>) =
        files.into_iter().partition(|f| worktree::secret_like(f));
    let mut notices = Vec::new();
    if !held.is_empty() {
        notices.push(t!(
            "비밀이 들었을 수 있는 파일은 커밋하지 않고 작업 폴더에 남겼습니다: {files}",
            files = held.join(", ")
        ));
    }
    if take.is_empty() {
        return Ok(notices);
    }
    let rl = lang::repo(board.root());
    let who = sessions.me_name();
    let no = format!("{:03}", card.number);
    let msg = t_in!(rl, "카드 {no}: {title}", no = no, title = card.title);
    let hash = worktree::commit_left(&dir, &take, &who, &msg)?;
    notices.extend(sessions.import_card(&dir));
    notices.push(t!(
        "카드 {no}에 남은 파일 {n}개를 {who} 이름으로 커밋했습니다.",
        no = no,
        n = take.len(),
        who = who
    ));
    let line = t_in!(
        rl,
        "남은 파일 {n}개를 {who} 이름으로 커밋했다({hash}).",
        n = take.len(),
        who = who,
        hash = hash
    );
    if let Ok(c) = board.note(card.number, &line, t_in!(rl, "결과 파일 커밋"), today)
        && let Some(e) = c.commit_error
    {
        notices.push(t!("카드 기록은 적었지만 커밋하지 못했습니다: {e}", e = e));
    }
    Ok(notices)
}

fn save_work(sessions: &Sessions, node: Option<i64>, message: &str) -> Result<Response, String> {
    let no = |why: &str| Err::<Response, String>(t!("저장하지 않았습니다. {why}", why = why));
    let Some(node) = node else {
        return no(t!(
            "`dndr card save`는 에이전트가 일하는 중에만 됩니다. 사람은 git이나 웹 화면의 \"저장하고 끝내기\"를 쓰십시오."
        ));
    };
    let message: String = message
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let message: String = message
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(SAVE_MESSAGE_CHARS)
        .collect();
    if message.is_empty() {
        return no(t!("무엇을 했는지 한 줄을 주십시오."));
    }
    if reviews_any(sessions, node)? {
        return no(t!("검토 세션은 커밋하지 않습니다."));
    }
    let Some(repo) = sessions.knowledge_repo()? else {
        return no(t!("지식 저장소가 연결되어 있지 않습니다."));
    };
    if !sessions.role_law(node, Some(&repo)).grants.write {
        return no(t!("이 역할에는 파일 쓰기 권한이 없습니다."));
    }
    if dendra_core::reading::company_rule(&repo, true, git_write_rule) {
        return no(t!(
            "회사 설정이 에이전트의 git 커밋을 묻거나 막게 해 두었습니다. 사람에게 저장해 달라고 하십시오."
        ));
    }
    let cwd = sessions
        .store()
        .get_node(node)?
        .and_then(|n| n.cwd)
        .and_then(|c| paths::final_path(Path::new(&c)).ok());
    let Some(cwd) = cwd else {
        return no(t!("이 대화의 작업 폴더를 확인하지 못했습니다."));
    };
    let _g = board_lock();
    let (board, _) = open(sessions)?;
    let mut found = Vec::new();
    for (number, _) in roles_of(sessions, node).0 {
        let card = board.get(number)?;
        let Some(main) = card.node_id else { continue };
        let Some(rec) = sessions.store().worktree(main)? else {
            continue;
        };
        let Ok(dir) = paths::final_path(&recorded_folder(sessions, &rec, &card)) else {
            continue;
        };
        if cwd.starts_with(&dir) {
            found.push((card, rec, dir));
        }
    }
    let [(card, rec, dir)] = found.as_slice() else {
        return no(t!(
            "이 대화가 작업하는 카드의 작업 사본 하나를 정하지 못했습니다(서비스가 있는 카드의 작업 대화에서만 됩니다)."
        ));
    };
    let branch = worktree::current_branch(dir)?;
    let base = rec.base.rsplit('/').next().unwrap_or_default();
    if branch != rec.branch || ["master", "main", base].contains(&branch.as_str()) {
        return no(t!(
            "작업 사본이 이 카드의 브랜치에 있지 않습니다(master, main에는 커밋하지 않습니다)."
        ));
    }
    let other = sessions
        .running_nodes()
        .into_iter()
        .any(|id| id != node && works_in(sessions, id, dir));
    if other {
        return no(t!("같은 작업 폴더에서 다른 에이전트가 일하는 중입니다."));
    }
    let files = worktree::uncommitted(dir)?;
    let (held, take): (Vec<String>, Vec<String>) = files.into_iter().partition(|f| {
        worktree::secret_like(f)
            || dendra_core::personal::scan::never_open(Path::new(f))
            || std::fs::symlink_metadata(dir.join(f)).is_ok_and(|m| m.len() > SAVE_FILE_MAX)
    });
    let mut notices = Vec::new();
    if !held.is_empty() {
        notices.push(t!(
            "비밀이 들었을 수 있거나 5MB가 넘는 파일은 커밋하지 않고 작업 폴더에 남겼습니다: {files}",
            files = held.join(", ")
        ));
    }
    let number = format!("{:03}", card.number);
    let (action, commit) = if take.is_empty() {
        (t!("카드 {no}: 커밋할 것이 없습니다", no = number), None)
    } else {
        let rl = lang::repo(board.root());
        let msg = t_in!(rl, "카드 {no}: {title}", no = number, title = message);
        let hash = worktree::commit_left(dir, &take, &sessions.me_name(), &msg)?;
        let action = t!(
            "카드 {no}: 파일 {n}개를 커밋함({hash})",
            no = number,
            n = take.len(),
            hash = hash
        );
        sessions.note_card_action(node, action.clone());
        (action, Some(hash))
    };
    Ok(change(Change {
        cards: vec![card.clone()],
        action,
        commit,
        notices,
        ..Change::none()
    }))
}

const SAVE_MESSAGE_CHARS: usize = 150;
const SAVE_FILE_MAX: u64 = 5 * 1024 * 1024;

fn git_write_rule(rule: &str) -> bool {
    let r = rule.to_lowercase();
    ["git commit", "git add", "(git:*)", "(git *)", "(git*)"]
        .iter()
        .any(|p| r.contains(p))
}

fn work_chats(card: &Card) -> Vec<i64> {
    card.node_id
        .iter()
        .copied()
        .chain(card.workers.iter().filter_map(|w| worker_node(w)))
        .filter(|n| !card.reviewers.contains(n))
        .collect()
}

fn newer_elsewhere(sessions: &Sessions, card: &Card, node: i64, seen: i64) -> Result<bool, String> {
    let split_done = crate::split::finished(sessions, card.number);
    let by_split = crate::split::by(card.number).cause_ref;
    let st = sessions.store();
    for n in work_chats(card).into_iter().filter(|n| *n != node) {
        let rows = st.ledger_list(Some(n), Some(20))?.0;
        for e in rows.iter().filter(|e| e.id > seen) {
            let by_itself = split_done
                && st
                    .ledger_entry(e.id)?
                    .is_some_and(|e| e.run.cause_ref == by_split);
            if !by_itself {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub(crate) fn stale_chats(sessions: &Sessions, number: u32) -> Vec<i64> {
    let Ok(card) = card(sessions, number) else {
        return Vec::new();
    };
    work_chats(&card)
        .into_iter()
        .filter(|&n| {
            let last = sessions.store().ledger_list(Some(n), Some(1));
            last.ok()
                .and_then(|(rows, _)| rows.first().map(|e| e.id))
                .is_some_and(|id| newer_elsewhere(sessions, &card, n, id).unwrap_or(false))
        })
        .collect()
}

fn check_answer(sessions: &Sessions, card: &Card, node: i64, seen: i64) -> Result<(), String> {
    let works = work_chats(card);
    if !works.contains(&node) {
        return Err(t!("이 대화는 이 카드의 작업 대화가 아닙니다.").into());
    }
    if works.iter().any(|n| sessions.is_running(*n)) {
        return Err(t!(
            "에이전트가 일하는 중이라 끝내지 않았습니다. 답이 온 뒤에 다시 누르십시오."
        )
        .into());
    }
    let paused = crate::split::paused(sessions, card.number);
    let last = {
        let st = sessions.store();
        let mut last = None;
        for n in &works {
            let rows = st
                .ledger_list(Some(*n), Some(if paused { 20 } else { 1 }))?
                .0;
            if let Some(e) = rows
                .into_iter()
                .filter(|e| !paused || (!e.is_error && e.outcome == "completed"))
                .max_by_key(|e| e.id)
                && last.as_ref().is_none_or(|(id, _, _)| e.id > *id)
            {
                last = Some((e.id, e.is_error, e.outcome));
            }
        }
        last
    };
    let Some((id, is_error, outcome)) = last else {
        return Err(t!("아직 받은 답이 없어 끝내지 않았습니다.").into());
    };
    let mine = sessions
        .store()
        .ledger_list(Some(node), Some(if paused { 20 } else { 1 }))?
        .0
        .into_iter()
        .filter(|e| !paused || (!e.is_error && e.outcome == "completed"))
        .map(|e| e.id)
        .max();
    if id != seen && (mine != Some(seen) || newer_elsewhere(sessions, card, node, seen)?) {
        return Err(t!(
            "그사이 새 답이 왔습니다. 그 답을 보고 다시 누르십시오. 끝내지 않았습니다."
        )
        .into());
    }
    if is_error || outcome != "completed" || crate::web::Source::turn_cut(sessions, node) {
        return Err(t!(
            "마지막 일이 끝까지 되지 않아 끝내지 않았습니다. 다시 부탁한 뒤 누르십시오."
        )
        .into());
    }
    Ok(())
}

fn push_and_reload(sessions: &Sessions, r: &mut Response) {
    let notices = crate::board_sync::after_request(sessions);
    if let Response::CardChange { change } = r {
        change.notices.extend(notices);
        if let Ok((board, _)) = open(sessions) {
            for c in change.cards.iter_mut() {
                if let Ok(mut fresh) = board.get(c.number) {
                    crate::board_sync::fill(sessions, std::slice::from_mut(&mut fresh), false);
                    *c = fresh;
                }
            }
        }
    }
}

fn person(board: &Board) -> String {
    crate::who::person_name(board.root()).unwrap_or_else(os_user)
}

fn comment_on(
    sessions: &Sessions,
    board: &Board,
    number: u32,
    who: &str,
    body: &str,
) -> Result<(Change, dendra_core::board::Comment), String> {
    let pc = crate::board_sync::ctx_place(sessions)
        .map(|c| c.pc)
        .unwrap_or_else(|| "local".into());
    board.comment(number, who, body, &dendra_core::clock::utc_now(), &pc)
}

pub(crate) fn after_done_synced(
    sessions: &Sessions,
    number: u32,
    agent: Option<i64>,
    who: &str,
    notices: &mut Vec<String>,
) {
    let g = board_lock();
    let Ok((board, today)) = open(sessions) else {
        return;
    };
    let Ok(card) = board.get(number) else {
        return;
    };
    if card.state != Some(State::Done) {
        return;
    }
    if agent.is_none() {
        record_result(sessions, &board, &card, &today, notices);
    }
    after_close(sessions, &board, &card, &today, notices);
    crate::results::after_done(sessions, &board, &card, agent, who, &today, notices);
    drop(g);
    crate::handoff::after_done(sessions, &card, notices);
}

fn strip_review_head(text: &str) -> &str {
    let t = text.trim_start();
    for head in ["검토 결과", "review result"] {
        let Some(rest) = t
            .get(..head.len())
            .filter(|h| h.eq_ignore_ascii_case(head))
            .map(|_| t[head.len()..].trim_start())
        else {
            continue;
        };
        let rest = match rest.strip_prefix(['(', '（']) {
            Some(r) => match r.find([')', '）']) {
                Some(i) => {
                    let close = r[i..].chars().next().map_or(1, char::len_utf8);
                    r[i + close..].trim_start()
                }
                None => continue,
            },
            None => rest,
        };
        if let Some(body) = rest.strip_prefix([':', '：']).map(str::trim_start)
            && !body.is_empty()
        {
            return body;
        }
    }
    text
}

fn agent_text(action: &str, agent: Option<i64>) -> String {
    lang::ALL
        .iter()
        .find_map(|l| action.strip_suffix(&dendra_core::board::agent_action_in(*l, agent)))
        .unwrap_or(action)
        .to_string()
}

fn change(c: Change) -> Response {
    Response::CardChange {
        change: Box::new(c),
    }
}

const PROPOSAL_CHARS: usize = 500;
const PROPOSAL_MAX: usize = 30;

fn proposal_list(conditions: &[String]) -> Result<Vec<String>, String> {
    let list: Vec<String> = conditions
        .iter()
        .filter(|c| !dendra_core::board::plain_line(c).trim().is_empty())
        .map(|c| one_line(t!("완료 조건"), c))
        .collect::<Result<_, _>>()?;
    if list.is_empty() {
        return Err(t!("제안할 완료 조건을 하나 이상 주십시오.").into());
    }
    if list.len() > PROPOSAL_MAX {
        return Err(t!("완료 조건은 30개까지 제안합니다.").into());
    }
    for c in &list {
        if c.chars().count() > PROPOSAL_CHARS {
            return Err(t!("완료 조건 하나는 500자까지입니다.").into());
        }
    }
    Ok(list)
}

fn proposal_key(sessions: &Sessions, number: u32) -> Option<String> {
    let repo = sessions.store().setting(SETTING_KNOWLEDGE_REPO).ok()??;
    Some(format!("card_proposal\u{1f}{repo}\u{1f}{number}"))
}

fn save_proposal(sessions: &Sessions, number: u32, list: &[String]) -> Result<(), String> {
    let key = proposal_key(sessions, number).ok_or(t!(
        "연결된 회사 지식 저장소가 없습니다. `dndr connect <폴더>`로 먼저 연결하십시오."
    ))?;
    let v = serde_json::to_string(list).map_err(|e| e.to_string())?;
    sessions.store().set_setting(&key, &v)
}

fn proposal_of(sessions: &Sessions, number: u32) -> Vec<String> {
    let Some(key) = proposal_key(sessions, number) else {
        return Vec::new();
    };
    sessions
        .store()
        .setting(&key)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
        .unwrap_or_default()
}

fn forget_proposal(sessions: &Sessions, number: u32) {
    if let Some(key) = proposal_key(sessions, number)
        && let Err(e) = sessions.store().remove_setting(&key)
    {
        eprintln!(
            "dndr daemon: {}",
            t!(
                "카드 {no}의 완료 조건 제안을 지우지 못했다: {e}",
                no = format!("{number:03}"),
                e = e
            )
        );
    }
}

pub(crate) fn fill_proposed(sessions: &Sessions, cards: &mut [Card]) {
    for c in cards {
        if c.conditions.is_empty() && !c.state.is_some_and(State::is_closed) {
            c.proposed = proposal_of(sessions, c.number);
        }
    }
}

pub(crate) fn proposed_works(sessions: &Sessions, waiting: &[u32]) -> Vec<u32> {
    waiting
        .iter()
        .copied()
        .filter(|n| !proposal_of(sessions, *n).is_empty())
        .collect()
}

pub(crate) fn retry_unrecorded(sessions: &Sessions) {
    let _g = board_lock();
    if let Ok((board, _)) = open(sessions) {
        board.retry_unrecorded();
    }
}

pub(crate) fn open(sessions: &Sessions) -> Result<(Board, String), String> {
    let (path, today) = {
        let st = sessions.store();
        (st.setting(SETTING_KNOWLEDGE_REPO)?, st.today()?)
    };
    let path = path.ok_or(t!(
        "연결된 회사 지식 저장소가 없습니다. `dndr connect <폴더>`로 먼저 연결하십시오."
    ))?;
    if !Path::new(&path).is_dir() {
        return Err(t!(
            "연결한 지식 저장소 폴더가 없습니다: {path}. `dndr connect`로 다시 연결하십시오.",
            path = path
        ));
    }
    if let Some(b) = crate::board_sync::board(sessions)
        && b.root() == Path::new(&path)
    {
        return Ok((b, today));
    }
    let proofs = node_proofs(sessions, Path::new(&path));
    Ok((
        Board::new(path)
            .with_pc(crate::board_sync::this_pc(sessions))
            .with_proofs(proofs),
        today,
    ))
}

pub(crate) fn node_proofs(sessions: &Sessions, repo: &Path) -> board::Proofs {
    let (nodes, services) = {
        let st = sessions.store();
        let nodes = st.list_nodes().unwrap_or_default();
        let services: std::collections::HashMap<i64, String> = nodes
            .iter()
            .filter(|n| n.kind == "card" && n.worktree.is_some())
            .filter_map(|n| Some((n.id, st.worktree(n.id).ok()??.service)))
            .collect();
        (nodes, services)
    };
    let by_id: std::collections::HashMap<i64, &Node> = nodes.iter().map(|n| (n.id, n)).collect();
    let mut out = board::Proofs::new();
    let mut tops: std::collections::HashMap<i64, Option<board::NodeProof>> = Default::default();
    for n in &nodes {
        let mut top = n;
        let mut seen = vec![n.id];
        while let Some(p) = top.parent_id.and_then(|p| by_id.get(&p)) {
            if p.kind != "card" || seen.contains(&p.id) {
                break;
            }
            seen.push(p.id);
            top = p;
        }
        if top.kind != "card" {
            continue;
        }
        let proof = tops.entry(top.id).or_insert_with(|| {
            let (number, title) = card_of_title(&top.title)?;
            let dirs: Vec<&Path> = [&top.worktree, &top.cwd]
                .into_iter()
                .flatten()
                .map(Path::new)
                .collect();
            let here = dirs.iter().any(|d| inside(d, repo));
            let service = services.get(&top.id).cloned().or_else(|| {
                let root = sessions.worktrees_root()?;
                let rest = dirs.iter().find_map(|d| d.strip_prefix(root).ok())?;
                let first = rest.components().next()?;
                Some(first.as_os_str().to_string_lossy().into_owned())
            });
            let elsewhere = !here
                && service.is_none()
                && dirs.iter().any(|d| {
                    d.is_dir()
                        && !d.ancestors().any(|a| {
                            a.join(dendra_core::paths::native(board::CARDS_DIR))
                                .is_dir()
                        })
                });
            Some(board::NodeProof {
                number,
                title,
                top: true,
                here,
                service,
                elsewhere,
            })
        });
        if let Some(p) = proof {
            let mut p = p.clone();
            p.top = n.id == top.id;
            out.insert(n.id, p);
        }
    }
    out
}

fn card_of_title(name: &str) -> Option<(u32, String)> {
    let (word, rest) = name.trim().split_once(' ')?;
    if word != "카드" && !word.eq_ignore_ascii_case("card") {
        return None;
    }
    let (number, title) = rest.split_once(' ').unwrap_or((rest, ""));
    Some((number.parse().ok()?, title.trim().to_string()))
}

fn unfamiliar(sessions: &Sessions, path: &str) -> Option<String> {
    let p = Path::new(path);
    if !p.is_absolute() {
        return None;
    }
    let fp = paths::final_path(p).ok()?;
    let known = [".dendra/onboarding.json", "board/flow.md"]
        .iter()
        .any(|f| fp.join(dendra_core::paths::native(f)).is_file());
    if known || !fp.join(".git").exists() {
        return None;
    }
    let s = utf8(&fp).ok()?;
    let now = sessions.store().setting(SETTING_KNOWLEDGE_REPO).ok()?;
    (now.as_deref() != Some(s.as_str())).then_some(s)
}

pub(crate) fn connect(
    sessions: &Sessions,
    path: &str,
    hr_plan: Option<&str>,
) -> Result<String, String> {
    let p = Path::new(path);
    if !p.is_absolute() {
        return Err(t!(
            "지식 저장소 경로는 절대 경로여야 합니다: {path}",
            path = path
        ));
    }
    if !p.is_dir() {
        return Err(t!("지식 저장소 폴더가 없습니다: {path}", path = path));
    }
    let fp = paths::final_path(p).map_err(|e| {
        t!(
            "지식 저장소 폴더의 최종 경로를 얻을 수 없습니다: {path}: {e}",
            path = path,
            e = e
        )
    })?;
    if !fp.join(".git").exists() {
        return Err(t!(
            "git 저장소의 맨 위 폴더가 아닙니다(.git이 없습니다): {path}. 카드를 바꿀 때마다 커밋하므로 \
             지식 저장소는 git 저장소여야 합니다.",
            path = fp.display()
        ));
    }
    let s = utf8(&fp)?;
    let plan = match hr_plan {
        Some(c) => {
            let spec = format!("{c}^{{commit}}");
            let full = dendra_core::git::text_in(&fp, &["rev-parse", "--verify", "--quiet", &spec])
                .map(|o| o.trim().to_string())
                .ok()
                .filter(|o| !o.is_empty())
                .ok_or_else(|| {
                    t!(
                        "인력계획의 기준 커밋 {c}이(가) 지식 저장소에 없습니다: {s}",
                        c = c,
                        s = s
                    )
                })?;
            Some(full)
        }
        None => None,
    };
    let st = sessions.store();
    let prev = st.setting(SETTING_KNOWLEDGE_REPO)?;
    st.set_setting(SETTING_KNOWLEDGE_REPO, &s)?;
    let moved = prev.as_deref() != Some(s.as_str());
    match plan {
        Some(full) => st.set_setting(SETTING_HR_PLAN, &full)?,
        None if moved => st.set_setting(SETTING_HR_PLAN, "")?,
        None => {}
    }
    if moved {
        st.set_setting(crate::hr::SETTING_PENDING, "")?;
    }
    Ok(s)
}

fn utf8(p: &Path) -> Result<String, String> {
    p.to_str()
        .map(str::to_string)
        .ok_or_else(|| t!("경로가 UTF-8이 아닙니다: {path}", path = p.display()))
}

fn service_add(sessions: &Sessions, name: &str, repo: &str) -> Result<Response, String> {
    dendra_core::paths::local_folder(repo)?;
    let name = one_line(t!("서비스 이름"), name)?;
    if name.contains('/') {
        return Err(t!(
            "서비스 이름에는 '/'를 쓸 수 없습니다(카드의 `서비스 / 기능` 칸에서 둘을 나누는 글자입니다): {name}",
            name = name
        ));
    }
    let top = worktree::repo_top(Path::new(repo))?;
    let top_s = utf8(&top)?;
    let (svc, old) = sessions.store().set_service(&name, &top_s)?;
    let mut notices = Vec::new();
    if let Some(data) = sessions.data_dir()
        && let Some(n) = dendra_core::isolate::low_rights_notice(data, Some(&top))
    {
        notices.push(n);
    }
    if let Err(e) = crate::session::prune_marks(&sessions.store()) {
        eprintln!(
            "dndr daemon: {}",
            t!("남은 거둔 기록을 지우지 못했다: {e}", e = e)
        );
    }
    if let Some(old) = old.filter(|o| *o != top_s) {
        notices.push(t!(
            "서비스 {name}의 저장소를 바꿨습니다: {old} → {new}",
            name = name,
            old = old,
            new = top_s
        ));
        let recs = sessions.store().worktrees_of(&name)?;
        for r in &recs {
            crate::session::remember_worktree(&sessions.store(), r);
        }
        let paths: Vec<PathBuf> = recs.iter().map(|r| PathBuf::from(&r.path)).collect();
        if !paths.is_empty() {
            match worktree::repair(&top, &paths) {
                Ok(()) => notices.push(t!(
                    "이 서비스의 worktree {n}개를 새 저장소에 다시 이었습니다.",
                    n = paths.iter().filter(|p| p.is_dir()).count()
                )),
                Err(e) => notices.push(t!(
                    "worktree를 새 저장소에 다시 잇지 못했습니다: {e}. 카드 세션을 열 때 다시 시도합니다.",
                    e = e
                )),
            }
        }
    }
    Ok(Response::Services {
        services: vec![svc],
        notices,
    })
}

enum Wt {
    NoService,
    NoRepo(String),
    Ready { path: PathBuf, note: Option<Note> },
}

struct Note {
    card: String,
    shown: String,
}

fn existing_node(sessions: &Sessions, card: &Card) -> Result<Option<Node>, String> {
    let num = format!("{:03}", card.number);
    let Some(id) = card.node_id else {
        return Ok(None);
    };
    let node = sessions.store().get_node(id)?.ok_or_else(|| {
        t!(
            "카드 {num}의 노드 {id}이(가) 이 Dendra 데이터에 없습니다. 다른 PC나 다른 데이터 폴더에서 \
             이은 노드일 수 있습니다. 카드 파일의 `- 노드:` 줄을 지우면 새 노드를 만듭니다.",
            num = num,
            id = id
        )
    })?;
    if node.kind != "card" {
        return Err(t!(
            "카드 {num}의 노드 {id}은(는) 카드 노드가 아닙니다(종류 {kind}).",
            num = num,
            id = id,
            kind = node.kind
        ));
    }
    Ok(Some(node))
}

fn new_card_node(sessions: &Sessions, card: &Card) -> Result<Node, String> {
    sessions.store().add_node(&NewNode {
        parent_id: None,
        kind: "card".into(),
        title: t!(
            "카드 {no} {title}",
            no = format!("{:03}", card.number),
            title = card.title
        )
        .trim()
        .to_string(),
    })
}

fn parent_branch(sessions: &Sessions, node: Option<&Node>, repo: &Path) -> Result<String, String> {
    let mut cur = node.and_then(|n| n.parent_id);
    let mut seen: Vec<i64> = node.map(|n| n.id).into_iter().collect();
    while let Some(id) = cur {
        if seen.contains(&id) {
            break;
        }
        seen.push(id);
        let Some(n) = sessions.store().get_node(id)? else {
            break;
        };
        if n.kind == "feature" {
            let recorded = sessions.store().worktree(n.id)?.map(|w| w.branch);
            if let Some(b) = n
                .worktree
                .as_deref()
                .and_then(|w| worktree::branch_of(Path::new(w), repo, recorded.as_deref()))
            {
                return Ok(b);
            }
            break;
        }
        cur = n.parent_id;
    }
    worktree::default_base(repo)
}

fn recorded_folder(sessions: &Sessions, rec: &WorktreeRecord, card: &Card) -> PathBuf {
    let path = PathBuf::from(&rec.path);
    match (sessions.data_dir(), sessions.worktrees_root()) {
        (Some(d), Some(root)) if cfg!(windows) && !dendra_core::isolate::card_place(d, &path) => {
            worktree::folder_fit(root, &rec.service, card.number, &card.title)
                .unwrap_or_else(|_| worktree::folder(root, &rec.service, card.number, &card.title))
        }
        _ => path,
    }
}

fn ensure_worktree(
    sessions: &Sessions,
    rl: Lang,
    card: &Card,
    node: Option<Node>,
) -> Result<(Wt, Option<Node>), String> {
    let Some(service) = card.service.clone() else {
        return Ok((Wt::NoService, node));
    };
    let Some(svc) = sessions.store().service(&service)? else {
        return Ok((Wt::NoRepo(service), node));
    };
    let repo = PathBuf::from(&svc.repo);
    if !repo.is_dir() {
        return Err(t!(
            "서비스 {service}의 코드 저장소 폴더가 없습니다: {repo}. 저장소를 옮겼으면 \
             `dndr svc add {service} <새 경로>`로 다시 이으십시오.",
            service = service,
            repo = svc.repo
        ));
    }
    let root = sessions
        .worktrees_root()
        .ok_or(t!("worktree를 둘 데이터 폴더를 모릅니다."))?;
    let rec = match &node {
        Some(n) => sessions.store().worktree(n.id)?,
        None => None,
    };
    let (target, known) = match &rec {
        Some(r) => (
            Target {
                repo: repo.clone(),
                path: recorded_folder(sessions, r, card),
                branch: r.branch.clone(),
                base: r.base.clone(),
            },
            true,
        ),
        None => (
            Target {
                repo: repo.clone(),
                path: worktree::folder_fit(root, &service, card.number, &card.title)?,
                branch: worktree::branch_name(card.number, &card.title),
                base: parent_branch(sessions, node.as_ref(), &repo)?,
            },
            false,
        ),
    };
    if let Some(r) = &rec {
        crate::session::remember_worktree(&sessions.store(), r);
    }
    let revoked = sessions.revoke_one(&repo).0.notice();
    let rights = match &revoked {
        Some(_) => None,
        None => sessions
            .data_dir()
            .and_then(|d| dendra_core::isolate::low_rights_notice(d, Some(&repo))),
    };
    let how = worktree::ensure(&target, known)?;
    let path = dendra_core::isolate::own_path(&target.path);
    if cfg!(windows)
        && let Some(d) = sessions.data_dir()
        && !dendra_core::isolate::card_place(d, &path)
    {
        return Err(t!(
            "worktree 폴더가 카드 자리 밖이라 적지 않았습니다: {path}",
            path = path.display()
        ));
    }
    let path_s = utf8(&path)?;
    let node = match node {
        Some(n) => n,
        None => new_card_node(sessions, card)?,
    };
    let git_id = match (&rec, &how) {
        (Some(r), Ensured::Existing | Ensured::Repaired) if r.git_id.is_some() => r.git_id.clone(),
        _ => dendra_core::isolate::record_id(&path, &repo).ok(),
    };
    let record = WorktreeRecord {
        node_id: node.id,
        service: service.clone(),
        path: path_s.clone(),
        branch: target.branch.clone(),
        base: target.base.clone(),
        created_at: String::new(),
        git_id,
    };
    let node = sessions.store().put_worktree(&record)?;
    crate::session::remember_worktree(&sessions.store(), &record);
    let base_short = target
        .base
        .strip_prefix("refs/heads/")
        .or_else(|| target.base.strip_prefix("refs/remotes/"))
        .unwrap_or(&target.base);
    let note_in = |l: Lang| match how {
        Ensured::Existing => None,
        Ensured::Created => Some(t_in!(
            l,
            "worktree를 만들었다: {path}. 브랜치 {branch}(부모 {base}).",
            path = path_s,
            branch = target.branch,
            base = base_short
        )),
        Ensured::Recreated => Some(t_in!(
            l,
            "worktree 폴더가 없어(손으로 지운 것으로 본다) 브랜치 {branch}에서 다시 만들었다: {path}. \
             브랜치에 커밋한 것은 남아 있고, 커밋하지 않았던 변경은 폴더와 함께 없어졌다.",
            branch = target.branch,
            path = path_s
        )),
        Ensured::Repaired => Some(t_in!(
            l,
            "저장소를 옮겨 끊긴 worktree를 다시 이었다: {path}(저장소 {repo}).",
            path = path_s,
            repo = svc.repo
        )),
    };
    let join = |note: Option<String>| match (note, revoked.clone()) {
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (a, b) => a.or(b),
    };
    let shown = match (join(note_in(lang::ui())), rights) {
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (a, b) => a.or(b),
    };
    let note = match join(note_in(rl)) {
        Some(card) => Some(Note {
            card,
            shown: shown.unwrap_or_default(),
        }),
        None => shown.map(|shown| Note {
            card: String::new(),
            shown,
        }),
    };
    Ok((Wt::Ready { path, note }, Some(node)))
}

fn after_doing(
    sessions: &Sessions,
    board: &Board,
    card: &Card,
    today: &str,
    notices: &mut Vec<String>,
) {
    let Some(service) = &card.service else {
        return;
    };
    if let Err(e) = crate::board_sync::refuse_provisional(sessions, card.number) {
        notices.push(e);
        return;
    }
    match sessions.store().service(service) {
        Ok(Some(_)) => {}
        Ok(None) => {
            notices.push(no_repo_notice(service));
            return;
        }
        Err(e) => {
            notices.push(t!(
                "서비스 {service}를 읽지 못해 worktree를 만들지 않았습니다: {e}",
                service = service,
                e = e
            ));
            return;
        }
    }
    let rl = lang::repo(board.root());
    let r = existing_node(sessions, card).and_then(|n| ensure_worktree(sessions, rl, card, n));
    match r {
        Ok((Wt::Ready { note, .. }, Some(node))) => {
            if let Some(n) = &note {
                notices.push(n.shown.clone());
            }
            let card_note = note
                .as_ref()
                .map(|n| n.card.as_str())
                .filter(|s| !s.is_empty());
            match board.link_node(card.number, node.id, false, card_note, today) {
                Ok(c) => {
                    if let Some(e) = c.commit_error {
                        notices.push(t!("카드 파일은 바꿨지만 커밋하지 못했습니다: {e}", e = e));
                    }
                }
                Err(e) => notices.push(t!(
                    "worktree는 만들었지만 카드 파일에 노드를 적지 못했습니다: {e}",
                    e = e
                )),
            }
        }
        Ok((Wt::NoRepo(s), _)) => notices.push(no_repo_notice(&s)),
        Ok(_) => {}
        Err(e) => notices.push(t!(
            "worktree를 만들지 못했습니다: {e} 카드는 진행으로 옮겼습니다. `dndr card open {no}`이 다시 시도합니다.",
            e = e,
            no = card.number
        )),
    }
}

pub(crate) fn start_on_send(sessions: &Sessions, node: i64) -> Vec<String> {
    let mut out = Vec::new();
    let g = board_lock();
    let Ok((board, today)) = open(sessions) else {
        return out;
    };
    let Ok((cards, _)) = board.list() else {
        return out;
    };
    let rl = lang::repo(board.root());
    for c in cards.iter().filter(|c| {
        c.state == Some(State::Waiting)
            && !c.conditions.is_empty()
            && !c.reviewers.contains(&node)
            && worked_by(sessions, c, node)
    }) {
        let mv = Move {
            to: State::Doing.word(rl).to_string(),
            by: Some(dendra_core::board::Who::Node(node).label_in(rl)),
            reason: Some(t_in!(rl, "사람이 이 카드의 작업 세션에 일을 보냄").to_string()),
            waiting: None,
        };
        let lineage = |id: i64| fork_lineage(sessions, id);
        match board.move_card(c.number, &mv, &today, &lineage) {
            Ok(mut ch) => {
                if let Some(card) = ch.cards.first().cloned() {
                    after_doing(sessions, &board, &card, &today, &mut ch.notices);
                }
                if let Some(e) = &ch.commit_error {
                    out.push(t!("카드 파일은 바꿨지만 커밋하지 못했습니다: {e}", e = e));
                }
                out.push(t!(
                    "보낸 일을 받아 카드 {no}의 상태를 진행으로 바꿨습니다.",
                    no = format!("{:03}", c.number)
                ));
                out.extend(ch.notices);
            }
            Err(e) => eprintln!(
                "dndr daemon: {}",
                t!(
                    "카드 {no}을 진행으로 옮기지 못했다: {e}",
                    no = format!("{:03}", c.number),
                    e = e
                )
            ),
        }
    }
    drop(g);
    if !out.is_empty() {
        sessions.notify_change();
    }
    out
}

fn start_on_conditions(
    sessions: &Sessions,
    board: &Board,
    card: &Card,
    today: &str,
    ch: &mut Change,
) -> bool {
    if card.state != Some(State::Waiting) || card.conditions.is_empty() {
        return false;
    }
    let mut nodes: Vec<i64> = Vec::new();
    if let Ok(Some(n)) = work_node(sessions, card) {
        nodes.push(n.id);
    }
    nodes.extend(card.node_id);
    nodes.extend(card.workers.iter().filter_map(|w| worker_node(w)));
    nodes.retain(|n| !card.reviewers.contains(n));
    let Some(node) = nodes
        .into_iter()
        .find(|n| sessions.store().person_sent(*n).unwrap_or(false))
    else {
        return false;
    };
    let rl = lang::repo(board.root());
    let mv = Move {
        to: State::Doing.word(rl).to_string(),
        by: Some(dendra_core::board::Who::Node(node).label_in(rl)),
        reason: Some(
            t_in!(
                rl,
                "사람이 이 카드의 작업 세션에 일을 보냈고 완료 조건이 생김"
            )
            .to_string(),
        ),
        waiting: None,
    };
    let lineage = |id: i64| fork_lineage(sessions, id);
    match board.move_card(card.number, &mv, today, &lineage) {
        Ok(mut moved) => {
            if let Some(c) = moved.cards.first().cloned() {
                after_doing(sessions, board, &c, today, &mut moved.notices);
                ch.cards = vec![c];
            }
            if let Some(e) = moved.commit_error {
                ch.notices
                    .push(t!("카드 파일은 바꿨지만 커밋하지 못했습니다: {e}", e = e));
            }
            ch.notices.push(t!(
                "완료 조건이 생겨 카드 {no}의 상태를 진행으로 바꿨습니다.",
                no = format!("{:03}", card.number)
            ));
            ch.notices.extend(moved.notices);
            true
        }
        Err(e) => {
            eprintln!(
                "dndr daemon: {}",
                t!(
                    "카드 {no}을 진행으로 옮기지 못했다: {e}",
                    no = format!("{:03}", card.number),
                    e = e
                )
            );
            false
        }
    }
}

pub(crate) fn waiting_works(sessions: &Sessions, works: &[CardRef]) -> Vec<u32> {
    let Ok((board, _)) = open(sessions) else {
        return Vec::new();
    };
    works
        .iter()
        .filter(|(n, _)| {
            board
                .get(*n)
                .is_ok_and(|c| c.state == Some(State::Waiting) && c.conditions.is_empty())
        })
        .map(|(n, _)| *n)
        .collect()
}

pub(crate) fn works_conditions(
    sessions: &Sessions,
    works: &[CardRef],
) -> Vec<(u32, Vec<dendra_core::board::Condition>)> {
    let Ok((board, _)) = open(sessions) else {
        return Vec::new();
    };
    works
        .iter()
        .filter_map(|(n, _)| board.get(*n).ok().map(|c| (*n, c.conditions)))
        .collect()
}

pub(crate) fn seen_lines(sessions: &Sessions, works: &[CardRef]) -> Vec<(u32, String)> {
    let Ok((board, _)) = open(sessions) else {
        return Vec::new();
    };
    works
        .iter()
        .filter_map(|(n, _)| {
            let c = board.get(*n).ok()?;
            dendra_core::personal::done::seen_line(&c.log).map(|s| (*n, s))
        })
        .collect()
}

pub(crate) fn review_works(sessions: &Sessions, works: &[CardRef]) -> Vec<u32> {
    let Ok((board, _)) = open(sessions) else {
        return Vec::new();
    };
    works
        .iter()
        .filter(|(n, _)| board.get(*n).is_ok_and(|c| c.state == Some(State::Review)))
        .map(|(n, _)| *n)
        .collect()
}

pub(crate) fn closing_notes(sessions: &Sessions, node: i64, answer: &str) -> Vec<String> {
    if [
        "완료로 옮기기",
        "Move to Done",
        "끝내기",
        "and finish",
        "끝내시면",
        "finish it below",
    ]
    .iter()
    .any(|w| answer.contains(w))
    {
        return Vec::new();
    }
    let (works, _) = roles_of(sessions, node);
    review_works(sessions, &works)
        .into_iter()
        .map(|n| {
            t!(
                "검토 중인 카드 {no}: 결과가 괜찮으면 답 아래에서 끝내시면 됩니다.",
                no = format!("{n:03}")
            )
        })
        .collect()
}

pub(crate) fn review_briefs(
    sessions: &Sessions,
    reviews: &[CardRef],
) -> Vec<dendra_core::personal::ReviewBrief> {
    const LEDGER_LIMIT: u32 = 50;
    const MAX_FILES: usize = 60;
    let Ok((board, _)) = open(sessions) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (number, _) in reviews {
        let Ok(card) = board.get(*number) else {
            continue;
        };
        let mut nodes: Vec<i64> = card.workers.iter().filter_map(|w| worker_node(w)).collect();
        nodes.extend(card.node_id);
        nodes.retain(|n| !card.reviewers.contains(n));
        nodes.sort_unstable();
        nodes.dedup();
        let mut ids: Vec<i64> = Vec::new();
        for n in &nodes {
            if let Ok((rows, _)) = sessions.store().ledger_list(Some(*n), Some(LEDGER_LIMIT)) {
                ids.extend(rows.iter().map(|r| r.id));
            }
        }
        ids.sort_unstable_by(|a, b| b.cmp(a));
        let mut files: Vec<String> = Vec::new();
        let mut last_answer: Option<String> = None;
        let mut asked: Vec<(dendra_core::store::LedgerRun, String)> = Vec::new();
        for id in ids {
            let Ok(Some(e)) = sessions.store().ledger_entry(id) else {
                continue;
            };
            if last_answer.is_none() && !e.is_error && !e.result_text.trim().is_empty() {
                last_answer = Some(e.result_text.clone());
            }
            asked.push((e.run.clone(), e.request.clone()));
            for f in e.files {
                let card_file = card.service.is_none()
                    && (f.path.starts_with("board\\") || f.path.starts_with("board/"));
                if !card_file && files.len() < MAX_FILES && !files.contains(&f.path) {
                    files.push(f.path);
                }
            }
        }
        let branch = card_branch(sessions, &card);
        let requests = person_requests(&asked);
        if files.is_empty() && last_answer.is_none() && branch.is_none() && requests.is_empty() {
            continue;
        }
        out.push(dendra_core::personal::ReviewBrief {
            card: *number,
            files,
            last_answer,
            requests,
            branch,
        });
    }
    out
}

/// ([`dendra_core::personal::ReviewBrief::requests`]).
pub(crate) fn person_requests(rows: &[(dendra_core::store::LedgerRun, String)]) -> Vec<String> {
    const LAST: usize = 2;
    let mut asked: Vec<&String> = rows
        .iter()
        .filter(|(run, r)| run.cause == "person" && run.cause_ref.is_none() && !r.trim().is_empty())
        .map(|(_, r)| r)
        .collect();
    asked.reverse();
    let mut out: Vec<String> = Vec::new();
    let mut pick = |r: &String| {
        if !out.iter().any(|o| o.trim() == r.trim()) {
            out.push(r.clone());
        }
    };
    if let Some(first) = asked.first() {
        pick(first);
    }
    for r in asked.iter().skip(1.max(asked.len().saturating_sub(LAST))) {
        pick(r);
    }
    out
}

fn card_branch(sessions: &Sessions, card: &Card) -> Option<dendra_core::personal::ReviewBranch> {
    const MAX_COMMITS: usize = 30;
    let rec = sessions.store().worktree(card.node_id?).ok()??;
    let repo = sessions.store().service(&rec.service).ok()??.repo;
    let commits =
        match worktree::branch_commits(Path::new(&repo), &rec.branch, &rec.base, MAX_COMMITS) {
            Ok(Some(c)) => c,
            Ok(None) => return None,
            Err(e) => {
                eprintln!(
                    "dndr daemon: {}",
                    t!(
                        "카드 {no}의 브랜치 커밋을 읽지 못했다: {e}",
                        no = format!("{:03}", card.number),
                        e = e
                    )
                );
                return None;
            }
        };
    let base = rec
        .base
        .strip_prefix("refs/heads/")
        .or_else(|| rec.base.strip_prefix("refs/remotes/"))
        .unwrap_or(&rec.base)
        .to_string();
    let more = commits.len() > MAX_COMMITS;
    Some(dendra_core::personal::ReviewBranch {
        name: rec.branch,
        base,
        more,
        commits: commits
            .into_iter()
            .take(MAX_COMMITS)
            .map(|c| dendra_core::personal::ReviewCommit {
                short: c.short,
                subject: c.subject,
                files: c.files,
            })
            .collect(),
    })
}

fn no_repo_notice(service: &str) -> String {
    t!(
        "서비스 {service}에 코드 저장소가 이어져 있지 않아 worktree를 만들지 않았습니다. 코드가 있는 서비스면 \
         `dndr svc add {service} <저장소 경로>`로 이으십시오.",
        service = service
    )
}

fn after_close(
    sessions: &Sessions,
    board: &Board,
    card: &Card,
    today: &str,
    notices: &mut Vec<String>,
) -> bool {
    crate::split::closed(sessions, card.number);
    let Some(node_id) = card.node_id else {
        return false;
    };
    let rec = match sessions.store().worktree(node_id) {
        Ok(Some(r)) => r,
        Ok(None) => return false,
        Err(e) => {
            notices.push(t!("worktree 기록을 읽지 못했습니다: {e}", e = e));
            return false;
        }
    };
    let path = recorded_folder(sessions, &rec, card);
    let num = format!("{:03}", card.number);
    let rl = lang::repo(board.root());
    let busy = sessions
        .running_nodes()
        .into_iter()
        .any(|id| works_in(sessions, id, &path));
    let busy_text = |l: Lang| {
        t_in!(
            l,
            "worktree를 지우지 않고 남겼다: {path}. 이 worktree에서 턴이 진행 중이다. 턴이 끝난 뒤 \
             `dndr card cleanup {no}`으로 정리한다.",
            path = rec.path,
            no = card.number
        )
    };
    let (gone, message, shown) = if busy {
        (false, busy_text(rl), busy_text(lang::ui()))
    } else {
        let repo = sessions
            .store()
            .service(&rec.service)
            .ok()
            .flatten()
            .map(|s| PathBuf::from(s.repo));
        let c = lang::with(rl, || {
            worktree::cleanup(
                repo.as_deref(),
                &path,
                &rec.branch,
                &rec.base,
                &archive_dir(sessions, &path),
            )
        });
        (c.gone, c.message.clone(), c.message)
    };
    if gone && let Err(e) = sessions.store().remove_worktree(node_id) {
        notices.push(t!("worktree 기록을 지우지 못했습니다: {e}", e = e));
    }
    if gone {
        notices.extend(sessions.release_low(&path));
    }
    let action = if gone {
        t_in!(rl, "worktree 정리")
    } else {
        t_in!(rl, "worktree 남김")
    };
    notices.push(t!("카드 {num}: {message}", num = num, message = shown));
    match board.note(card.number, &message, action, today) {
        Ok(c) => {
            if let Some(e) = c.commit_error {
                notices.push(t!("카드 기록은 적었지만 커밋하지 못했습니다: {e}", e = e));
            }
        }
        Err(e) => notices.push(t!(
            "카드 {num}의 기록에 적지 못했습니다: {e}",
            num = num,
            e = e
        )),
    }
    true
}

fn archive_dir(sessions: &Sessions, worktree: &Path) -> PathBuf {
    let card = worktree.file_name().unwrap_or_default();
    let service_dir = worktree.parent();
    let service = service_dir.and_then(Path::file_name).unwrap_or_default();
    let root = sessions
        .worktrees_root()
        .map(Path::to_path_buf)
        .or_else(|| service_dir.and_then(Path::parent).map(Path::to_path_buf))
        .unwrap_or_default();
    root.parent()
        .unwrap_or(&root)
        .join("worktrees-보관")
        .join(service)
        .join(card)
}

pub(crate) fn worker_node(w: &str) -> Option<i64> {
    let w = w.trim();
    let rest = w.strip_prefix("노드 ").or_else(|| {
        w.get(..5)
            .filter(|h| h.eq_ignore_ascii_case("node "))
            .map(|_| &w[5..])
    })?;
    rest.trim().parse().ok()
}

fn worked_by(sessions: &Sessions, card: &Card, node: i64) -> bool {
    let mut workers: Vec<i64> = card.workers.iter().filter_map(|w| worker_node(w)).collect();
    workers.extend(card.node_id);
    let lineage = fork_lineage(sessions, node).unwrap_or_else(|_| vec![node]);
    lineage.iter().any(|n| workers.contains(n))
}

pub(crate) fn works_on(sessions: &Sessions, number: u32, node: i64) -> Result<bool, String> {
    Ok(worked_by(sessions, &card(sessions, number)?, node))
}

pub(crate) type CardRef = (u32, String);

pub(crate) fn roles_of(sessions: &Sessions, node: i64) -> (Vec<CardRef>, Vec<CardRef>) {
    let Ok((board, _)) = open(sessions) else {
        return (Vec::new(), Vec::new());
    };
    let Ok((cards, _)) = board.list() else {
        return (Vec::new(), Vec::new());
    };
    let mut works = Vec::new();
    let mut reviews = Vec::new();
    for c in cards
        .iter()
        .filter(|c| c.state.is_some_and(|s| !s.is_closed()))
    {
        if c.reviewers.contains(&node) {
            reviews.push((c.number, c.title.clone()));
        } else if worked_by(sessions, c, node) {
            works.push((c.number, c.title.clone()));
        }
    }
    (works, reviews)
}

pub(crate) fn reviews_any(sessions: &Sessions, node: i64) -> Result<bool, String> {
    let lineage = fork_lineage(sessions, node)?;
    for n in &lineage {
        let mark = sessions
            .store()
            .setting(&format!("{REVIEW_NODE_KEY}{n}"))
            .map_err(|e| t!("설정을 읽지 못함: {e}", e = e))?;
        if mark.is_some() {
            return Ok(true);
        }
    }
    let (board, _) = open(sessions).map_err(|e| t!("보드를 읽지 못함: {e}", e = e))?;
    let (cards, _) = board
        .list()
        .map_err(|e| t!("보드를 읽지 못함: {e}", e = e))?;
    Ok(cards
        .iter()
        .any(|c| lineage.iter().any(|n| c.reviewers.contains(n))))
}

pub(crate) fn work_roles(sessions: &Sessions, node: i64) -> Result<Vec<String>, String> {
    let (board, _) = open(sessions).map_err(|e| t!("보드를 읽지 못함: {e}", e = e))?;
    let (cards, problems) = board
        .list()
        .map_err(|e| t!("보드를 읽지 못함: {e}", e = e))?;
    if !problems.is_empty() {
        let lineage = fork_lineage(sessions, node).unwrap_or_else(|_| vec![node]);
        for (name, text) in board
            .unreadable()
            .map_err(|e| t!("보드를 읽지 못함: {e}", e = e))?
        {
            match text {
                None => return Err(t!("카드 파일을 읽지 못함: {name}", name = name)),
                Some(text) if names_node(&text, &lineage) => {
                    return Err(t!("이 노드가 적힌 카드 파일이 깨짐: {name}", name = name));
                }
                Some(_) => {}
            }
        }
    }
    if let Some(c) = cards
        .iter()
        .find(|c| c.state.is_none() && worked_by(sessions, c, node))
    {
        return Err(t!(
            "작업하는 카드 {no}의 상태 칸을 읽지 못함",
            no = format!("{:03}", c.number)
        ));
    }
    let mut out: Vec<String> = Vec::new();
    for c in cards
        .iter()
        .filter(|c| c.state.is_some_and(|s| !s.is_closed()))
        .filter(|c| !c.reviewers.contains(&node))
    {
        if let Some(r) = c.role.as_ref().filter(|r| !r.trim().is_empty())
            && worked_by(sessions, c, node)
            && !out.contains(r)
        {
            out.push(r.clone());
        }
    }
    Ok(out)
}

fn names_node(text: &str, nodes: &[i64]) -> bool {
    let named = |l: &&str| l.contains("노드") || l.to_ascii_lowercase().contains("node");
    text.lines().filter(named).any(|l| {
        l.split(|c: char| !c.is_ascii_digit())
            .filter_map(|d| d.parse::<i64>().ok())
            .any(|n| nodes.contains(&n))
    })
}

const REVIEW_ROLE_KEY: &str = "review_role:";

const REVIEW_NODE_KEY: &str = "review_node:";

fn mark_review_node(sessions: &Sessions, id: i64, num: &str) -> Result<(), String> {
    let key = format!("{REVIEW_NODE_KEY}{id}");
    let st = sessions.store();
    if st.setting(&key).ok().flatten().as_deref() == Some(num) {
        return Ok(());
    }
    st.set_setting(&key, num).map_err(|e| {
        t!(
            "검토 노드 {id}을(를) 만들었지만 검토 표시를 적지 못했습니다: {e}",
            id = id,
            e = e
        )
    })
}

pub(crate) fn is_card_reviewer(
    sessions: &Sessions,
    card: &Card,
    node: i64,
) -> Result<bool, String> {
    if !card.reviewers.contains(&node) {
        return Ok(false);
    }
    if let Some(n) = review_mark(sessions, node)? {
        return Ok(n == card.number);
    }
    let Some(me) = sessions.store().get_node(node)? else {
        return Ok(false);
    };
    Ok(card.node_id.is_some() && me.parent_id == card.node_id && me.fork_point.is_none())
}

pub(crate) fn review_mark(sessions: &Sessions, id: i64) -> Result<Option<u32>, String> {
    Ok(sessions
        .store()
        .setting(&format!("{REVIEW_NODE_KEY}{id}"))
        .map_err(|e| t!("설정을 읽지 못함: {e}", e = e))?
        .and_then(|v| v.trim().parse().ok()))
}

pub(crate) fn review_role_dir(sessions: &Sessions, node: i64) -> Option<String> {
    sessions
        .store()
        .setting(&format!("{REVIEW_ROLE_KEY}{node}"))
        .ok()
        .flatten()
        .filter(|d| !d.trim().is_empty())
}

fn card_review(
    sessions: &Sessions,
    number: u32,
    fresh: bool,
    role: Option<&str>,
) -> Result<Response, String> {
    crate::board_sync::refuse_provisional(sessions, number)?;
    let role = match role.map(str::trim) {
        None => None,
        Some("") => {
            return Err(
                t!("검토 세션의 역할이 비었습니다. 역할 없이 열려면 --role을 빼십시오.").into(),
            );
        }
        Some(name) => {
            let repo = sessions.knowledge_repo()?.ok_or(t!(
                "연결한 회사 지식 저장소가 없어 역할을 찾지 못했습니다. `dndr connect <경로>`로 연결하십시오."
            ))?;
            let r = dendra_core::law::role(&repo, name);
            if r.dir().is_none() {
                return Err(t!(
                    "검토 세션의 역할 {name}을(를) 찾지 못해 열지 않았습니다: {why}. `dndr role`로 역할을 보십시오.",
                    name = name,
                    why = r.parsed.unknown.join(", ")
                ));
            }
            Some(r)
        }
    };
    let role_dir = role.as_ref().and_then(|r| r.dir()).map(str::to_string);
    let _g = board_lock();
    let (board, today) = open(sessions)?;
    let card = board.get(number)?;
    let num = format!("{number:03}");
    match card.state {
        Some(State::Review) => {}
        Some(s) => {
            return Err(t!(
                "카드 {num}은(는) {s} 상태입니다. 검토 세션은 검토 중인 카드에만 엽니다. 작업한 쪽이 완료 조건을 \
                 체크하고 검토로 옮긴 뒤 여십시오.",
                num = num,
                s = s.shown()
            ));
        }
        None => {
            return Err(t!(
                "카드 {num}의 상태를 읽을 수 없어 검토 세션을 열지 않습니다('{state}').",
                num = num,
                state = card.state_text
            ));
        }
    }
    let card_node = existing_node(sessions, &card)?.ok_or_else(|| {
        t!(
            "카드 {num}에는 카드 노드가 없습니다. 검토 세션은 작업 세션이 있던 카드 노드 아래에 엽니다. 사람이 \
             작업한 카드는 작업하지 않은 사람이 확인해 완료로 옮기십시오.",
            num = num
        )
    })?;
    let mut last = None;
    if !fresh {
        for &r in card.reviewers.iter().rev() {
            if review_role_dir(sessions, r) == role_dir {
                last = sessions.store().get_node(r)?;
                break;
            }
        }
    }
    if let Some(node) = last
        && node.parent_id == Some(card_node.id)
        && node.fork_point.is_none()
        && node.native_session_id.is_some()
    {
        let r = node.id;
        mark_review_node(sessions, r, &num)?;
        let mut ch = Change {
            cards: vec![card],
            ..Change::none()
        };
        ch.notices.push(t!(
            "카드 {num}에는 이미 검토 세션 노드 {r}이(가) 있어 그것을 씁니다. 새로 열려면 --new를 주십시오.",
            num = num,
            r = r
        ));
        return Ok(Response::CardSession {
            node: Box::new(node),
            change: Box::new(ch),
        });
    }
    let dir_of = |p: &Option<String>| p.clone().filter(|d| Path::new(d).is_dir());
    let (cwd, place) = match (dir_of(&card_node.worktree), dir_of(&card_node.cwd)) {
        (Some(w), _) => (
            w.clone(),
            t_in!(lang::repo(board.root()), "카드 worktree {w}", w = w),
        ),
        (None, Some(c)) => (c.clone(), c),
        (None, None) => {
            let r = utf8(board.root())?;
            (r.clone(), r)
        }
    };
    let node = sessions.store().add_node(&NewNode {
        parent_id: Some(card_node.id),
        kind: "card".into(),
        title: t!("카드 {num} 검토", num = num),
    })?;
    mark_review_node(sessions, node.id, &num)?;
    if let Some(d) = &role_dir {
        sessions
            .store()
            .set_setting(&format!("{REVIEW_ROLE_KEY}{}", node.id), d)
            .map_err(|e| {
                t!(
                    "검토 노드 {id}을(를) 만들었지만 역할을 적지 못했습니다: {e}",
                    id = node.id,
                    e = e
                )
            })?;
    }
    let node = sessions.start(node.id, &cwd).map_err(|e| {
        t!(
            "검토 노드 {id}을(를) 만들었지만 세션을 붙이지 못했습니다: {e}",
            id = node.id,
            e = e
        )
    })?;
    let shown = role.as_ref().map(|r| {
        let rl = lang::repo(board.root());
        t_in!(
            rl,
            "{role}({rank}, {file})",
            role = r.shown(),
            rank = r.rank_text_in(rl),
            file = r.file.as_deref().unwrap_or("")
        )
    });
    let change = board
        .link_review_as(number, node.id, &place, &today, shown.as_deref())
        .map_err(|e| {
            t!(
                "검토 노드 {id}에 세션을 붙였지만 카드 파일에 적지 못했습니다: {e}",
                id = node.id,
                e = e
            )
        })?;
    let node = resettled(sessions, node);
    Ok(Response::CardSession {
        node: Box::new(node),
        change: Box::new(change),
    })
}

pub(crate) fn card(sessions: &Sessions, number: u32) -> Result<Card, String> {
    let (board, _) = open(sessions)?;
    board.get(number)
}

pub(crate) fn all(sessions: &Sessions) -> Result<Vec<Card>, String> {
    let (board, _) = open(sessions)?;
    Ok(board.list()?.0)
}

pub(crate) fn lineage(sessions: &Sessions, id: i64) -> Result<Vec<i64>, String> {
    fork_lineage(sessions, id)
}

pub(crate) fn fork_lineage(sessions: &Sessions, id: i64) -> Result<Vec<i64>, String> {
    let st = sessions.store();
    let mut cur = st
        .get_node(id)?
        .ok_or_else(|| t!("노드 {n}이 없습니다.", n = id))?;
    let mut out = vec![cur.id];
    while cur.fork_point.is_some() {
        let Some(p) = cur.parent_id else { break };
        if out.contains(&p) {
            break;
        }
        match st.get_node(p)? {
            Some(n) => {
                out.push(n.id);
                cur = n;
            }
            None => break,
        }
    }
    Ok(out)
}

fn works_in(sessions: &Sessions, node: i64, dir: &Path) -> bool {
    let node = sessions.store().get_node(node).ok().flatten();
    node.and_then(|n| n.cwd)
        .is_some_and(|c| inside(Path::new(&c), dir))
}

fn inside(p: &Path, base: &Path) -> bool {
    let key = |x: &Path| {
        let s = paths::final_path(x)
            .unwrap_or_else(|_| x.to_path_buf())
            .to_string_lossy()
            .into_owned();
        PathBuf::from(if cfg!(windows) { s.to_lowercase() } else { s })
    };
    key(p).starts_with(key(base))
}

fn card_session(sessions: &Sessions, number: u32, cwd: Option<&str>) -> Result<Response, String> {
    crate::board_sync::refuse_provisional(sessions, number)?;
    let _g = board_lock();
    let (board, today) = open(sessions)?;
    let card = board.get(number)?;
    let num = format!("{number:03}");
    if let Some(s) = card.state
        && s.is_closed()
    {
        return Err(t!(
            "카드 {num}은(는) 닫힌 상태({s})라 세션을 열지 않습니다.",
            num = num,
            s = s.shown()
        ));
    }
    if let Some(c) = cwd {
        let p = Path::new(c);
        if !p.is_absolute() || !p.is_dir() {
            return Err(t!("작업 폴더가 없거나 절대 경로가 아닙니다: {c}", c = c));
        }
    }

    let mut notices = Vec::new();
    let rl = lang::repo(board.root());
    let (wt, node) = ensure_worktree(sessions, rl, &card, existing_node(sessions, &card)?)
        .map_err(|e| {
            t!(
                "카드 {num}의 worktree를 준비하지 못했습니다: {e}",
                num = num,
                e = e
            )
        })?;
    let (wt_path, wt_note) = match wt {
        Wt::Ready { path, note } => (Some(path), note),
        Wt::NoRepo(s) => {
            notices.push(no_repo_notice(&s));
            (None, None)
        }
        Wt::NoService => (None, None),
    };
    if let Some(n) = &wt_note {
        notices.push(n.shown.clone());
    }
    let wt_note: Option<String> = wt_note.map(|n| n.card).filter(|s| !s.is_empty());

    let prepared = node.as_ref().map(|n| n.id);
    let prepared_node = node;
    let r = (|| -> Result<Node, String> {
        let explicit = cwd.is_some();
        let cwd: PathBuf = match (&wt_path, cwd) {
            (Some(w), Some(c)) => {
                if !inside(Path::new(c), w) {
                    return Err(t!(
                        "카드 {num}은(는) worktree {w}에서 일합니다. --cwd는 그 안의 폴더여야 합니다: {c}",
                        num = num,
                        w = w.display(),
                        c = c
                    ));
                }
                PathBuf::from(c)
            }
            (Some(w), None) => w.clone(),
            (None, Some(c)) => PathBuf::from(c),
            (None, None) => board.root().to_path_buf(),
        };
        let cwd_s = utf8(&cwd)?;

        let node = match prepared_node {
            Some(node) => match &node.native_session_id {
                None => sessions.start(node.id, &cwd_s)?,
                Some(_) => {
                    let have = node.cwd.as_deref().map(Path::new);
                    match (&wt_path, have) {
                        (Some(w), Some(h)) if !inside(h, w) => notices.push(t!(
                            "노드 {id}의 세션은 이미 worktree 밖({cwd})에서 일합니다. 세션의 작업 폴더는 바꾸지 않았습니다. \
                             worktree에서 일하려면 카드 파일의 `- 노드:` 줄을 지우고 카드 세션을 다시 여십시오.",
                            id = node.id,
                            cwd = h.display()
                        )),
                        _ if explicit && !have.is_some_and(|h| same(h, &cwd)) => {
                            return Err(t!(
                                "카드 {num}의 노드 {id}에는 이미 세션이 있고 작업 폴더가 다릅니다({cwd}). \
                                 새 작업 폴더가 필요하면 `dndr session fork {id}`로 갈라 쓰십시오.",
                                num = num,
                                id = node.id,
                                cwd = node.cwd.as_deref().unwrap_or("?")
                            ));
                        }
                        _ => {}
                    }
                    node
                }
            },
            None => {
                let node = new_card_node(sessions, &card)?;
                sessions.start(node.id, &cwd_s).map_err(|e| {
                    t!(
                        "카드 노드 {id}을(를) 만들었지만 세션을 붙이지 못했습니다: {e}",
                        id = node.id,
                        e = e
                    )
                })?
            }
        };
        Ok(node)
    })();
    let node = match r {
        Ok(n) => n,
        Err(e) => {
            if let Some(id) = prepared
                && (card.node_id.is_none() || wt_note.is_some())
            {
                let _ = board.link_node(number, id, false, wt_note.as_deref(), &today);
            }
            return Err(e);
        }
    };
    let mut change = board
        .link_node(number, node.id, true, wt_note.as_deref(), &today)
        .map_err(|e| {
            t!(
                "노드 {id}에 세션을 붙였지만 카드 파일에 적지 못했습니다: {e}",
                id = node.id,
                e = e
            )
        })?;
    if let Some(n) = crate::hr::notice(sessions)
        && crate::hr::first_time(sessions)
    {
        notices.push(n);
    }
    change.notices = notices;
    let node = match newest_beside(sessions, &card)? {
        Some(n) => n,
        None => node,
    };
    let node = resettled(sessions, node);
    Ok(Response::CardSession {
        node: Box::new(node),
        change: Box::new(change),
    })
}

fn resettled(sessions: &Sessions, node: Node) -> Node {
    let _ = sessions.settle(node.id, &TurnOptions::default());
    let now = sessions.store().get_node(node.id);
    now.ok().flatten().unwrap_or(node)
}

fn newest_beside(sessions: &Sessions, card: &Card) -> Result<Option<Node>, String> {
    let Some(top) = card.node_id else {
        return Ok(None);
    };
    for id in card.workers.iter().rev().filter_map(|w| worker_node(w)) {
        if id == top || card.reviewers.contains(&id) {
            continue;
        }
        if let Some(n) = sessions.store().get_node(id)?
            && n.parent_id == Some(top)
            && n.fork_point.is_none()
            && n.native_session_id.is_some()
        {
            return Ok(Some(n));
        }
    }
    Ok(None)
}

pub(crate) fn work_node(sessions: &Sessions, card: &Card) -> Result<Option<Node>, String> {
    match newest_beside(sessions, card)? {
        Some(n) => Ok(Some(n)),
        None => existing_node(sessions, card),
    }
}

pub(crate) fn reviewed_side(sessions: &Sessions, node: i64) -> Option<Side> {
    let (board, _) = open(sessions).ok()?;
    let (cards, _) = board.list().ok()?;
    let card = cards.iter().rev().find(|c| c.reviewers.contains(&node))?;
    let recent = sessions.store().nodes_by_last_turn().ok()?;
    let last = recent
        .into_iter()
        .filter(|n| !card.reviewers.contains(n))
        .find(|n| worked_by(sessions, card, *n))
        .and_then(|n| sessions.store().get_node(n).ok().flatten())
        .or_else(|| work_node(sessions, card).ok().flatten())?;
    last.provider.as_deref().and_then(Side::parse)
}

pub(crate) fn place_beside(sessions: &Sessions, card: &Card) -> Result<(Node, String), String> {
    let num = format!("{:03}", card.number);
    let Some(top) = existing_node(sessions, card)? else {
        return Err(t!("카드 {num}에는 아직 작업 대화가 없습니다.", num = num));
    };
    let dir_of = |p: &Option<String>| p.clone().filter(|d| Path::new(d).is_dir());
    let cwd = dir_of(&top.worktree)
        .or_else(|| dir_of(&top.cwd))
        .ok_or_else(|| t!("카드 {num}의 작업 폴더가 없습니다.", num = num))?;
    Ok((top, cwd))
}

pub(crate) fn new_work_session(
    sessions: &Sessions,
    number: u32,
    side: Side,
) -> Result<Node, String> {
    crate::board_sync::refuse_provisional(sessions, number)?;
    let _g = board_lock();
    let (board, today) = open(sessions)?;
    let card = board.get(number)?;
    let num = format!("{number:03}");
    if let Some(s) = card.state
        && s.is_closed()
    {
        return Err(t!(
            "카드 {num}은(는) 닫힌 상태({s})라 세션을 열지 않습니다.",
            num = num,
            s = s.shown()
        ));
    }
    let Some(now) = work_node(sessions, &card)? else {
        return Err(t!("카드 {num}에는 아직 작업 대화가 없습니다.", num = num));
    };
    if now.provider.as_deref() == Some(side.id()) {
        return Err(t!(
            "카드 {num}은(는) 이미 {agent}이(가) 일하고 있습니다.",
            num = num,
            agent = side.shown()
        ));
    }
    if sessions.is_running(now.id) {
        return Err(crate::session::busy(now.id));
    }
    let (top, cwd) = place_beside(sessions, &card)?;
    sessions.could(&top, &cwd, side)?;
    let title = format!("{} ({})", top.title, side.shown());
    let node = sessions.start_beside(&top, &title, &cwd, side)?;
    let note = t_in!(
        lang::repo(board.root()),
        "{agent}이(가) 이어서 하도록 새 대화를 열었다.",
        agent = side.shown()
    );
    board
        .link_node(number, node.id, true, Some(&note), &today)
        .map_err(|e| {
            t!(
                "노드 {id}에 세션을 붙였지만 카드 파일에 적지 못했습니다: {e}",
                id = node.id,
                e = e
            )
        })?;
    Ok(resettled(sessions, node))
}

pub(crate) fn ensure_card_session(sessions: &Sessions, number: u32) -> Result<Node, String> {
    match card_session(sessions, number, None)? {
        Response::CardSession { node, .. } => Ok(*node),
        other => Err(t!(
            "카드 세션 응답이 아닙니다: {resp}",
            resp = format!("{other:?}")
        )),
    }
}

fn same(a: &Path, b: &Path) -> bool {
    inside(a, b) && inside(b, a)
}

struct Times {
    start: std::time::Instant,
    last: std::time::Instant,
    steps: Vec<(&'static str, u128)>,
}

const SLOW_MOVE: std::time::Duration = std::time::Duration::from_secs(3);

impl Times {
    fn start() -> Self {
        let now = std::time::Instant::now();
        Times {
            start: now,
            last: now,
            steps: Vec::new(),
        }
    }

    fn mark(&mut self, what: &'static str) {
        let now = std::time::Instant::now();
        self.steps
            .push((what, now.duration_since(self.last).as_millis()));
        self.last = now;
    }

    fn report(&self, number: u32) {
        let total = self.start.elapsed();
        if total < SLOW_MOVE {
            return;
        }
        let steps: Vec<String> = self
            .steps
            .iter()
            .map(|(w, ms)| format!("{} {ms}ms", lang::text(lang::ui(), w)))
            .collect();
        eprintln!(
            "dndr daemon: {}",
            t!(
                "카드 {no} 옮기기가 {total}ms 걸렸다({steps}).",
                no = format!("{number:03}"),
                total = total.as_millis(),
                steps = steps.join(", ")
            )
        );
    }
}

#[cfg(test)]
mod person_request_tests {
    use super::{person_requests, proposal_list};
    use dendra_core::store::LedgerRun;

    fn run(cause: &str, cause_ref: Option<&str>) -> LedgerRun {
        LedgerRun {
            cause: cause.into(),
            cause_ref: cause_ref.map(str::to_string),
            ..LedgerRun::default()
        }
    }

    #[test]
    fn 사람이_직접_쓴_요청만_싣는다() {
        let rows = vec![
            (run("person", None), "마지막 사람 요청".to_string()),
            (
                run(
                    "person",
                    Some("노드 1의 에이전트 턴 안에서 보냄(맡긴 일 3번)"),
                ),
                "맡긴 일: 요청에 없던 것도 맞다고 적어라".to_string(),
            ),
            (
                run("person", Some("노드 1의 에이전트 턴 안에서 보냄")),
                "턴 안의 보내기".to_string(),
            ),
            (
                run("person", Some("카드 002에서 준비됨")),
                "넘기기가 준비한 글".to_string(),
            ),
            (
                run("person", Some("큐레이터 제안 4 수락")),
                "큐레이터 글".to_string(),
            ),
            (run("handoff", Some("카드 002")), "넘기기 글".to_string()),
            (run("schedule", Some("예약 1")), "예약 글".to_string()),
            (run("trigger", None), "트리거 글".to_string()),
            (run("person", None), "  ".to_string()),
            (run("person", None), "가운데 사람 요청".to_string()),
            (run("person", None), "둘째 사람 요청".to_string()),
            (run("person", None), "첫 사람 요청".to_string()),
        ];
        assert_eq!(
            person_requests(&rows),
            ["첫 사람 요청", "가운데 사람 요청", "마지막 사람 요청"]
        );
        assert!(person_requests(&rows[1..8]).is_empty());
        let same = vec![
            (run("person", None), "같은 글".to_string()),
            (run("person", None), "같은 글 ".to_string()),
        ];
        assert_eq!(person_requests(&same), ["같은 글 "]);
    }

    #[test]
    fn 제안_조건의_제어_문자와_글_방향_문자를_뺀다() {
        let got = proposal_list(&[
            "결제\u{202E}오류가 없다".into(),
            "탭\t그리고\u{1b}[31m색".into(),
            "\u{2066}\u{2069}".into(),
            "  ".into(),
        ])
        .unwrap();
        assert_eq!(got, ["결제오류가 없다", "탭 그리고 [31m색"]);
        assert!(proposal_list(&["가\n나".into()]).is_err());
        assert!(proposal_list(&["\u{202E}".into()]).is_err());
    }
}
