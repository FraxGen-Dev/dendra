use std::path::Path;

use dendra_core::adapter::TurnOptions;
use dendra_core::board::Card;
use dendra_core::lang;
use dendra_core::proto::{Request, TurnReport};
use dendra_core::store::NewNode;
use dendra_core::{t, t_in};

use super::text::{
    Planned, block, check_plan, clean, fix_message, full_message, handover, keep, name_of,
    plan_ask, plan_message, plan_standing, question, recheck_message, redo_message, resume_message,
    revise_message, summary, team, verdict, verdict_again, write_steps,
};
use super::{
    Ask, FILES_MAX, Mark, PASS_MAX, REFUSED, RETURNS_MAX, STOPPING, Saved, Verdict, asked_line,
    gone, has, key, load, mark_of, node_key, open_card, quiet_key, refused_line, role_of, save,
    take,
};
use crate::session::Sessions;

fn note(sessions: &Sessions, number: u32, text: &str, action: &str) {
    let _g = crate::cards::board_lock();
    if let Ok((board, today)) = crate::cards::open(sessions) {
        let _ = board.note(number, text, action, &today);
    }
}

fn ask_duri(
    sessions: &Sessions,
    repo: &Path,
    number: u32,
    light: Option<(String, String)>,
    full: String,
    send: &Ask<'_>,
) -> Result<TurnReport, String> {
    let node = sessions.store().add_node(&NewNode {
        parent_id: None,
        kind: "request".into(),
        title: t!("두리 일 나누기 · 카드 {no}", no = format!("{number:03}")),
    })?;
    let dir = repo
        .to_str()
        .ok_or(t!("지식 저장소 경로가 UTF-8이 아닙니다"))?;
    sessions.store().set_setting(&quiet_key(node.id), "plan")?;
    sessions.start(node.id, dir)?;
    let mut opts = TurnOptions {
        model: duri_model(repo),
        tools: Some(String::new()),
        ..TurnOptions::default()
    };
    let _ = sessions.settle(node.id, &opts);
    let node = sessions.store().get_node(node.id)?.unwrap_or(node);
    let message = match light {
        Some((standing, ask)) if node.provider.as_deref() == Some("claude") => {
            opts.bare = Some(standing);
            ask
        }
        _ => full,
    };
    let report = send(node.id, &message, &opts)?;
    if report.is_error {
        return Err(t!(
            "두리가 일을 나누지 못했습니다: {why}",
            why = clean(&report.text, 300)
        ));
    }
    Ok(report)
}

fn duri_model(repo: &Path) -> Option<String> {
    let text = std::fs::read_to_string(repo.join("roles/hr/role.md")).ok()?;
    let v = text.lines().find_map(|l| {
        let l = l.trim();
        ["- 쓰는 모델:", "- Model:"]
            .iter()
            .find_map(|p| l.strip_prefix(p))
    })?;
    let v = v.trim();
    (v.starts_with("claude-") || ["haiku", "sonnet", "opus", "fable"].contains(&v))
        .then(|| v.to_string())
}

