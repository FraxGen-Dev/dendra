use std::collections::HashSet;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use dendra_core::adapter::TurnOptions;
use dendra_core::board::Card;
use dendra_core::law::{self, NodeLaw, Role};
use dendra_core::proto::split::{SplitOp, Stage, View};
use dendra_core::proto::{Response, TurnReport};
use dendra_core::t;
use serde::{Deserialize, Serialize};

use crate::session::{RunBy, Sessions};

mod known;
pub(crate) mod marks;
mod run;
mod text;

use run::{divide, go};
use text::{asks_only, clean, handover, question, verdict};
use text::{name_of, team, write_steps};

const STAGES_MAX: usize = 6;
const RETURNS_MAX: u32 = 2;
const FIX_MAX: usize = 8;
const PASS_MAX: usize = 1500;
const SAID_MAX: usize = 6000;
const SAID_ALL: usize = 9000;
const LOOKED_MAX: usize = 3000;
const ASK_MAX: usize = 8000;
const FILES_MAX: usize = 30;

pub(crate) enum Event {
    Stage(usize, i64),
    Turn(i64, crate::session::Progress),
}

pub(crate) type Ask<'a> = dyn Fn(i64, &str, &TurnOptions) -> Result<TurnReport, String> + 'a;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Step {
    role: String,
    check: bool,
    what: String,
    give: String,
    /// `wait`, `run`, `done`, `paused`.
    state: String,
    node: Option<i64>,
    returns: u32,
    turns: u32,
    handover: String,
    #[serde(default)]
    said: Vec<String>,
    files: Vec<String>,
    answered: bool,
    over: bool,
    verdict: Option<Verdict>,
    #[serde(default)]
    redo: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Saved {
    stages: Vec<Step>,
    at: usize,
    /// `ready`, `running`, `paused`, `done`, `solo`.
    status: String,
    why: String,
    cost: f64,
    turns: u32,
    fix: Option<(usize, Vec<String>)>,
    unchecked: String,
    #[serde(default)]
    met: Vec<usize>,
    solo: Option<String>,
    #[serde(default)]
    plan: Option<i64>,
    #[serde(default)]
    ask: Option<(usize, String)>,
    #[serde(default)]
    asked: String,
    #[serde(default)]
    asks: bool,
    #[serde(default)]
    goes: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Verdict {
    pub pass: bool,
    #[serde(default)]
    pub fix: Vec<String>,
    #[serde(default)]
    pub unchecked: String,
    #[serde(default)]
    pub met: Vec<usize>,
}

#[derive(Serialize, Deserialize)]
struct Mark {
    n: u32,
    role: String,
    #[serde(default)]
    check: bool,
}

static ACTIVE: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static STOPPING: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static REFUSED: Mutex<Option<HashSet<i64>>> = Mutex::new(None);

fn set<T>(m: &Mutex<Option<HashSet<T>>>) -> MutexGuard<'_, Option<HashSet<T>>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn has(m: &Mutex<Option<HashSet<String>>>, key: &str) -> bool {
    set(m).as_ref().is_some_and(|s| s.contains(key))
}

fn put<T: std::hash::Hash + Eq>(m: &Mutex<Option<HashSet<T>>>, v: T) -> bool {
    set(m).get_or_insert_with(HashSet::new).insert(v)
}

fn take<T, Q>(m: &Mutex<Option<HashSet<T>>>, v: &Q) -> bool
where
    T: std::hash::Hash + Eq + std::borrow::Borrow<Q>,
    Q: std::hash::Hash + Eq + ?Sized,
{
    set(m).as_mut().is_some_and(|s| s.remove(v))
}

struct Running(String);

impl Drop for Running {
    fn drop(&mut self) {
        take(&ACTIVE, self.0.as_str());
        take(&STOPPING, self.0.as_str());
    }
}

pub(crate) fn refused(node: i64) {
    put(&REFUSED, node);
}

fn off_key(repo: &Path) -> String {
    format!("split_off:{}", repo.display())
}

pub(crate) fn enabled(sessions: &Sessions, repo: &Path) -> bool {
    !matches!(sessions.store().setting(&off_key(repo)), Ok(Some(v)) if v == "1")
}

pub(crate) fn set_enabled(sessions: &Sessions, repo: &Path, on: bool) -> Result<(), String> {
    sessions
        .store()
        .set_setting(&off_key(repo), if on { "0" } else { "1" })
}

fn repo_of(sessions: &Sessions) -> Result<std::path::PathBuf, String> {
    sessions.knowledge_repo()?.ok_or_else(|| {
        t!("연결한 회사 지식 저장소가 없습니다. `dndr connect <경로>`로 연결하십시오.").into()
    })
}

fn key(repo: &Path, number: u32) -> String {
    format!("split:{}:{number}", repo.display())
}

pub(crate) fn quiet_key(node: i64) -> String {
    format!("quiet_node:{node}")
}

fn node_key(node: i64) -> String {
    format!("split_node:{node}")
}

fn load(sessions: &Sessions, repo: &Path, number: u32) -> Option<Saved> {
    let text = sessions.store().setting(&key(repo, number)).ok()??;
    serde_json::from_str(&text).ok()
}

fn save(sessions: &Sessions, repo: &Path, number: u32, s: &Saved) -> Result<(), String> {
    let text = serde_json::to_string(s).map_err(|e| e.to_string())?;
    sessions.store().set_setting(&key(repo, number), &text)
}

fn mark_of(sessions: &Sessions, node: i64) -> Result<Option<Mark>, String> {
    let Some(v) = sessions.store().setting(&node_key(node))? else {
        return Ok(None);
    };
    serde_json::from_str(&v)
        .map(Some)
        .map_err(|e| e.to_string())
}

pub(crate) fn law_of(sessions: &Sessions, node: i64, repo: &Path) -> Option<NodeLaw> {
    let lineage = crate::cards::lineage(sessions, node).unwrap_or_else(|_| vec![node]);
    for n in lineage {
        match mark_of(sessions, n) {
            Ok(None) => {}
            Err(e) => return Some(NodeLaw::closed(&t!("설정을 읽지 못함: {e}", e = e))),
            Ok(Some(m)) => {
                let mut law = role_of(repo, &m.role)
                    .and_then(|r| NodeLaw::of(repo, std::slice::from_ref(&r.name)))
                    .unwrap_or_else(|| NodeLaw::closed(&gone(&m.role)));
                if m.check {
                    law.grants.write = false;
                }
                return Some(law);
            }
        }
    }
    None
}

pub(crate) fn holds(sessions: &Sessions, node: i64) -> bool {
    let lineage = crate::cards::lineage(sessions, node).unwrap_or_else(|_| vec![node]);
    for n in lineage {
        match mark_of(sessions, n) {
            Ok(None) => {}
            Err(_) => return true,
            Ok(Some(m)) => {
                let Ok(repo) = repo_of(sessions) else {
                    return true;
                };
                return load(sessions, &repo, m.n).is_some_and(|s| s.status != "done");
            }
        }
    }
    false
}

fn gone(dir: &str) -> String {
    t!("차례의 역할 {role}이(가) 없어졌습니다.", role = dir)
}

fn role_of(repo: &Path, dir: &str) -> Option<Role> {
    law::role_dirs(repo).iter().find(|d| *d == dir)?;
    let r = law::role_in_dir(repo, dir);
    r.file.is_some().then_some(r)
}

fn view(sessions: &Sessions, repo: &Path, number: u32) -> View {
    let roles = team(repo);
    let mut v = View {
        on: enabled(sessions, repo),
        can_ask: roles.len() >= 2,
        number,
        status: "none".into(),
        roles: roles
            .iter()
            .map(|(d, r)| (d.clone(), r.shown().to_string()))
            .collect(),
        ..View::default()
    };
    let Some(mut s) = load(sessions, repo, number) else {
        v.quick = crate::cards::card(sessions, number).is_ok_and(|c| {
            c.conditions.is_empty() && c.todo.trim().is_empty() && asks_only(&c.title)
        });
        return v;
    };
    if s.status == "running" && !has(&ACTIVE, &key(repo, number)) {
        s.status = "paused".into();
        s.why = t!("Dendra가 다시 켜져 멈췄습니다. 이어서를 누르십시오.").into();
        if let Some(st) = s.stages.get_mut(s.at) {
            st.state = "paused".into();
        }
    }
    v.goes = s.goes && s.status == "paused";
    v.status = s.status;
    v.why = s.why;
    v.cost_usd = s.cost;
    v.plan_node = s.plan;
    v.solo = s.solo.map(|d| name_of(repo, &d));
    v.stages = s
        .stages
        .into_iter()
        .map(|st| Stage {
            name: name_of(repo, &st.role),
            role: st.role,
            check: st.check,
            what: st.what,
            state: st.state,
            node: st.node,
            returns: st.returns,
        })
        .collect();
    if v.status == "done" {
        v.stale = crate::cards::stale_chats(sessions, number);
    }
    v
}

pub(crate) fn stopped(sessions: &Sessions, repo: &Path) -> Vec<dendra_core::proto::team::Stopped> {
    let Ok((board, _)) = crate::cards::open(sessions) else {
        return Vec::new();
    };
    let Ok((cards, _)) = board.list() else {
        return Vec::new();
    };
    cards
        .iter()
        .filter(|c| !c.state.is_some_and(dendra_core::board::State::is_closed))
        .filter(|c| load(sessions, repo, c.number).is_some())
        .filter_map(|c| {
            let v = view(sessions, repo, c.number);
            (v.status == "paused").then(|| dendra_core::proto::team::Stopped {
                number: c.number,
                title: c.title.clone(),
                why: v.why,
            })
        })
        .collect()
}

pub(crate) fn handle(sessions: &Sessions, op: &SplitOp) -> Response {
    if matches!(op, SplitOp::Marks) {
        return Response::SplitMarks {
            marks: Box::new(marks::marks(sessions)),
        };
    }
    let r = (|| -> Result<View, String> {
        let repo = repo_of(sessions)?;
        match op {
            SplitOp::Show { number } => Ok(view(sessions, &repo, *number)),
            SplitOp::Edit {
                number,
                index,
                role,
                remove,
            } => edit(sessions, &repo, *number, *index, role.as_deref(), *remove),
            SplitOp::Stop { number } => {
                stop(sessions, &repo, *number);
                Ok(view(sessions, &repo, *number))
            }
            SplitOp::Revise { number, to, text } => revise(sessions, &repo, *number, *to, text),
            SplitOp::Marks => Err(t!("나눠 맡기기는 웹 화면에서 시작하십시오.").into()),
            SplitOp::Run { .. } => Err(t!("나눠 맡기기는 웹 화면에서 시작하십시오.").into()),
        }
    })();
    match r {
        Ok(view) => Response::Split {
            view: Box::new(view),
        },
        Err(message) => Response::Error { message },
    }
}

fn edit(
    sessions: &Sessions,
    repo: &Path,
    number: u32,
    index: usize,
    role: Option<&str>,
    remove: bool,
) -> Result<View, String> {
    let k = key(repo, number);
    let mut s = load(sessions, repo, number)
        .filter(|s| s.status == "ready" && !has(&ACTIVE, &k) && index < s.stages.len())
        .ok_or_else(|| String::from(t!("시작 전의 차례만 고칩니다.")))?;
    if remove {
        s.stages.remove(index);
    } else if let Some(dir) = role {
        let roles = team(repo);
        let (_, r) = roles
            .iter()
            .find(|(d, _)| d == dir)
            .ok_or_else(|| t!("팀에 없는 역할입니다: {role}", role = clean(dir, 40)))?;
        if !s.stages[index].check && !r.parsed.grants.write {
            return Err(t!(
                "만드는 차례의 역할에 파일 쓰기 권한이 없습니다: {role}",
                role = r.shown()
            ));
        }
        s.stages[index].role = dir.to_string();
    }
    if s.stages.is_empty() {
        sessions.store().set_setting(&k, "")?;
    } else {
        save(sessions, repo, number, &s)?;
    }
    write_steps(sessions, repo, number, &s);
    Ok(view(sessions, repo, number))
}

fn revise(
    sessions: &Sessions,
    repo: &Path,
    number: u32,
    to: usize,
    text: &str,
) -> Result<View, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(t!("고칠 것을 적으십시오.").into());
    }
    open_card(sessions, number)?;
    let mut s = load(sessions, repo, number)
        .filter(|s| s.status == "done" && !has(&ACTIVE, &key(repo, number)))
        .ok_or_else(|| String::from(t!("다 끝난 일만 고쳐 달라고 할 수 있습니다.")))?;
    if !s
        .stages
        .get(to)
        .is_some_and(|st| !st.check && st.node.is_some())
    {
        return Err(t!("만든 사람을 고르십시오.").into());
    }
    s.ask = Some((to, text.chars().take(ASK_MAX).collect()));
    s.at = to;
    s.fix = None;
    s.met.clear();
    s.unchecked.clear();
    s.stages[to].state = "paused".into();
    s.stages[to].answered = false;
    redo_from(&mut s, to + 1);
    s.status = "paused".into();
    s.why = t!("고쳐 달라는 말을 받았습니다. 이어서를 누르면 시작합니다.").into();
    save(sessions, repo, number, &s)?;
    Ok(view(sessions, repo, number))
}

