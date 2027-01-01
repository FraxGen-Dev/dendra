mod agents;
mod allow;
mod always;
mod board_sync;
mod cards;
mod curator;
mod delegate;
mod desk;
mod done_mark;
pub mod duty;
mod folder_pick;
mod handoff;
mod hosting;
mod hr;
mod in_turn;
mod install;
mod limits;
mod look;
mod meaning_model;
mod papers;
mod personal;
#[cfg(all(test, windows))]
#[path = "../../dendra-core/src/plain_token.rs"]
mod plain_token;
mod ready;
mod report;
mod results;
mod roles;
#[cfg(test)]
#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;
mod script_peek;
mod session;
mod shot;
mod split;
mod table;
mod team;
mod touched;
mod transcript;
mod unattended;
mod used;
mod web;
mod who;
mod words;

use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dendra_core::adapter::Adapter;
use dendra_core::adapter::claude::ClaudeAdapter;
use dendra_core::adapter::codex::CodexAdapter;
use dendra_core::ipc::{self, Listener};
use dendra_core::paths;
use dendra_core::proto::{self, Request, Response};
use dendra_core::store::Store;
use dendra_core::t;

use session::Sessions;

pub use folder_pick::{CHILD_ARG as PICK_FOLDER_ARG, child_main as pick_folder_child};
pub use web::{ChainOp, OnboardOp, Onboarding};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const ENV_AGENT: &str = "DENDRA_AGENT";

fn one_agent() -> Result<Option<Box<dyn Adapter>>, String> {
    match std::env::var(ENV_AGENT).unwrap_or_default().as_str() {
        "" => Ok(None),
        "claude" => Ok(Some(Box::new(ClaudeAdapter))),
        "codex" => Ok(Some(Box::new(CodexAdapter::default()))),
        v => Err(t!(
            "{name}의 값을 알 수 없습니다: {v} (claude, codex)",
            name = ENV_AGENT,
            v = v
        )),
    }
}

pub fn run(data_dir: Option<PathBuf>) -> Result<(), String> {
    run_with(data_dir, None)
}

