use std::path::{Path, PathBuf};
use std::sync::Mutex;

use dendra_core::proto::ask::{AskOp, AskView};
use dendra_core::proto::{Request, Response};
use dendra_core::{t, t_in};
use dendra_daemon::{ChainOp, OnboardOp, Onboarding};
use serde_json::{Value, json};

use super::flow::{Entry, Flow, Reply, Step, Val};
use super::repo::{self, Who};
use super::spec::{Form, Spec};
use crate::ui::action::{self, Api};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Start,
    Ask,
    Location,
    Confirm,
}

struct St {
    rev: u64,
    stage: Stage,
    flow: Flow<'static>,
    step: Option<Step>,
    location: Option<PathBuf>,
    who: Option<Who>,
    error: Option<String>,
    error_field: Option<&'static str>,
}

pub struct WebOnboard {
    fixed: Option<&'static Spec>,
    st: Mutex<St>,
    identity_known: fn() -> bool,
    data: Option<PathBuf>,
    qlock: Mutex<()>,
}

impl WebOnboard {
    pub fn new() -> Result<WebOnboard, String> {
        let mut o = WebOnboard::with(super::spec_static()?, git_identity_known);
        o.fixed = None;
        Ok(o)
    }

    pub fn with(spec: &'static Spec, identity_known: fn() -> bool) -> WebOnboard {
        WebOnboard {
            fixed: Some(spec),
            st: Mutex::new(St {
                rev: 1,
                stage: Stage::Start,
                flow: Flow::first(spec),
                step: None,
                location: None,
                who: None,
                error: None,
                error_field: None,
            }),
            identity_known,
            data: None,
            qlock: Mutex::new(()),
        }
    }

    fn spec(&self) -> &'static Spec {
        self.fixed.unwrap_or_else(|| {
            super::spec_static_in(dendra_core::lang::ui())
                .or_else(|_| super::spec_static_in(dendra_core::lang::Lang::Ko))
                .expect("실행 파일에 든 한국어 질문 목록")
        })
    }

    fn repo_spec(&self, repo: &std::path::Path) -> &'static Spec {
        self.fixed.unwrap_or_else(|| {
            super::spec_static_in(dendra_core::lang::repo(repo))
                .or_else(|_| super::spec_static_in(dendra_core::lang::Lang::Ko))
                .expect("실행 파일에 든 한국어 질문 목록")
        })
    }

    fn sync(&self, st: &mut St) {
        let spec = self.spec();
        if !std::ptr::eq(st.flow.spec, spec) {
            reset(st, spec);
        }
    }

    pub fn with_data(mut self, data: PathBuf) -> WebOnboard {
        self.data = Some(data);
        self
    }

    fn repo(&self, call: &(dyn Fn(&Request) -> Response + Sync)) -> Result<PathBuf, String> {
        match connected(call)? {
            Some(p) => Ok(PathBuf::from(p)),
            None => Err(t!(
                "연결한 지식 저장소가 없어 질문함이 없습니다. 처음 설정을 먼저 하십시오."
            )
            .into()),
        }
    }

    fn facts(
        &self,
        call: &(dyn Fn(&Request) -> Response + Sync),
        p: &super::chain::Progress,
    ) -> super::chain::Facts {
        use dendra_core::board::State;
        let mut f = std::collections::BTreeMap::new();
        if let Response::Cards { cards, .. } = call(&Request::CardList { state: None }) {
            let n = |s: State| cards.iter().filter(|c| c.state == Some(s)).count() as u64;
            f.insert("cards".to_string(), cards.len() as u64);
            f.insert("cards_done".to_string(), n(State::Done));
            f.insert("cards_review".to_string(), n(State::Review));
        }
        if let Response::Ledger { total, .. } = call(&Request::LedgerList {
            node_id: None,
            limit: Some(1),
        }) {
            f.insert("agent_turns".to_string(), total.max(0) as u64);
        }
        if let Response::Services { services, .. } = call(&Request::ServiceList) {
            f.insert("services".to_string(), services.len() as u64);
        }
        f.insert("visit_days".to_string(), p.visit_days.len() as u64);
        super::chain::Facts(f)
    }
}