fn redo_from(s: &mut Saved, from: usize) {
    for later in &mut s.stages[from..] {
        later.state = "wait".into();
        later.answered = false;
        later.over = false;
        later.returns = 0;
        later.verdict = None;
        later.redo = later.turns > 0;
    }
}

fn stop(sessions: &Sessions, repo: &Path, number: u32) {
    let k = key(repo, number);
    if !has(&ACTIVE, &k) {
        return;
    }
    put(&STOPPING, k);
    let node = load(sessions, repo, number).and_then(|s| s.stages.get(s.at).and_then(|st| st.node));
    if let Some(n) = node {
        let _ = sessions.interrupt(n);
    }
}

pub(crate) fn ever(sessions: &Sessions, repo: &Path, number: u32) -> bool {
    load(sessions, repo, number).is_some_and(|s| s.status != "solo" && !s.stages.is_empty())
}

pub(crate) fn paused(sessions: &Sessions, number: u32) -> bool {
    repo_of(sessions).is_ok_and(|repo| {
        load(sessions, &repo, number).is_some_and(|s| {
            s.status == "paused" || (s.status == "running" && !has(&ACTIVE, &key(&repo, number)))
        })
    })
}

pub(crate) fn finished(sessions: &Sessions, number: u32) -> bool {
    repo_of(sessions)
        .is_ok_and(|repo| load(sessions, &repo, number).is_some_and(|s| s.status == "done"))
}

