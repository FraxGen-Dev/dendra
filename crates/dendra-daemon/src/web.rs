pub(crate) mod approve;
mod changes;
pub(crate) mod gate;
mod history;
mod http;
pub mod onboard;
mod outbox;
mod plain;
mod questions;
mod setup;

#[cfg(test)]
mod approve_tests;
#[cfg(test)]
mod names_tests;
#[cfg(test)]
mod setup_tests;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use dendra_core::adapter::TurnOptions;
use dendra_core::agent::Side;
use dendra_core::lang;
use dendra_core::personal::Op;
use dendra_core::proto::agents::AgentsOp;
use dendra_core::proto::curator::CuratorOp;
use dendra_core::proto::hosting::HostingOp;
use dendra_core::proto::{Request, Response};
use dendra_core::t;
use serde::Deserialize;

use crate::curator::check::CheckOp;
use crate::curator::fill::FillOp;
use crate::ready;
use crate::session::Progress;
use gate::{Gate, Pass};
use http::{Bad, Deadline, Req, Resp};
pub use onboard::{ChainOp, OnboardOp, Onboarding};

pub trait Source: Send + Sync + 'static {
    fn answer(&self, req: &Request) -> Response;

    fn send(
        &self,
        node_id: i64,
        message: &str,
        on: &dyn Fn(Progress),
        closed: &(dyn Fn() -> bool + Sync),
    ) -> Response;

    fn hr_pending(&self) -> Result<Option<crate::hr::Pending>, String> {
        Ok(None)
    }

    fn hr_decide(&self, _picks: &[(u32, String)], _approve: bool, _by: Option<&str>) -> Response {
        Response::Error {
            message: t!("이 데몬은 승인 대기를 정하지 못합니다.").into(),
        }
    }

    fn hr_accept_edited(&self, _pick: (u32, String), _text: &str, _by: Option<&str>) -> Response {
        Response::Error {
            message: t!("이 데몬은 승인 대기를 정하지 못합니다.").into(),
        }
    }

    fn answer_permission(
        &self,
        _node_id: i64,
        _request_id: &str,
        _allow: bool,
        _keep: crate::always::Keep,
    ) -> Result<bool, String> {
        Err(t!("이미 답했거나 끝난 허락 요청입니다.").into())
    }

    fn always_list(&self) -> Result<Vec<crate::always::Saved>, String> {
        Ok(Vec::new())
    }

    fn always_remove(&self, _which: &crate::always::Saved) -> Result<(), String> {
        Err(t!("이 데몬은 저장한 명령을 지우지 못합니다.").into())
    }

    fn finish_card(&self, _number: u32, _node: i64, _seen: i64, _left: Option<&Left>) -> Response {
        Response::Error {
            message: t!("이 데몬은 카드를 끝내지 못합니다.").into(),
        }
    }

    fn put_in_view(&self, _number: u32) -> Result<serde_json::Value, String> {
        Ok(serde_json::json!({ "type": "putin", "state": "none" }))
    }

    fn no_role(&self, _number: u32) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn no_role_seen(&self, _number: u32) -> Result<(), String> {
        Ok(())
    }

    fn put_in_waiting(&self) -> Result<serde_json::Value, String> {
        Ok(serde_json::json!({ "type": "putin_waiting", "cards": [] }))
    }

    fn put_in(&self, _number: u32, _base: &str, _tip: &str, _left: &[String]) -> Response {
        Response::Error {
            message: t!("이 데몬은 회사 자료에 넣지 못합니다.").into(),
        }
    }

    fn seen(&self, _number: u32, _text: &str) -> Response {
        Response::Error {
            message: t!("이 데몬은 확인한 것을 남기지 못합니다.").into(),
        }
    }

    fn put_in_undo(&self, _number: u32, _merge: &str) -> Response {
        Response::Error {
            message: t!("이 데몬은 회사 자료에 넣지 못합니다.").into(),
        }
    }

    fn code_place(&self, _number: u32) -> Option<serde_json::Value> {
        None
    }

    fn left_files(&self, _number: u32) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    fn late_files(&self, _number: u32) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    fn save_late(&self, _number: u32, _files: &[String]) -> Response {
        Response::Error {
            message: t!("이 데몬은 회사 자료에 넣지 못합니다.").into(),
        }
    }

    fn settle_left(&self, _number: u32, _left: Option<&Left>) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    fn script_changed(
        &self,
        _node_id: i64,
        _request_id: &str,
    ) -> Option<Vec<crate::script_peek::Script>> {
        None
    }

    fn set_service(&self, _number: u32, _service: &str) -> Response {
        Response::Error {
            message: String::new(),
        }
    }

    fn answered(&self) -> Result<serde_json::Value, String> {
        Ok(serde_json::json!({ "type": "answered", "cards": [] }))
    }

    fn superseded(&self) -> Result<serde_json::Value, String> {
        Ok(serde_json::json!({ "type": "superseded", "pairs": [] }))
    }

    fn keep_old(&self, _old: u32, _new: u32) -> Result<(), String> {
        Ok(())
    }

    fn my_work(&self) -> Result<serde_json::Value, String> {
        Ok(serde_json::json!({ "type": "my_work", "name": null, "work": "", "editable": false }))
    }

    fn set_my_work(&self, _work: &str) -> Result<serde_json::Value, String> {
        Err(t!("이 데몬은 하는 일을 저장하지 못합니다.").into())
    }

    fn fill(&self, _op: FillOp) -> Result<serde_json::Value, String> {
        Err(t!("이 데몬은 문서를 받지 않습니다.").into())
    }

    fn check(&self, _op: CheckOp) -> Result<serde_json::Value, String> {
        Err(t!("이 데몬은 글을 대조하지 않습니다.").into())
    }

    fn lang_dir(&self) -> Option<PathBuf> {
        None
    }

    fn model_turn(&self, _on: bool) -> Result<(), String> {
        Err(t!("이 데몬은 뜻 모델을 켜지 못합니다.").to_string())
    }

    fn hr_plan(
        &self,
        _note: Option<&str>,
        _scope: Option<&str>,
        _closed: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        Response::Error {
            message: t!("이 데몬은 두리의 계획을 세우지 못합니다.").into(),
        }
    }

    fn split_run(
        &self,
        _number: u32,
        _plan: bool,
        _told: Option<&str>,
        _on: &(dyn Fn(crate::split::Event) + Sync),
        _closed: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        Response::Error {
            message: t!("이 데몬은 일을 나눠 맡기지 못합니다.").into(),
        }
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        outbox::open_folder(path)
    }

    fn turn_texts(&self, _node_id: i64) -> Result<Vec<history::TurnText>, String> {
        Ok(Vec::new())
    }

    fn turn_tools(&self, _node_id: i64) -> Result<Vec<i64>, String> {
        Ok(Vec::new())
    }

    fn turn_used(&self, _node_id: i64) -> Result<Vec<crate::used::TurnUsed>, String> {
        Ok(Vec::new())
    }

    fn used_detail(&self, _node_id: i64, _turn: i64) -> Result<Vec<crate::used::Detail>, String> {
        Ok(Vec::new())
    }

    fn turn_cut(&self, _node_id: i64) -> bool {
        false
    }

    fn turn_left(&self, _node_id: i64) -> Option<serde_json::Value> {
        None
    }

    fn pick_folder(
        &self,
        purpose: dendra_core::proto::FolderPurpose,
        start: Option<&str>,
        _closed: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        self.answer(&Request::PickFolder {
            purpose,
            start: start.map(str::to_string),
        })
    }

    fn in_turn(
        &self,
        _client: std::net::SocketAddrV4,
        _server: std::net::SocketAddrV4,
    ) -> Option<bool> {
        Some(false)
    }

    fn change_mark(&self) -> u64 {
        0
    }
}

impl Source for crate::session::Sessions {
    #[cfg(windows)]
    fn in_turn(
        &self,
        client: std::net::SocketAddrV4,
        server: std::net::SocketAddrV4,
    ) -> Option<bool> {
        let peer = dendra_core::ipc::tcp_peer(client, server)?;
        self.turn_chain_of(&peer).map(|chain| !chain.is_empty())
    }

    #[cfg(target_os = "linux")]
    fn in_turn(
        &self,
        client: std::net::SocketAddrV4,
        server: std::net::SocketAddrV4,
    ) -> Option<bool> {
        if !self.any_turn() {
            return Some(false);
        }
        let (peers, sure) = dendra_core::ipc::tcp_holders(client, server)?;
        for p in &peers {
            match self.turn_chain_of(p) {
                Some(chain) if chain.is_empty() => {}
                Some(_) if sure => return Some(true),
                None if !sure && !p.alive() => {}
                _ => return None,
            }
        }
        Some(false)
    }

    fn answer(&self, req: &Request) -> Response {
        crate::answer(req, self)
    }

    fn fill(&self, op: FillOp) -> Result<serde_json::Value, String> {
        crate::curator::fill::handle(self, op)
    }

    fn check(&self, op: CheckOp) -> Result<serde_json::Value, String> {
        crate::curator::check::handle(self, op)
    }

    fn send(
        &self,
        node_id: i64,
        message: &str,
        on: &dyn Fn(Progress),
        closed: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        let done = AtomicBool::new(false);
        let r = std::thread::scope(|sc| {
            sc.spawn(|| self.watch_window(node_id, closed, &done));
            let r = self.send_asking(node_id, message, &TurnOptions::default(), on);
            done.store(true, Ordering::SeqCst);
            r
        });
        match r {
            Ok(mut report) => {
                if let Some(n) = crate::hr::first_send_notice_on(self, node_id, true)
                    && crate::hr::first_time(self)
                {
                    report.notices.push(n);
                }
                Response::Turn {
                    report: Box::new(report),
                }
            }
            Err(message) => Response::Error { message },
        }
    }

    fn hr_pending(&self) -> Result<Option<crate::hr::Pending>, String> {
        crate::hr::pending(self)
    }

    fn hr_accept_edited(&self, pick: (u32, String), text: &str, by: Option<&str>) -> Response {
        crate::hr::accept_edited_from_web(self, pick, text, by)
    }

    fn hr_decide(&self, picks: &[(u32, String)], approve: bool, by: Option<&str>) -> Response {
        crate::hr::decide_from_web(self, picks, approve, by)
    }

    fn answer_permission(
        &self,
        node_id: i64,
        request_id: &str,
        allow: bool,
        keep: crate::always::Keep,
    ) -> Result<bool, String> {
        crate::session::Sessions::answer_permission(self, node_id, request_id, allow, keep)
    }

    fn always_list(&self) -> Result<Vec<crate::always::Saved>, String> {
        crate::always::list(&self.store())
    }

    fn always_remove(&self, which: &crate::always::Saved) -> Result<(), String> {
        crate::always::remove(&self.store(), which)
    }

    fn finish_card(&self, number: u32, node: i64, seen: i64, left: Option<&Left>) -> Response {
        crate::cards::finish(self, number, node, seen, left)
    }

    fn left_files(&self, number: u32) -> Result<Vec<String>, String> {
        crate::cards::left_files(self, number)
    }

    fn late_files(&self, number: u32) -> Result<Vec<String>, String> {
        crate::cards::late_files(self, number)
    }

    fn save_late(&self, number: u32, files: &[String]) -> Response {
        crate::cards::putin::save_late(self, number, files)
    }

    fn code_place(&self, number: u32) -> Option<serde_json::Value> {
        crate::cards::code_place(self, number)
    }

    fn script_changed(
        &self,
        node_id: i64,
        request_id: &str,
    ) -> Option<Vec<crate::script_peek::Script>> {
        crate::session::Sessions::script_changed(self, node_id, request_id)
    }

    fn set_service(&self, number: u32, service: &str) -> Response {
        crate::cards::service::set(self, number, service)
    }

    fn answered(&self) -> Result<serde_json::Value, String> {
        crate::cards::answered::view(self)
    }