pub fn run_with(
    data_dir: Option<PathBuf>,
    onboard: Option<Arc<dyn Onboarding>>,
) -> Result<(), String> {
    #[cfg(windows)]
    if let Err(e) = dendra_core::proc::own_files_as_user() {
        eprintln!("dndr daemon: own_files_as_user: {e}");
    }
    let dir = paths::data_dir(data_dir)?;
    paths::create_data_dir(&dir).map_err(|e| {
        t!(
            "데이터 폴더를 만들 수 없습니다: {path}: {e}",
            path = dir.display(),
            e = e
        )
    })?;
    let dir = paths::canonical_data_dir(&dir).map_err(|e| {
        t!(
            "데이터 폴더의 최종 경로를 얻을 수 없습니다: {path}: {e}",
            path = dir.display(),
            e = e
        )
    })?;

    dendra_core::lang::init(&dir);

    let _lock = lock_data_dir(&dir)?;

    let pipe = paths::pipe_name(&dir);
    #[cfg(unix)]
    if !std::path::Path::new(&pipe).starts_with(&dir) {
        eprintln!(
            "dndr daemon: {}",
            t!(
                "소켓을 데이터 폴더 밖에 둔다({pipe}). 경로가 길거나, 데이터 폴더를 그룹이나 다른 사용자가 쓸 수 있다.",
                pipe = pipe
            )
        );
    }
    let mut listener = Listener::bind(&pipe).map_err(|e| format!("{e} ({pipe})"))?;
    let store = Store::open(&paths::db_path(&dir))?;
    for note in store.migration_notes() {
        eprintln!(
            "dndr daemon: {}",
            t!("DB 판을 올렸다. 외래 키 확인: {note}", note = note)
        );
    }
    let n = store.close_unfinished_turns("daemon_stopped")?;
    if n > 0 {
        eprintln!(
            "dndr daemon: {}",
            t!(
                "지난 실행에서 끝나지 않은 턴 {n}개를 daemon_stopped로 닫았다.",
                n = n
            )
        );
    }
    store.cut_unrecorded_turns("daemon_stopped")?;
    let n = store.close_open_delegations()?;
    if n > 0 {
        eprintln!(
            "dndr daemon: {}",
            t!(
                "지난 실행에서 끝나지 않은 맡긴 일 {n}개를 끝난 것으로 적었다.",
                n = n
            )
        );
    }
    let backup = transcript::Backup::new(dir.join("transcripts"));
    let sessions = Arc::new({
        let s = match one_agent()? {
            Some(a) => Sessions::new(store, a, backup),
            None => Sessions::new(store, Box::new(ClaudeAdapter), backup).with_codex(
                Box::new(CodexAdapter::default()),
                Box::new(agents::look_here),
            ),
        };
        let s = s
            .with_worktrees(dir.join("worktrees"))
            .with_data(dir.clone())
            .with_fold(session::FoldMode::from_env())
            .with_onboarding(onboard.clone());
        let exe = std::env::current_exe().map_err(|e| e.to_string());
        let s = match &exe {
            Ok(e) => s.with_dndr_source(e.clone()),
            Err(_) => s,
        };
        match exe.and_then(|exe| dendra_core::personal::agent_bin(&dir, &exe)) {
            Ok(dndr) => s.with_dndr(dndr),
            Err(e) => {
                let n = t!(
                    "에이전트에게 dndr을 알리지 않았습니다. 에이전트는 카드를 스스로 체크하거나 검토로 옮기지 못하고, \
                     사람이 합니다: {e}",
                    e = e
                );
                eprintln!("dndr daemon: {n}");
                s.with_notice(n)
            }
        }
    });

    keep_warm(Arc::clone(&sessions));
    meaning_model::keep(Arc::clone(&sessions));

    if let Ok(Some(repo)) = sessions.knowledge_repo() {
        let since = std::time::SystemTime::now() - std::time::Duration::from_secs(7 * 24 * 3600);
        match dendra_core::board::git::repair_zeroed(&repo, since) {
            Ok(fixed) => {
                for path in fixed {
                    eprintln!(
                        "dndr daemon: {}",
                        t!(
                            "갑자기 꺼지며 깨진 파일을 마지막에 저장된 글로 되살렸다: {path}",
                            path = path
                        )
                    );
                }
            }
            Err(e) => eprintln!("dndr daemon: {e}"),
        }
    }

    unattended::start(Arc::clone(&sessions), unattended::TICK);

    board_sync::start(Arc::clone(&sessions));

    let web = Arc::new(web::Web::with_onboarding(onboard));

    eprintln!(
        "dndr daemon: {}",
        t!(
            "시작. 데이터 폴더 {dir}, 파이프 {pipe}",
            dir = dir.display(),
            pipe = pipe
        )
    );

    loop {
        let conn = match listener.accept() {
            Ok(c) => c,
            Err(e) => {
                eprintln!(
                    "dndr daemon: {}",
                    t!("연결을 받지 못했다(계속 받는다): {e}", e = e)
                );
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            }
        };
        let chain = ipc::peer(&conn).and_then(|p| sessions.turn_chain_of(&p));
        let sessions = Arc::clone(&sessions);
        let web = Arc::clone(&web);
        std::thread::spawn(move || {
            if let Err(e) = serve(conn, chain, &sessions, &web) {
                eprintln!("dndr daemon: {}", t!("연결 처리 실패: {e}", e = e));
            }
        });
    }
}

const WARM_TICK: std::time::Duration = std::time::Duration::from_secs(1);

fn keep_warm(sessions: Arc<Sessions>) {
    let mine = Arc::clone(&sessions);
    std::thread::spawn(move || {
        let sessions = mine;
        let mut papers_done = Vec::new();
        loop {
            if let Ok(Some(repo)) = sessions.knowledge_repo() {
                let all = sessions.store().services().unwrap_or_default();
                let now: Vec<_> = all
                    .into_iter()
                    .map(|s| {
                        let head = dendra_core::git::quick_head(std::path::Path::new(&s.repo));
                        (s.name, s.repo, head)
                    })
                    .collect();
                if now != papers_done {
                    papers::warm(&sessions, &repo);
                    papers_done = now;
                }
            }
            std::thread::sleep(WARM_TICK);
        }
    });
    std::thread::spawn(move || {
        let mut done = None;
        loop {
            if let Ok(Some(repo)) = sessions.knowledge_repo()
                && let Some(head) = dendra_core::git::quick_head(&repo)
            {
                let now = Some((repo, head));
                if now != done {
                    if let Some((repo, _)) = &now
                        && let Err(e) = dendra_core::personal::index::warm(repo)
                    {
                        eprintln!("dndr daemon: {e}");
                    }
                    done = now;
                }
            }
            std::thread::sleep(WARM_TICK);
        }
    });
}