pub(super) fn divide(
    sessions: &Sessions,
    repo: &Path,
    number: u32,
    send: &Ask<'_>,
) -> Result<(), String> {
    let card = open_card(sessions, number)?;
    if load(sessions, repo, number).is_some_and(|s| matches!(s.status.as_str(), "done" | "paused"))
    {
        return Err(t!("이미 나눈 카드입니다.").into());
    }
    let l = lang::repo(repo);
    let mut s = Saved::default();
    let mut wrong: Option<String> = None;
    let mut hired = false;
    let mut retried = false;
    let mut fallback: Option<String> = None;
    loop {
        let roles = team(repo);
        if roles.len() < 2 && hired {
            break;
        }
        let known = super::known::known(sessions, repo, &card, &roles);
        let light = known.map(|k| {
            (
                plan_standing(l, &roles, &k.standing),
                plan_ask(l, repo, &card, &k.near, wrong.as_deref()),
            )
        });
        let full = plan_message(l, repo, &card, &roles, wrong.as_deref());
        let report = ask_duri(sessions, repo, number, light, full, send)?;
        s.cost += report.cost_usd.unwrap_or(0.0);
        s.plan = Some(report.node_id);
        let planned: Result<Planned, String> = block(&report.text, "dendra-split")
            .and_then(|b| serde_json::from_str(b).ok())
            .ok_or_else(|| t!("dendra-split 블록이 없거나 깨졌습니다.").into());
        let planned = match planned {
            Ok(p) => p,
            Err(e) if !retried => {
                retried = true;
                wrong = Some(e);
                continue;
            }
            Err(_) => break,
        };
        if let Some(solo) = planned.solo {
            fallback = roles
                .iter()
                .find(|(d, _)| d == &solo)
                .map(|(d, _)| d.clone());
            break;
        }
        if let Some(missing) = planned.missing {
            if hired {
                break;
            }
            hired = true;
            let ask = t!(
                "카드의 일을 나누는데 맡을 역할이 없습니다. 필요한 일의 갈래: 「{kind}」",
                kind = clean(&missing, 100)
            );
            if let Err(e) = crate::hr::plan_for(sessions, &ask, send) {
                wrong = Some(clean(&e, 200));
            }
            continue;
        }
        match check_plan(&planned.stages, &roles) {
            Ok(stages) => {
                s.stages = stages;
                s.status = "ready".into();
                save(sessions, repo, number, &s)?;
                write_steps(sessions, repo, number, &s);
                return Ok(());
            }
            Err(e) if !retried => {
                retried = true;
                wrong = Some(e);
            }
            Err(_) => {
                fallback = planned
                    .stages
                    .iter()
                    .find(|p| p.kind == "make")
                    .and_then(|p| roles.iter().find(|(d, _)| d == &p.role))
                    .map(|(d, _)| d.clone());
                break;
            }
        }
    }
    s.status = "solo".into();
    s.solo = card.role.clone().or_else(|| fallback.clone());
    if let Some(dir) = fallback
        && card.role.is_none()
    {
        let _ = crate::cards::handle(
            &Request::CardRole {
                number,
                role: Some(dir),
                by: Some(t!("두리").into()),
            },
            sessions,
        );
    }
    save(sessions, repo, number, &s)
}

fn open_stage(
    sessions: &Sessions,
    repo: &Path,
    number: u32,
    card: &Card,
    role: &str,
    check: bool,
) -> Result<i64, String> {
    crate::cards::ensure_card_session(sessions, number)?;
    let card_now = crate::cards::card(sessions, number)?;
    let (top, cwd) = crate::cards::place_beside(sessions, &card_now)?;
    let node = sessions.store().add_node(&NewNode {
        parent_id: Some(top.id),
        kind: "card".into(),
        title: format!("{} ({})", card.title, name_of(repo, role)),
    })?;
    let mark = serde_json::to_string(&Mark {
        n: number,
        role: role.to_string(),
        check,
    })
    .map_err(|e| e.to_string())?;
    sessions.store().set_setting(&node_key(node.id), &mark)?;
    sessions.start(node.id, &cwd)?;
    let _g = crate::cards::board_lock();
    let (board, today) = crate::cards::open(sessions)?;
    let note = t_in!(
        lang::repo(repo),
        "{role}의 차례를 위해 새 대화를 열었다.",
        role = clean(&name_of(repo, role), 40)
    );
    board.link_node(number, node.id, true, Some(&note), &today)?;
    Ok(node.id)
}