    fn superseded(&self) -> Result<serde_json::Value, String> {
        crate::cards::answered::superseded(self)
    }

    fn keep_old(&self, old: u32, new: u32) -> Result<(), String> {
        crate::cards::answered::keep(self, old, new)
    }

    fn my_work(&self) -> Result<serde_json::Value, String> {
        let repo = self.knowledge_repo()?;
        let staff = self
            .data_dir()
            .is_some_and(dendra_core::hosting::me::is_staff);
        Ok(serde_json::json!({
            "type": "my_work",
            "name": repo.as_deref().and_then(crate::who::person_name),
            "work": repo.as_deref().and_then(|r| crate::duty::of(r, self.data_dir())).unwrap_or_default(),
            "editable": repo.is_some(),
            "own": staff,
        }))
    }

    fn set_my_work(&self, work: &str) -> Result<serde_json::Value, String> {
        if let Some(data) = self
            .data_dir()
            .filter(|d| dendra_core::hosting::me::is_staff(d))
        {
            let work = crate::duty::save_own(data, work)?;
            return Ok(serde_json::json!({ "type": "my_work_saved", "work": work }));
        }
        let repo = self
            .knowledge_repo()?
            .ok_or_else(|| t!("연결한 지식 저장소가 없습니다.").to_string())?;
        let work = crate::duty::save(&repo, work)?;
        Ok(serde_json::json!({ "type": "my_work_saved", "work": work }))
    }

    fn put_in_view(&self, number: u32) -> Result<serde_json::Value, String> {
        crate::cards::putin::view(self, number)
    }

    fn put_in_waiting(&self) -> Result<serde_json::Value, String> {
        crate::cards::putin::waiting(self)
    }

    fn no_role(&self, number: u32) -> Result<Option<String>, String> {
        crate::cards::no_role_note(self, number)
    }

    fn no_role_seen(&self, number: u32) -> Result<(), String> {
        crate::cards::no_role_seen(self, number)
    }

    fn put_in(&self, number: u32, base: &str, tip: &str, left: &[String]) -> Response {
        crate::cards::putin::put(self, number, base, tip, left)
    }

    fn seen(&self, number: u32, text: &str) -> Response {
        crate::cards::putin::seen(self, number, text)
    }

    fn put_in_undo(&self, number: u32, merge: &str) -> Response {
        crate::cards::putin::undo(self, number, merge)
    }

    fn settle_left(&self, number: u32, left: Option<&Left>) -> Result<Vec<String>, String> {
        crate::cards::settle_left(self, number, left)
    }

    fn lang_dir(&self) -> Option<PathBuf> {
        crate::session::Sessions::data_dir(self).map(Path::to_path_buf)
    }

    fn model_turn(&self, on: bool) -> Result<(), String> {
        crate::meaning_model::turn(self, on)
    }

    fn change_mark(&self) -> u64 {
        crate::session::Sessions::change_mark(self)
    }

    fn pick_folder(
        &self,
        purpose: dendra_core::proto::FolderPurpose,
        start: Option<&str>,
        closed: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        crate::folder_pick::answer_watched(purpose, start, closed)
    }

    fn split_run(
        &self,
        number: u32,
        plan: bool,
        told: Option<&str>,
        on: &(dyn Fn(crate::split::Event) + Sync),
        closed: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        let send_by = |by: crate::session::RunBy| {
            move |node: i64, message: &str, options: &TurnOptions| {
                let done = AtomicBool::new(false);
                std::thread::scope(|sc| {
                    sc.spawn(|| self.watch_window(node, closed, &done));
                    let r = self.send_watched(node, message, options, &by, &|p| {
                        on(crate::split::Event::Turn(node, p))
                    });
                    done.store(true, Ordering::SeqCst);
                    r
                })
            }
        };
        let send = send_by(crate::split::by(number));
        let stage = |at: usize, node: i64| on(crate::split::Event::Stage(at, node));
        let mut r = crate::split::run(self, number, plan, &send, &stage);
        if let (Ok(_), true, Some(text)) = (&r, plan, told)
            && closed()
        {
            let solo = send_by(crate::session::RunBy::person());
            r = crate::split::go_on(self, number, text, &solo, &send, &stage);
            if let Err(e) = &r {
                eprintln!("dndr daemon: {e}");
            }
        }
        match r {
            Ok(view) => Response::Split {
                view: Box::new(view),
            },
            Err(message) => Response::Error { message },
        }
    }

    fn hr_plan(
        &self,
        note: Option<&str>,
        scope: Option<&str>,
        closed: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        let op = dendra_core::proto::hr::HrOp::Plan {
            note: note.map(str::to_string),
            model: None,
            scope: scope.map(str::to_string),
        };
        crate::hr::handle(self, &op, &|node_id, message, opts| {
            let done = AtomicBool::new(false);
            std::thread::scope(|sc| {
                sc.spawn(|| self.watch_window(node_id, closed, &done));
                let r = self.send_as(
                    node_id,
                    message,
                    opts,
                    &crate::hr::plan_by(&crate::session::RunBy::person()),
                    &|_| {},
                );
                done.store(true, Ordering::SeqCst);
                r
            })
        })
    }

    fn turn_used(&self, node_id: i64) -> Result<Vec<crate::used::TurnUsed>, String> {
        crate::used::of_node(self, node_id)
    }

    fn used_detail(&self, node_id: i64, turn: i64) -> Result<Vec<crate::used::Detail>, String> {
        crate::used::detail(self, node_id, turn)
    }

    fn turn_cut(&self, node_id: i64) -> bool {
        let turns = self.store().turns(node_id).unwrap_or_default();
        turns
            .last()
            .is_some_and(|t| t.outcome.as_deref() == Some("daemon_stopped"))
    }

    fn turn_left(&self, node_id: i64) -> Option<serde_json::Value> {
        let (ledger, tools) = self.left_undone(node_id)?;
        let mut names: Vec<&str> = tools.iter().map(|t| crate::words::tool_word(t)).collect();
        names.sort_unstable();
        names.dedup();
        Some(serde_json::json!({ "ledger": ledger, "tools": names }))
    }

    fn turn_texts(&self, node_id: i64) -> Result<Vec<history::TurnText>, String> {
        Ok(transcript_of(self, node_id)?
            .map(|(dir, sid, want)| history::collect(&dir, &sid, &want))
            .unwrap_or_default())
    }

    fn turn_tools(&self, node_id: i64) -> Result<Vec<i64>, String> {
        Ok(transcript_of(self, node_id)?
            .map(|(dir, sid, want)| history::tool_turns(&dir, &sid, &want))
            .unwrap_or_default())
    }
}

type Transcript = (PathBuf, Vec<String>, HashMap<String, i64>);

fn transcript_of(
    sessions: &crate::session::Sessions,
    node_id: i64,
) -> Result<Option<Transcript>, String> {
    let info = sessions.show(node_id)?;
    let (Some(sid), Some(provider), Some(data)) = (
        info.node.native_session_id.as_deref(),
        info.node.provider.as_deref(),
        sessions.data_dir(),
    ) else {
        return Ok(None);
    };
    if !provider.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Ok(None);
    }
    let want: HashMap<String, i64> = info
        .messages
        .into_iter()
        .map(|m| (m.uuid, m.turn_id))
        .collect();
    let dir = data.join("transcripts").join(provider);
    let mut sids = sessions.folded_sessions(node_id);
    sids.push(sid.to_string());
    Ok(Some((dir, sids, want)))
}

pub const TICK: Duration = Duration::from_secs(2);
const MAX_CONNS: usize = 32;
const MAX_EVENTS: usize = gate::MAX_WINDOWS + 8;
const MAX_SENDS: usize = 8;
const LINGER: Duration = Duration::from_secs(1);
const REQUEST_DEADLINE: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const ACTIVITY: u32 = 30;
const READY_FRESH: Duration = Duration::from_secs(5);
const READY_KEEP: Duration = Duration::from_secs(60);

pub(crate) type Checker = Arc<dyn Fn(&ready::Scope) -> Vec<ready::Item> + Send + Sync>;

fn system_checker() -> Checker {
    Arc::new(|scope| ready::check(&ready::Env::current(), &ready::System, scope))
}

#[derive(Default)]
struct Ready {
    last: Option<(Instant, ready::Scope, Vec<ready::Item>)>,
    running: bool,
    stale: bool,
    lang: Option<lang::Lang>,
}

#[derive(Default)]
pub struct Web {
    server: Mutex<Option<Arc<Server>>>,
    onboard: Option<Arc<dyn Onboarding>>,
}

impl Web {
    pub fn with_onboarding(onboard: Option<Arc<dyn Onboarding>>) -> Web {
        Web {
            server: Mutex::new(None),
            onboard,
        }
    }

    pub fn open<S: Source>(&self, source: &Arc<S>) -> Result<String, String> {
        let mut slot = self.server.lock().unwrap_or_else(|e| e.into_inner());
        let server = match &*slot {
            Some(s) => Arc::clone(s),
            None => {
                let src: Arc<dyn Source> = Arc::clone(source) as Arc<dyn Source>;
                let s = Server::start_full(src, self.onboard.clone(), REQUEST_DEADLINE)?;
                eprintln!(
                    "dndr daemon: {}",
                    t!(
                        "웹 화면을 열었다. http://127.0.0.1:{port}/ (127.0.0.1에만 묶음)",
                        port = s.port
                    )
                );
                *slot = Some(Arc::clone(&s));
                s
            }
        };
        let token = server.gate.issue()?;
        Ok(format!("http://127.0.0.1:{}/?t={token}", server.port))
    }

    pub fn stop_setup(&self, wait: Duration) -> bool {
        let server = self
            .server
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        server.is_none_or(|s| s.stop_setup(wait))
    }
}

pub struct Server {
    pub port: u16,
    gate: Gate,
    source: Arc<dyn Source>,
    conns: AtomicUsize,
    events: AtomicUsize,
    sends: AtomicUsize,
    listeners: Mutex<HashMap<String, u64>>,
    next_listener: AtomicU64,
    deadline: Duration,
    onboard: Option<Arc<dyn Onboarding>>,
    ready: Arc<Mutex<Ready>>,
    checker: Checker,
    ready_fresh_ms: AtomicU64,
    job: Arc<Mutex<Option<setup::Job>>>,
    launcher: Arc<dyn crate::install::Launch>,
    asks: Mutex<HashMap<String, (i64, String)>>,
}

impl Server {
    #[cfg(test)]
    pub fn start(source: Arc<dyn Source>) -> Result<Arc<Server>, String> {
        Server::start_full(source, None, REQUEST_DEADLINE)
    }

    #[cfg(test)]
    fn start_with(source: Arc<dyn Source>, deadline: Duration) -> Result<Arc<Server>, String> {
        Server::start_full(source, None, deadline)
    }

    pub(crate) fn start_full(
        source: Arc<dyn Source>,
        onboard: Option<Arc<dyn Onboarding>>,
        deadline: Duration,
    ) -> Result<Arc<Server>, String> {
        crate::install::remember_path();
        Server::start_inner(
            source,
            onboard,
            deadline,
            system_checker(),
            Arc::new(crate::install::System),
        )
    }