fn lock_data_dir(dir: &std::path::Path) -> Result<File, String> {
    let path = paths::lock_path(dir);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| {
            t!(
                "잠금 파일을 열 수 없습니다: {path}: {e}",
                path = path.display(),
                e = e
            )
        })?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(t!(
            "같은 데이터 폴더를 쓰는 데몬이 이미 실행 중입니다 ({path}){hint}",
            path = path.display(),
            hint = socket_hint(dir)
        )),
        Err(std::fs::TryLockError::Error(e)) => Err(t!(
            "잠금 파일을 잠글 수 없습니다: {path}: {e}",
            path = path.display(),
            e = e
        )),
    }
}

#[cfg(unix)]
fn socket_hint(dir: &std::path::Path) -> String {
    let pipe = paths::pipe_name(dir);
    let reachable = || {
        !matches!(
            ipc::connect(&pipe, std::time::Duration::from_millis(200)),
            Err(e) if ipc::is_not_running(&e)
        )
    };
    if reachable_within(
        &reachable,
        SOCKET_GRACE,
        std::time::Duration::from_millis(100),
    ) {
        String::new()
    } else {
        unreachable_hint(&pipe, cfg!(target_os = "macos"))
    }
}

#[cfg(not(unix))]
fn socket_hint(_dir: &std::path::Path) -> String {
    String::new()
}

#[cfg_attr(not(unix), allow(dead_code))]
const SOCKET_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg_attr(not(unix), allow(dead_code))]
fn reachable_within(
    probe: &dyn Fn() -> bool,
    grace: std::time::Duration,
    step: std::time::Duration,
) -> bool {
    let end = std::time::Instant::now() + grace;
    loop {
        if probe() {
            return true;
        }
        if std::time::Instant::now() >= end {
            return false;
        }
        std::thread::sleep(step);
    }
}

#[cfg_attr(not(unix), allow(dead_code))]
fn unreachable_hint(pipe: &str, macos: bool) -> String {
    let mut s = t!(
        ". 그러나 소켓({pipe})으로는 그 데몬에 닿지 않습니다. 데몬을 띄운 뒤 데이터 폴더의 권한이 바뀌었으면(그룹이나 \
         다른 사람이 쓸 수 있는지에 따라 소켓 자리가 달라집니다) 권한을 되돌리면 다시 닿습니다",
        pipe = pipe
    );
    if macos {
        s.push_str(t!(
            ". macOS에서는 소켓 자리가 TMPDIR에 따라서도 달라집니다. 데몬을 띄운 셸과 TMPDIR이 다르면 그 TMPDIR로 \
             다시 하십시오(권한을 되돌려도 닿지 않습니다)"
        ));
    }
    s.push_str(t!(
        ". 새 자리로 쓰려면 데몬에 닿는 상태로 되돌려 `dndr daemon stop`으로 데몬을 끝낸 뒤 다시 띄우십시오"
    ));
    s
}

#[cfg(test)]
mod hint_tests {
    use super::*;
    use std::cell::Cell;
    use std::time::Duration;

    #[test]
    fn 막_뜨는_데몬은_기다려_보고_닿지_않을_때만_알린다() {
        let n = Cell::new(0);
        let soon = || {
            n.set(n.get() + 1);
            n.get() >= 3
        };
        assert!(reachable_within(
            &soon,
            Duration::from_secs(2),
            Duration::from_millis(5)
        ));
        let t = std::time::Instant::now();
        assert!(!reachable_within(
            &|| false,
            Duration::from_millis(200),
            Duration::from_millis(20)
        ));
        assert!(t.elapsed() >= Duration::from_millis(200));
    }

    #[test]
    fn 닿지_않을_때의_알림은_까닭을_나눠_적는다() {
        let pipe = "/tmp/dendra-1000/한글 폴더.sock";
        let linux = unreachable_hint(pipe, false);
        assert!(linux.contains("닿지 않습니다"), "{linux}");
        assert!(linux.contains("권한을 되돌리면 다시 닿습니다"), "{linux}");
        assert!(!linux.contains("TMPDIR"), "{linux}");
        let mac = unreachable_hint(pipe, true);
        assert!(mac.contains("TMPDIR"), "{mac}");
        assert!(mac.contains("권한을 되돌려도 닿지 않습니다"), "{mac}");
        assert!(mac.contains(pipe), "{mac}");
    }
}

