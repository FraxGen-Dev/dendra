use dendra_core::adapter::TurnOptions;
use dendra_core::board::{Card, Change};
use dendra_core::ipc;
use dendra_core::proto::hr::HrOp;
use dendra_core::proto::{Request, Response, SessionInfo, TurnReport};
use dendra_core::report::Report;
use dendra_core::store::{LedgerEntry, Node};
use dendra_core::t;

pub trait Api: Send + Sync {
    fn call(&self, req: &Request) -> Result<Response, String>;
}

pub struct PipeApi {
    pipe: String,
}

impl PipeApi {
    pub fn new(pipe: &str) -> Self {
        PipeApi {
            pipe: pipe.to_string(),
        }
    }
}

pub fn not_running(pipe: &str) -> String {
    t!(
        "데몬이 실행 중이 아닙니다 ({pipe}). 화면을 닫고 `dndr`을 다시 실행하면 데몬을 띄웁니다.",
        pipe = pipe
    )
}

impl Api for PipeApi {
    fn call(&self, req: &Request) -> Result<Response, String> {
        match ipc::request(&self.pipe, req) {
            Ok(Response::Error { message }) => Err(message),
            Ok(r) => Ok(r),
            Err(e) if ipc::is_not_running(&e) => Err(not_running(&self.pipe)),
            Err(e) => Err(t!("데몬과 통신할 수 없습니다: {e}", e = e)),
        }
    }
}

fn unexpected(r: Response) -> String {
    t!("예상하지 못한 응답: {r}", r = format!("{r:?}"))
}

