use dendra_core::adapter::limit::Level;
use dendra_core::board::State;
use dendra_core::proto::{LimitSeen, Request, Response};
use dendra_core::t;
use serde::Serialize;

use super::args::{self, flag};
use super::client::Daemon;
use super::fail::unexpected;
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "status",
    section: Section::Start,
    about: || t!("데몬, 사용 한도, 지식 저장소, 검토·막힘 카드, 인력계획 낡음"),
    commands: &[Command {
        verb: "",
        usage: || t!("status [--json]"),
        about: || {
            t!(
                "데몬이 도는지, 사용 한도, 연결한 지식 저장소, 검토와 막힘 카드 수, 인력계획이 낡았는지를 보인다.\n\
                사용 한도는 에이전트가 턴 중에 알려 준 마지막 값이다(모르면 보이지 않는다).\n\
                데몬을 띄우지 않는다. 데몬이 없으면 그렇다고 보이고 종료 코드 3으로 끝난다."
            )
        },
        model: false,
    }],
    bare: Bare::Run,
    autostart: super::registry::Autostart::No,
    run,
};

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Status {
    pub data_dir: String,
    pub daemon: Option<DaemonInfo>,
    pub limits: Vec<LimitSeen>,
    pub knowledge: Option<String>,
    pub cards: Option<CardCounts>,
    pub unrecorded: usize,
    pub hr_stale: Option<bool>,
    pub problems: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct DaemonInfo {
    pub pid: u32,
    pub version: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CardCounts {
    pub review: usize,
    pub blocked: usize,
}

fn parse(a: &[String]) -> Result<bool, Fail> {
    let p = args::parse("status", a, &[flag("--json")])?;
    p.exactly(0, t!("status [--json]"))?;
    Ok(p.flag("--json"))
}

pub fn collect(daemon: &dyn Daemon, data_dir: String) -> Result<Status, Fail> {
    let mut st = Status {
        data_dir,
        daemon: None,
        limits: Vec::new(),
        knowledge: None,
        cards: None,
        unrecorded: 0,
        hr_stale: None,
        problems: Vec::new(),
    };
    match daemon.request(&Request::Ping) {
        Ok(Response::Pong {
            version,
            pid,
            notices,
        }) => {
            st.daemon = Some(DaemonInfo { pid, version });
            st.problems.extend(notices);
        }
        Ok(other) => return Err(unexpected(other)),
        Err(Fail::NoDaemon(_)) => return Ok(st),
        Err(e) => return Err(e),
    }
    if let Ok(Response::Limits { limits }) = daemon.request(&Request::Limits) {
        st.limits = limits;
    }
    st.knowledge = match daemon.request(&Request::KnowledgeShow)? {
        Response::Knowledge { path, .. } => path,
        other => return Err(unexpected(other)),
    };
    if st.knowledge.is_none() {
        return Ok(st);
    }
    match daemon.request(&Request::CardList { state: None }) {
        Ok(Response::Cards {
            cards,
            problems,
            unrecorded,
        }) => {
            st.unrecorded = unrecorded;
            let count = |s: State| cards.iter().filter(|c| c.state == Some(s)).count();
            st.cards = Some(CardCounts {
                review: count(State::Review),
                blocked: count(State::Blocked),
            });
            st.problems.extend(
                problems
                    .into_iter()
                    .map(|p| t!("읽지 못한 카드: {p}", p = p)),
            );
        }
        Ok(other) => return Err(unexpected(other)),
        Err(e) => st.problems.push(t!("카드 목록: {e}", e = e.message())),
    }
    match daemon.request(&Request::Hr {
        op: dendra_core::proto::hr::HrOp::Status,
    }) {
        Ok(Response::Knowledge { stale, .. }) => st.hr_stale = Some(stale),
        Ok(other) => return Err(unexpected(other)),
        Err(e) => st.problems.push(t!("인력계획: {e}", e = e.message())),
    }
    Ok(st)
}

pub fn text(st: &Status, out: &mut dyn Output) {
    match &st.daemon {
        Some(d) => out.line(&t!(
            "데몬        실행 중 (pid {pid}, 판 {version})",
            pid = d.pid,
            version = d.version
        )),
        None => out.line(t!(
            "데몬        실행 중이 아님 (데몬이 필요한 명령이나 인자 없는 dndr이 띄운다)"
        )),
    }
    out.line(&t!("데이터 폴더 {dir}", dir = st.data_dir));
    if st.daemon.is_none() {
        return;
    }
    for l in &st.limits {
        out.line(&t!("사용 한도   {limit}", limit = limit_line(l)));
    }
    match &st.knowledge {
        Some(k) => out.line(&t!("지식 저장소 {k}", k = k)),
        None => out.line(t!(
            "지식 저장소 연결 안 됨 (`dndr init`으로 만들거나 `dndr connect <폴더>`로 연결한다)"
        )),
    }
    if let Some(c) = &st.cards {
        out.line(&t!(
            "카드        검토 {review}, 막힘 {blocked} (dndr card list --state 검토|막힘)",
            review = c.review,
            blocked = c.blocked
        ));
    }
    if st.unrecorded > 0 {
        out.line(&t!(
            "기록 안 됨  카드 {n}개(파일은 바뀌었고 커밋하지 못함, 곧 다시 시도합니다)",
            n = st.unrecorded
        ));
    }
    match st.hr_stale {
        Some(true) => out.line(t!(
            "인력계획    낡음 (`dndr hr`로 보고, 다시 계획은 `dndr hr plan`)"
        )),
        Some(false) => out.line(t!("인력계획    최신")),
        None => {}
    }
    for p in &st.problems {
        out.note(&format!("dndr: {p}"));
    }
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let json = parse(a)?;
    let st = collect(ctx.daemon, ctx.place.dir().display().to_string())?;
    ctx.out.show(json, &st, text)?;
    if st.daemon.is_none() {
        return Err(Fail::NoDaemon(t!(
            "데몬이 실행 중이 아닙니다 ({pipe}).",
            pipe = ctx.place.pipe()
        )));
    }
    Ok(())
}

pub fn limit_line(l: &LimitSeen) -> String {
    let who = match l.provider.as_str() {
        "claude" => "Claude",
        "codex" => "Codex",
        other => other,
    };
    let how = match l.auth.as_str() {
        "login" => t!("구독"),
        "api_key" => t!("API 키"),
        "cloud" => t!("클라우드"),
        "profile" => t!("프로필"),
        other => other,
    };
    let mut s = format!("{who} {how}");
    for w in &l.windows {
        s.push_str(" · ");
        s.push_str(&w.label());
        if let Some(p) = w.used_pct {
            s.push_str(&format!(" {p}%"));
        }
        match w.level(&l.status) {
            Level::Full => s.push_str(t!(" 다 씀")),
            Level::High => s.push_str(t!(" 높음")),
            Level::Ok => {}
        }
        if let Some(r) = w.resets_at {
            s.push_str(&t!(
                " ({at} 초기화)",
                at = dendra_core::clock::local_short_unix(r)
            ));
        }
    }
    s
}