fn serve(
    conn: File,
    chain: Option<Vec<i64>>,
    sessions: &Arc<Sessions>,
    web: &web::Web,
) -> io::Result<()> {
    let read: Request = match proto::read_line(&conn) {
        Ok(r) => r,
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            let resp = Response::Error {
                message: t!("요청을 해석할 수 없습니다: {e}", e = e),
            };
            return reply(&conn, &resp);
        }
        Err(e) => return Err(e),
    };

    let req = match in_turn::guard(&read, sessions, chain.as_deref()) {
        Ok(Some(r)) => r,
        Ok(None) => read,
        Err(message) => return reply(&conn, &Response::Error { message }),
    };
    let outside = chain.as_ref().is_some_and(|c| c.is_empty());
    let chain = chain.unwrap_or_default();
    let by = session::RunBy {
        cause_ref: chain
            .first()
            .map(|n| t!("노드 {n}의 에이전트 턴 안에서 보냄", n = n)),
        via: chain.clone(),
        ..session::RunBy::person()
    };

    let mut waited: Vec<i64> = Vec::new();

    let resp = match &req {
        Request::SessionSend {
            node_id,
            message,
            options,
        } if !chain.is_empty() => {
            delegate::start(sessions, &chain, *node_id, message, &options.asked())
        }
        Request::SessionSend {
            node_id,
            message,
            options,
        } => match send_while_client_present(
            &conn,
            sessions,
            *node_id,
            message,
            &options.asked(),
            &by,
        ) {
            Ok(mut report) => {
                if let Some(n) = hr::first_send_notice(sessions, *node_id) {
                    report.notices.push(n);
                }
                Response::Turn {
                    report: Box::new(report),
                }
            }
            Err(message) => Response::Error { message },
        },
        Request::Hr {
            op: dendra_core::proto::hr::HrOp::Decide { approve: true, .. },
        }
        | Request::Team {
            op: dendra_core::proto::team::TeamOp::Goal { .. },
        }
        | Request::Curator {
            op:
                dendra_core::proto::curator::CuratorOp::Decide { approve: true, .. }
                | dendra_core::proto::curator::CuratorOp::EditAccept { .. }
                | dendra_core::proto::curator::CuratorOp::WithLinks { .. }
                | dendra_core::proto::curator::CuratorOp::LinksAccept { .. }
                | dendra_core::proto::curator::CuratorOp::LinksAsk { .. }
                | dendra_core::proto::curator::CuratorOp::Shorten { approve: true, .. },
        } if staff(sessions) => Response::Error {
            message: dendra_core::hosting::words::staff_cannot_approve(),
        },
        Request::Hr { op } => {
            let by = hr::plan_by(&by);
            hr::handle(sessions, op, &|node_id, message, opts| {
                send_while_client_present(&conn, sessions, node_id, message, opts, &by)
            })
        }
        Request::WebOpen => match web.open(sessions) {
            Ok(url) => Response::Web { url },
            Err(message) => Response::Error { message },
        },
        Request::SessionWait {
            delegation,
            timeout_secs,
        } => {
            let (r, marks) = delegate::wait(sessions, *delegation, *timeout_secs, &chain, &|| {
                ipc::peer_closed(&conn).unwrap_or(false)
            });
            waited = marks;
            r
        }
        Request::Shutdown => Response::Ok,
        Request::PickFolder { .. } => Response::Error {
            message: t!("폴더 고르기 창은 웹 화면에서만 띄웁니다. 명령줄에서는 경로를 적으십시오.")
                .into(),
        },
        r @ (Request::CardMove { .. } | Request::CardCheck { .. } | Request::CardNote { .. })
            if !chain.is_empty() =>
        {
            let mut r = r.clone();
            if let Request::CardNote { text, .. } = &mut r {
                *text = dendra_core::paths::without_claude_paths(text);
            }
            let resp = cards::handle_as(&r, sessions, chain.first().copied());
            if !matches!(resp, Response::Error { .. })
                && matches!(r, Request::CardMove { .. } | Request::CardCheck { .. })
            {
                sessions.notify_change();
            }
            resp
        }
        Request::Find { words } => {
            let beside = match sessions.knowledge_repo() {
                Ok(Some(repo)) if outside || !chain.is_empty() => {
                    papers::lines(sessions, &repo, chain.first().copied(), words)
                }
                _ => Vec::new(),
            };
            found(sessions, words, beside)
        }
        other => answer(other, sessions),
    };
    let resp = fit_line(if outside { resp } else { without_product(resp) }, &req);
    let handed = delegate::hand_over(sessions, &delegate::handed_marks(&resp, waited));
    if let Err(e) = reply(&conn, &resp) {
        delegate::not_handed(sessions, &handed);
        return Err(e);
    }

    if req == Request::Shutdown {
        sessions.stop_all();
        if !web.stop_setup(SETUP_STOP_WAIT) {
            eprintln!(
                "dndr daemon: {}",
                t!("도는 로그인 명령을 끝내지 못했다. 작업 관리자에서 끝내야 할 수 있다.")
            );
        }
        if !sessions.wait_idle(SHUTDOWN_WAIT) {
            eprintln!(
                "dndr daemon: {}",
                t!(
                    "진행 중인 send가 {secs}초 안에 끝나지 않았다. 그 send는 작업 대장에 남지 않는다.",
                    secs = SHUTDOWN_WAIT.as_secs()
                )
            );
        }
        let guard = sessions.store();
        if let Err(e) = guard.close_unfinished_turns("daemon_stopped") {
            eprintln!(
                "dndr daemon: {}",
                t!("끝나지 않은 턴을 닫지 못했다: {e}", e = e)
            );
        }
        if let Err(e) = guard.checkpoint() {
            eprintln!(
                "dndr daemon: {}",
                t!("WAL 정리 실패(데이터는 남아 있다): {e}", e = e)
            );
        }
        eprintln!("dndr daemon: {}", t!("종료 요청을 받아 끝낸다."));
        ipc::before_exit();
        std::process::exit(0);
    }
    Ok(())
}