fn opt(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

pub fn load_tree(api: &dyn Api) -> Result<(Vec<Node>, Vec<i64>), String> {
    let nodes = match api.call(&Request::NodeList)? {
        Response::Nodes { nodes } => nodes,
        r => return Err(unexpected(r)),
    };
    let running = match api.call(&Request::SessionRunning)? {
        Response::Running { node_ids } => node_ids,
        r => return Err(unexpected(r)),
    };
    Ok((nodes, running))
}

#[derive(Debug, Clone)]
pub struct BoardData {
    pub cards: Vec<Card>,
    pub problems: Vec<String>,
    pub report: Result<Report, String>,
}

pub fn load_board(api: &dyn Api) -> Result<BoardData, String> {
    let (cards, problems) = match api.call(&Request::CardList { state: None })? {
        Response::Cards {
            cards, problems, ..
        } => (cards, problems),
        r => return Err(unexpected(r)),
    };
    Ok(BoardData {
        cards,
        problems,
        report: load_report(api),
    })
}

pub fn load_report(api: &dyn Api) -> Result<Report, String> {
    match api.call(&Request::Report {
        since: None,
        until: None,
        service: None,
    })? {
        Response::Report { report } => Ok(*report),
        r => Err(unexpected(r)),
    }
}

#[derive(Debug, Clone)]
pub struct SessionView {
    pub info: SessionInfo,
    pub last: Option<LedgerEntry>,
}

pub fn load_session(api: &dyn Api, node_id: i64) -> Result<SessionView, String> {
    let info = match api.call(&Request::SessionShow { node_id })? {
        Response::Session { info } => *info,
        r => return Err(unexpected(r)),
    };
    let last = match api.call(&Request::LedgerList {
        node_id: Some(node_id),
        limit: Some(1),
    })? {
        Response::Ledger { entries, .. } => match entries.last() {
            Some(e) => Some(ledger_entry(api, e.id)?),
            None => None,
        },
        r => return Err(unexpected(r)),
    };
    Ok(SessionView { info, last })
}

pub fn ledger_entry(api: &dyn Api, id: i64) -> Result<LedgerEntry, String> {
    match api.call(&Request::LedgerShow { id })? {
        Response::LedgerEntry { entry } => Ok(*entry),
        r => Err(unexpected(r)),
    }
}

fn change(r: Response) -> Result<Change, String> {
    match r {
        Response::CardChange { change } => Ok(*change),
        r => Err(unexpected(r)),
    }
}

pub fn create_card(
    api: &dyn Api,
    title: &str,
    service: &str,
    conditions: &[String],
) -> Result<Change, String> {
    change(api.call(&Request::CardNew {
        title: title.trim().to_string(),
        service: opt(service),
        feature: None,
        role: None,
        conditions: conditions.to_vec(),
        body: None,
        requester: None,
    })?)
}

pub fn move_card(
    api: &dyn Api,
    number: u32,
    to: &str,
    by: &str,
    waiting: &str,
    reason: &str,
) -> Result<Change, String> {
    change(api.call(&Request::CardMove {
        number,
        to: to.to_string(),
        by: opt(by),
        reason: opt(reason),
        waiting: opt(waiting),
    })?)
}

pub fn check(api: &dyn Api, number: u32, index: usize, undo: bool) -> Result<Change, String> {
    change(api.call(&Request::CardCheck {
        number,
        index,
        undo,
        seen: None,
        by: None,
    })?)
}

pub fn open_session(api: &dyn Api, number: u32) -> Result<(Node, Change), String> {
    match api.call(&Request::CardSession { number, cwd: None })? {
        Response::CardSession { node, change } => Ok((*node, *change)),
        r => Err(unexpected(r)),
    }
}

pub fn send(
    api: &dyn Api,
    node_id: i64,
    message: &str,
    options: &TurnOptions,
) -> Result<(TurnReport, Option<LedgerEntry>), String> {
    let report = match api.call(&Request::SessionSend {
        node_id,
        message: message.to_string(),
        options: options.clone(),
    })? {
        Response::Turn { report } => *report,
        r => return Err(unexpected(r)),
    };
    let entry = report.ledger_id.and_then(|id| ledger_entry(api, id).ok());
    Ok((report, entry))
}

pub fn hr(api: &dyn Api, op: HrOp) -> Result<(bool, String), String> {
    match api.call(&Request::Hr { op })? {
        Response::Knowledge {
            hr: Some(text),
            stale,
            ..
        } => Ok((stale, text)),
        r => Err(unexpected(r)),
    }
}

pub fn interrupt(api: &dyn Api, node_id: i64) -> Result<(), String> {
    match api.call(&Request::SessionInterrupt { node_id })? {
        Response::Ok => Ok(()),
        r => Err(unexpected(r)),
    }
}

pub fn change_summary(c: &Change) -> (String, bool) {
    let mut s = c.action.clone();
    if let Some(h) = &c.commit {
        s.push_str(&t!(" (커밋 {h})", h = h));
    }
    for n in &c.notices {
        s.push_str(&format!(" {n}"));
    }
    match &c.commit_error {
        Some(e) => (
            t!(
                "{s} 카드 파일은 바꿨지만 지식 저장소에 커밋하지 못했습니다: {e} 바뀐 파일은 그대로 있습니다.",
                s = s,
                e = e
            ),
            true,
        ),
        None => (s, false),
    }
}

// ---------------------------------------------------------------------------------------------

pub fn knowledge(api: &dyn Api) -> Result<Option<String>, String> {
    match api.call(&Request::KnowledgeShow)? {
        Response::Knowledge { path, .. } => Ok(path),
        r => Err(unexpected(r)),
    }
}

pub enum Connected {
    Done(String),
    Ask(String),
}

pub fn connect_ask(path: &str) -> String {
    t!(
        "Dendra로 만든 저장소가 아닙니다: {path}. 연결하면 카드를 이 저장소의 board/cards/에 커밋합니다. 회사 지식과 역할 파일은 없습니다.",
        path = path
    )
}

pub fn connect(
    api: &dyn Api,
    path: &str,
    hr_plan: Option<&str>,
    anyway: bool,
) -> Result<Connected, String> {
    let p = std::path::absolute(path.trim())
        .map_err(|e| t!("경로를 해석할 수 없습니다: {path}: {e}", path = path, e = e))?;
    let path = p.to_str().ok_or(t!("경로가 UTF-8이 아닙니다"))?.to_string();
    let hr_plan = hr_plan.map(str::to_string);
    let req = Request::KnowledgeConnect {
        path,
        hr_plan,
        anyway,
    };
    match api.call(&req)? {
        Response::Knowledge { path: Some(p), .. } => Ok(Connected::Done(p)),
        Response::ConnectAsk { path } => Ok(Connected::Ask(path)),
        r => Err(unexpected(r)),
    }
}

pub fn service_add(api: &dyn Api, name: &str, repo: &str) -> Result<Vec<String>, String> {
    match api.call(&Request::ServiceAdd {
        name: name.to_string(),
        repo: repo.to_string(),
    })? {
        Response::Services { services, notices } => {
            let mut out: Vec<String> = services
                .iter()
                .map(|s| {
                    t!(
                        "서비스 {name}의 코드 저장소를 이었습니다: {repo}",
                        name = s.name,
                        repo = s.repo
                    )
                })
                .collect();
            out.extend(notices);
            Ok(out)
        }
        r => Err(unexpected(r)),
    }
}

fn add_services(api: &dyn Api, repos: &[(String, String)], lines: &mut Vec<String>) {
    for (name, path) in repos {
        match service_add(api, name, path) {
            Ok(n) => lines.extend(n),
            Err(e) => lines.push(t!(
                "서비스 {name}의 저장소를 잇지 못했습니다: {e} 나중에 `dndr svc add {name} <폴더>`로 잇습니다.",
                name = name,
                e = e
            )),
        }
    }
}

pub fn onboard_create(
    api: &dyn Api,
    spec: &crate::onboard::spec::Spec,
    answers: &crate::onboard::flow::Answers,
    repo: &str,
) -> Result<Vec<String>, String> {
    onboard_create_as(api, spec, answers, repo, None)
}

pub fn onboard_create_as(
    api: &dyn Api,
    spec: &crate::onboard::spec::Spec,
    answers: &crate::onboard::flow::Answers,
    repo: &str,
    who: Option<&crate::onboard::repo::Who>,
) -> Result<Vec<String>, String> {
    use crate::onboard::{flow, repo as r};
    let path = std::path::absolute(repo.trim())
        .map_err(|e| t!("경로를 해석할 수 없습니다: {path}: {e}", path = repo, e = e))?;
    let today = dendra_core::clock::local_today()?;
    let created = r::create_as(spec, answers, &path, &today, who)?;
    let shown = created.repo.display().to_string();
    let mut lines = vec![t!(
        "지식 저장소를 만들었습니다: {shown} (첫 커밋 {commit}, 뼈대 {skeleton}판)",
        shown = shown,
        commit = created.commit,
        skeleton = spec.skeleton
    )];
    match connect(api, &shown, Some(&created.commit), true) {
        Ok(Connected::Done(p) | Connected::Ask(p)) => {
            lines.push(t!("Dendra에 연결했습니다: {p}", p = p))
        }
        Err(e) => {
            return Err(t!(
                "지식 저장소는 만들었지만({shown}, 커밋 {commit}) 연결하지 못했습니다: {e} \
                 데몬을 확인한 뒤 `dndr connect \"{shown}\"`로 연결하십시오.",
                shown = shown,
                commit = created.commit,
                e = e
            ));
        }
    }
    add_services(api, &created.service_repos, &mut lines);
    lines.extend(created.notes);
    let (und, est) = flow::summary(spec, answers);
    if !und.is_empty() {
        lines.push(t!(
            "아직 답하지 않아 미정으로 둔 칸 {n}개는 질문함에 있습니다(웹 화면의 질문함, `dndr ask`). 그 칸에 기대는 일만 멈춥니다.",
            n = und.len()
        ));
    }
    if !est.is_empty() {
        lines.push(t!(
            "짐작해 채우고 (추정)을 붙인 칸 {n}개도 질문함에서 확인합니다.",
            n = est.len()
        ));
    }
    lines.push(
        t!("다음: `dndr`로 화면을 열고 첫 카드를 만드십시오. 남은 질문은 일하는 동안 하나씩 나오고, 에이전트도 관련 있을 때 묻습니다.")
            .into(),
    );
    Ok(lines)
}

pub fn onboard_resume(
    api: &dyn Api,
    spec: &crate::onboard::spec::Spec,
    start: &crate::onboard::repo::ResumeStart,
    answers: &crate::onboard::flow::Answers,
) -> Result<Vec<String>, String> {
    let today = dendra_core::clock::local_today()?;
    let done = crate::onboard::repo::resume_finish(spec, start, answers, &today)?;
    let mut lines = Vec::new();
    match &done.commit {
        Some(c) => lines.push(t!(
            "빈칸을 채워 파일 {n}개를 커밋했습니다(커밋 {c}): {files}",
            n = done.changed.len(),
            c = c,
            files = done.changed.join(", ")
        )),
        None => lines.push(t!("바뀐 칸이 없어 커밋하지 않았습니다.").into()),
    }
    lines.extend(done.kept);
    add_services(api, &done.service_repos, &mut lines);
    if !start.filled_by_hand.is_empty() {
        lines.push(t!(
            "미정이었지만 손으로 채워 묻지 않은 칸: {fields}",
            fields = start.filled_by_hand.join(", ")
        ));
    }
    let (und, _) = crate::onboard::flow::summary(spec, answers);
    let und: Vec<String> = und
        .into_iter()
        .filter(|u| !start.filled_by_hand.contains(u))
        .collect();
    if !und.is_empty() {
        lines.push(t!(
            "아직 미정인 칸 {n}개: {fields}",
            n = und.len(),
            fields = und.join(", ")
        ));
    }
    Ok(lines)
}