fn person(by: Option<&str>, l: dendra_core::lang::Lang) -> String {
    by.map(str::trim)
        .filter(|b| !b.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| t_in!(l, "사람").into())
}

struct Inproc<'a>(&'a (dyn Fn(&Request) -> Response + Sync));

impl Api for Inproc<'_> {
    fn call(&self, req: &Request) -> Result<Response, String> {
        match (self.0)(req) {
            Response::Error { message } => Err(message),
            r => Ok(r),
        }
    }
}

fn connected(call: &(dyn Fn(&Request) -> Response + Sync)) -> Result<Option<String>, String> {
    match call(&Request::KnowledgeShow) {
        Response::Knowledge { path, .. } => Ok(path),
        Response::Error { message } => Err(message),
        r => Err(t!("예상하지 못한 응답: {r}", r = format!("{r:?}"))),
    }
}

pub fn git_identity_known() -> bool {
    use dendra_core::git;
    let dir = std::env::temp_dir();
    ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"].iter().all(|v| {
        git::run(&dir, &["var", v], &git::Opts::new(git::TIMEOUT)).is_ok_and(|o| o.success)
    })
}

impl Onboarding for WebOnboard {
    fn ask(
        &self,
        op: &AskOp,
        call: &(dyn Fn(&Request) -> Response + Sync),
    ) -> Result<AskView, String> {
        use super::qbox;
        let repo = self.repo(call)?;
        let spec = self.repo_spec(&repo);
        let l = dendra_core::lang::repo(&repo);
        let at = dendra_core::clock::utc_now();
        let _g = self.qlock.lock().unwrap_or_else(|e| e.into_inner());
        let done = match op {
            AskOp::List => None,
            AskOp::Answer {
                id,
                value,
                by,
                agent,
            } => Some(qbox::answer(
                spec,
                &repo,
                id,
                value,
                &person(by.as_deref(), l),
                &at,
                *agent,
            )?),
            AskOp::Propose { id, value, by } => Some(qbox::propose(
                spec,
                &repo,
                id,
                value,
                &person(by.as_deref(), l),
                &at,
            )?),
            AskOp::Confirm { no, by } => Some(qbox::confirm(
                spec,
                &repo,
                *no,
                &person(by.as_deref(), l),
                &at,
            )?),
            AskOp::Reject { no, by } => {
                Some(qbox::reject(spec, &repo, *no, &person(by.as_deref(), l))?)
            }
        };
        let mut v = qbox::list(spec, &repo)?;
        if let Some(d) = done {
            v.done = Some(d.message);
            v.commit = d.commit;
            v.notices = d.notices;
        }
        Ok(v)
    }

    fn sensitive(&self, id: &str) -> bool {
        super::qbox::sensitive(self.spec(), id)
    }

    fn chain(&self, call: &(dyn Fn(&Request) -> Response + Sync)) -> Value {
        let Ok(repo) = self.repo(call) else {
            return json!({ "type": "chain" });
        };
        let spec = self.repo_spec(&repo);
        let Ok(view) = super::qbox::list(spec, &repo) else {
            return json!({ "type": "chain" });
        };
        let today = dendra_core::clock::local_today().unwrap_or_default();
        let mut p = self
            .data
            .as_deref()
            .map(super::chain::load)
            .unwrap_or_default();
        if let Some(d) = &self.data
            && super::chain::visit(&mut p, &today)
            && let Err(e) = super::chain::store(d, &p)
        {
            eprintln!("dndr daemon: {}", t!("진행 기록을 적지 못했다: {e}", e = e));
        }
        let facts = self.facts(call, &p);
        super::chain::render(spec, &view, &facts, &p, &today)
    }