pub(crate) fn closed(sessions: &Sessions, number: u32) {
    if let Ok(repo) = repo_of(sessions) {
        stop(sessions, &repo, number);
    }
}

pub(crate) fn after_person_turn(sessions: &Sessions, node: i64, answer: &str, changed: bool) {
    let Ok(Some(mark)) = mark_of(sessions, node) else {
        return;
    };
    let Ok(repo) = repo_of(sessions) else {
        return;
    };
    let Some(mut s) = load(sessions, &repo, mark.n) else {
        return;
    };
    if has(&ACTIVE, &key(&repo, mark.n)) {
        return;
    }
    let Some(at) = s.stages.iter().position(|st| st.node == Some(node)) else {
        return;
    };
    let refused = take(&REFUSED, &node);
    let asked = question(answer);
    let passed = text::block(answer, "dendra-pass").is_some();
    let finished = passed && asked.is_none();
    let past = at < s.at || s.status == "done";
    let st = &mut s.stages[at];
    st.turns += 1;
    if st.check {
        text::keep(&mut st.said, answer);
        if past {
            let _ = save(sessions, &repo, mark.n, &s);
            return;
        }
        st.answered = true;
        st.verdict = verdict(answer);
        let _ = save(sessions, &repo, mark.n, &s);
        return;
    }
    if past && !(passed && changed) {
        return;
    }
    if at > s.at {
        return;
    }
    st.handover = handover(answer);
    text::keep(&mut st.said, answer);
    st.answered = finished;
    if past {
        st.state = "paused".into();
        s.at = at;
        s.fix = None;
        s.met.clear();
        redo_from(&mut s, at + 1);
    }
    s.goes =
        std::mem::replace(&mut s.asks, asked.is_some()) && !past && asked.is_none() && !refused;
    s.status = "paused".into();
    s.why = if let Some(q) = asked {
        asked_line(&q)
    } else if finished && refused {
        t!("허락하지 않은 일이 있었습니다. 대화를 보고, 이대로 다음 차례로 가려면 이어서를 누르십시오.").into()
    } else if refused {
        refused_line()
    } else if finished {
        t!("답을 받았습니다. 이어서를 누르면 다음 차례가 이 결과로 합니다.").into()
    } else {
        t!("이 차례의 일이 아직 끝나지 않았습니다. 이어서를 누르면 마저 합니다.").into()
    };
    let _ = save(sessions, &repo, mark.n, &s);
}