    fn start_inner(
        source: Arc<dyn Source>,
        onboard: Option<Arc<dyn Onboarding>>,
        deadline: Duration,
        checker: Checker,
        launcher: Arc<dyn crate::install::Launch>,
    ) -> Result<Arc<Server>, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .map_err(|e| t!("웹 화면의 포트를 열 수 없습니다: {e}", e = e))?;
        let port = listener
            .local_addr()
            .map_err(|e| t!("웹 화면의 포트를 알 수 없습니다: {e}", e = e))?
            .port();
        let server = Arc::new(Server {
            port,
            gate: Gate::new(port),
            source,
            conns: AtomicUsize::new(0),
            events: AtomicUsize::new(0),
            sends: AtomicUsize::new(0),
            listeners: Mutex::new(HashMap::new()),
            next_listener: AtomicU64::new(0),
            deadline,
            onboard,
            ready: Arc::new(Mutex::new(Ready::default())),
            checker,
            ready_fresh_ms: AtomicU64::new(READY_FRESH.as_millis() as u64),
            job: Arc::new(Mutex::new(None)),
            launcher,
            asks: Mutex::new(HashMap::new()),
        });
        let s = Arc::clone(&server);
        std::thread::Builder::new()
            .name("web-accept".into())
            .spawn(move || s.accept_loop(listener))
            .map_err(|e| t!("웹 화면 스레드를 띄울 수 없습니다: {e}", e = e))?;
        Ok(server)
    }

    #[cfg(test)]
    pub(crate) fn set_ready_fresh(&self, d: Duration) {
        self.ready_fresh_ms
            .store(d.as_millis() as u64, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(crate) fn test_window(&self) -> (String, String) {
        let (cookie, key) = self.gate.add_window(None).unwrap();
        let cookie = cookie.unwrap();
        (
            format!("Cookie: {}={cookie}", self.gate.cookie_name()),
            format!("X-Dendra-Key: {key}"),
        )
    }

    fn accept_loop(self: Arc<Self>, listener: TcpListener) {
        for conn in listener.incoming() {
            let stream = match conn {
                Ok(s) => s,
                Err(e) => {
                    eprintln!(
                        "dndr daemon: {}",
                        t!("웹 연결을 받지 못했다(계속 받는다): {e}", e = e)
                    );
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            if self.conns.fetch_add(1, Ordering::SeqCst) >= MAX_CONNS {
                self.conns.fetch_sub(1, Ordering::SeqCst);
                let mut stream = stream;
                let _ = http::write_response(
                    &mut stream,
                    &Resp::text(503, t!("연결이 너무 많습니다. 잠시 뒤 다시 여십시오.")),
                );
                continue;
            }
            let s = Arc::clone(&self);
            let spawned = std::thread::Builder::new()
                .name("web-conn".into())
                .spawn(move || s.serve(stream, Slot(&s.conns)));
            if spawned.is_err() {
                self.conns.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }

    fn serve(&self, mut stream: TcpStream, conn: Slot<'_>) {
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        let Ok(read) = stream.try_clone() else {
            return;
        };
        let mut r = BufReader::new(Deadline::new(read, Instant::now() + self.deadline));
        let resp = match http::read_request(&mut r) {
            Ok(req) if let Some(no) = self.not_person(&stream, &req) => no,
            Ok(mut req) => match self.gate.check(&req) {
                Ok(Pass::Exchanged { cookie, key }) => {
                    let page = Resp::new(200, "text/html; charset=utf-8", page_with_key(&key));
                    match cookie {
                        Some(c) => page.with("Set-Cookie", self.gate.set_cookie(&c)),
                        None => page,
                    }
                }
                Ok(Pass::Page) => self.page_route(&req),
                Ok(Pass::Api { key }) if req.method == "GET" && req.path == "/api/events" => {
                    drop(conn);
                    return self.stream(stream, &key);
                }
                Ok(Pass::Api { .. }) if req.method == "GET" => self.read_route(&req),
                Ok(Pass::Api { key }) if req.method == "POST" => match body(&mut r, &mut req) {
                    Err(resp) => resp,
                    Ok(()) if req.path == "/api/session/send" => {
                        drop(conn);
                        return self.send_stream(stream, &req.body, &key);
                    }
                    Ok(()) if req.path == SPLIT_RUN_PATH => {
                        drop(conn);
                        return self.split_stream(stream, &req.body, &key);
                    }
                    Ok(()) if req.path == HR_PLAN_PATH => {
                        drop(conn);
                        return self.hr_plan_stream(stream, &req.body);
                    }
                    Ok(()) if req.path == PERMISSION_PATH => self.permission(&req.body, &key),
                    Ok(()) if req.path == FOLDER_PICK_PATH => self.folder_pick(&stream, &req.body),
                    Ok(()) if req.path == REVEAL_PATH => outbox::reveal(&*self.source, &req.body),
                    Ok(()) => self.write_route(&req),
                },
                Ok(Pass::Api { .. }) => {
                    Resp::text(405, t!("GET과 POST만 받습니다.")).with("Allow", "GET, POST")
                }
                Err(resp) => resp,
            },
            Err(Bad(status, why)) => Resp::text(status, why),
        };
        if http::write_response(&mut stream, &resp).is_ok() {
            linger(&mut stream);
        }
    }

    fn not_person(&self, stream: &TcpStream, req: &Req) -> Option<Resp> {
        use std::net::SocketAddr::V4;
        let asked = match (stream.peer_addr(), stream.local_addr()) {
            (Ok(V4(c)), Ok(V4(s))) => self.source.in_turn(c, s),
            _ => None,
        };
        match asked {
            Some(false) => None,
            Some(true) => Some(Resp::text(
                403,
                t!("에이전트 턴 안의 프로그램이 보낸 요청은 받지 않습니다."),
            )),
            None if req.method == "GET" => None,
            None => Some(
                Resp::text(
                    403,
                    t!(
                        "이 브라우저가 보낸 것인지 확인하지 못해 바꾸는 일을 받지 않았습니다. 보는 것은 됩니다. Chrome이나 Edge 같은 다른 브라우저로 Dendra를 다시 여십시오."
                    ),
                )
                .with(BROWSER_HEADER, "unknown"),
            ),
        }
    }

    fn page_route(&self, req: &Req) -> Resp {
        if req.method != "GET" {
            return Resp::text(405, t!("화면 파일은 GET만 받습니다.")).with("Allow", "GET");
        }
        if let Some((ty, body)) = page(&req.path) {
            return Resp::new(200, ty, body);
        }
        match font(&req.path) {
            Some(body) => Resp::new(200, "font/woff2", body).with("Cache-Control", FONT_CACHE),
            None => Resp::text(404, t!("없는 주소입니다.")),
        }
    }

    fn read_route(&self, req: &Req) -> Resp {
        if let Some(r) = self.questions_read(&req.path) {
            return r;
        }
        match req.path.as_str() {
            "/api/onboard" => {
                return match &self.onboard {
                    Some(o) => Resp::json(
                        serde_json::to_vec(&o.view(&|r| self.source.answer(r))).unwrap_or_default(),
                    ),
                    None => Resp::text(404, t!("없는 주소입니다.")),
                };
            }
            "/api/card/uncommitted" => {
                let Some(n) = req
                    .query_value("number")
                    .and_then(|n| n.parse::<u32>().ok())
                else {
                    return Resp::text(400, t!("카드 번호가 숫자여야 합니다."));
                };
                let v = match self.source.left_files(n) {
                    Ok(files) => serde_json::json!({
                        "type": "uncommitted",
                        "files": files,
                        "code": self.source.code_place(n),
                        "late": self.source.late_files(n).unwrap_or_default(),
                    }),
                    Err(message) => serde_json::json!({ "type": "error", "message": message }),
                };
                return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
            }
            "/api/card/answered" => {
                let v = self.source.answered().unwrap_or_else(
                    |message| serde_json::json!({ "type": "error", "message": message }),
                );
                return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
            }
            "/api/card/superseded" => {
                let v = self.source.superseded().unwrap_or_else(
                    |message| serde_json::json!({ "type": "error", "message": message }),
                );
                return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
            }
            NO_ROLE_PATH => {
                let Some(n) = req
                    .query_value("number")
                    .and_then(|n| n.parse::<u32>().ok())
                else {
                    return Resp::text(400, t!("카드 번호가 숫자여야 합니다."));
                };
                let v = match self.source.no_role(n) {
                    Ok(kind) => serde_json::json!({ "type": "norole", "kind": kind }),
                    Err(message) => serde_json::json!({ "type": "error", "message": message }),
                };
                return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
            }
            PUT_IN_PATH | PUT_IN_WAITING_PATH => {
                let got = if req.path == PUT_IN_WAITING_PATH {
                    self.source.put_in_waiting()
                } else {
                    match req
                        .query_value("number")
                        .and_then(|n| n.parse::<u32>().ok())
                    {
                        Some(n) => self.source.put_in_view(n),
                        None => {
                            return Resp::text(400, t!("카드 번호가 숫자여야 합니다."));
                        }
                    }
                };
                let v = got.unwrap_or_else(
                    |message| serde_json::json!({ "type": "error", "message": message }),
                );
                return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
            }
            "/api/always" => {
                let v = match self.source.always_list() {
                    Ok(items) => serde_json::json!({ "type": "always", "items": items }),
                    Err(message) => serde_json::json!({ "type": "error", "message": message }),
                };
                return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
            }
            "/api/lang" => return self.lang_view(),
            MODEL_PATH => return self.model_view(),
            "/api/knowledge" => return self.knowledge(),
            "/api/setup" => return self.setup(req.query_value("fresh") == Some("1")),
            "/api/approvals" => return self.approvals(),
            MY_WORK_PATH => return self.my_work_reply(self.source.my_work()),
            FILL_PATH => return self.fill_reply(FillOp::View),
            "/api/session/messages" => {
                let Some(node) = req.query_value("node").and_then(|n| n.parse::<i64>().ok()) else {
                    return Resp::text(400, t!("노드 번호(node)가 숫자여야 합니다."));
                };
                let v = match self.source.turn_texts(node) {
                    Ok(items) => serde_json::json!({
                        "type": "messages",
                        "items": items,
                        "tools": self.source.turn_tools(node).unwrap_or_default(),
                        "cut": self.source.turn_cut(node),
                        "left": self.source.turn_left(node),
                    }),
                    Err(message) => serde_json::json!({ "type": "error", "message": message }),
                };
                return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
            }
            "/api/session/used" => {
                let num = |k: &str| req.query_value(k).and_then(|n| n.parse::<i64>().ok());
                let Some(node) = num("node") else {
                    return Resp::text(400, t!("노드 번호(node)가 숫자여야 합니다."));
                };
                let v = match num("turn") {
                    Some(turn) => self
                        .source
                        .used_detail(node, turn)
                        .map(|items| serde_json::json!({ "type": "used", "items": items })),
                    None => self
                        .source
                        .turn_used(node)
                        .map(|turns| serde_json::json!({ "type": "used", "turns": turns })),
                };
                let v = v.unwrap_or_else(
                    |message| serde_json::json!({ "type": "error", "message": message }),
                );
                return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
            }
            "/api/changes/raw" => return outbox::raw(&*self.source, req),
            "/api/changes" | "/api/changes/file" => {
                return match changes::route(&*self.source, req) {
                    Ok(v) => Resp::json(serde_json::to_vec(&v).unwrap_or_default()),
                    Err((status, why)) => Resp::text(status, &why),
                };
            }
            _ => {}
        }
        match read_request(&req.path, req) {
            Some(Ok(r)) => self.json(&r),
            Some(Err(why)) => Resp::text(400, why),
            None => Resp::text(404, t!("없는 주소입니다.")),
        }
    }

    fn write_route(&self, req: &Req) -> Resp {
        if let Some(r) = self.questions_write(&req.path, &req.body) {
            return r;
        }
        if req.path == "/api/onboard" {
            let Some(o) = &self.onboard else {
                return Resp::text(404, t!("없는 주소입니다."));
            };
            let op: OnboardOp = match parse(&req.body) {
                Ok(op) => op,
                Err(why) => return Resp::text(400, &why),
            };
            let v = match o.act(op, &|r| self.source.answer(r)) {
                Ok(v) => v,
                Err(message) => serde_json::json!({ "type": "error", "message": message }),
            };
            if v.get("stage").and_then(serde_json::Value::as_str) == Some("done") {
                self.ready.lock().unwrap_or_else(|e| e.into_inner()).stale = true;
            }
            return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
        }
        match req.path.as_str() {
            FINISH_PATH => return self.finish_card(&req.body),
            PUT_IN_PATH => {
                let b: PutInBody = match parse(&req.body) {
                    Ok(b) => b,
                    Err(why) => return Resp::text(400, &why),
                };
                return self.changed(self.source.put_in(b.number, &b.base, &b.tip, &b.left));
            }
            SEEN_PATH => {
                let b: SeenBody = match parse(&req.body) {
                    Ok(b) => b,
                    Err(why) => return Resp::text(400, &why),
                };
                return self.changed(self.source.seen(b.number, &b.text));
            }
            SAVE_PATH => {
                let b: SaveBody = match parse(&req.body) {
                    Ok(b) => b,
                    Err(why) => return Resp::text(400, &why),
                };
                return self.changed(self.source.save_late(b.number, &b.files));
            }
            PUT_IN_UNDO_PATH => {
                let b: PutInUndoBody = match parse(&req.body) {
                    Ok(b) => b,
                    Err(why) => return Resp::text(400, &why),
                };
                return self.changed(self.source.put_in_undo(b.number, &b.merge));
            }
            "/api/card/move" => {
                if let Some(r) = self.move_left(&req.body) {
                    return r;
                }
            }
            "/api/hr/decide" => return self.hr_decide(&req.body),
            MY_WORK_PATH => {
                let b: MyWorkBody = match parse(&req.body) {
                    Ok(b) => b,
                    Err(why) => return Resp::text(400, &why),
                };
                return self.my_work_reply(self.source.set_my_work(&b.work));
            }
            CHECK_PATH => {
                return match parse::<CheckOp>(&req.body) {
                    Ok(op) => {
                        let v = self.source.check(op).unwrap_or_else(
                            |message| serde_json::json!({ "type": "error", "message": message }),
                        );
                        Resp::json(serde_json::to_vec(&v).unwrap_or_default())
                    }
                    Err(why) => Resp::text(400, &why),
                };
            }
            path if path.starts_with(FILL_PATH) => {
                return match self.fill_op(path, &req.body) {
                    Ok(op) => self.fill_reply(op),
                    Err(why) => Resp::text(400, &why),
                };
            }
            setup::RUN_PATH => return self.setup_run(&req.body),
            setup::IDENTITY_PATH => return self.setup_identity(&req.body),
            "/api/personal/decide" => return self.personal_decide(&req.body),
            "/api/always/remove" => {
                let which: crate::always::Saved = match parse(&req.body) {
                    Ok(w) => w,
                    Err(why) => return Resp::text(400, &why),
                };
                let v = match self.source.always_remove(&which) {
                    Ok(()) => serde_json::json!({ "type": "removed" }),
                    Err(message) => serde_json::json!({ "type": "error", "message": message }),
                };
                return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
            }
            NO_ROLE_SEEN_PATH => {
                let b: NoRoleBody = match parse(&req.body) {
                    Ok(b) => b,
                    Err(why) => return Resp::text(400, &why),
                };
                let v = match self.source.no_role_seen(b.number) {
                    Ok(()) => serde_json::json!({ "type": "norole_seen" }),
                    Err(message) => serde_json::json!({ "type": "error", "message": message }),
                };
                return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
            }
            "/api/card/service" => {
                let b: ServiceBody = match parse(&req.body) {
                    Ok(b) => b,
                    Err(why) => return Resp::text(400, &why),
                };
                return self.changed(self.source.set_service(b.number, &b.service));
            }
            "/api/card/superseded/keep" => {
                let b: KeepBody = match parse(&req.body) {
                    Ok(b) => b,
                    Err(why) => return Resp::text(400, &why),
                };
                let v = match self.source.keep_old(b.old, b.new) {
                    Ok(()) => serde_json::json!({ "type": "kept" }),
                    Err(message) => serde_json::json!({ "type": "error", "message": message }),
                };
                return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
            }
            "/api/lang" => return self.lang_set(&req.body),
            MODEL_PATH => return self.model_set(&req.body),
            _ => {}
        }
        match write_request(&req.path, &req.body) {
            Some(Ok(Request::CardNew {
                title,
                service,
                feature,
                role,
                conditions,
                body,
                requester: None,
            })) => self.json(&Request::CardNew {
                title,
                service,
                feature,
                role,
                conditions,
                body,
                requester: self.requester(),
            }),
            Some(Ok(Request::ReadyStart { id, by: None })) => self.json(&Request::ReadyStart {
                id,
                by: self.requester(),
            }),
            Some(Ok(Request::CardRole {
                number,
                role,
                by: None,
            })) => self.json(&Request::CardRole {
                number,
                role,
                by: self.requester(),
            }),
            Some(Ok(Request::CardAssign {
                number,
                to,
                by: None,
                note,
            })) => self.json(&Request::CardAssign {
                number,
                to,
                by: self.requester(),
                note,
            }),
            Some(Ok(Request::CardComment {
                number,
                body,
                by: None,
            })) => self.json(&Request::CardComment {
                number,
                body,
                by: self.requester(),
            }),
            Some(Ok(Request::CardEdit {
                number,
                title,
                conditions,
                by: None,
                seen,
            })) => self.json(&Request::CardEdit {
                number,
                title,
                conditions,
                by: self.requester(),
                seen,
            }),
            Some(Ok(Request::Curator { op })) => {
                let op = match self.requester() {
                    Some(who) => op.with_by(who),
                    None => op,
                };
                self.json(&Request::Curator { op })
            }
            Some(Ok(r)) => self.json(&r),
            Some(Err(why)) => Resp::text(400, &why),
            None => Resp::text(404, t!("없는 주소입니다.")),
        }
    }

    fn folder_pick(&self, stream: &TcpStream, body: &[u8]) -> Resp {
        let (purpose, start) = match write_request(FOLDER_PICK_PATH, body) {
            Some(Ok(Request::PickFolder { purpose, start })) => (purpose, start),
            Some(Err(why)) => return Resp::text(400, &why),
            _ => return Resp::text(404, t!("없는 주소입니다.")),
        };
        let probe = stream.try_clone();
        let closed = || probe.as_ref().map_or(true, peer_closed);
        let resp = self.source.pick_folder(purpose, start.as_deref(), &closed);
        match serde_json::to_vec(&resp) {
            Ok(body) => Resp::json(body),
            Err(e) => Resp::text(503, &t!("응답을 JSON으로 바꾸지 못했습니다: {e}", e = e)),
        }
    }

    fn knowledge(&self) -> Resp {
        let resp = self.source.answer(&Request::KnowledgeShow);
        let mut v = serde_json::to_value(&resp).unwrap_or_default();
        if let Response::Knowledge { path: Some(p), .. } = &resp
            && let Some(name) = company_name(Path::new(p))
            && let Some(o) = v.as_object_mut()
        {
            o.insert("company".into(), serde_json::Value::String(name));
        }
        if let Response::Knowledge { path: Some(p), .. } = &resp
            && let Some(o) = v.as_object_mut()
        {
            let record = Path::new(p).join(".dendra").join("onboarding.json");
            o.insert("company_edit".into(), record.is_file().into());
        }
        Resp::json(serde_json::to_vec(&v).unwrap_or_default())
    }

    fn model_view(&self) -> Resp {
        let v = crate::meaning_model::view(self.source.lang_dir().as_deref());
        Resp::json(serde_json::to_vec(&v).unwrap_or_default())
    }

    fn model_set(&self, body: &[u8]) -> Resp {
        let b: ModelBody = match parse(body) {
            Ok(b) => b,
            Err(why) => return Resp::text(400, &why),
        };
        match self.source.model_turn(b.on) {
            Ok(()) => self.model_view(),
            Err(e) => Resp::text(503, &e),
        }
    }

    fn lang_view(&self) -> Resp {
        let (now, from) = lang::ui_source();
        let source = match from {
            lang::Source::Thread => "thread",
            lang::Source::Env => "env",
            lang::Source::Setting => "setting",
            lang::Source::Os => "os",
        };
        let saved = self
            .source
            .lang_dir()
            .and_then(|d| lang::saved(&d))
            .map(lang::Lang::code);
        let choices: Vec<_> = lang::ALL
            .iter()
            .map(|l| serde_json::json!({ "code": l.code(), "name": l.native() }))
            .collect();
        let v = serde_json::json!({
            "type": "lang", "lang": now.code(), "source": source, "saved": saved, "choices": choices,
        });
        Resp::json(serde_json::to_vec(&v).unwrap_or_default())
    }

    fn lang_set(&self, body: &[u8]) -> Resp {
        let b: LangBody = match parse(body) {
            Ok(b) => b,
            Err(why) => return Resp::text(400, &why),
        };
        let Some(l) = lang::ALL.iter().copied().find(|l| l.code() == b.lang) else {
            return Resp::text(400, t!("말은 en 또는 ko여야 합니다."));
        };
        let Some(dir) = self.source.lang_dir() else {
            return Resp::text(503, t!("이 데몬은 화면 말을 저장하지 못합니다."));
        };
        if let Err(e) = lang::save(&dir, l) {
            return Resp::text(503, &t!("화면 말을 저장하지 못했습니다: {e}", e = e));
        }
        self.lang_view()
    }

    fn permission(&self, body: &[u8], key: &str) -> Resp {
        let b: PermissionBody = match parse(body) {
            Ok(b) => b,
            Err(why) => return Resp::text(400, &why),
        };
        if b.request_id.is_empty()
            || b.request_id.len() > 100
            || !b
                .request_id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Resp::text(400, t!("허락 요청 id의 꼴이 아닙니다."));
        }
        let mine = {
            let asks = self.asks.lock().unwrap_or_else(|e| e.into_inner());
            asks.get(&b.request_id)
                .is_some_and(|(node, owner)| *node == b.node_id && owner == key)
        };
        if mine
            && b.allow
            && let Some(scripts) = self.source.script_changed(b.node_id, &b.request_id)
        {
            let v = serde_json::json!({ "type": "changed", "scripts": scripts });
            return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
        }
        {
            let mut asks = self.asks.lock().unwrap_or_else(|e| e.into_inner());
            match asks.get(&b.request_id) {
                None => {
                    let v = serde_json::json!({
                        "type": "error", "message": t!("이미 답했거나 끝난 허락 요청입니다.")
                    });
                    return Resp::json(serde_json::to_vec(&v).unwrap_or_default());
                }
                Some((node, owner)) if *node != b.node_id || owner != key => {
                    return Resp::text(403, t!("이 창에서 띄운 보내기의 허락 요청이 아닙니다."));
                }
                Some(_) => {
                    asks.remove(&b.request_id);
                }
            }
        }
        let keep = match (b.rest, b.always) {
            (true, _) => crate::always::Keep::Rest,
            (_, always) => always.into(),
        };
        let v = match self
            .source
            .answer_permission(b.node_id, &b.request_id, b.allow, keep)
        {
            Ok(allowed) => serde_json::json!({ "type": "answered", "allow": allowed }),
            Err(message) => serde_json::json!({ "type": "error", "message": message }),
        };
        Resp::json(serde_json::to_vec(&v).unwrap_or_default())
    }

    fn my_work_reply(&self, v: Result<serde_json::Value, String>) -> Resp {
        let v =
            v.unwrap_or_else(|message| serde_json::json!({ "type": "error", "message": message }));
        Resp::json(serde_json::to_vec(&v).unwrap_or_default())
    }

    fn fill_reply(&self, op: FillOp) -> Resp {
        let v = self
            .source
            .fill(op)
            .unwrap_or_else(|message| serde_json::json!({ "type": "error", "message": message }));
        Resp::json(serde_json::to_vec(&v).unwrap_or_default())
    }

    fn fill_op(&self, path: &str, body: &[u8]) -> Result<FillOp, String> {
        Ok(match &path[FILL_PATH.len()..] {
            "/add" => {
                let b: FillAddBody = parse(body)?;
                FillOp::Add {
                    name: b.name,
                    data: b.data,
                }
            }
            "/start" => parse::<EmptyBody>(body).map(|_| FillOp::Start)?,
            "/stop" => parse::<EmptyBody>(body).map(|_| FillOp::Stop)?,
            "/drop" => FillOp::Drop {
                doc: parse::<FillDropBody>(body)?.doc,
            },
            "/put" => FillOp::Put {
                picks: parse::<FillPutBody>(body)?.picks,
                by: self.requester(),
            },
            "/discard" => FillOp::Discard {
                ids: parse::<FillDiscardBody>(body)?.ids,
            },
            _ => return Err(t!("없는 주소입니다.").into()),
        })
    }

    fn requester(&self) -> Option<String> {
        crate::who::person_name(&self.knowledge_path()?)
    }

    fn knowledge_path(&self) -> Option<PathBuf> {
        let Response::Knowledge { path: Some(p), .. } = self.source.answer(&Request::KnowledgeShow)
        else {
            return None;
        };
        Some(PathBuf::from(p))
    }

    fn shown(&self, resp: &mut Response) {
        let repo = matches!(resp, Response::Curator { .. })
            .then(|| self.knowledge_path())
            .flatten();
        plain::response_in(resp, repo.as_deref());
    }

    fn changed(&self, mut resp: Response) -> Resp {
        self.shown(&mut resp);
        match serde_json::to_vec(&resp) {
            Ok(body) => Resp::json(body),
            Err(e) => Resp::text(503, &t!("응답을 JSON으로 바꾸지 못했습니다: {e}", e = e)),
        }
    }

    fn finish_card(&self, body: &[u8]) -> Resp {
        match parse::<CardFinishBody>(body) {
            Ok(b) => {
                let mut resp =
                    self.source
                        .finish_card(b.number, b.node_id, b.ledger_id, b.left.as_ref());
                plain::response(&mut resp);
                match serde_json::to_vec(&resp) {
                    Ok(body) => Resp::json(body),
                    Err(e) => Resp::text(503, &t!("응답을 JSON으로 바꾸지 못했습니다: {e}", e = e)),
                }
            }
            Err(why) => Resp::text(400, &why),
        }
    }

    fn move_left(&self, body: &[u8]) -> Option<Resp> {
        let b = parse::<CardMoveBody>(body).ok()?;
        if dendra_core::board::State::parse(&b.to) != Some(dendra_core::board::State::Done) {
            return None;
        }
        let notices = match self.source.settle_left(b.number, b.left.as_ref()) {
            Ok(n) => n,
            Err(message) => {
                let mut resp = Response::Error { message };
                plain::response(&mut resp);
                return Some(Resp::json(serde_json::to_vec(&resp).unwrap_or_default()));
            }
        };
        if notices.is_empty() {
            return None;
        }
        let Some(Ok(req)) = write_request("/api/card/move", body) else {
            return None;
        };
        let mut resp = self.source.answer(&req);
        if let Response::CardChange { change } = &mut resp {
            change.notices.splice(0..0, notices);
        }
        plain::response(&mut resp);
        Some(Resp::json(serde_json::to_vec(&resp).unwrap_or_default()))
    }

    fn json(&self, req: &Request) -> Resp {
        let mut resp = self.source.answer(req);
        self.shown(&mut resp);
        match serde_json::to_vec(&resp) {
            Ok(body) => Resp::json(body),
            Err(e) => Resp::text(503, &t!("응답을 JSON으로 바꾸지 못했습니다: {e}", e = e)),
        }
    }

    fn setup(&self, fresh: bool) -> Resp {
        let scope = self.scope();
        let ready_fresh = Duration::from_millis(self.ready_fresh_ms.load(Ordering::SeqCst));
        let mut r = self.ready.lock().unwrap_or_else(|e| e.into_inner());
        let due = r.stale
            || r.lang != Some(lang::ui())
            || match &r.last {
                None => true,
                Some((at, seen, _)) => {
                    *seen != scope || at.elapsed() >= if fresh { ready_fresh } else { READY_KEEP }
                }
            };
        if due && !r.running {
            r.running = true;
            r.stale = false;
            let ready = Arc::clone(&self.ready);
            let checker = Arc::clone(&self.checker);
            let spawned = std::thread::Builder::new()
                .name("web-ready".into())
                .spawn(move || {
                    let l = lang::ui();
                    let items = lang::with(l, || checker(&scope));
                    let mut r = ready.lock().unwrap_or_else(|e| e.into_inner());
                    r.last = Some((Instant::now(), scope, items));
                    r.lang = Some(l);
                    r.running = false;
                });
            if spawned.is_err() {
                r.running = false;
            }
        }
        let items = r
            .last
            .as_ref()
            .map(|(_, _, v)| v.clone())
            .unwrap_or_default();
        let checking = r.running || r.stale;
        drop(r);
        let job = self
            .job
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(setup::Job::view);
        let v = serde_json::json!({ "type": "setup", "checking": checking, "items": items, "job": job });
        Resp::json(serde_json::to_vec(&v).unwrap_or_default())
    }

    fn scope(&self) -> ready::Scope {
        let repo = match self.source.answer(&Request::KnowledgeShow) {
            Response::Knowledge { path: Some(p), .. } => Some(PathBuf::from(p)),
            _ => None,
        };
        let services = match self.source.answer(&Request::ServiceList) {
            Response::Services { services, .. } => services
                .into_iter()
                .map(|s| (s.name, PathBuf::from(s.repo)))
                .collect(),
            _ => Vec::new(),
        };
        ready::Scope { repo, services }
    }

    fn send_stream(&self, stream: TcpStream, body: &[u8], key: &str) {
        let mut stream = stream;
        let send: SendBody = match parse(body) {
            Ok(b) => b,
            Err(why) => {
                let _ = http::write_response(&mut stream, &Resp::text(400, &why));
                return linger(&mut stream);
            }
        };
        if send.message.trim().is_empty() {
            let _ =
                http::write_response(&mut stream, &Resp::text(400, t!("메시지가 비어 있습니다.")));
            return linger(&mut stream);
        }
        let Some(slot) = Slot::take(&self.sends, MAX_SENDS) else {
            let _ = http::write_response(
                &mut stream,
                &Resp::text(
                    503,
                    t!("보내기가 너무 많이 진행 중입니다. 잠시 뒤 다시 보내십시오."),
                ),
            );
            return linger(&mut stream);
        };
        let probe = stream.try_clone();
        let mine: Mutex<Vec<String>> = Mutex::new(Vec::new());
        if http::write_stream_head(&mut stream).is_ok() {
            let w = &stream;
            let on = |p: Progress| {
                let (name, data) = self.progress_event(p, send.node_id, key, &mine);
                let _ = event(w, name, &data);
            };
            let closed = || probe.as_ref().map_or(true, peer_closed);
            let mut resp = self.source.send(send.node_id, &send.message, &on, &closed);
            {
                let mut asks = self.asks.lock().unwrap_or_else(|e| e.into_inner());
                for id in mine.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                    asks.remove(id);
                }
            }
            plain::response(&mut resp);
            let data = serde_json::to_value(&resp).unwrap_or_default();
            let _ = event(w, "end", &data);
        }
        drop(slot);
        linger(&mut stream);
    }

    fn split_stream(&self, stream: TcpStream, body: &[u8], key: &str) {
        let mut stream = stream;
        let b: SplitRunBody = match parse(body) {
            Ok(b) => b,
            Err(why) => {
                let _ = http::write_response(&mut stream, &Resp::text(400, &why));
                return linger(&mut stream);
            }
        };
        let Some(slot) = Slot::take(&self.sends, MAX_SENDS) else {
            let _ = http::write_response(
                &mut stream,
                &Resp::text(
                    503,
                    t!("보내기가 너무 많이 진행 중입니다. 잠시 뒤 다시 보내십시오."),
                ),
            );
            return linger(&mut stream);
        };
        let probe = stream.try_clone();
        let mine: Mutex<Vec<String>> = Mutex::new(Vec::new());
        if http::write_stream_head(&mut stream).is_ok() {
            let w = Mutex::new(&stream);
            let on = |e: crate::split::Event| {
                let out = |name: &str, data: &serde_json::Value| {
                    let w = w.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = event(*w, name, data);
                };
                match e {
                    crate::split::Event::Stage(at, node) => {
                        out("stage", &serde_json::json!({ "at": at, "node_id": node }))
                    }
                    crate::split::Event::Turn(node, p) => {
                        let (name, mut data) = self.progress_event(p, node, key, &mine);
                        data["node_id"] = node.into();
                        out(name, &data)
                    }
                }
            };
            let closed = || probe.as_ref().map_or(true, peer_closed);
            let mut resp = self
                .source
                .split_run(b.number, b.plan, b.told.as_deref(), &on, &closed);
            {
                let mut asks = self.asks.lock().unwrap_or_else(|e| e.into_inner());
                for id in mine.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                    asks.remove(id);
                }
            }
            plain::response(&mut resp);
            let data = serde_json::to_value(&resp).unwrap_or_default();
            let _ = event(&stream, "end", &data);
        }
        drop(slot);
        linger(&mut stream);
    }

    fn progress_event(
        &self,
        p: Progress,
        node: i64,
        key: &str,
        mine: &Mutex<Vec<String>>,
    ) -> (&'static str, serde_json::Value) {
        match p {
            Progress::Started => ("start", serde_json::json!({ "node_id": node })),
            Progress::Assistant { text, tools, steps } => (
                "assistant",
                serde_json::json!({ "text": text, "tools": tools, "steps": steps }),
            ),
            Progress::Draft(text) => ("draft", serde_json::json!({ "text": text })),
            Progress::ToolDone { id, ok } => {
                ("tool_done", serde_json::json!({ "id": id, "ok": ok }))
            }
            Progress::Notices(mut notices) => {
                notices.iter_mut().for_each(plain::notice_words);
                ("notice", serde_json::json!({ "notices": notices }))
            }
            Progress::Finishing => ("finishing", serde_json::json!({})),
            Progress::Permission(a) => {
                self.asks
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(a.id.clone(), (node, key.to_string()));
                mine.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(a.id.clone());
                ("permission", serde_json::to_value(&*a).unwrap_or_default())
            }
        }
    }

    fn hr_plan_stream(&self, stream: TcpStream, body: &[u8]) {
        let mut stream = stream;
        let b: HrPlanBody = match parse(body) {
            Ok(b) => b,
            Err(why) => {
                let _ = http::write_response(&mut stream, &Resp::text(400, &why));
                return linger(&mut stream);
            }
        };
        let note = given(b.note);
        if note.as_ref().is_some_and(|n| n.chars().count() > 2000) {
            let _ = http::write_response(
                &mut stream,
                &Resp::text(400, t!("메모가 너무 깁니다(2000자까지).")),
            );
            return linger(&mut stream);
        }
        let Some(slot) = Slot::take(&self.sends, MAX_SENDS) else {
            let _ = http::write_response(
                &mut stream,
                &Resp::text(
                    503,
                    t!("보내기가 너무 많이 진행 중입니다. 잠시 뒤 다시 보내십시오."),
                ),
            );
            return linger(&mut stream);
        };
        let probe = stream.try_clone();
        if http::write_stream_head(&mut stream).is_ok()
            && event(&stream, "start", &serde_json::json!({})).is_ok()
        {
            let closed = || probe.as_ref().map_or(true, peer_closed);
            let mut resp = self
                .source
                .hr_plan(note.as_deref(), b.scope.as_deref(), &closed);
            plain::response(&mut resp);
            let data = serde_json::to_value(&resp).unwrap_or_default();
            let _ = event(&stream, "end", &data);
        }
        drop(slot);
        linger(&mut stream);
    }

    fn stream(&self, mut stream: TcpStream, key: &str) {
        let Some(_slot) = Slot::take(&self.events, MAX_EVENTS) else {
            let _ = http::write_response(
                &mut stream,
                &Resp::text(503, t!("알림 스트림이 너무 많습니다.")),
            );
            return linger(&mut stream);
        };
        let _window = crate::board_sync::Window::open();
        let mine = self.next_listener.fetch_add(1, Ordering::SeqCst);
        self.listeners
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.to_string(), mine);
        let ended = self.pump(&mut stream, key, mine).is_ok();
        {
            let mut l = self.listeners.lock().unwrap_or_else(|e| e.into_inner());
            if l.get(key) == Some(&mine) {
                l.remove(key);
            }
        }
        if ended {
            linger(&mut stream);
        }
    }

    fn listener_gone(&self, key: &str, mine: u64) -> Option<&'static str> {
        if !self.gate.alive(key) {
            return Some("closed");
        }
        let l = self.listeners.lock().unwrap_or_else(|e| e.into_inner());
        (l.get(key) != Some(&mine)).then_some("replaced")
    }

    fn pump(&self, w: &mut TcpStream, key: &str, mine: u64) -> std::io::Result<()> {
        http::write_stream_head(w)?;
        w.write_all(b"retry: 3000\n\n")?;
        let mut last: Option<Vec<u8>> = None;
        loop {
            if let Some(reason) = self.listener_gone(key, mine) {
                event(&*w, "bye", &serde_json::json!({ "reason": reason }))?;
                return Ok(());
            }
            let snap = self.snapshot();
            if last.as_ref() != Some(&snap) {
                w.write_all(b"event: change\ndata: ")?;
                w.write_all(&snap)?;
                w.write_all(b"\n\n")?;
                last = Some(snap);
            } else {
                w.write_all(b": \n\n")?;
            }
            w.flush()?;
            std::thread::sleep(TICK);
        }
    }

    fn snapshot(&self) -> Vec<u8> {
        let nodes = self.source.answer(&Request::NodeList);
        let running = self.source.answer(&Request::SessionRunning);
        let activity = self.source.answer(&Request::LedgerList {
            node_id: None,
            limit: Some(ACTIVITY),
        });
        let delegations = self
            .source
            .answer(&Request::Delegations { from_node: None });
        let mark = self.source.change_mark();
        serde_json::to_vec(&serde_json::json!({
            "nodes": nodes,
            "running": running,
            "activity": activity,
            "delegations": delegations,
            "mark": mark,
        }))
        .unwrap_or_default()
    }
}