    fn chain_act(
        &self,
        op: ChainOp,
        call: &(dyn Fn(&Request) -> Response + Sync),
    ) -> Result<Value, String> {
        let Some(d) = &self.data else {
            return Err(t!("데이터 폴더가 없어 진행 기록을 적지 못합니다.").into());
        };
        let today = dendra_core::clock::local_today()?;
        let spec = match self.repo(call) {
            Ok(repo) => self.repo_spec(&repo),
            Err(_) => self.spec(),
        };
        {
            let _g = self.qlock.lock().unwrap_or_else(|e| e.into_inner());
            let mut p = super::chain::load(d);
            match &op {
                ChainOp::Later { id } => {
                    if !spec.steps.iter().any(|s| s.id == *id) {
                        return Err(t!("없는 묶음입니다: {id}", id = id));
                    }
                    let facts = self.facts(call, &p);
                    super::chain::defer(&mut p, id, &today, &facts);
                }
                ChainOp::Seen { id } => {
                    if !spec.howto.iter().any(|h| h.id == *id) {
                        return Err(t!("없는 쓰는 법입니다: {id}", id = id));
                    }
                    p.seen.insert(id.clone());
                }
                ChainOp::Term { id } => {
                    if !spec.terms.iter().any(|t| t.id == *id) {
                        return Err(t!("없는 낱말입니다: {id}", id = id));
                    }
                    p.terms.insert(id.clone());
                }
            }
            super::chain::store(d, &p)?;
        }
        Ok(self.chain(call))
    }

    fn view(&self, call: &(dyn Fn(&Request) -> Response + Sync)) -> Value {
        let mut st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        self.sync(&mut st);
        match connected(call) {
            Ok(Some(path)) => json!({ "type": "onboard", "stage": "connected", "path": path }),
            Ok(None) => self.render(&st),
            Err(message) => json!({ "type": "error", "message": message }),
        }
    }