fn found(sessions: &Sessions, words: &[String], beside: Vec<String>) -> Response {
    let repo = match sessions.knowledge_repo() {
        Ok(Some(repo)) => repo,
        Ok(None) => {
            return Response::Error {
                message: t!("연결된 회사 지식 저장소가 없습니다.").into(),
            };
        }
        Err(message) => return Response::Error { message },
    };
    let x = match dendra_core::personal::index::of(&repo) {
        Ok(x) => x,
        Err(message) => return Response::Error { message },
    };
    if let Err(e) = curator::care::found(sessions, &repo, words) {
        eprintln!("dndr daemon: {e}");
    }
    let l = dendra_core::lang::repo(&repo);
    let mut lines = x.find_beside(l, words, &beside);
    if x.other_tongue(words).is_some() && meaning_model::could_help() {
        lines.push(
            dendra_core::t_in!(
                l,
                "옮긴 말로도 찾지 못했으면, 내 설정에서 뜻으로 찾기를 켜면 말이 달라도 찾을 수 있다고 묻는 이에게 한 번 알린다."
            )
            .to_string(),
        );
    }
    lines.extend(beside);
    Response::CardFound { lines }
}

fn answer(req: &Request, sessions: &Sessions) -> Response {
    match req {
        Request::Ping => Response::Pong {
            version: VERSION.to_string(),
            pid: std::process::id(),
            notices: sessions.notices(),
        },
        Request::Limits => Response::Limits {
            limits: sessions.limits.current(limits::now()),
        },
        Request::NodeAdd(new) => node_resp(sessions.store().add_node(new)),
        Request::NodeList => match sessions.store().list_nodes() {
            Ok(nodes) => Response::Nodes { nodes },
            Err(message) => Response::Error { message },
        },
        Request::SessionStart { node_id, cwd } => node_resp(sessions.start(*node_id, cwd)),
        Request::SessionInterrupt { node_id } => {
            let below = delegate::cascade(sessions, *node_id, false);
            stopped_resp(sessions.interrupt(*node_id), below)
        }
        Request::SessionStop { node_id } => {
            let below = delegate::cascade(sessions, *node_id, true);
            stopped_resp(sessions.stop(*node_id), below)
        }
        Request::SessionFork {
            node_id,
            title,
            kind,
            at,
        } => node_resp(sessions.fork(*node_id, title, kind.as_deref(), at.as_deref())),
        Request::SessionShow { node_id } => match sessions.show(*node_id) {
            Ok(info) => Response::Session {
                info: Box::new(info),
            },
            Err(message) => Response::Error { message },
        },
        Request::SessionRunning => {
            let mut node_ids = sessions.running_nodes();
            node_ids.sort_unstable();
            Response::Running { node_ids }
        }
        Request::TurnTools { node } => match sessions.turn_tools(*node) {
            Ok(tools) => Response::TurnTools { tools },
            Err(message) => Response::Error { message },
        },
        Request::Delegations { from_node } => delegate::list(sessions, *from_node),
        Request::LedgerList { node_id, limit } => {
            match sessions.store().ledger_list(*node_id, *limit) {
                Ok((entries, total)) => Response::Ledger { entries, total },
                Err(message) => Response::Error { message },
            }
        }
        Request::LedgerShow { id } => match sessions.store().ledger_entry(*id) {
            Ok(Some(entry)) => Response::LedgerEntry {
                entry: Box::new(entry),
            },
            Ok(None) => Response::Error {
                message: t!("작업 대장에 {id}번 줄이 없습니다.", id = id),
            },
            Err(message) => Response::Error { message },
        },
        Request::LedgerSetType { id, request_type } => {
            match sessions.store().set_ledger_type(*id, request_type) {
                Ok(entry) => Response::LedgerEntry {
                    entry: Box::new(entry),
                },
                Err(message) => Response::Error { message },
            }
        }
        Request::FactFind { word } => match sessions.knowledge_repo() {
            Ok(Some(repo)) => {
                use dendra_core::personal::facts;
                Response::CardFound {
                    lines: facts::find(
                        dendra_core::lang::repo(&repo),
                        &facts::committed(&repo),
                        &facts::committed_at(&repo, facts::TRIED_PATH),
                        word,
                    ),
                }
            }
            Ok(None) => Response::Error {
                message: t!("연결된 회사 지식 저장소가 없습니다.").into(),
            },
            Err(message) => Response::Error { message },
        },
        Request::Find { words } => found(sessions, words, Vec::new()),
        Request::LedgerStats => match sessions.store().ledger_stats() {
            Ok(counts) => Response::LedgerStats { counts },
            Err(message) => Response::Error { message },
        },
        r @ (Request::KnowledgeConnect { .. }
        | Request::KnowledgeShow
        | Request::CardNew { .. }
        | Request::CardList { .. }
        | Request::CardShow { .. }
        | Request::CardFind { .. }
        | Request::CardMove { .. }
        | Request::CardCheck { .. }
        | Request::CardNote { .. }
        | Request::CardSession { .. }
        | Request::CardReview { .. }
        | Request::CardCleanup { .. }
        | Request::CardRole { .. }
        | Request::CardEdit { .. }
        | Request::CardPropose { .. }
        | Request::CardSave { .. }
        | Request::CardAssign { .. }
        | Request::CardComment { .. }
        | Request::BoardSync { .. }
        | Request::ServiceAdd { .. }
        | Request::ServiceList
        | Request::ServiceEnd { .. }) => cards::handle(r, sessions),
        Request::Report {
            since,
            until,
            service,
        } => report::handle(
            sessions,
            since.as_deref(),
            until.as_deref(),
            service.as_deref(),
        ),
        Request::Personal { op } => {
            let r = personal::handle(sessions, op);
            if !matches!(
                op,
                dendra_core::personal::Op::List | dendra_core::personal::Op::Show { .. }
            ) {
                sessions.reseal_personal();
            }
            r
        }
        Request::Ask { op } => match sessions.onboarding() {
            Some(o) => match o.ask(op, &|r| answer(r, sessions)) {
                Ok(view) => Response::Questions {
                    view: Box::new(view),
                },
                Err(message) => Response::Error { message },
            },
            None => Response::Error {
                message: t!("이 데몬에는 질문함이 없습니다(질문 목록을 읽지 못했습니다).").into(),
            },
        },
        Request::Curator { op } => curator::handle(sessions, op),
        Request::Team { op } => team::handle(sessions, op),
        Request::Split { op } => split::handle(sessions, op),
        Request::Table {
            file,
            spec,
            cwd,
            node,
        } => table::handle(sessions, file, spec, cwd.as_deref(), *node),
        Request::Shot { spec, node } => shot::handle(sessions, spec, *node),
        Request::Hosting { op } => hosting::handle(sessions, op),
        Request::Agents { op } => agents::handle(sessions, op),
        Request::Roles { node, role, card } => {
            roles::handle(sessions, *node, role.as_deref(), *card)
        }
        Request::PickFolder { purpose, start } => folder_pick::answer(*purpose, start.as_deref()),
        r @ (Request::ScheduleAdd { .. }
        | Request::ScheduleList
        | Request::ScheduleRemove { .. }
        | Request::ReadyStart { .. }
        | Request::ReadySkip { .. }
        | Request::Trigger { .. }) => unattended::handle(r, sessions),
        Request::SessionSend { .. }
        | Request::SessionWait { .. }
        | Request::Hr { .. }
        | Request::WebOpen
        | Request::Shutdown => Response::Error {
            message: t!("이 길로는 받지 않는 요청입니다.").into(),
        },
    }
}

