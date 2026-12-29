use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use dendra_core::board::{Card, Condition, State};
use dendra_core::proto::{Request, Response, TurnReport};

use super::browser::{Browser, Opened};
use super::client::{AutoStart, Daemon, Place};
use super::launch::{Launcher, Never};
use super::output::Captured;
use super::registry::{self, Bare, GROUPS, Section};
use super::{Ctx, Fail, Screen, dispatch, parse_global, report_fail};

type Answer = dyn Fn(&Request) -> Result<Response, Fail> + Send + Sync;

pub struct Fake {
    answer: Box<Answer>,
    pub calls: Mutex<Vec<Request>>,
}

impl Fake {
    pub fn new(f: impl Fn(&Request) -> Result<Response, Fail> + Send + Sync + 'static) -> Self {
        Fake {
            answer: Box::new(f),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<Request> {
        self.calls.lock().unwrap().clone()
    }
}

impl Daemon for Fake {
    fn request(&self, req: &Request) -> Result<Response, Fail> {
        self.calls.lock().unwrap().push(req.clone());
        (self.answer)(req)
    }
}

fn absent() -> Fake {
    Fake::new(|_| Err(Fail::NoDaemon("데몬이 실행 중이 아닙니다 (가짜)".into())))
}

pub fn card(number: u32, title: &str) -> Card {
    Card {
        number,
        file: format!("board/cards/{number:03}-{title}.md"),
        title: title.into(),
        service: None,
        feature: None,
        requester: Some("대표".into()),
        state: Some(State::Review),
        state_text: "검토".into(),
        role: None,
        node_id: None,
        workers: vec![],
        reviewers: vec![],
        conditions: vec![Condition {
            text: "된다".into(),
            checked: true,
        }],
        log: vec![],
        todo: String::new(),
        log_short: Vec::new(),
        notes: String::new(),
        worker_nodes: Vec::new(),
        proposed: Vec::new(),
        waiting: None,
        sync: None,
        node_label: None,
        assignee: None,
        warnings: vec![],
    }
}

pub fn turn_report() -> TurnReport {
    TurnReport {
        node_id: 0,
        turn_id: 0,
        session_id: "s".into(),
        outcome: "completed".into(),
        is_error: false,
        text: String::new(),
        cost_usd: None,
        duration_ms: None,
        assistant_uuids: vec![],
        pid: 0,
        notices: vec![],
        ledger_id: None,
    }
}

#[derive(Default)]
struct FakeScreen {
    interactive: bool,
    opened: AtomicUsize,
}

impl Screen for FakeScreen {
    fn interactive(&self) -> bool {
        self.interactive
    }

    fn open(&self, start: crate::ui::Start) -> Result<(), Fail> {
        assert!(matches!(start, crate::ui::Start::Auto));
        self.opened.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

struct FakeBrowser {
    opened: Mutex<Vec<String>>,
    how: Opened,
}

impl Default for FakeBrowser {
    fn default() -> Self {
        FakeBrowser {
            opened: Mutex::new(Vec::new()),
            how: Opened::Edge(PathBuf::from(
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            )),
        }
    }
}

impl Browser for FakeBrowser {
    fn open(&self, url: &str) -> Result<Opened, Fail> {
        self.opened.lock().unwrap().push(url.to_string());
        Ok(self.how.clone())
    }
}

struct FakeLauncher {
    ok: bool,
    started: AtomicUsize,
    up: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Launcher for FakeLauncher {
    fn ensure_running(&self) -> Result<(), Fail> {
        self.started.fetch_add(1, Ordering::SeqCst);
        if self.ok {
            self.up.store(true, Ordering::SeqCst);
            Ok(())
        } else {
            Err(Fail::NoDaemon(
                "데몬을 띄우지 못했습니다: 데몬(pid 1)이 15초 안에 응답하지 않았습니다.".into(),
            ))
        }
    }
}

fn place() -> Place {
    Place {
        data_dir: PathBuf::from(r"C:\없는 시험 폴더\데이터 폴더\회사 가"),
        warning: None,
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn run_with(
    args: &[&str],
    daemon: &dyn Daemon,
    present: &dyn Daemon,
    screen: &dyn Screen,
) -> (Result<(), Fail>, Captured) {
    run_full(
        args,
        daemon,
        present,
        screen,
        &FakeBrowser::default(),
        false,
    )
}

fn run_full(
    args: &[&str],
    daemon: &dyn Daemon,
    present: &dyn Daemon,
    screen: &dyn Screen,
    browser: &dyn Browser,
    tui: bool,
) -> (Result<(), Fail>, Captured) {
    let mut out = Captured::default();
    let place = place();
    let mut ctx = Ctx {
        out: &mut out,
        daemon,
        screen,
        browser,
        tui,
        place: &place,
    };
    let r = dispatch(&s(args), &mut ctx, present);
    (r, out)
}

fn run(args: &[&str], daemon: &dyn Daemon) -> (Result<(), Fail>, Captured) {
    run_with(args, daemon, daemon, &FakeScreen::default())
}

// ---------------------------------------------------------------------------------------------

#[test]
fn 묶음_목록은_확정한_틀과_같다() {
    let names: Vec<&str> = GROUPS.iter().map(|g| g.name).collect();
    assert_eq!(
        names,
        [
            "init", "connect", "hosting", "personal", "status", "lang", "daemon", "card", "board",
            "ask", "svc", "schedule", "report", "log", "find", "table", "shot", "hr", "role",
            "agent", "curator", "node", "session", "mcp", "setup"
        ]
    );
    let verbs = |n: &str| -> Vec<&str> {
        registry::find(n)
            .unwrap()
            .commands
            .iter()
            .map(|c| c.verb)
            .filter(|v| !v.is_empty())
            .collect()
    };
    assert_eq!(
        verbs("card"),
        [
            "new", "list", "show", "find", "move", "check", "propose", "save", "note", "open",
            "review", "cleanup", "assign", "comment"
        ]
    );
    assert_eq!(verbs("board"), ["sync"]);
    assert_eq!(verbs("svc"), ["add", "list", "end"]);
    assert_eq!(
        verbs("schedule"),
        ["add", "list", "rm", "start", "skip", "trigger"]
    );
    assert_eq!(verbs("log"), ["list", "show", "stats", "type"]);
    assert_eq!(verbs("hr"), ["plan", "approve", "reject"]);
    assert_eq!(
        verbs("curator"),
        [
            "run", "allow", "rule", "fact", "approve", "reject", "undo", "confirm", "refuse",
            "revoke"
        ]
    );
    assert_eq!(verbs("daemon"), ["run", "stop"]);
    assert_eq!(verbs("node"), ["add", "list"]);
    assert_eq!(verbs("setup"), ["install", "uninstall"]);
    assert_eq!(
        verbs("session"),
        ["send", "start", "show", "fork", "interrupt", "stop", "wait"]
    );
    for old in ["onboard", "knowledge", "service", "ledger", "ui", "dendra"] {
        assert!(registry::find(old).is_none(), "{old}");
    }
    assert!(
        !registry::find("card")
            .unwrap()
            .commands
            .iter()
            .any(|c| c.verb == "review" && c.model)
    );
    assert!(!verbs("card").contains(&"session"));
    let model: Vec<String> = GROUPS
        .iter()
        .flat_map(|g| {
            g.commands
                .iter()
                .filter(|c| c.model)
                .map(move |c| format!("{} {}", g.name, c.verb))
        })
        .collect();
    assert_eq!(
        model,
        [
            "schedule add",
            "schedule start",
            "schedule trigger",
            "hr plan",
            "curator run",
            "session send"
        ]
    );
}

#[test]
fn 도움말은_목록에서_만들고_모델을_부르는_명령을_표시한다() {
    let all = registry::help_all();
    for g in GROUPS {
        assert!(all.contains(&format!("  {}", g.name)), "{}: {all}", g.name);
    }
    for section in Section::ALL {
        assert!(all.contains(&format!("{}:", section.title())), "{all}");
    }
    assert!(
        all.contains("session send*|start") || all.contains("session send*"),
        "{all}"
    );
    assert!(all.contains("hr [plan*|approve|reject]"), "{all}");
    assert!(all.contains("log [list|show|stats|type]"), "{all}");
    assert!(all.contains("--data-dir <경로>"));
    assert!(all.contains("--no-start"));
    assert!(all.find("시작과 상태:").unwrap() < all.find("고급:").unwrap());
    assert!(!all.contains("dendra "), "{all}");

    let card = registry::help_group(registry::find("card").unwrap());
    assert!(
        card.contains("dndr card open <번호> [--cwd <폴더>]"),
        "{card}"
    );
    assert!(!card.contains("*모델을 부른다"));
    let session = registry::help_group(registry::find("session").unwrap());
    assert!(session.contains("dndr session send <노드>"), "{session}");
    assert!(session.contains("*모델을 부른다"), "{session}");
}

#[test]
fn 묶음_이름만_치면_도움말이거나_기본_동작이다() {
    let fake = Fake::new(|req| match req {
        Request::LedgerList { .. } => Ok(Response::Ledger {
            entries: vec![],
            total: 0,
        }),
        Request::Hr { op } => {
            assert_eq!(op, &dendra_core::proto::hr::HrOp::Status);
            Ok(Response::Knowledge {
                path: None,
                hr: Some("인력계획은 최신입니다".into()),
                stale: false,
            })
        }
        r => panic!("{r:?}"),
    });
    for g in GROUPS.iter().filter(|g| g.bare == Bare::Help) {
        let (r, out) = run(&[g.name], &fake);
        assert!(r.is_ok());
        assert!(
            out.out.starts_with(&format!("dndr {}:", g.name)),
            "{}",
            out.out
        );
    }
    let (r, out) = run(&["hr"], &fake);
    assert!(r.is_ok());
    assert_eq!(out.out, "인력계획은 최신입니다\n");
    assert!(run(&["log"], &fake).0.is_ok());
    let before = fake.calls().len();
    let (_, a) = run(&["help", "card"], &fake);
    let (_, b) = run(&["card", "new", "--help"], &fake);
    assert_eq!(a.out, b.out);
    assert_eq!(fake.calls().len(), before);
}

// ---------------------------------------------------------------------------------------------

#[test]
fn 사용법_오류는_종료_코드_2이고_그_묶음의_도움말을_붙인다() {
    let fake = Fake::new(|r| panic!("요청이 가면 안 된다: {r:?}"));
    for args in [
        &["모름"][..],
        &["card", "모름"],
        &["card", "show"],
        &["card", "show", "일"],
        &["card", "new", "--모름", "x"],
        &["card", "session", "1"],
        &["svc", "add", "이름만"],
        &["log", "show"],
        &["log", "--limit", "0"],
        &["hr", "status"],
        &["node", "add", "--title", "제목만"],
        &["session", "send", "3"],
        &["session", "start", "3"],
        &["daemon", "start"],
        &["status", "--모름"],
        &["help", "card", "new"],
        &["help", "ledger"],
        &["init", "--resume", "--repo", r"C:\새 폴더"],
        &["connect", r"C:\가", r"C:\나"],
        &["report", "남는 인자"],
    ] {
        let (r, _) = run(args, &fake);
        let e = r.unwrap_err();
        assert_eq!(e.code(), 2, "{args:?}: {e:?}");
    }
    let (r, _) = run(&["card", "show", "일"], &fake);
    let e = r.unwrap_err();
    assert_eq!(
        e,
        Fail::Usage {
            message: "카드 번호는 숫자여야 합니다: 일".into(),
            group: Some("card"),
        }
    );
    let mut out = Captured::default();
    report_fail(&e, &mut out);
    assert!(
        out.err
            .starts_with("dndr: 카드 번호는 숫자여야 합니다: 일\n"),
        "{}",
        out.err
    );
    assert!(out.err.contains("dndr card: "), "{}", out.err);
    assert!(fake.calls().is_empty());
}

#[test]
fn 전역_옵션은_대상_앞에서만_읽는다() {
    let os = |v: &[&str]| v.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
    let g = parse_global(os(&[
        "--data-dir",
        r"C:\시험 폴더\데이터",
        "--no-start",
        "card",
        "list",
        "--json",
    ]))
    .unwrap();
    assert_eq!(g.data_dir, Some(PathBuf::from(r"C:\시험 폴더\데이터")));
    assert!(g.no_start);
    assert_eq!(g.rest, ["card", "list", "--json"]);
    let g = parse_global(os(&["card", "list", "--data-dir", "x"])).unwrap();
    assert_eq!(g.data_dir, None);
    assert_eq!(g.rest, ["card", "list", "--data-dir", "x"]);
    assert_eq!(parse_global(os(&["--모름"])).unwrap_err().code(), 2);
    assert_eq!(parse_global(os(&["--data-dir"])).unwrap_err().code(), 2);
    assert!(parse_global(os(&["--tui", "--model", "haiku"])).is_ok());
    assert_eq!(
        parse_global(os(&["--model", "haiku", "card", "list"]))
            .unwrap_err()
            .code(),
        2
    );
}

// ---------------------------------------------------------------------------------------------

fn web_daemon() -> Fake {
    Fake::new(|req| match req {
        Request::WebOpen => Ok(Response::Web {
            url: "http://127.0.0.1:50123/?t=abcdef".into(),
        }),
        r => panic!("{r:?}"),
    })
}

#[test]
fn 인자_없는_dndr은_웹_화면을_브라우저로_연다() {
    let fake = web_daemon();
    let browser = FakeBrowser::default();
    let screen = FakeScreen::default();
    let (r, out) = run_full(&[], &fake, &fake, &screen, &browser, false);
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(fake.calls(), vec![Request::WebOpen]);
    assert_eq!(
        *browser.opened.lock().unwrap(),
        vec!["http://127.0.0.1:50123/?t=abcdef".to_string()]
    );
    assert!(
        out.out
            .contains("Edge 창으로 열었습니다: http://127.0.0.1:50123/"),
        "{}",
        out.out
    );
    assert!(!out.out.contains("abcdef"), "{}", out.out);
    assert_eq!(screen.opened.load(Ordering::SeqCst), 0);

    let browser = FakeBrowser {
        how: Opened::Default,
        ..FakeBrowser::default()
    };
    let (r, out) = run_full(&[], &fake, &fake, &screen, &browser, false);
    assert!(r.is_ok());
    assert!(out.out.contains("기본 브라우저로"), "{}", out.out);
    let browser = FakeBrowser {
        how: Opened::Printed,
        ..FakeBrowser::default()
    };
    let (r, out) = run_full(&[], &fake, &fake, &screen, &browser, false);
    assert!(r.is_ok());
    assert_eq!(out.out.trim(), "http://127.0.0.1:50123/?t=abcdef");
}

#[test]
fn 데몬이_웹_화면을_주지_못하면_브라우저를_열지_않는다() {
    let fake = Fake::new(|_| Err(Fail::Other("웹 화면의 포트를 열 수 없습니다: 거부".into())));
    let browser = FakeBrowser::default();
    let (r, _) = run_full(&[], &fake, &fake, &FakeScreen::default(), &browser, false);
    assert!(r.unwrap_err().message().contains("포트를 열 수 없습니다"));
    assert!(browser.opened.lock().unwrap().is_empty());
}

#[test]
fn tui는_터미널이면_터미널_화면을_열고_아니면_사용법_오류다() {
    let fake = absent();
    let browser = FakeBrowser::default();
    let screen = FakeScreen {
        interactive: true,
        ..FakeScreen::default()
    };
    let (r, _) = run_full(&[], &fake, &fake, &screen, &browser, true);
    assert!(r.is_ok());
    assert_eq!(screen.opened.load(Ordering::SeqCst), 1);
    let screen = FakeScreen::default();
    let (r, _) = run_full(&[], &fake, &fake, &screen, &browser, true);
    let e = r.unwrap_err();
    assert_eq!(e.code(), 2);
    assert!(e.message().contains("--tui"), "{e:?}");
    assert_eq!(screen.opened.load(Ordering::SeqCst), 0);
    assert!(browser.opened.lock().unwrap().is_empty());
    assert!(fake.calls().is_empty());
}

#[test]
fn tui와_model은_인자_없는_dndr에만_쓴다() {
    let os = |v: &[&str]| v.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
    assert!(parse_global(os(&["--tui"])).unwrap().tui);
    let g = parse_global(os(&["--tui", "--model", "haiku"])).unwrap();
    assert_eq!(g.model.as_deref(), Some("haiku"));
    assert_eq!(
        parse_global(os(&["--tui", "card", "list"]))
            .unwrap_err()
            .code(),
        2
    );
    let e = parse_global(os(&["--model", "haiku"])).unwrap_err();
    assert_eq!(e.code(), 2);
    assert!(e.message().contains("dndr --tui"), "{e:?}");
}

// ---------------------------------------------------------------------------------------------

fn sleeping(up: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Fake {
    Fake::new(move |req| {
        if !up.load(Ordering::SeqCst) {
            return Err(Fail::NoDaemon("데몬이 실행 중이 아닙니다 (가짜)".into()));
        }
        match req {
            Request::NodeList => Ok(Response::Nodes { nodes: vec![] }),
            Request::Ping => Ok(Response::Pong {
                version: "0.0.1".into(),
                pid: 77,
                notices: vec![],
            }),
            Request::KnowledgeShow => Ok(Response::Knowledge {
                path: None,
                hr: None,
                stale: false,
            }),
            Request::WebOpen => Ok(Response::Web {
                url: "http://127.0.0.1:50124/?t=00".into(),
            }),
            r => panic!("{r:?}"),
        }
    })
}

#[test]
fn 데몬이_필요한_명령은_데몬이_없으면_띄우고_같은_요청을_다시_보낸다() {
    let up = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let inner = sleeping(up.clone());
    let launcher = FakeLauncher {
        ok: true,
        started: AtomicUsize::new(0),
        up: up.clone(),
    };
    let auto = AutoStart::new(&inner, &launcher);
    let (r, out) = run_with(&["node", "list"], &auto, &inner, &FakeScreen::default());
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(out.out, "");
    assert_eq!(launcher.started.load(Ordering::SeqCst), 1);
    assert_eq!(inner.calls(), [Request::NodeList, Request::NodeList]);
    let (r, _) = run_with(&["node", "list"], &auto, &inner, &FakeScreen::default());
    assert!(r.is_ok());
    assert_eq!(launcher.started.load(Ordering::SeqCst), 1);
}

#[test]
fn 인자_없는_dndr은_데몬이_없으면_띄우고_웹_화면을_연다() {
    let up = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let inner = sleeping(up.clone());
    let launcher = FakeLauncher {
        ok: true,
        started: AtomicUsize::new(0),
        up,
    };
    let auto = AutoStart::new(&inner, &launcher);
    let browser = FakeBrowser::default();
    let (r, _) = run_full(&[], &auto, &inner, &FakeScreen::default(), &browser, false);
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(launcher.started.load(Ordering::SeqCst), 1);
    assert_eq!(inner.calls(), [Request::WebOpen, Request::WebOpen]);
    assert_eq!(browser.opened.lock().unwrap().len(), 1);
}

#[test]
fn 띄우지_못하면_종료_코드_3이고_까닭을_알린다() {
    let up = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let inner = sleeping(up.clone());
    let launcher = FakeLauncher {
        ok: false,
        started: AtomicUsize::new(0),
        up,
    };
    let auto = AutoStart::new(&inner, &launcher);
    let (r, _) = run_with(&["card", "list"], &auto, &inner, &FakeScreen::default());
    let e = r.unwrap_err();
    assert_eq!(e.code(), 3);
    assert!(
        e.message().contains("15초 안에 응답하지 않았습니다"),
        "{e:?}"
    );
    let never = AutoStart::new(&inner, &Never);
    let (r, _) = run_with(&["card", "list"], &never, &inner, &FakeScreen::default());
    let e = r.unwrap_err();
    assert_eq!(e.code(), 3);
    assert!(e.message().contains("--no-start"), "{e:?}");
}

#[test]
fn 상태와_데몬_끄기는_데몬을_띄우지_않는다() {
    let up = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let inner = sleeping(up.clone());
    let launcher = FakeLauncher {
        ok: true,
        started: AtomicUsize::new(0),
        up: up.clone(),
    };
    let auto = AutoStart::new(&inner, &launcher);
    let (r, out) = run_with(&["status"], &auto, &inner, &FakeScreen::default());
    assert_eq!(r.unwrap_err().code(), 3);
    assert!(out.out.contains("실행 중이 아님"), "{}", out.out);
    assert!(
        out.out.contains(r"C:\없는 시험 폴더\데이터 폴더\회사 가"),
        "{}",
        out.out
    );
    let (r, out) = run_with(&["status", "--json"], &auto, &inner, &FakeScreen::default());
    assert_eq!(r.unwrap_err().code(), 3);
    let v: serde_json::Value = serde_json::from_str(&out.out).unwrap();
    assert!(v["daemon"].is_null());
    let (r, _) = run_with(&["daemon", "stop"], &auto, &inner, &FakeScreen::default());
    assert_eq!(r.unwrap_err().code(), 3);
    assert_eq!(launcher.started.load(Ordering::SeqCst), 0);
    let screen = FakeScreen {
        interactive: true,
        ..FakeScreen::default()
    };
    let browser = FakeBrowser::default();
    assert!(
        run_full(&[], &auto, &inner, &screen, &browser, true)
            .0
            .is_ok()
    );
}

#[test]
fn 상태는_지식_저장소와_검토_막힘_카드와_인력계획을_한_화면에_보인다() {
    let fake = Fake::new(|req| match req {
        Request::Ping => Ok(Response::Pong {
            version: "0.0.1".into(),
            pid: 4242,
            notices: vec![],
        }),
        Request::Limits => Ok(Response::Limits {
            limits: vec![dendra_core::proto::LimitSeen {
                provider: "claude".into(),
                auth: "login".into(),
                seen_at: 1,
                status: "rejected".into(),
                windows: vec![dendra_core::adapter::limit::LimitWindow {
                    name: "five_hour".into(),
                    used_pct: Some(100),
                    resets_at: None,
                    status: Some("rejected".into()),
                }],
            }],
        }),
        Request::KnowledgeShow => Ok(Response::Knowledge {
            path: Some(r"C:\회사 저장소\가나다".into()),
            hr: None,
            stale: false,
        }),
        Request::CardList { state: None } => {
            let mut blocked = card(2, "막힌 카드");
            blocked.state = Some(State::Blocked);
            Ok(Response::Cards {
                cards: vec![card(1, "검토 카드"), blocked, card(3, "또 검토")],
                problems: vec![],
                unrecorded: 0,
            })
        }
        Request::Hr { .. } => Ok(Response::Knowledge {
            path: None,
            hr: Some("낡음".into()),
            stale: true,
        }),
        r => panic!("{r:?}"),
    });
    let (r, out) = run(&["status"], &fake);
    assert!(r.is_ok(), "{r:?}");
    assert!(out.out.contains("실행 중 (pid 4242"), "{}", out.out);
    assert!(
        out.out.contains(r"지식 저장소 C:\회사 저장소\가나다"),
        "{}",
        out.out
    );
    assert!(out.out.contains("검토 2, 막힘 1"), "{}", out.out);
    assert!(out.out.contains("인력계획    낡음"), "{}", out.out);
    assert!(
        out.out
            .contains("사용 한도   Claude 구독 · 5시간 100% 다 씀\n"),
        "{}",
        out.out
    );
    let (_, out) = run(&["status", "--json"], &fake);
    let v: serde_json::Value = serde_json::from_str(&out.out).unwrap();
    assert_eq!(v["daemon"]["pid"], 4242);
    assert_eq!(v["cards"]["review"], 2);
    assert_eq!(v["cards"]["blocked"], 1);
    assert_eq!(v["hr_stale"], true);
    assert_eq!(v["limits"][0]["windows"][0]["used_pct"], 100);
}

// ---------------------------------------------------------------------------------------------

#[test]
fn 값_자리의_help는_도움말로_읽지_않는다() {
    let fake = Fake::new(|r| match r {
        Request::NodeAdd(n) => Ok(Response::Node {
            node: Box::new(dendra_core::store::Node {
                id: 7,
                parent_id: n.parent_id,
                kind: n.kind.clone(),
                title: n.title.clone(),
                provider: None,
                native_session_id: None,
                fork_point: None,
                cwd: None,
                worktree: None,
                stage: None,
                status: None,
                created_at: "2026-12-15T00:00:00Z".into(),
                last_used_at: None,
            }),
        }),
        r => panic!("{r:?}"),
    });
    for title in ["-h", "--help"] {
        let (r, out) = run(
            &["node", "add", "--kind", "company", "--title", title],
            &fake,
        );
        assert!(r.is_ok(), "{title}: {r:?}");
        assert_eq!(out.out, "7\n", "{title}");
    }
    let titles: Vec<String> = fake
        .calls()
        .iter()
        .filter_map(|r| match r {
            Request::NodeAdd(n) => Some(n.title.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(titles, ["-h", "--help"]);
    let before = fake.calls().len();
    for args in [
        &["node", "add", "-h"][..],
        &["node", "add", "--kind", "company", "--help"],
        &["node", "list", "--json", "-h"],
    ] {
        let (r, out) = run(args, &fake);
        assert!(r.is_ok(), "{args:?}");
        assert!(out.out.starts_with("dndr node:"), "{args:?}: {}", out.out);
    }
    assert_eq!(fake.calls().len(), before);
    let g = registry::find("session").unwrap();
    assert!(g.takes_value("--model") && g.takes_value("--allowed-tools"));
    assert!(!g.takes_value("--json"));
    assert!(!g.wants_help(&s(&["send", "3", "--", "-h"])));
    assert!(!g.wants_help(&s(&["send", "3", "--model", "-h", "메시지"])));
    let sched = registry::find("schedule").unwrap();
    assert!(sched.takes_value("--auth") && sched.takes_value("--card"));
}

#[test]
fn 데몬을_띄울지는_묶음_표에_적힌_값으로_정한다() {
    let no: Vec<&str> = GROUPS
        .iter()
        .filter(|g| g.autostart == registry::Autostart::No)
        .map(|g| g.name)
        .collect();
    assert_eq!(no, ["status", "lang", "daemon", "shot", "mcp", "setup"]);
    let auto_only = Fake::new(|r| panic!("띄우는 길로 요청이 갔다: {r:?}"));
    let (r, _) = run_with(&["status"], &auto_only, &absent(), &FakeScreen::default());
    assert_eq!(r.unwrap_err().code(), 3);
    let (r, _) = run_with(
        &["daemon", "stop"],
        &auto_only,
        &absent(),
        &FakeScreen::default(),
    );
    assert_eq!(r.unwrap_err().code(), 3);
    let auto = Fake::new(|r| match r {
        Request::NodeList => Ok(Response::Nodes { nodes: vec![] }),
        r => panic!("{r:?}"),
    });
    let never = Fake::new(|r| panic!("띄우지 않는 길로 요청이 갔다: {r:?}"));
    let (r, _) = run_with(&["node", "list"], &auto, &never, &FakeScreen::default());
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn 턴_안이면_띄우지_않는_쪽을_고른다() {
    use super::{Pick, pick_launcher};
    assert_eq!(pick_launcher(false, false), Pick::Spawn);
    assert_eq!(pick_launcher(false, true), Pick::InTurn);
    assert_eq!(pick_launcher(true, true), Pick::Never);
    assert_eq!(pick_launcher(true, false), Pick::Never);
}

#[test]
fn 세션_기다리기는_결과를_내고_진행_중과_오류를_종료_코드로_알린다() {
    use dendra_core::store::{Delegation, LedgerEntry};
    let entry = |is_error: bool| LedgerEntry {
        id: 12,
        requested_at: "2026-12-15T00:00:00.000Z".into(),
        recorded_at: "2026-12-15T00:01:00.000Z".into(),
        request: "해 줘".into(),
        requester: "김 직원".into(),
        node_id: 7,
        turn_id: Some(3),
        session_id: None,
        request_type: None,
        duration_ms: None,
        wall_ms: 0,
        usage: None,
        cost_usd: None,
        cost_session_usd: None,
        cost_guessed: false,
        cost_unread: false,
        files: vec![],
        git_checked: false,
        outcome: if is_error { "max_turns" } else { "completed" }.into(),
        is_error,
        result_text: "고쳤습니다".into(),
        run: Default::default(),
        card_actions: vec![],
    };
    let mk = |state: &str, is_error: bool| Delegation {
        id: 5,
        from_node: 3,
        to_node: 7,
        task: "표를 고친다".into(),
        root: 5,
        depth: 2,
        up_note: None,
        report_to: Some(3),
        started_at: "2026-12-15T00:00:00.000Z".into(),
        ended_at: (state != "running").then(|| "2026-12-15T00:01:00.000Z".into()),
        ledger_id: (state != "running").then_some(12),
        outcome: (state != "running")
            .then(|| if is_error { "max_turns" } else { "completed" }.into()),
        is_error,
        state: state.into(),
        result_preview: "고쳤습니다".into(),
        denied: if state == "blocked" {
            vec!["Bash".into()]
        } else {
            vec![]
        },
        seen_at: None,
        seen_how: None,
        continued: None,
    };
    let answer = move |state: &'static str, is_error: bool| {
        let d = mk(state, is_error);
        Fake::new(move |r| match r {
            Request::SessionWait { .. } => Ok(Response::Waited {
                running: d.state == "running",
                entry: (d.state != "running").then(|| Box::new(entry(is_error))),
                outstanding: if d.state == "running" {
                    vec![5]
                } else {
                    vec![]
                },
                delegation: Some(Box::new(d.clone())),
            }),
            other => panic!("{other:?}"),
        })
    };
    let fake = answer("blocked", false);
    let (r, out) = run(&["session", "wait", "5", "--timeout", "30"], &fake);
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(
        fake.calls(),
        [Request::SessionWait {
            delegation: Some(5),
            timeout_secs: Some(30)
        }]
    );
    assert!(
        out.out
            .contains("맡긴 일 5번(노드 3 → 노드 7, 대장 12번): 막힘"),
        "{}",
        out.out
    );
    assert!(out.out.contains("(Bash)"), "{}", out.out);
    assert!(out.out.contains("고쳤습니다"), "{}", out.out);
    let (r, _) = run(&["session", "wait"], &fake);
    assert!(r.is_ok());
    assert_eq!(
        fake.calls()[1],
        Request::SessionWait {
            delegation: None,
            timeout_secs: None
        }
    );
    let (r, out) = run(&["session", "wait", "5", "--json"], &fake);
    assert!(r.is_ok());
    let v: serde_json::Value = serde_json::from_str(out.out.trim()).unwrap();
    assert_eq!(v["delegation"]["state"], "blocked");
    let (r, _) = run(&["session", "wait", "5"], &answer("running", false));
    let f = r.unwrap_err();
    assert_eq!(f.code(), 1);
    assert!(
        f.message().contains("아직 도는 맡긴 일 1개(5번)")
            && f.message().contains("dndr session wait 5"),
        "{}",
        f.message()
    );
    let (r, _) = run(&["session", "wait", "5"], &answer("error", true));
    assert_eq!(r.unwrap_err().code(), 4);
    let (r, _) = run(&["session", "wait", "5"], &answer("stopped", true));
    assert_eq!(r.unwrap_err().code(), 4);
    let none = Fake::new(|r| match r {
        Request::SessionWait { .. } => Ok(Response::Waited {
            running: false,
            delegation: None,
            entry: None,
            outstanding: vec![],
        }),
        other => panic!("{other:?}"),
    });
    let (r, out) = run(&["session", "wait"], &none);
    assert!(r.is_ok());
    assert!(out.out.contains("기다릴 맡긴 일이 없습니다"), "{}", out.out);
    let still = Fake::new(|r| match r {
        Request::SessionWait { .. } => Ok(Response::Waited {
            running: true,
            delegation: None,
            entry: None,
            outstanding: vec![5, 8],
        }),
        other => panic!("{other:?}"),
    });
    let (r, out) = run(&["session", "wait"], &still);
    let f = r.unwrap_err();
    assert_eq!(f.code(), 1);
    assert!(
        f.message().contains("아직 도는 맡긴 일 2개(5번, 8번)"),
        "{}",
        f.message()
    );
    assert!(
        !out.out.contains("기다릴 맡긴 일이 없습니다"),
        "{}",
        out.out
    );
    let long = Fake::new(move |r| match r {
        Request::SessionWait { .. } => {
            let mut d = mk("blocked", false);
            d.denied = (0..8)
                .map(|i| format!("도구{i}\n{}", "가".repeat(100)))
                .collect();
            let up = "[Dendra 덧붙임: 이 턴이 맡긴 일] 이 턴이 끝날 때 아직 알리지 않은 맡긴 일 1건입니다.\n\
                      - 맡긴 일 9번(노드 4 \"다\"에 맡긴 일 \"표\"): 노드 4이(가) 맡아 하는 중.";
            d.up_note = Some(up.into());
            let mut e = entry(false);
            e.result_text = format!("{}\n\n{up}", "나".repeat(5000));
            Ok(Response::Waited {
                running: false,
                delegation: Some(Box::new(d)),
                entry: Some(Box::new(e)),
                outstanding: vec![],
            })
        }
        other => panic!("{other:?}"),
    });
    let (r, out) = run(&["session", "wait", "5"], &long);
    assert!(r.is_ok(), "{r:?}");
    assert!(out.out.contains("외 3개"), "{}", out.out);
    assert!(!out.out.contains(&"가".repeat(40)), "{}", out.out);
    assert!(out.out.contains("도구0 가"), "{}", out.out);
    assert!(out.out.contains("뒤 1000자를 줄였습니다"), "{}", out.out);
    assert!(out.out.contains("dndr log show 12"), "{}", out.out);
    assert!(!out.out.contains(&"나".repeat(4001)), "{}", out.out);
    let at_up = out
        .out
        .find("노드 4이(가) 맡아 하는 중")
        .expect("덧붙인 것");
    let at_reply = out.out.find("맡은 에이전트의 응답:").unwrap();
    assert!(at_up < at_reply, "{}", out.out);
    assert_eq!(out.out.matches("맡아 하는 중").count(), 1, "{}", out.out);
    assert!(
        out.out.contains("    [Dendra 덧붙임: 이 턴이 맡긴 일]"),
        "{}",
        out.out
    );
    for args in [
        &["session", "wait", "0"][..],
        &["session", "wait", "가"],
        &["session", "wait", "7", "--timeout", "-1"],
        &["session", "wait", "7", "--timeout", "곧"],
        &["session", "wait", "7", "8"],
    ] {
        let (r, _) = run(args, &absent());
        assert_eq!(r.unwrap_err().code(), 2, "{args:?}");
    }
}

#[test]
fn 턴_안의_보내기는_맡긴_일_번호를_낸다() {
    use dendra_core::store::Delegation;
    let fake = Fake::new(|r| match r {
        Request::SessionSend { node_id: 7, .. } => Ok(Response::Delegated {
            delegation: Box::new(Delegation {
                id: 9,
                from_node: 3,
                to_node: 7,
                task: "표".into(),
                root: 9,
                depth: 2,
                up_note: None,
                report_to: Some(3),
                started_at: "2026-12-15T00:00:00.000Z".into(),
                ended_at: None,
                ledger_id: None,
                outcome: None,
                is_error: false,
                state: "running".into(),
                result_preview: String::new(),
                denied: vec![],
                seen_at: None,
                seen_how: None,
                continued: None,
            }),
            notices: vec!["따로 돕니다".into()],
        }),
        other => panic!("{other:?}"),
    });
    let (r, out) = run(&["session", "send", "7", "표를 고쳐"], &fake);
    assert!(r.is_ok(), "{r:?}");
    assert!(out.out.contains("맡긴 일 9번"), "{}", out.out);
    assert!(out.out.contains("dndr session wait 9"), "{}", out.out);
    let (r, out) = run(&["session", "send", "7", "--json", "표를 고쳐"], &fake);
    assert!(r.is_ok());
    let v: serde_json::Value = serde_json::from_str(out.out.trim()).unwrap();
    assert_eq!(v["delegation"]["id"], 9);
}