    fn act(
        &self,
        op: OnboardOp,
        call: &(dyn Fn(&Request) -> Response + Sync),
    ) -> Result<Value, String> {
        let mut st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        self.sync(&mut st);
        let rev = match &op {
            OnboardOp::Start { rev }
            | OnboardOp::Answer { rev, .. }
            | OnboardOp::Back { rev }
            | OnboardOp::Location { rev, .. }
            | OnboardOp::Create { rev }
            | OnboardOp::Connect { rev, .. }
            | OnboardOp::First { rev, .. }
            | OnboardOp::Reset { rev } => *rev,
        };
        if let Some(p) = connected(call)? {
            return Err(t!(
                "지식 저장소가 이미 연결돼 있습니다: {p}. 처음 설정은 하지 않아도 됩니다.",
                p = p
            ));
        }
        if rev != st.rev {
            return Err(
                t!("다른 창에서 처음 설정이 이미 바뀌었습니다. 화면을 다시 읽으십시오.").into(),
            );
        }
        st.error = None;
        st.error_field = None;
        let api = Inproc(call);
        match op {
            OnboardOp::Reset { .. } => {
                st.flow = Flow::first(self.spec());
                st.step = None;
                st.location = None;
                st.who = None;
                st.stage = Stage::Start;
            }
            OnboardOp::Start { .. } => {
                if st.stage != Stage::Start {
                    return Err(t!("이미 시작했습니다.").into());
                }
                st.flow = Flow::first(self.spec());
                advance(&mut st);
            }
            OnboardOp::Answer {
                entry,
                text,
                picked,
                ..
            } => {
                let Some(step) = st.step.clone().filter(|_| st.stage == Stage::Ask) else {
                    return Err(t!("지금은 답할 질문이 없습니다.").into());
                };
                let reply = reply(&st.flow, &step, entry, text, picked)?;
                match st.flow.answer(&step, reply) {
                    Ok(()) => advance(&mut st),
                    Err(e) => st.error = Some(e),
                }
            }
            OnboardOp::Back { .. } => match st.stage {
                Stage::Confirm => st.stage = Stage::Location,
                Stage::Ask | Stage::Location => {
                    if st.flow.back() {
                        st.step = st.flow.next_step();
                        st.stage = Stage::Ask;
                    } else {
                        st.stage = Stage::Start;
                        st.step = None;
                    }
                }
                Stage::Start => return Err(t!("앞 질문이 없습니다.").into()),
            },
            OnboardOp::Location {
                path, name, email, ..
            } => {
                if st.stage != Stage::Location {
                    return Err(t!("지금은 위치를 고르는 단계가 아닙니다.").into());
                }
                match location(&path).and_then(|p| {
                    let who = if (self.identity_known)() {
                        None
                    } else {
                        Some(who(name.as_deref(), email.as_deref())?)
                    };
                    Ok((p, who))
                }) {
                    Ok((p, who)) => {
                        st.location = Some(p);
                        st.who = who;
                        st.stage = Stage::Confirm;
                    }
                    Err(e) => st.error = Some(e),
                }
            }
            OnboardOp::Create { .. } => {
                let (Stage::Confirm, Some(path)) = (st.stage, st.location.clone()) else {
                    return Err(t!("만들기 전에 위치를 고르십시오.").into());
                };
                let target = path
                    .to_str()
                    .ok_or(t!("경로가 UTF-8이 아닙니다"))?
                    .to_string();
                match action::onboard_create_as(
                    &api,
                    self.spec(),
                    &st.flow.answers,
                    &target,
                    st.who.as_ref(),
                ) {
                    Ok(lines) => {
                        let cards = first_cards(self.spec(), &st.flow);
                        reset(&mut st, self.spec());
                        let mut v = done(lines, true, st.rev);
                        v["first_cards"] = cards;
                        return Ok(v);
                    }
                    Err(e) => {
                        st.stage = Stage::Location;
                        st.error = Some(e);
                    }
                }
            }
            OnboardOp::First {
                company,
                people_mode,
                person,
                work,
                line,
                kinds,
                path,
                name,
                email,
                ..
            } => {
                if !matches!(st.stage, Stage::Start | Stage::Ask) {
                    return Err(t!("지금은 첫 질문을 받는 단계가 아닙니다.").into());
                }
                match self
                    .first(
                        &company,
                        &people_mode,
                        &person,
                        &line,
                        kinds,
                        &path,
                        name,
                        email,
                    )
                    .and_then(|(mut flow, p, who)| {
                        let work = dendra_daemon::duty::input(&work).map_err(|e| ("work", e))?;
                        set_my_duty(&mut flow.answers, work);
                        Ok((flow, p, who))
                    }) {
                    Ok((flow, p, who)) => {
                        let target = p.to_str().ok_or(t!("경로가 UTF-8이 아닙니다"))?.to_string();
                        match action::onboard_create_as(
                            &api,
                            self.spec(),
                            &flow.answers,
                            &target,
                            who.as_ref(),
                        ) {
                            Ok(lines) => {
                                let cards = first_cards(self.spec(), &flow);
                                reset(&mut st, self.spec());
                                let mut v = done(lines, true, st.rev);
                                v["first_cards"] = cards;
                                return Ok(v);
                            }
                            Err(e) => {
                                st.flow = flow;
                                st.stage = Stage::Ask;
                                st.error = Some(e);
                                st.error_field = Some("path");
                            }
                        }
                    }
                    Err((field, e)) => {
                        st.stage = Stage::Ask;
                        st.error = Some(e);
                        st.error_field = Some(field);
                    }
                }
            }
            OnboardOp::Connect { path, anyway, .. } => {
                if path.trim().is_empty() {
                    st.error = Some(t!("지식 저장소 폴더의 경로를 적으십시오.").into());
                    st.error_field = Some("conn");
                } else {
                    match full_path(&path).and_then(|p| {
                        action::connect(
                            &api,
                            p.to_str().ok_or(t!("경로가 UTF-8이 아닙니다"))?,
                            None,
                            anyway,
                        )
                    }) {
                        Ok(action::Connected::Ask(p)) => {
                            st.error = Some(action::connect_ask(&p));
                            st.error_field = Some("conn_ask");
                        }
                        Ok(action::Connected::Done(p)) => {
                            reset(&mut st, self.spec());
                            let lines = vec![t!("Dendra에 연결했습니다: {p}", p = p)];
                            return Ok(done(lines, false, st.rev));
                        }
                        Err(e) => {
                            st.error = Some(e);
                            st.error_field = Some("conn");
                        }
                    }
                }
            }
        }
        st.rev += 1;
        Ok(self.render(&st))
    }
}