pub(super) fn go(
    sessions: &Sessions,
    repo: &Path,
    number: u32,
    send: &Ask<'_>,
    stage: &dyn Fn(usize, i64),
) -> Result<(), String> {
    let k = key(repo, number);
    let mut s = load(sessions, repo, number)
        .filter(|s| ["ready", "paused", "running"].contains(&s.status.as_str()))
        .ok_or_else(|| String::from(t!("시작할 차례가 없습니다. 먼저 나누십시오.")))?;
    let l = lang::repo(repo);
    let resuming = s.status != "ready";
    s.status = "running".into();
    s.why = String::new();
    (s.asks, s.goes) = (false, false);
    if resuming {
        accept(&mut s);
    }
    save(sessions, repo, number, &s)?;
    let mut resume = resuming;
    let mut asked_again = false;
    let why: Option<String> = loop {
        if s.at >= s.stages.len() {
            break None;
        }
        if has(&STOPPING, &k) {
            break Some(t!("멈춤을 눌렀습니다.").into());
        }
        let card = match open_card(sessions, number) {
            Ok(c) => c,
            Err(e) => break Some(e),
        };
        let at = s.at;
        let role = s.stages[at].role.clone();
        if role_of(repo, &role).is_none() {
            break Some(gone(&role));
        }
        let rules = crate::delegate::rules(sessions);
        if let Some(line) = &rules.unread {
            break Some(t!(
                "회사가 정한 상한을 읽지 못했습니다: {line}",
                line = line
            ));
        }
        if rules.max_delegations.is_some_and(|m| s.turns >= m) {
            break Some(t!("회사가 정한 맡기기 횟수 상한에 닿았습니다.").into());
        }
        let budget = match rules.max_delegation_cost_cents {
            Some(max) => {
                let left = max.saturating_sub((s.cost * 100.0).ceil() as u64);
                if left == 0 {
                    break Some(t!("회사가 정한 맡기기 비용 상한에 닿았습니다.").into());
                }
                Some(left)
            }
            None => None,
        };
        let node = match s.stages[at].node {
            Some(n) => n,
            None => match open_stage(sessions, repo, number, &card, &role, s.stages[at].check) {
                Ok(n) => n,
                Err(e) => break Some(e),
            },
        };
        s.stages[at].node = Some(node);
        match mark_of(sessions, node) {
            Ok(Some(m)) if m.n == number && m.role == role => {}
            _ => break Some(t!("차례의 역할 기록이 맞지 않아 멈췄습니다.").into()),
        }
        let st = &s.stages[at];
        let fix = s.fix.as_ref().filter(|(m, _)| *m == at).map(|f| &f.1);
        let ask = s.ask.as_ref().filter(|(m, _)| *m == at).map(|a| &a.1);
        let own = ask.is_some();
        let message = if st.turns == 0 {
            full_message(l, repo, &card, &s, at)
        } else if let Some(text) = ask {
            revise_message(l, repo, &s, at, text)
        } else if asked_again {
            verdict_again(l)
        } else if let Some(f) = fix {
            fix_message(l, f)
        } else if st.redo && !st.check {
            redo_message(l, repo, &s, at)
        } else if resume && !st.redo {
            resume_message(l, st.check)
        } else {
            recheck_message(l, repo, &s, at)
        };
        resume = false;
        s.stages[at].state = "run".into();
        save(sessions, repo, number, &s)?;
        stage(at, node);
        take(&REFUSED, &node);
        let opts = TurnOptions {
            max_budget_cents: budget,
            ..TurnOptions::default()
        };
        let report = match send(node, &message, &opts) {
            Ok(r) => r,
            Err(e) => break Some(e),
        };
        s.turns += 1;
        s.cost += report.cost_usd.unwrap_or(0.0);
        s.stages[at].turns += 1;
        s.stages[at].redo = false;
        let files = changed(sessions, report.ledger_id);
        for f in files {
            if !s.stages[at].files.contains(&f) && s.stages[at].files.len() < FILES_MAX {
                s.stages[at].files.push(f);
            }
        }
        if has(&STOPPING, &k) {
            break Some(t!("멈춤을 눌렀습니다.").into());
        }
        if report.is_error || report.outcome != "completed" {
            break Some(t!(
                "차례가 끝까지 가지 못했습니다({outcome}): {text}",
                outcome = clean(&report.outcome, 40),
                text = clean(&report.text, 200)
            ));
        }
        keep(&mut s.stages[at].said, &report.text);
        if own {
            s.asked = s.ask.take().map(|a| a.1).unwrap_or_default();
        }
        if take(&REFUSED, &node) {
            if !s.stages[at].check {
                s.stages[at].handover = handover(&report.text);
            }
            break Some(refused_line());
        }
        if !s.stages[at].check {
            s.stages[at].handover = handover(&report.text);
            if let Some(q) = question(&report.text) {
                s.asks = true;
                break Some(asked_line(&q));
            }
            s.stages[at].state = "done".into();
            if s.fix.as_ref().is_some_and(|(m, _)| *m == at) {
                s.fix = None;
                s.at = s
                    .stages
                    .iter()
                    .enumerate()
                    .skip(at + 1)
                    .find(|(_, st)| st.check)
                    .map_or(at + 1, |(i, _)| i);
            } else {
                s.at = at + 1;
            }
        } else {
            let Some(v) = verdict(&report.text) else {
                if !asked_again {
                    asked_again = true;
                    continue;
                }
                break Some(t!("보는 사람의 판정을 읽지 못했습니다.").into());
            };
            asked_again = false;
            if let Some(w) = judge(&mut s, at, v) {
                break Some(w);
            }
        }
        save(sessions, repo, number, &s)?;
    };
    match why {
        Some(why) => {
            if let Some(st) = s.stages.get_mut(s.at) {
                st.state = "paused".into();
            }
            s.status = "paused".into();
            s.why = why.clone();
            save(sessions, repo, number, &s)?;
            note(
                sessions,
                number,
                &t_in!(l, "나눠 맡긴 일이 멈췄다: {why}", why = clean(&why, 300)),
                t_in!(l, "차례 멈춤"),
            );
        }
        None => {
            s.status = "done".into();
            s.why = summary(repo, &s, l);
            save(sessions, repo, number, &s)?;
            let checker = s
                .stages
                .iter()
                .rev()
                .find(|st| st.check)
                .and_then(|st| st.node);
            let said = format!(
                "{} {}",
                s.why,
                t_in!(l, "비용 ${cost}.", cost = format!("{:.2}", s.cost))
            );
            if let Some(left) = finish(sessions, repo, number, &said, &s.met, checker) {
                s.why = format!("{} {left}", s.why);
                save(sessions, repo, number, &s)?;
            }
        }
    }
    Ok(())
}