fn company_name(repo: &Path) -> Option<String> {
    let path = repo.join("company").join("profile.md");
    if std::fs::metadata(&path).ok()?.len() > 64 * 1024 {
        return None;
    }
    dendra_core::personal::facts::company_name(&std::fs::read_to_string(&path).ok()?)
}

fn linger(stream: &mut TcpStream) {
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let until = Instant::now() + LINGER;
    let mut sink = [0u8; 4096];
    let mut left: usize = 256 * 1024;
    while left > 0 {
        let rest = until.saturating_duration_since(Instant::now());
        if rest.is_zero() || stream.set_read_timeout(Some(rest)).is_err() {
            break;
        }
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => left = left.saturating_sub(n),
        }
    }
}

struct Slot<'a>(&'a AtomicUsize);

impl<'a> Slot<'a> {
    fn take(count: &'a AtomicUsize, max: usize) -> Option<Slot<'a>> {
        if count.fetch_add(1, Ordering::SeqCst) >= max {
            count.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Slot(count))
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn peer_closed(s: &TcpStream) -> bool {
    let _ = s.set_read_timeout(Some(Duration::from_millis(20)));
    let mut b = [0u8; 1];
    match s.peek(&mut b) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => !matches!(
            e.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ),
    }
}

fn event(mut w: &TcpStream, name: &str, data: &serde_json::Value) -> std::io::Result<()> {
    let mut buf = format!("event: {name}\ndata: ").into_bytes();
    serde_json::to_writer(&mut buf, data).map_err(std::io::Error::other)?;
    buf.extend_from_slice(b"\n\n");
    w.write_all(&buf)?;
    w.flush()
}

fn body(r: &mut impl BufRead, req: &mut Req) -> Result<(), Resp> {
    let json = req.header("content-type").is_some_and(|t| {
        t.split(';')
            .next()
            .is_some_and(|t| t.trim() == "application/json")
    });
    if !json {
        return Err(Resp::text(
            415,
            t!("본문은 JSON(application/json)이어야 합니다."),
        ));
    }
    let max = if req.path == FILL_ADD_PATH {
        FILL_BODY_MAX
    } else {
        http::MAX_BODY
    };
    req.body = http::read_body(r, req, max).map_err(|Bad(st, why)| Resp::text(st, why))?;
    Ok(())
}

fn page(path: &str) -> Option<(&'static str, &'static str)> {
    Some(match path {
        "/" | "/index.html" => ("text/html; charset=utf-8", index(lang::ui())),
        "/lang.js" => ("text/javascript; charset=utf-8", lang_js(lang::ui())),
        "/app.css" => ("text/css; charset=utf-8", include_str!("web/page/app.css")),
        "/closed.css" => (
            "text/css; charset=utf-8",
            include_str!("web/page/closed.css"),
        ),
        "/app.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/app.js"),
        ),
        "/bots.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/bots.js"),
        ),
        "/approvals.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/approvals.js"),
        ),
        "/work.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/work.js"),
        ),
        "/setup.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/setup.js"),
        ),
        "/schedule.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/schedule.js"),
        ),
        "/questions.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/questions.js"),
        ),
        "/followup.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/followup.js"),
        ),
        "/curator.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/curator.js"),
        ),
        "/fill.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/fill.js"),
        ),
        "/check.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/check.js"),
        ),
        "/orgmap.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/orgmap.js"),
        ),
        "/team.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/team.js"),
        ),
        "/split.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/split.js"),
        ),
        "/hosting.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/hosting.js"),
        ),
        "/board.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/board.js"),
        ),
        "/agents.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/agents.js"),
        ),
        "/limits.js" => (
            "text/javascript; charset=utf-8",
            include_str!("web/page/limits.js"),
        ),
        "/fonts/LICENSE.txt" => (
            "text/plain; charset=utf-8",
            include_str!("web/page/fonts/LICENSE.txt"),
        ),
        "/fonts/NOTICE.txt" => (
            "text/plain; charset=utf-8",
            include_str!("web/page/fonts/NOTICE.txt"),
        ),
        _ => return None,
    })
}