fn reset(st: &mut St, spec: &'static Spec) {
    st.rev += 1;
    st.flow = Flow::first(spec);
    st.step = None;
    st.location = None;
    st.who = None;
    st.stage = Stage::Start;
}

fn pattern_of(p: &'static str, hole: &str) -> (&'static str, &'static str) {
    p.split_once(hole).unwrap_or((p, ""))
}

fn done(lines: Vec<String>, created: bool, rev: u64) -> Value {
    let pattern = |p: &'static str| pattern_of(p, "{n}");
    let counts = [
        pattern(t!(
            "아직 답하지 않아 미정으로 둔 칸 {n}개는 질문함에 있습니다(웹 화면의 질문함, `dndr ask`). 그 칸에 기대는 일만 멈춥니다."
        )),
        pattern(t!(
            "짐작해 채우고 (추정)을 붙인 칸 {n}개도 질문함에서 확인합니다."
        )),
    ];
    let connected = pattern_of(t!("Dendra에 연결했습니다: {p}"), "{p}").0;
    let made = pattern_of(
        t!("지식 저장소를 만들었습니다: {shown} (첫 커밋 {commit}, 뼈대 {skeleton}판)"),
        "{shown}",
    )
    .0;
    let path = lines
        .iter()
        .find_map(|l| l.strip_prefix(connected))
        .map(str::to_string);
    let lines: Vec<String> = lines
        .into_iter()
        .filter(|l| path.is_none() || !(l.starts_with(connected) || l.starts_with(made)))
        .filter(|l| !l.starts_with(t!("다음: ")))
        .filter(|l| {
            !counts
                .iter()
                .any(|(a, b)| l.starts_with(a) && l.ends_with(b))
        })
        .collect();
    json!({
        "type": "onboard",
        "stage": "done",
        "rev": rev,
        "created": created,
        "lines": lines,
        "path": path,
        "personal": personal(),
    })
}

pub fn personal() -> &'static str {
    t!(
        "Dendra의 에이전트는 회사 설정만 씁니다. 개인 Claude Code에 쌓아 둔 규칙이나 skill이 있으면 \
         나중에 골라 옮길 수 있습니다. 서두르지 않아도 됩니다. 화면 왼쪽 아래의 내 이름을 누르면 고르는 곳이 열립니다."
    )
}

fn advance(st: &mut St) {
    st.step = st.flow.next_step();
    st.stage = if st.step.is_some() {
        Stage::Ask
    } else {
        Stage::Location
    };
}

fn reply(
    flow: &Flow,
    step: &Step,
    entry: Option<usize>,
    text: Option<String>,
    picked: Vec<String>,
) -> Result<Reply, String> {
    let form = match step {
        Step::Ask(at) => Some(flow.question(*at).form),
        Step::More(_) => None,
    };
    let Some(i) = entry else {
        return if form == Some(Form::Multi) {
            Ok(Reply::Multi(picked))
        } else {
            Err(t!("보기를 고르십시오.").into())
        };
    };
    let entries = flow.entries(step);
    let e = entries
        .get(i)
        .ok_or(t!("없는 보기입니다. 화면을 다시 읽으십시오."))?;
    Ok(match e.clone() {
        Entry::Text => Reply::Text(text.unwrap_or_default()),
        Entry::Opt { id, .. } if form == Some(Form::Multi) => Reply::Multi(vec![id]),
        Entry::Opt {
            id, custom: true, ..
        } => Reply::Choice(id, Some(text.unwrap_or_default())),
        Entry::Opt { id, .. } => Reply::Choice(id, None),
        Entry::Name(n) if form == Some(Form::Text) => Reply::Text(n),
        Entry::Name(n) => Reply::Name(n),
        Entry::Undecided(_) => Reply::Undecided,
        Entry::Skip(_) => Reply::Skip,
        Entry::More(b) => Reply::More(b),
    })
}