fn without_product(mut resp: Response) -> Response {
    use dendra_core::proto::curator::Change;
    if let Response::Curator { view } = &mut resp {
        for i in &mut view.items {
            if let Change::Links { product, .. } = &mut i.change {
                for p in product {
                    p.lines.clear();
                    p.files.clear();
                }
            }
        }
    }
    resp
}

fn fit_line(resp: Response, req: &Request) -> Response {
    match proto::line_len(&resp) {
        Some(len) if len > proto::MAX_LINE => {
            let hint = match req {
                Request::LedgerList { .. } => {
                    t!(" `dndr log list`의 --limit을 줄이거나 --node로 나눠 보십시오.")
                }
                Request::LedgerShow { .. } => {
                    t!(" 이 대장 줄은 너무 커서 지금은 한 번에 볼 수 없습니다.")
                }
                Request::CardList { .. } => t!(" `dndr card list`의 --state로 나눠 보십시오."),
                Request::Report { .. } => {
                    t!(" `dndr report`의 --since로 기간을 줄이거나 --service로 나눠 보십시오.")
                }
                _ => "",
            };
            Response::Error {
                message: t!(
                    "응답({len}바이트)이 통신 한 줄 제한({max}바이트)을 넘습니다.{hint}",
                    len = len,
                    max = proto::MAX_LINE,
                    hint = hint
                ),
            }
        }
        _ => resp,
    }
}