const BROWSER_HEADER: &str = "X-Dendra-Browser";

const FONT_CACHE: &str = "public, max-age=31536000, immutable";

fn font(path: &str) -> Option<&'static [u8]> {
    Some(match path {
        "/fonts/1.3.9/Pretendard-Regular.woff2" => {
            include_bytes!("web/page/fonts/Pretendard-Regular.woff2")
        }
        "/fonts/1.3.9/Pretendard-Medium.woff2" => {
            include_bytes!("web/page/fonts/Pretendard-Medium.woff2")
        }
        "/fonts/1.3.9/Pretendard-SemiBold.woff2" => {
            include_bytes!("web/page/fonts/Pretendard-SemiBold.woff2")
        }
        "/fonts/1.3.9/Pretendard-Bold.woff2" => {
            include_bytes!("web/page/fonts/Pretendard-Bold.woff2")
        }
        _ => return None,
    })
}

const INDEX: &str = include_str!("web/page/index.html");
const LANG_JS: &str = include_str!("web/page/lang.js");
const KEY_SLOT: &str = r#"<meta name="dndr-key" content="">"#;

fn index(l: lang::Lang) -> &'static str {
    static EN: OnceLock<String> = OnceLock::new();
    static KO: OnceLock<String> = OnceLock::new();
    let cell = match l {
        lang::Lang::En => &EN,
        lang::Lang::Ko => &KO,
    };
    cell.get_or_init(|| render_html(INDEX, l))
}