fn location(path: &str) -> Result<PathBuf, String> {
    if path.trim().is_empty() {
        return Err(t!("지식 저장소를 만들 폴더를 적으십시오.").into());
    }
    let p = full_path(path)?;
    repo::check_target(&p)?;
    Ok(p)
}

fn full_path(path: &str) -> Result<PathBuf, String> {
    let t = path.trim();
    let p = Path::new(t);
    let example = if cfg!(windows) {
        t!("드라이브부터 적은 전체 경로여야 합니다(예: C:\\Users\\…\\Documents\\회사 지식 저장소)")
    } else {
        t!("/부터 적은 전체 경로여야 합니다(예: /home/…/회사 지식 저장소)")
    };
    if !p.is_absolute() {
        return Err(format!("{example}: {t}"));
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        match p.components().next() {
            Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(_)) => {}
            Some(Component::Prefix(x))
                if matches!(x.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..)) =>
            {
                return Err(t!(
                    "네트워크 폴더(\\\\서버\\공유)는 아직 쓸 수 없습니다. 이 PC의 드라이브에 있는 폴더를 적으십시오: {t}",
                    t = t
                ));
            }
            _ => return Err(format!("{example}: {t}")),
        }
    }
    let abs = std::path::absolute(p).map_err(|e| t!("경로를 해석할 수 없습니다: {e}", e = e))?;
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(abs.components().next(), Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(_)))
        {
            return Err(t!(
                "Windows가 장치 이름으로 쓰는 이름(con, nul, com1 등)은 폴더 이름으로 쓸 수 없습니다: {t}",
                t = t
            ));
        }
    }
    Ok(abs)
}

fn who(name: Option<&str>, email: Option<&str>) -> Result<Who, String> {
    let (name, email) = dendra_core::git::check_identity(name, email)?;
    Ok(Who { name, email })
}

const EXAMPLES: usize = 8;

fn first_cards(spec: &Spec, flow: &Flow) -> Value {
    let kinds: Vec<String> = match flow.answers.get("business_kinds").map(|a| &a.val) {
        Some(Val::Multi(m)) => m.iter().map(|(id, _)| id.clone()).collect(),
        _ => Vec::new(),
    };
    let mut out: Vec<Value> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let kinds: Vec<&String> = kinds.iter().filter(|k| seen.insert(k.as_str())).collect();
    for round in 0..2 {
        for k in &kinds {
            if let Some(c) = spec.first_cards.iter().filter(|c| c.kind == **k).nth(round) {
                out.push(json!({ "kind": c.kind, "title": c.title, "done": c.done, "ask": c.ask }));
            }
        }
    }
    out.truncate(EXAMPLES);
    Value::Array(out)
}