fn judge(s: &mut Saved, at: usize, v: Verdict) -> Option<String> {
    s.stages[at].handover = clean(&v.fix.join("\n"), PASS_MAX);
    s.unchecked = v.unchecked.clone();
    s.stages[at].verdict = Some(v.clone());
    if v.pass {
        s.met.extend(v.met.iter().copied());
        s.stages[at].handover = String::new();
        s.stages[at].state = "done".into();
        s.at = at + 1;
        return None;
    }
    let maker = s.stages[..at].iter().rposition(|st| !st.check);
    let left = if v.fix.is_empty() {
        t!("통과하지 않았는데 고칠 점이 없습니다.").to_string()
    } else {
        v.fix.join(" / ")
    };
    match maker {
        Some(m) if s.stages[at].returns < RETURNS_MAX && !v.fix.is_empty() => {
            s.stages[at].returns += 1;
            s.stages[at].state = "wait".into();
            s.stages[m].state = "wait".into();
            s.fix = Some((m, v.fix));
            s.at = m;
            None
        }
        _ => {
            s.stages[at].over = true;
            Some(t!(
                "보는 사람이 남은 고칠 점을 냈습니다: {left} 이대로 두려면 이어서를 누르십시오.",
                left = clean(&left, 600)
            ))
        }
    }
}

fn accept(s: &mut Saved) {
    let at = s.at;
    let Some(st) = s.stages.get_mut(at) else {
        return;
    };
    if st.over && !st.answered {
        st.state = "done".into();
        s.at = at + 1;
        s.fix = None;
        return;
    }
    if !std::mem::take(&mut st.answered) {
        return;
    }
    st.over = false;
    if !st.check {
        st.state = "done".into();
        if s.fix.take().is_some()
            && let Some(i) = s.stages.iter().skip(at + 1).position(|st| st.check)
        {
            s.at = at + 1 + i;
        } else {
            s.at = at + 1;
        }
    } else if let Some(v) = st.verdict.take() {
        let _ = judge(s, at, v);
    }
}

fn changed(sessions: &Sessions, ledger: Option<i64>) -> Vec<String> {
    let entry = ledger.and_then(|id| sessions.store().ledger_entry(id).ok().flatten());
    entry
        .map(|e| {
            e.files
                .iter()
                .map(|f| clean(&f.path, 120))
                .filter(|f| !f.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn finish(
    sessions: &Sessions,
    repo: &Path,
    number: u32,
    said: &str,
    met: &[usize],
    checker: Option<i64>,
) -> Option<String> {
    let l = lang::repo(repo);
    note(
        sessions,
        number,
        &t_in!(l, "나눠 맡긴 일이 끝났다. {said}", said = said),
        t_in!(l, "차례 끝"),
    );
    if let Ok(card) = crate::cards::card(sessions, number) {
        let _g = crate::cards::board_lock();
        if let Ok((board, today)) = crate::cards::open(sessions) {
            for (i, c) in card.conditions.iter().enumerate() {
                if !c.checked && met.contains(&(i + 1)) {
                    let _ = board.check_as(number, i + 1, true, &today, checker);
                }
            }
        }
    }
    for to in ["진행", "검토"] {
        let _ = crate::cards::handle(
            &Request::CardMove {
                number,
                to: to.into(),
                by: None,
                reason: None,
                waiting: None,
            },
            sessions,
        );
    }
    let card = crate::cards::card(sessions, number).ok()?;
    let left = card.conditions.iter().filter(|c| !c.checked).count();
    (left > 0).then(|| {
        t_in!(
            l,
            "완료 조건 {n}개는 보는 사람이 확인하지 못했습니다. 직접 보고 체크하십시오.",
            n = left
        )
    })
}