fn asked_line(q: &str) -> String {
    t!(
        "사람에게 물었습니다: {q} 그 대화에 답하면 이어 갑니다.",
        q = q
    )
}

fn refused_line() -> String {
    t!("허락하지 않은 일이 있어 멈췄습니다. 대화를 보고 이어서를 누르십시오.").into()
}

pub(crate) fn by(number: u32) -> RunBy {
    RunBy {
        cause_ref: Some(t!("나눠 맡긴 일(카드 {no})", no = format!("{number:03}"))),
        ..RunBy::person()
    }
}

pub(crate) fn run(
    sessions: &Sessions,
    number: u32,
    plan: bool,
    send: &Ask<'_>,
    stage: &dyn Fn(usize, i64),
) -> Result<View, String> {
    let repo = repo_of(sessions)?;
    crate::board_sync::refuse_provisional(sessions, number)?;
    let k = key(&repo, number);
    if !put(&ACTIVE, k.clone()) {
        return Err(t!("이 카드는 이미 도는 중입니다.").into());
    }
    let _running = Running(k);
    if plan {
        divide(sessions, &repo, number, send)?;
    } else {
        go(sessions, &repo, number, send, stage)?;
    }
    drop(_running);
    Ok(view(sessions, &repo, number))
}

pub(crate) fn go_on(
    sessions: &Sessions,
    number: u32,
    text: &str,
    solo: &Ask<'_>,
    send: &Ask<'_>,
    stage: &dyn Fn(usize, i64),
) -> Result<View, String> {
    let repo = repo_of(sessions)?;
    let now = view(sessions, &repo, number);
    match now.status.as_str() {
        "ready" => run(sessions, number, false, send, stage),
        "solo" => {
            open_card(sessions, number)?;
            let node = crate::cards::ensure_card_session(sessions, number)?;
            solo(node.id, text, &TurnOptions::default())?;
            Ok(view(sessions, &repo, number))
        }
        _ => Ok(now),
    }
}

fn open_card(sessions: &Sessions, number: u32) -> Result<Card, String> {
    let card = crate::cards::card(sessions, number)?;
    if card.state.is_none_or(|s| s.is_closed()) {
        return Err(t!("카드가 닫혔거나 상태를 읽지 못해 멈췄습니다.").into());
    }
    Ok(card)
}

#[cfg(test)]
mod quick_tests;
#[cfg(test)]
mod tests;