impl WebOnboard {
    #[allow(clippy::too_many_arguments)]
    fn first(
        &self,
        company: &str,
        people_mode: &str,
        person: &str,
        line: &str,
        kinds: Vec<String>,
        path: &str,
        name: Option<String>,
        email: Option<String>,
    ) -> Result<(Flow<'static>, PathBuf, Option<Who>), (&'static str, String)> {
        let mut flow = Flow::first(self.spec());
        let p = if path.trim().is_empty() {
            let mut f = Flow::first(self.spec());
            if let Some(Step::Ask(at)) = f.next_step()
                && self.spec().questions[at.top].id == "company_name"
            {
                f.answer(&Step::Ask(at), Reply::Text(company.to_string()))
                    .map_err(|e| ("company", t!("회사 이름: {e}", e = e)))?;
            }
            location(&crate::ui::onboard::suggest_location(&f)).map_err(|e| ("path", e))?
        } else {
            location(path).map_err(|e| ("path", e))?
        };
        flow.ctx.repo_path = p.to_str().unwrap_or_default().to_string();
        let mut guard = 0;
        while let Some(step) = flow.next_step() {
            guard += 1;
            if guard > 50 {
                return Err(("", t!("첫 묶음을 끝내지 못했습니다.").into()));
            }
            let Step::Ask(at) = step else {
                return Err(("", t!("첫 묶음에 없는 질문이 나왔습니다.").into()));
            };
            let top = &self.spec().questions[at.top];
            let id = match at.field {
                Some(f) => format!("{}.{}", top.id, top.fields[f].id),
                None => top.id.clone(),
            };
            let field = match id.as_str() {
                "company_name" => "company",
                "people_mode" => "people_mode",
                "people.name" => "person",
                "business_line" => "line",
                "business_kinds" => "kinds",
                _ => "",
            };
            let (reply, what) = match id.as_str() {
                "company_name" => (Reply::Text(company.to_string()), t!("회사 이름")),
                "people_mode" => (
                    Reply::Choice(people_mode.to_string(), None),
                    t!("함께 일하는 사람"),
                ),
                "people.name" => (Reply::Text(person.to_string()), t!("이름")),
                "business_line" if line.trim().is_empty() => (Reply::Undecided, t!("한 줄 소개")),
                "business_line" => (Reply::Text(line.to_string()), t!("한 줄 소개")),
                "business_kinds" if kinds.is_empty() => (Reply::Undecided, t!("직군")),
                "business_kinds" => (Reply::Multi(kinds.clone()), t!("직군")),
                _ => {
                    return Err(("", t!("첫 묶음에 없는 질문이 나왔습니다: {id}", id = id)));
                }
            };
            flow.answer(&step, reply)
                .map_err(|e| (field, format!("{what}: {e}")))?;
        }
        let who = if (self.identity_known)() {
            None
        } else {
            let given = |v: &Option<String>| v.clone().filter(|v| !v.trim().is_empty());
            let name = given(&name).unwrap_or_else(|| person.to_string());
            let email = given(&email).unwrap_or_else(|| "dendra@localhost".to_string());
            Some(who(Some(&name), Some(&email)).map_err(|e| ("email", e))?)
        };
        Ok((flow, p, who))
    }

    fn first_form(&self, st: &St) -> Value {
        let q = |id: &str| self.spec().question(id);
        let opts = |id: &str| -> Vec<Value> {
            q(id).map_or(Vec::new(), |q| {
                q.options
                    .iter()
                    .map(|o| {
                        json!({ "id": o.id, "label": o.label, "exclusive": o.exclusive,
                                "custom": o.custom, "group": o.group,
                                "code": o.tags.iter().any(|t| t == "code") })
                    })
                    .collect()
            })
        };
        let text = |id: &str| -> Option<String> {
            match st.flow.answers.get(id).map(|a| &a.val) {
                Some(Val::Text(t)) => Some(t.clone()),
                _ => None,
            }
        };
        json!({
            "company": text("company_name"),
            "line": text("business_line"),
            "people_mode": opts("people_mode"),
            "kinds": opts("business_kinds"),
            "later": self.spec().undecided.get(1).cloned().unwrap_or_else(|| t!("나중에").into()),
            "suggest": crate::ui::onboard::suggest_location(&st.flow),
            "suggest_dir": std::path::Path::new(&crate::ui::onboard::suggest_location(&st.flow))
                .parent()
                .map(|p| p.display().to_string()),
            "need_identity": !(self.identity_known)(),
        })
    }