fn render_html(src: &str, l: lang::Lang) -> String {
    let mut out = String::with_capacity(src.len() + src.len() / 4);
    let mut rest = src;
    while let Some(i) = rest.find("{{") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else {
            break;
        };
        out.push_str(&rest[..i]);
        out.push_str(&html_escape(&lang::text_of(l, &after[..j])));
        rest = &after[j + 2..];
    }
    out.push_str(rest);
    out.replacen(
        r#"<html lang="ko">"#,
        &format!(r#"<html lang="{}">"#, l.code()),
        1,
    )
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn lang_js(l: lang::Lang) -> &'static str {
    static EN: OnceLock<String> = OnceLock::new();
    static KO: OnceLock<String> = OnceLock::new();
    let cell = match l {
        lang::Lang::En => &EN,
        lang::Lang::Ko => &KO,
    };
    cell.get_or_init(|| {
        format!(
            "'use strict';\nwindow.DENDRA_LANG = \"{}\";\nwindow.DENDRA_T = {};\n{LANG_JS}",
            l.code(),
            lang::web_table(l).trim()
        )
    })
}

fn page_with_key(key: &str) -> String {
    debug_assert!(key.bytes().all(|b| b.is_ascii_hexdigit()));
    index(lang::ui()).replacen(
        KEY_SLOT,
        &format!(r#"<meta name="dndr-key" content="{key}">"#),
        1,
    )
}

pub fn read_request(path: &str, req: &Req) -> Option<Result<Request, &'static str>> {
    let num = |k: &str| req.query_value(k).and_then(|n| n.parse::<i64>().ok());
    Some(Ok(match path {
        "/api/ping" => Request::Ping,
        "/api/limits" => Request::Limits,
        "/api/knowledge" => Request::KnowledgeShow,
        "/api/nodes" => Request::NodeList,
        "/api/running" => Request::SessionRunning,
        "/api/delegations" => Request::Delegations { from_node: None },
        "/api/cards" => Request::CardList { state: None },
        "/api/board/sync" => Request::BoardSync {
            op: dendra_core::board::sync::SyncOp::Watch,
        },
        "/api/services" => Request::ServiceList,
        "/api/schedules" => Request::ScheduleList,
        "/api/roles" => Request::Roles {
            node: num("node"),
            card: req.query_value("card").and_then(|n| n.parse::<u32>().ok()),
            role: req
                .query_value("role")
                .and_then(changes::percent_decode)
                .as_deref()
                .map(str::trim)
                .filter(|r| !r.is_empty() && r.chars().count() <= 100)
                .map(String::from),
        },
        "/api/agents" => Request::Agents {
            op: AgentsOp::Show {
                node: num("node"),
                card: req.query_value("card").and_then(|n| n.parse::<u32>().ok()),
            },
        },
        "/api/split/marks" => Request::Split {
            op: dendra_core::proto::split::SplitOp::Marks,
        },
        "/api/split" => match req.query_value("n").and_then(|n| n.parse::<u32>().ok()) {
            Some(number) => Request::Split {
                op: dendra_core::proto::split::SplitOp::Show { number },
            },
            None => return Some(Err(t!("카드 번호가 필요합니다."))),
        },
        "/api/team" => Request::Team {
            op: dendra_core::proto::team::TeamOp::Show,
        },
        "/api/desk" => Request::Team {
            op: dendra_core::proto::team::TeamOp::Desk,
        },
        "/api/curator" => Request::Curator {
            op: CuratorOp::Status,
        },
        "/api/hosting" => Request::Hosting {
            op: HostingOp::Status {
                check: req.query_value("check") == Some("1"),
            },
        },
        "/api/card" => match req.query_value("n").and_then(|n| n.parse::<u32>().ok()) {
            Some(number) => Request::CardShow { number },
            None => return Some(Err(t!("카드 번호(n)가 숫자여야 합니다."))),
        },
        "/api/session" => match num("node") {
            Some(node_id) => Request::SessionShow { node_id },
            None => return Some(Err(t!("노드 번호(node)가 숫자여야 합니다."))),
        },
        "/api/ledger" => Request::LedgerList {
            node_id: num("node"),
            limit: Some(
                req.query_value("limit")
                    .and_then(|n| n.parse::<u32>().ok())
                    .unwrap_or(20)
                    .min(200),
            ),
        },
        "/api/ledger/entry" => match num("id") {
            Some(id) => Request::LedgerShow { id },
            None => return Some(Err(t!("대장 줄 번호(id)가 숫자여야 합니다."))),
        },
        "/api/personal" => Request::Personal { op: Op::List },
        "/api/personal/item" => match req.query_value("key").filter(|k| approve::key_ok(k)) {
            Some(key) => Request::Personal {
                op: Op::Show { key: key.into() },
            },
            None => return Some(Err(t!("항목 이름(key)이 맞지 않습니다."))),
        },
        _ => return None,
    }))
}