const SHUTDOWN_WAIT: std::time::Duration = std::time::Duration::from_secs(8);

const SETUP_STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

fn reply(mut conn: &File, resp: &Response) -> io::Result<()> {
    proto::write_line(&mut conn, resp)?;
    ipc::flush(conn)
}

fn send_while_client_present(
    conn: &File,
    sessions: &Sessions,
    node_id: i64,
    message: &str,
    options: &dendra_core::adapter::TurnOptions,
    by: &session::RunBy,
) -> Result<dendra_core::proto::TurnReport, String> {
    let done = AtomicBool::new(false);
    std::thread::scope(|sc| {
        sc.spawn(|| {
            let closed = || ipc::peer_closed(conn).unwrap_or(false);
            sessions.watch_client(node_id, &closed, &done);
        });
        let r = sessions.send_as(node_id, message, options, by, &|_| {});
        done.store(true, Ordering::SeqCst);
        r
    })
}

fn node_resp(r: Result<dendra_core::store::Node, String>) -> Response {
    match r {
        Ok(node) => Response::Node {
            node: Box::new(node),
        },
        Err(message) => Response::Error { message },
    }
}

fn stopped_resp(r: Result<(), String>, below: usize) -> Response {
    match r {
        Err(_) if below > 0 => Response::Ok,
        r => ok_resp(r),
    }
}

fn ok_resp(r: Result<(), String>) -> Response {
    match r {
        Ok(()) => Response::Ok,
        Err(message) => Response::Error { message },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 한_줄_제한을_넘는_응답은_안내하는_오류로_바꾼다() {
        let list = Request::LedgerList {
            node_id: None,
            limit: Some(1000),
        };
        let big = Response::Error {
            message: "가".repeat(400_000),
        };
        let Response::Error { message } = fit_line(big, &list) else {
            panic!("오류가 아님");
        };
        assert!(message.contains("--limit을 줄이거나"), "{message}");
        assert!(proto::line_len(&Response::Error { message }).unwrap() < 1000);
        assert_eq!(fit_line(Response::Ok, &list), Response::Ok);
        let small = Response::Error {
            message: "가".repeat(1000),
        };
        assert_eq!(fit_line(small.clone(), &list), small);
    }
}

fn staff(sessions: &Sessions) -> bool {
    sessions
        .data_dir()
        .is_some_and(dendra_core::hosting::me::is_staff)
}