    fn render(&self, st: &St) -> Value {
        let mut v = json!({
            "type": "onboard",
            "rev": st.rev,
            "error": st.error,
            "error_field": st.error_field,
        });
        let o = v.as_object_mut().expect("객체");
        match st.stage {
            Stage::Start => {
                o.insert("stage".into(), "start".into());
                if !self.spec().first.is_empty() {
                    o.insert("first".into(), self.first_form(st));
                }
            }
            Stage::Ask => {
                o.insert("stage".into(), "ask".into());
                if !self.spec().first.is_empty() {
                    o.insert("first".into(), self.first_form(st));
                }
                if let Some(step) = &st.step {
                    o.insert("ask".into(), ask(&st.flow, step));
                }
                o.insert("answered".into(), st.flow.answered().into());
            }
            Stage::Location => {
                o.insert("stage".into(), "location".into());
                let suggest = st
                    .location
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| crate::ui::onboard::suggest_location(&st.flow));
                o.insert("suggest".into(), suggest.into());
                o.insert("need_identity".into(), (!(self.identity_known)()).into());
            }
            Stage::Confirm => {
                o.insert("stage".into(), "confirm".into());
                let (und, est) = super::flow::summary(st.flow.spec, &st.flow.answers);
                let company = match st.flow.answers.get("company_name").map(|a| &a.val) {
                    Some(Val::Text(t)) => Some(t.clone()),
                    _ => None,
                };
                o.insert(
                    "path".into(),
                    st.location.as_ref().map(|p| p.display().to_string()).into(),
                );
                o.insert("company".into(), company.into());
                o.insert("undecided".into(), und.into());
                o.insert("estimated".into(), est.len().into());
                o.insert(
                    "who".into(),
                    st.who
                        .as_ref()
                        .map(|w| json!({ "name": w.name, "email": w.email }))
                        .unwrap_or(Value::Null),
                );
            }
        }
        v
    }
}

fn set_my_duty(answers: &mut super::flow::Answers, work: String) {
    if work.is_empty() {
        return;
    }
    if let Some(Val::Group(g)) = answers.get_mut("people").map(|a| &mut a.val)
        && let Some(me) = g.items.first_mut()
    {
        me.insert("duty".into(), super::flow::Ans::new(Val::Text(work)));
    }
}

fn ask(flow: &Flow, step: &Step) -> Value {
    let (form, field, undecided_reason, note) = match step {
        Step::More(_) => ("more", String::new(), None, String::new()),
        Step::Ask(at) => {
            let q = flow.question(*at);
            let form = match q.form {
                Form::Text => "text",
                Form::Choice => "choice",
                Form::Multi => "multi",
                Form::Person => "person",
                Form::Group | Form::Derived => "other",
            };
            let reason = (!q.undecided.allowed && q.form != Form::Group)
                .then(|| q.undecided.reason.clone())
                .filter(|r| !r.is_empty());
            (form, q.field.clone(), reason, q.note.clone())
        }
    };
    let exclusive = |id: &str| match step {
        Step::Ask(at) => flow
            .question(*at)
            .options
            .iter()
            .any(|o| o.id == id && o.exclusive),
        Step::More(_) => false,
    };
    let entries: Vec<Value> = flow
        .entries(step)
        .into_iter()
        .map(|e| match &e {
            Entry::Text => json!({ "kind": "text", "label": e.label() }),
            Entry::Opt { id, label, custom } => json!({
                "kind": "opt", "id": id, "label": label, "custom": custom, "exclusive": exclusive(id),
            }),
            Entry::Name(n) => json!({ "kind": "name", "label": n }),
            Entry::Undecided(l) => json!({ "kind": "undecided", "label": l }),
            Entry::Skip(l) => json!({ "kind": "skip", "label": l }),
            Entry::More(b) => json!({ "kind": "more", "more": b, "label": e.label() }),
        })
        .collect();
    json!({
        "text": flow.ask_text(step),
        "place": flow.place(step),
        "form": form,
        "field": field,
        "note": note,
        "undecided_reason": undecided_reason,
        "entries": entries,
        "can_back": true,
    })
}

#[cfg(test)]
mod tests;