/// ([`Server::hr_plan_stream`]).
pub const HR_PLAN_PATH: &str = "/api/hr/plan";
pub const SPLIT_RUN_PATH: &str = "/api/split/run";
pub const FINISH_PATH: &str = "/api/card/finish";
pub const PUT_IN_PATH: &str = "/api/card/putin";
pub const SEEN_PATH: &str = "/api/card/seen";
pub const SAVE_PATH: &str = "/api/card/save";
pub const PUT_IN_UNDO_PATH: &str = "/api/card/putin/undo";
pub const PUT_IN_WAITING_PATH: &str = "/api/card/putin/waiting";
pub const NO_ROLE_PATH: &str = "/api/card/norole";
pub const NO_ROLE_SEEN_PATH: &str = "/api/card/norole/seen";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ServiceBody {
    number: u32,
    service: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeepBody {
    old: u32,
    new: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoRoleBody {
    number: u32,
}
pub const FOLDER_PICK_PATH: &str = "/api/folder/pick";

pub const REVEAL_PATH: &str = "/api/file/reveal";

pub const PERMISSION_PATH: &str = "/api/session/permission";

pub const CARD_TITLE_MAX: usize = 200;

pub fn write_request(path: &str, body: &[u8]) -> Option<Result<Request, String>> {
    Some(match path {
        "/api/card/new" => parse::<CardNewBody>(body).and_then(|b| {
            if b.title.trim().is_empty() {
                return Err(t!("카드 제목이 비어 있습니다.").into());
            }
            if b.title.trim().chars().count() > CARD_TITLE_MAX {
                return Err(t!(
                    "카드 제목은 {max}자까지입니다(지금 {n}자).",
                    max = CARD_TITLE_MAX,
                    n = b.title.trim().chars().count()
                ));
            }
            Ok(Request::CardNew {
                title: b.title,
                service: given(b.service),
                feature: given(b.feature),
                role: given(b.role),
                conditions: b
                    .conditions
                    .into_iter()
                    .filter(|c| !c.trim().is_empty())
                    .collect(),
                body: given(b.body),
                requester: None,
            })
        }),
        "/api/card/move" => parse::<CardMoveBody>(body).map(|b| Request::CardMove {
            number: b.number,
            to: b.to,
            by: given(b.by),
            reason: given(b.reason),
            waiting: given(b.waiting),
        }),
        "/api/card/role" => parse::<CardRoleBody>(body).and_then(|b| {
            let role = given(b.role);
            if role.as_ref().is_some_and(|r| r.chars().count() > 100) {
                return Err(t!("역할 이름이 너무 깁니다(100자까지).").into());
            }
            Ok(Request::CardRole {
                number: b.number,
                role,
                by: None,
            })
        }),
        "/api/card/edit" => parse::<CardEditBody>(body).and_then(|b| {
            let title = match b.title {
                Some(t) if t.trim().is_empty() => {
                    return Err(t!("카드 제목이 비어 있습니다.").into());
                }
                Some(t) => Some(t.trim().to_string()),
                None => None,
            };
            if title.as_ref().is_some_and(|t| t.chars().count() > EDIT_MAX) {
                return Err(t!("제목이 너무 깁니다(500자까지).").into());
            }
            let conditions = b.conditions.map(|cs| {
                cs.into_iter()
                    .map(|c| c.trim().to_string())
                    .filter(|c| !c.is_empty())
                    .collect::<Vec<_>>()
            });
            if let Some(cs) = &conditions {
                if cs.len() > EDIT_CONDITIONS {
                    return Err(t!("완료 조건이 너무 많습니다(30개까지).").into());
                }
                if cs.iter().any(|c| c.chars().count() > EDIT_MAX) {
                    return Err(t!("완료 조건 하나가 너무 깁니다(500자까지).").into());
                }
            }
            if title.is_none() && conditions.is_none() {
                return Err(t!("고칠 것(제목이나 완료 조건)이 없습니다.").into());
            }
            let seen = (b.seen_title.is_some() || b.seen_conditions.is_some()).then_some(
                dendra_core::board::merge::Seen {
                    title: b.seen_title,
                    conditions: b.seen_conditions,
                },
            );
            Ok(Request::CardEdit {
                number: b.number,
                title,
                conditions,
                by: None,
                seen,
            })
        }),
        "/api/service/add" => parse::<ServiceAddBody>(body).and_then(|b| {
            let (name, repo) = (b.name.trim().to_string(), b.repo.trim().to_string());
            if name.is_empty() || repo.is_empty() {
                return Err(t!("서비스 이름과 폴더를 모두 적으십시오.").into());
            }
            if name.chars().count() > 100 || repo.chars().count() > 400 {
                return Err(t!("서비스 이름이나 폴더가 너무 깁니다.").into());
            }
            dendra_core::paths::local_folder(&repo)?;
            Ok(Request::ServiceAdd { name, repo })
        }),
        FOLDER_PICK_PATH => parse::<FolderPickBody>(body).map(|b| Request::PickFolder {
            purpose: b.purpose,
            start: given(b.start),
        }),
        "/api/card/assign" => parse::<CardAssignBody>(body).and_then(|b| {
            let to = given(b.to).map(|t| t.trim().to_string());
            if to.as_ref().is_some_and(|t| t.chars().count() > 100) {
                return Err(t!("맡을 사람 이름이 너무 깁니다(100자까지).").into());
            }
            let note = given(b.note);
            if note
                .as_ref()
                .is_some_and(|n| n.chars().count() > dendra_core::board::COMMENT_MAX)
            {
                return Err(t!("댓글이 너무 깁니다(2000자까지).").into());
            }
            Ok(Request::CardAssign {
                number: b.number,
                to,
                by: None,
                note,
            })
        }),
        "/api/card/comment" => parse::<CardCommentBody>(body).and_then(|b| {
            if b.body.trim().is_empty() {
                return Err(t!("댓글이 비어 있습니다.").into());
            }
            if b.body.chars().count() > dendra_core::board::COMMENT_MAX {
                return Err(t!("댓글이 너무 깁니다(2000자까지).").into());
            }
            Ok(Request::CardComment {
                number: b.number,
                body: b.body,
                by: None,
            })
        }),
        "/api/board/sync" => parse::<EmptyBody>(body).map(|_| Request::BoardSync {
            op: dendra_core::board::sync::SyncOp::Now,
        }),
        "/api/board/sync/set" => parse::<BoardSyncSetBody>(body).and_then(|b| {
            use dendra_core::board::sync::{MAX_EVERY, MIN_EVERY, SyncOp};
            if b.every.is_some_and(|e| e < MIN_EVERY) {
                return Err(t!(
                    "주기는 {min}초보다 짧게 할 수 없습니다.",
                    min = MIN_EVERY
                ));
            }
            if b.every.is_some_and(|e| e > MAX_EVERY) {
                return Err(t!(
                    "주기는 {max}초보다 길게 할 수 없습니다.",
                    max = MAX_EVERY
                ));
            }
            Ok(Request::BoardSync {
                op: if b.on {
                    SyncOp::On { every: b.every }
                } else {
                    SyncOp::Off
                },
            })
        }),
        "/api/card/check" => parse::<CardCheckBody>(body).map(|b| Request::CardCheck {
            number: b.number,
            index: b.index,
            undo: b.undo,
            seen: Some(b.text),
            by: given(b.by),
        }),
        "/api/card/session" => parse::<CardBody>(body).map(|b| Request::CardSession {
            number: b.number,
            cwd: None,
        }),
        "/api/card/review" => parse::<CardReviewBody>(body).map(|b| Request::CardReview {
            number: b.number,
            fresh: false,
            role: b.role.filter(|r| !r.trim().is_empty()),
        }),
        "/api/agents/pick" => parse::<AgentPickBody>(body).map(|b| Request::Agents {
            op: AgentsOp::Pick {
                node: b.node_id,
                card: b.number,
                side: b.side,
            },
        }),
        "/api/agents/fresh" => parse::<AgentFreshBody>(body).map(|b| Request::Agents {
            op: AgentsOp::Fresh {
                card: b.number,
                side: b.side,
            },
        }),
        "/api/agents/company" => parse::<AgentCompanyBody>(body).map(|b| Request::Agents {
            op: AgentsOp::Company {
                default: b.default,
                other_reviews: b.other_reviews,
            },
        }),
        "/api/session/interrupt" => {
            parse::<NodeBody>(body).map(|b| Request::SessionInterrupt { node_id: b.node_id })
        }
        "/api/personal/copy" | "/api/personal/off" | "/api/personal/on" => parse::<KeysBody>(body)
            .and_then(|b| {
                approve::keys_ok(&b.keys)?;
                let keys = b.keys;
                Ok(Request::Personal {
                    op: match path {
                        "/api/personal/copy" => Op::Copy { keys },
                        "/api/personal/off" => Op::Off { keys },
                        _ => Op::On { keys },
                    },
                })
            }),
        "/api/ready/start" => {
            parse::<IdBody>(body).map(|b| Request::ReadyStart { id: b.id, by: None })
        }
        "/api/curator/run" => parse::<EmptyBody>(body).map(|_| Request::Curator {
            op: CuratorOp::Run { by: None },
        }),
        "/api/curator/decide" => parse::<CuratorDecideBody>(body).and_then(|b| {
            if b.approve && b.confirm.as_deref() != Some(approve::confirm_word()) {
                return Err(approve::confirm_refused());
            }
            Ok(Request::Curator {
                op: with_links(
                    b.links,
                    CuratorOp::Decide {
                        id: b.id,
                        approve: b.approve,
                        confirm: b.confirm,
                        by: None,
                    },
                ),
            })
        }),
        "/api/curator/edit" => parse::<CuratorEditBody>(body).and_then(|b| {
            if b.confirm.as_deref() != Some(approve::confirm_word()) {
                return Err(approve::confirm_refused());
            }
            Ok(Request::Curator {
                op: with_links(
                    b.links,
                    CuratorOp::EditAccept {
                        id: b.id,
                        text: b.text,
                        other: b.other,
                        rule: false,
                        replaces: None,
                        confirm: b.confirm,
                        by: None,
                    },
                ),
            })
        }),
        "/api/curator/shorten" => parse::<CuratorShortenBody>(body).and_then(|b| {
            if b.approve && b.confirm.as_deref() != Some(approve::confirm_word()) {
                return Err(approve::confirm_refused());
            }
            Ok(Request::Curator {
                op: CuratorOp::Shorten {
                    approve: b.approve,
                    shown: b.shown,
                    confirm: b.confirm,
                    by: None,
                },
            })
        }),
        "/api/curator/reopen" => parse::<CuratorIdBody>(body).map(|b| Request::Curator {
            op: CuratorOp::Reopen { id: b.id, by: None },
        }),
        "/api/curator/undo" => parse::<CuratorIdBody>(body).map(|b| Request::Curator {
            op: CuratorOp::Undo { id: b.id, by: None },
        }),
        "/api/curator/confirm" => parse::<CuratorConfirmBody>(body).map(|b| Request::Curator {
            op: with_links(
                b.links,
                match b.text {
                    Some(text) if b.approve => CuratorOp::EditAccept {
                        id: b.id,
                        text,
                        other: false,
                        rule: true,
                        replaces: b.replaces,
                        confirm: b.confirm,
                        by: None,
                    },
                    _ => CuratorOp::Confirm {
                        id: b.id,
                        approve: b.approve,
                        replaces: b.replaces,
                        confirm: b.confirm,
                        by: None,
                    },
                },
            ),
        }),
        "/api/curator/links" => parse::<CuratorLinksBody>(body).map(|b| Request::Curator {
            op: CuratorOp::LinksAccept {
                id: b.id,
                keys: b.keys,
                by: None,
            },
        }),
        "/api/curator/linksask" => parse::<CuratorIdBody>(body).map(|b| Request::Curator {
            op: CuratorOp::LinksAsk { id: b.id },
        }),
        "/api/curator/linkscard" => parse::<CuratorCardBody>(body).map(|b| Request::Curator {
            op: CuratorOp::LinksCard {
                id: b.id,
                service: b.service,
                card: b.card,
            },
        }),
        "/api/facts/accept" => parse::<FactsAcceptBody>(body).map(|b| Request::Curator {
            op: with_links(
                b.links,
                CuratorOp::FactsAccept {
                    id: b.id,
                    shown: b.shown,
                    picks: b.picks,
                    by: None,
                },
            ),
        }),
        "/api/team/taker" => parse::<TeamTakerBody>(body).map(|b| Request::Team {
            op: dendra_core::proto::team::TeamOp::Taker { title: b.title },
        }),
        "/api/team/persona" => parse::<TeamPersonaBody>(body).map(|b| Request::Team {
            op: dendra_core::proto::team::TeamOp::Persona {
                role: b.role,
                values: b.values,
            },
        }),
        "/api/team/remove" => parse::<TeamRemoveBody>(body).map(|b| Request::Team {
            op: dendra_core::proto::team::TeamOp::Remove { role: b.role },
        }),
        "/api/team/nosuggest" => parse::<EmptyBody>(body).map(|_| Request::Team {
            op: dendra_core::proto::team::TeamOp::NoSuggest,
        }),
        "/api/team/keepline" => parse::<KeepLineBody>(body).map(|b| Request::Team {
            op: dendra_core::proto::team::TeamOp::KeepLine { line: b.line },
        }),
        "/api/team/apply" => parse::<TeamApplyBody>(body).map(|b| Request::Team {
            op: dendra_core::proto::team::TeamOp::Apply {
                edits: b.edits,
                dry: b.dry,
            },
        }),
        "/api/team/undo" => parse::<EmptyBody>(body).map(|_| Request::Team {
            op: dendra_core::proto::team::TeamOp::Undo,
        }),
        "/api/team/redo" => parse::<EmptyBody>(body).map(|_| Request::Team {
            op: dendra_core::proto::team::TeamOp::Redo,
        }),
        "/api/split/edit" => parse::<SplitEditBody>(body).map(|b| Request::Split {
            op: dendra_core::proto::split::SplitOp::Edit {
                number: b.number,
                index: b.index,
                role: b.role,
                remove: b.remove,
            },
        }),
        "/api/split/revise" => parse::<SplitReviseBody>(body).map(|b| Request::Split {
            op: dendra_core::proto::split::SplitOp::Revise {
                number: b.number,
                to: b.to,
                text: b.text,
            },
        }),
        "/api/split/stop" => parse::<CardBody>(body).map(|b| Request::Split {
            op: dendra_core::proto::split::SplitOp::Stop { number: b.number },
        }),
        "/api/team/auto" => parse::<TeamAutoBody>(body).map(|b| Request::Team {
            op: dendra_core::proto::team::TeamOp::Auto {
                look: b.look,
                again: b.again,
                split: b.split,
            },
        }),
        "/api/team/goal" => parse::<TeamGoalBody>(body).map(|b| Request::Team {
            op: dendra_core::proto::team::TeamOp::Goal {
                company: b.company,
                services: b.services,
                confirm: b.confirm,
            },
        }),
        "/api/curator/place" => parse::<CuratorPlaceBody>(body).map(|b| Request::Curator {
            op: CuratorOp::RulePlace {
                id: b.id,
                file: b.file,
            },
        }),
        "/api/facts/fill" => parse::<FactsFillBody>(body).map(|b| Request::Curator {
            op: CuratorOp::FactsFill {
                lines: b.lines,
                by: None,
            },
        }),
        "/api/facts/edit" => parse::<FactEditBody>(body).map(|b| Request::Curator {
            op: CuratorOp::FactEdit {
                old: b.old,
                name: b.name,
                value: b.value,
                tried: b.tried,
                owner: b.owner,
                by: None,
            },
        }),
        "/api/curator/revoke" => parse::<CuratorRevokeBody>(body).map(|b| Request::Curator {
            op: CuratorOp::Revoke {
                line: b.line,
                what: b.what,
                by: None,
            },
        }),
        "/api/hosting/sync" => parse::<HostingSyncBody>(body).map(|b| Request::Hosting {
            op: HostingOp::Sync {
                repo: given(b.repo),
                keep_theirs: b.keep_theirs,
            },
        }),
        "/api/hosting/share" => parse::<HostingShareBody>(body).map(|b| Request::Hosting {
            op: HostingOp::Share {
                repo: given(b.repo),
                title: None,
            },
        }),
        "/api/hosting/me" => parse::<HostingMeBody>(body).map(|b| Request::Hosting {
            op: HostingOp::Me { role: Some(b.role) },
        }),
        _ => return None,
    })
}

const MY_WORK_PATH: &str = "/api/my-work";

pub const FILL_PATH: &str = "/api/curator/fill";
pub const CHECK_PATH: &str = "/api/curator/check";
const FILL_ADD_PATH: &str = "/api/curator/fill/add";
const FILL_BODY_MAX: u64 = 7 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FillAddBody {
    name: String,
    data: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FillDropBody {
    doc: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FillPutBody {
    picks: Vec<crate::curator::fill::Pick>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FillDiscardBody {
    ids: Vec<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MyWorkBody {
    work: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HostingMeBody {
    role: dendra_core::hosting::me::PersonRole,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HostingSyncBody {
    #[serde(default)]
    repo: Option<String>,
    #[serde(default)]
    keep_theirs: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HostingShareBody {
    #[serde(default)]
    repo: Option<String>,
}

fn parse<T: for<'de> Deserialize<'de>>(body: &[u8]) -> Result<T, String> {
    serde_json::from_slice(body).map_err(|e| t!("요청 본문을 읽을 수 없습니다: {e}", e = e))
}

fn given(v: Option<String>) -> Option<String> {
    v.filter(|s| !s.trim().is_empty())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardNewBody {
    title: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    conditions: Vec<String>,
    #[serde(default)]
    service: Option<String>,
    #[serde(default)]
    feature: Option<String>,
    #[serde(default)]
    role: Option<String>,
}

const EDIT_MAX: usize = 500;
const EDIT_CONDITIONS: usize = 30;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardEditBody {
    number: u32,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    conditions: Option<Vec<String>>,
    #[serde(default)]
    seen_title: Option<String>,
    #[serde(default)]
    seen_conditions: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardAssignBody {
    number: u32,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardCommentBody {
    number: u32,
    body: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoardSyncSetBody {
    on: bool,
    #[serde(default)]
    every: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardRoleBody {
    number: u32,
    #[serde(default)]
    role: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ServiceAddBody {
    name: String,
    repo: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FolderPickBody {
    purpose: dendra_core::proto::FolderPurpose,
    #[serde(default)]
    start: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HrPlanBody {
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardMoveBody {
    number: u32,
    to: String,
    #[serde(default)]
    by: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    waiting: Option<String>,
    #[serde(default)]
    left: Option<Left>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardFinishBody {
    number: u32,
    node_id: i64,
    ledger_id: i64,
    #[serde(default)]
    left: Option<Left>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Left {
    pub commit: bool,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutInBody {
    number: u32,
    base: String,
    tip: String,
    #[serde(default)]
    left: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveBody {
    number: u32,
    files: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SeenBody {
    number: u32,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutInUndoBody {
    number: u32,
    merge: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardCheckBody {
    number: u32,
    index: usize,
    #[serde(default)]
    undo: bool,
    text: String,
    #[serde(default)]
    by: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardBody {
    number: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentPickBody {
    #[serde(default)]
    node_id: Option<i64>,
    #[serde(default)]
    number: Option<u32>,
    side: Option<Side>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentFreshBody {
    number: u32,
    side: Side,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentCompanyBody {
    default: Option<Side>,
    other_reviews: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardReviewBody {
    number: u32,
    #[serde(default)]
    role: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyBody {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CuratorLinksBody {
    id: u32,
    keys: Vec<String>,
}

fn with_links(keys: Option<Vec<String>>, op: CuratorOp) -> CuratorOp {
    match keys {
        None => op,
        Some(keys) => CuratorOp::WithLinks {
            keys,
            inner: Box::new(op),
        },
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CuratorIdBody {
    id: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CuratorCardBody {
    id: u32,
    service: String,
    card: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CuratorShortenBody {
    approve: bool,
    shown: String,
    #[serde(default)]
    confirm: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CuratorDecideBody {
    #[serde(default)]
    links: Option<Vec<String>>,
    id: u32,
    approve: bool,
    #[serde(default)]
    confirm: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CuratorEditBody {
    #[serde(default)]
    links: Option<Vec<String>>,
    id: u32,
    text: String,
    #[serde(default)]
    other: bool,
    #[serde(default)]
    confirm: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CuratorConfirmBody {
    #[serde(default)]
    links: Option<Vec<String>>,
    #[serde(default)]
    text: Option<String>,
    id: u32,
    approve: bool,
    #[serde(default)]
    replaces: Option<String>,
    #[serde(default)]
    confirm: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactsAcceptBody {
    #[serde(default)]
    links: Option<Vec<String>>,
    id: u32,
    shown: Vec<String>,
    picks: Vec<dendra_core::proto::curator::FactPick>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactsFillBody {
    lines: Vec<dendra_core::proto::curator::FactFill>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CuratorPlaceBody {
    id: u32,
    file: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TeamTakerBody {
    title: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TeamPersonaBody {
    role: String,
    values: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TeamApplyBody {
    edits: Vec<dendra_core::proto::team::Edit>,
    #[serde(default)]
    dry: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TeamRemoveBody {
    role: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitEditBody {
    number: u32,
    index: usize,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    remove: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitReviseBody {
    number: u32,
    to: usize,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitRunBody {
    number: u32,
    #[serde(default)]
    plan: bool,
    #[serde(default)]
    told: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TeamAutoBody {
    #[serde(default)]
    look: Option<bool>,
    #[serde(default)]
    again: Option<bool>,
    #[serde(default)]
    split: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TeamGoalBody {
    company: Vec<String>,
    #[serde(default)]
    services: Vec<(String, String)>,
    #[serde(default)]
    confirm: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeepLineBody {
    line: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactEditBody {
    #[serde(default)]
    owner: Option<String>,
    #[serde(default)]
    tried: bool,
    #[serde(default)]
    old: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    value: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CuratorRevokeBody {
    line: u32,
    what: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdBody {
    id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeBody {
    node_id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PermissionBody {
    node_id: i64,
    request_id: String,
    allow: bool,
    #[serde(default)]
    always: bool,
    #[serde(default)]
    rest: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeysBody {
    keys: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LangBody {
    lang: String,
}

const MODEL_PATH: &str = "/api/model";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelBody {
    on: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendBody {
    node_id: i64,
    message: String,
}
