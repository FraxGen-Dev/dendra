use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dendra_core::agent::Side;
use dendra_core::board::{Card, Change, State};
use dendra_core::proto::agents::AgentsOp;
use dendra_core::proto::{Request, Response, TurnReport};
use dendra_core::store::Node;

use super::http::{self, Bad};
use super::{Server, Source};
use crate::session::Progress;

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<Request>>,
    sends: Mutex<Vec<(i64, String)>>,
    stopped_by_close: AtomicBool,
    permissions: Mutex<Vec<(i64, String, bool)>>,
    hr_plans: Mutex<Vec<Option<String>>>,
    mark: AtomicU64,
    knowledge: Mutex<Option<String>>,
    pick_closed: AtomicBool,
    caller: std::sync::atomic::AtomicU8,
}

fn node(id: i64, parent: Option<i64>, title: &str) -> Node {
    Node {
        id,
        parent_id: parent,
        kind: "card".into(),
        title: title.into(),
        provider: None,
        native_session_id: None,
        fork_point: None,
        cwd: None,
        worktree: None,
        stage: None,
        status: None,
        created_at: "2026-12-14T00:00:00Z".into(),
        last_used_at: None,
    }
}

fn card(n: u32) -> Card {
    Card {
        number: n,
        file: format!("board/cards/{n:03}-한글 카드.md"),
        title: "한글 카드 제목".into(),
        service: None,
        feature: None,
        requester: None,
        state: Some(State::Review),
        state_text: "검토".into(),
        role: None,
        node_id: None,
        workers: vec![],
        reviewers: vec![],
        conditions: vec![],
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

fn changed(n: u32) -> Response {
    Response::CardChange {
        change: Box::new(Change {
            cards: vec![card(n)],
            action: "시험".into(),
            ..Change::none()
        }),
    }
}

#[test]
fn 턴_안의_프로그램은_열쇠가_있어도_받지_않는다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let read = || get(port, "/api/nodes", Some(&host), &[&w.cookie, &w.key]).status;
    let write = || {
        let body = Some(r#"{"lang":"ko"}"#);
        send(port, "POST", "/api/lang", Some(&host), &api, body).status
    };
    assert_eq!(read(), 200);
    assert_ne!(write(), 403);
    fake.caller.store(1, Ordering::SeqCst);
    assert_eq!((read(), write()), (403, 403));
    for path in [
        super::PUT_IN_PATH,
        super::PUT_IN_UNDO_PATH,
        super::SEEN_PATH,
        super::SAVE_PATH,
    ] {
        let body = Some(r#"{"number":2,"base":"a","tip":"b"}"#);
        let no = send(port, "POST", path, Some(&host), &api, body);
        assert_eq!(no.status, 403, "{}", no.body);
        assert!(super::write_request(path, b"{}").is_none());
        fake.caller.store(2, Ordering::SeqCst);
        assert_eq!(
            send(port, "POST", path, Some(&host), &api, body).status,
            403
        );
        fake.caller.store(0, Ordering::SeqCst);
        let wrong = [w.cookie.as_str(), "X-Dendra-Key: nope", o.as_str(), JSON];
        assert_eq!(
            send(port, "POST", path, Some(&host), &wrong, body).status,
            401
        );
        let none = [w.cookie.as_str(), o.as_str(), JSON];
        assert_eq!(
            send(port, "POST", path, Some(&host), &none, body).status,
            401
        );
        fake.caller.store(1, Ordering::SeqCst);
    }
    let done = Some(r#"{"number":2,"node_id":1,"ledger_id":1}"#);
    let no = send(port, "POST", super::FINISH_PATH, Some(&host), &api, done);
    assert_eq!(no.status, 403, "{}", no.body);
    let token = server.gate.issue().unwrap();
    let page = || {
        get(
            port,
            &format!("/?t={token}"),
            Some(&host),
            &["Sec-Fetch-Site: none"],
        )
    };
    assert_eq!(page().status, 403);
    fake.caller.store(2, Ordering::SeqCst);
    assert_eq!((read(), write()), (200, 403));
    let body = Some(r#"{"lang":"ko"}"#);
    let no = send(port, "POST", "/api/lang", Some(&host), &api, body);
    assert!(no.head.contains("X-Dendra-Browser: unknown"), "{}", no.head);
    assert!(no.body.contains("다른 브라우저"), "{}", no.body);
    fake.caller.store(0, Ordering::SeqCst);
    assert_eq!(page().status, 200);
}

impl Source for Fake {
    fn in_turn(&self, _: std::net::SocketAddrV4, _: std::net::SocketAddrV4) -> Option<bool> {
        match self.caller.load(Ordering::SeqCst) {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn answer(&self, req: &Request) -> Response {
        self.calls.lock().unwrap().push(req.clone());
        match req {
            Request::Ping => Response::Pong {
                version: "0".into(),
                pid: 1,
                notices: vec![],
            },
            Request::NodeList => Response::Nodes {
                nodes: vec![node(1, None, "회사 가"), node(2, Some(1), "카드 노드")],
            },
            Request::SessionRunning => Response::Running { node_ids: vec![2] },
            Request::Delegations { from_node: None } => Response::Delegations {
                items: vec![dendra_core::store::Delegation {
                    id: 7,
                    from_node: 1,
                    to_node: 2,
                    task: "<b>표</b>를 고친다".into(),
                    root: 7,
                    depth: 2,
                    up_note: None,
                    report_to: Some(1),
                    started_at: "2026-12-15T00:00:00Z".into(),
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
                }],
            },
            Request::KnowledgeShow => Response::Knowledge {
                path: Some(
                    self.knowledge
                        .lock()
                        .unwrap()
                        .clone()
                        .unwrap_or_else(|| r"C:\회사 저장소\가 나".into()),
                ),
                hr: None,
                stale: false,
            },
            Request::CardList { .. } => Response::Cards {
                cards: vec![card(28)],
                problems: vec![],
                unrecorded: 0,
            },
            Request::CardShow { number } => Response::Card {
                card: Box::new(card(*number)),
            },
            Request::LedgerList { .. } => Response::Ledger {
                entries: vec![],
                total: 0,
            },
            Request::LedgerShow { id } => Response::Error {
                message: format!("작업 대장에 {id}번 줄이 없습니다."),
            },
            Request::SessionShow { node_id } => Response::Error {
                message: format!("노드 {node_id}이 없습니다."),
            },
            Request::CardNew { .. } => changed(29),
            Request::CardMove { number, .. }
            | Request::CardCheck { number, .. }
            | Request::CardEdit { number, .. }
            | Request::CardAssign { number, .. }
            | Request::CardComment { number, .. }
            | Request::CardSession { number, .. } => changed(*number),
            Request::BoardSync { .. } => Response::BoardSync {
                view: Box::new(dendra_core::board::sync::SyncView {
                    available: true,
                    on: true,
                    every_secs: 30,
                    interval_secs: 30,
                    pc: "a1b2c3d4".into(),
                    synced_at: Some("2026-12-20T00:00:00Z".into()),
                    ..Default::default()
                }),
            },
            Request::CardReview { number, .. } => Response::CardSession {
                node: Box::new(node(3, Some(2), "카드 검토")),
                change: Box::new(Change {
                    cards: vec![card(*number)],
                    action: "시험".into(),
                    ..Change::none()
                }),
            },
            Request::SessionInterrupt { .. } => Response::Ok,
            Request::ServiceList => Response::Services {
                services: vec![],
                notices: vec![],
            },
            Request::ReadyStart { .. } => Response::Started {
                node_id: 2,
                notices: vec![],
            },
            Request::PickFolder { purpose, start } => match start.as_deref() {
                Some("취소") => Response::Folder {
                    path: None,
                    empty: None,
                },
                _ => Response::Folder {
                    path: Some(r"C:\Users\나\문서\회사 지식 저장소".into()),
                    empty: (*purpose == dendra_core::proto::FolderPurpose::New).then_some(false),
                },
            },
            other => panic!("웹 화면이 보내면 안 되는 요청: {other:?}"),
        }
    }

    fn pick_folder(
        &self,
        purpose: dendra_core::proto::FolderPurpose,
        start: Option<&str>,
        closed: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        if start == Some("기다려") {
            self.calls.lock().unwrap().push(Request::PickFolder {
                purpose,
                start: start.map(str::to_string),
            });
            let until = Instant::now() + Duration::from_secs(30);
            while Instant::now() < until {
                if closed() {
                    self.pick_closed.store(true, Ordering::SeqCst);
                    return Response::Folder {
                        path: None,
                        empty: None,
                    };
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            return Response::Error {
                message: "닫히지 않았다".into(),
            };
        }
        assert!(!closed(), "창이 열려 있는데 닫혔다고 본다");
        self.answer(&Request::PickFolder {
            purpose,
            start: start.map(str::to_string),
        })
    }

    fn hr_plan(
        &self,
        note: Option<&str>,
        _scope: Option<&str>,
        closed: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        self.hr_plans.lock().unwrap().push(note.map(str::to_string));
        assert!(!closed(), "창이 열려 있는데 닫혔다고 본다");
        Response::Knowledge {
            path: None,
            hr: Some("제안 2건을 승인 기다림에 올렸습니다.".into()),
            stale: false,
        }
    }

    fn turn_texts(&self, node_id: i64) -> Result<Vec<super::history::TurnText>, String> {
        if node_id != 2 {
            return Err(format!("노드 {node_id}이 없습니다."));
        }
        Ok(vec![
            super::history::TurnText {
                turn_id: 1,
                text: "초안: <b>그대로</b>".into(),
            },
            super::history::TurnText {
                turn_id: 1,
                text: "마지막 답".into(),
            },
        ])
    }

    fn send(
        &self,
        node_id: i64,
        message: &str,
        on: &dyn Fn(Progress),
        closed: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        self.sends
            .lock()
            .unwrap()
            .push((node_id, message.to_string()));
        on(Progress::Started);
        on(Progress::Assistant {
            text: "첫 줄\n둘째 줄 \"따옴표\"".into(),
            tools: 1,
            steps: Vec::new(),
        });
        if message == "기다려" {
            let until = Instant::now() + Duration::from_secs(10);
            while Instant::now() < until {
                if closed() {
                    self.stopped_by_close.store(true, Ordering::SeqCst);
                    return Response::Error {
                        message: "창이 닫혀 멈췄다".into(),
                    };
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            return Response::Error {
                message: "닫히지 않았다".into(),
            };
        }
        assert!(!closed(), "창이 열려 있는데 닫혔다고 본다");
        Response::Turn {
            report: Box::new(TurnReport {
                node_id,
                turn_id: 1,
                session_id: "s".into(),
                outcome: "completed".into(),
                is_error: false,
                text: "끝".into(),
                cost_usd: Some(0.001),
                duration_ms: Some(10),
                assistant_uuids: vec![],
                pid: 1,
                notices: vec![],
                ledger_id: Some(1),
            }),
        }
    }

    fn answer_permission(
        &self,
        node_id: i64,
        request_id: &str,
        allow: bool,
        _keep: crate::always::Keep,
    ) -> Result<bool, String> {
        self.permissions
            .lock()
            .unwrap()
            .push((node_id, request_id.to_string(), allow));
        if request_id == "req-1" {
            Ok(allow)
        } else {
            Err("이미 답했거나 끝난 허락 요청입니다.".into())
        }
    }

    fn change_mark(&self) -> u64 {
        self.mark.load(Ordering::SeqCst)
    }
}

struct Got {
    status: u16,
    head: String,
    body: String,
}

impl Got {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|l| {
            let (n, v) = l.split_once(':')?;
            n.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
    }
}

fn raw(port: u16, text: &str) -> Got {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(text.as_bytes()).unwrap();
    let mut buf = Vec::new();
    if let Err(e) = s.read_to_end(&mut buf) {
        assert!(!buf.is_empty(), "응답 없이 끊겼다: {e}");
    }
    let all = String::from_utf8(buf).unwrap();
    let (head, body) = all.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    Got {
        status,
        head: head.to_string(),
        body: body.to_string(),
    }
}

fn get(port: u16, path: &str, host: Option<&str>, extra: &[&str]) -> Got {
    send(port, "GET", path, host, extra, None)
}

fn send(
    port: u16,
    method: &str,
    path: &str,
    host: Option<&str>,
    extra: &[&str],
    body: Option<&str>,
) -> Got {
    let mut t = format!("{method} {path} HTTP/1.1\r\n");
    if let Some(h) = host {
        t.push_str(&format!("Host: {h}\r\n"));
    }
    for e in extra {
        t.push_str(e);
        t.push_str("\r\n");
    }
    match body {
        Some(b) => t.push_str(&format!("Content-Length: {}\r\n\r\n{b}", b.len())),
        None if method != "GET" => t.push_str("Content-Length: 0\r\n\r\n"),
        None => t.push_str("\r\n"),
    }
    raw(port, &t)
}

fn start() -> (Arc<Server>, Arc<Fake>) {
    let fake = Arc::new(Fake::default());
    let server = Server::start(Arc::clone(&fake) as Arc<dyn Source>).unwrap();
    (server, fake)
}

struct Win {
    cookie: String,
    key: String,
}

impl Win {
    fn api(&self) -> [&str; 2] {
        [&self.cookie, &self.key]
    }
}

fn login(server: &Server) -> Win {
    let port = server.port;
    let token = server.gate.issue().unwrap();
    let host = format!("127.0.0.1:{port}");
    let g = get(
        port,
        &format!("/?t={token}"),
        Some(&host),
        &["Sec-Fetch-Site: none"],
    );
    assert_eq!(g.status, 200, "{}", g.head);
    let c = g.header("Set-Cookie").unwrap();
    assert!(c.contains("HttpOnly"), "{c}");
    assert!(c.contains("SameSite=Strict"), "{c}");
    assert!(c.contains("Path=/"), "{c}");
    assert!(c.starts_with(&format!("dndr_{port}=")), "{c}");
    let key = page_key(&g.body).expect("첫 화면에 창 열쇠가 있어야 한다");
    assert_eq!(key.len(), 64);
    assert!(
        !c.contains(&key),
        "창 열쇠는 쿠키에 실리면 안 된다(쿠키는 포트를 가리지 않는다)"
    );
    Win {
        cookie: format!("Cookie: {}", c.split(';').next().unwrap()),
        key: format!("X-Dendra-Key: {key}"),
    }
}

fn page_key(html: &str) -> Option<String> {
    let rest = html.split(r#"<meta name="dndr-key" content=""#).nth(1)?;
    let key = rest.split('"').next()?;
    (!key.is_empty()).then(|| key.to_string())
}

fn origin(port: u16) -> String {
    format!("Origin: http://127.0.0.1:{port}")
}

const JSON: &str = "Content-Type: application/json";

#[test]
fn 일회용_토큰은_한_번만_창_세션으로_바뀐다() {
    let (server, _) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let token = server.gate.issue().unwrap();
    assert_eq!(token.len(), 64);
    assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(
        token,
        server.gate.issue().unwrap(),
        "토큰은 매번 달라야 한다"
    );

    let g = get(port, &format!("/?t={token}"), Some(&host), &[]);
    assert_eq!(g.status, 200);
    assert!(page_key(&g.body).is_some(), "{}", g.body);
    let g = get(port, &format!("/?t={token}"), Some(&host), &[]);
    assert_eq!(g.status, 403, "{}", g.body);
    assert!(g.body.contains("이미 쓰였거나"), "{}", g.body);
    let g = get(port, &format!("/?t={}", "0".repeat(64)), Some(&host), &[]);
    assert_eq!(g.status, 403);
}

#[test]
fn 토큰도_쿠키도_없는_요청은_거절한다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    for path in [
        "/",
        "/app.js",
        "/work.js",
        "/api/cards",
        "/api/nodes",
        "/api/events",
        "/api/changes?node=2",
    ] {
        let g = get(port, path, Some(&host), &[]);
        assert_eq!(g.status, 401, "{path}: {}", g.body);
        assert!(g.body.contains("Dendra 아이콘을 다시 "), "{}", g.body);
        assert!(!g.body.contains("dndr"), "{}", g.body);
    }
    let g = get(port, "/", Some(&host), &[]);
    assert!(
        g.head.to_ascii_lowercase().contains("text/html"),
        "{}",
        g.head
    );
    assert!(
        g.body.contains("<h1>") && g.body.contains("끝까지 합니다"),
        "{}",
        g.body
    );
    assert!(
        g.body.contains("href=\"/closed.css\"") && !g.body.contains("<script"),
        "{}",
        g.body
    );
    assert_eq!(get(port, "/closed.css", Some(&host), &[]).status, 200);
    let cross = "Sec-Fetch-Site: cross-site";
    assert_eq!(get(port, "/closed.css", Some(&host), &[cross]).status, 403);
    assert_eq!(
        get(port, "/closed.css", Some("evil.example"), &[]).status,
        403
    );
    let css = super::page("/closed.css").unwrap().1;
    for url in css
        .split("url(")
        .skip(1)
        .map(|u| &u[..u.find(')').unwrap()])
    {
        assert!(super::font(url).is_some(), "{url}");
        assert!(super::gate::OPEN_FILES.contains(&url), "{url}");
    }
    for shut in ["/app.css", "/closed.css/", "/fonts/NOTICE.txt"] {
        assert_eq!(get(port, shut, Some(&host), &[]).status, 401, "{shut}");
    }
    let wrong = format!("Cookie: dndr_{port}={}", "a".repeat(64));
    assert_eq!(get(port, "/api/cards", Some(&host), &[&wrong]).status, 401);
    let w = login(&server);
    let other_port = w.cookie.replace(&format!("dndr_{port}="), "dndr_1=");
    assert_eq!(
        get(port, "/api/cards", Some(&host), &[&other_port, &w.key]).status,
        401
    );
    assert!(
        fake.calls.lock().unwrap().is_empty(),
        "데몬에 닿으면 안 된다"
    );
}

#[test]
fn 쿠키만으로는_자료를_읽지도_고치지도_못한다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let g = get(port, "/", Some(&host), &[&w.cookie]);
    assert_eq!(g.status, 200);
    assert!(g.body.contains(r#"<meta name="dndr-key" content="">"#));
    assert_eq!(page_key(&g.body), None);
    let g = get(port, "/?t=다시", Some(&host), &[&w.cookie]);
    assert_eq!(g.status, 200);
    assert_eq!(page_key(&g.body), None);
    for path in ["/api/cards", "/api/nodes", "/api/events", "/api/ledger"] {
        assert_eq!(
            get(port, path, Some(&host), &[&w.cookie]).status,
            401,
            "{path}"
        );
    }
    let body = r#"{"title":"몰래 만든 카드","conditions":["x"]}"#;
    let g = send(
        port,
        "POST",
        "/api/card/new",
        Some(&host),
        &[&w.cookie, &o, JSON],
        Some(body),
    );
    assert_eq!(g.status, 401, "{}", g.body);
    let g = send(
        port,
        "POST",
        "/api/session/send",
        Some(&host),
        &[&w.cookie, &o, JSON],
        Some(r#"{"node_id":2,"message":"몰래"}"#),
    );
    assert_eq!(g.status, 401);
    let bad = format!("X-Dendra-Key: {}", "b".repeat(64));
    assert_eq!(
        get(port, "/api/cards", Some(&host), &[&w.cookie, &bad]).status,
        401
    );
    let w2 = login(&server);
    assert_eq!(
        get(port, "/api/cards", Some(&host), &[&w.cookie, &w2.key]).status,
        401
    );
    assert_eq!(
        get(
            port,
            "/api/cards",
            Some(&host),
            &[&w.cookie, &w.key, &w.key]
        )
        .status,
        400
    );
    assert!(fake.calls.lock().unwrap().is_empty());
    assert!(fake.sends.lock().unwrap().is_empty());
    assert_eq!(get(port, "/api/cards", Some(&host), &w.api()).status, 200);
    assert_eq!(get(port, "/api/cards", Some(&host), &w2.api()).status, 200);
}

fn login_again(server: &Server, w: &Win) -> (Got, Win) {
    let port = server.port;
    let token = server.gate.issue().unwrap();
    let host = format!("127.0.0.1:{port}");
    let g = get(
        port,
        &format!("/?t={token}"),
        Some(&host),
        &["Sec-Fetch-Site: none", &w.cookie],
    );
    assert_eq!(g.status, 200, "{}", g.head);
    let key = page_key(&g.body).expect("새 창의 화면에 창 열쇠가 있어야 한다");
    let win = Win {
        cookie: w.cookie.clone(),
        key: format!("X-Dendra-Key: {key}"),
    };
    (g, win)
}

#[test]
fn 같은_브라우저에서_창을_더_열어도_앞_창이_산다() {
    let (server, _) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let a = login(&server);
    let (g, b) = login_again(&server, &a);
    assert!(
        g.header("Set-Cookie").is_none(),
        "맞는 쿠키가 있으면 쿠키를 바꾸지 않는다: {}",
        g.head
    );
    assert_ne!(a.key, b.key, "창마다 열쇠가 따로다");
    for w in [&a, &b] {
        assert_eq!(get(port, "/api/cards", Some(&host), &w.api()).status, 200);
        let o = origin(port);
        let g = send(
            port,
            "POST",
            "/api/session/interrupt",
            Some(&host),
            &[&w.cookie, &w.key, &o, JSON],
            Some(r#"{"node_id":2}"#),
        );
        assert_eq!(g.status, 200, "{}", g.body);
    }
    let c = login(&server);
    assert_ne!(c.cookie, a.cookie);
    let g = get(port, "/api/cards", Some(&host), &[&c.cookie, &a.key]);
    assert_eq!(g.status, 401);
    let stale = Win {
        cookie: format!("Cookie: dndr_{port}={}", "0".repeat(64)),
        key: String::new(),
    };
    let token = server.gate.issue().unwrap();
    let g = get(
        port,
        &format!("/?t={token}"),
        Some(&host),
        &["Sec-Fetch-Site: none", &stale.cookie],
    );
    assert_eq!(g.status, 200);
    assert!(g.header("Set-Cookie").is_some(), "{}", g.head);
}

#[test]
fn 밀려난_창은_401로_다시_열기를_안내하고_알림도_끝난다() {
    let (server, _) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let first = login(&server);
    assert_eq!(
        get(port, "/api/cards", Some(&host), &first.api()).status,
        200
    );
    let mut events = open_events(port, &first);
    let (_, second) = login_again(&server, &first);
    for _ in 1..super::gate::MAX_WINDOWS {
        login(&server);
    }
    let g = get(port, "/api/cards", Some(&host), &first.api());
    assert_eq!(g.status, 401);
    assert_eq!(
        get(port, "/api/cards", Some(&host), &second.api()).status,
        200,
        "밀려나는 것은 가장 오래된 창 하나뿐이다"
    );
    assert_eq!(bye(&mut events), "closed");
    assert!(
        g.body.contains("Dendra 아이콘을 다시 누르십시오"),
        "{}",
        g.body
    );
    let js = super::page("/app.js").unwrap().1;
    assert!(js.contains("r.status === 401") && js.contains("reopen()"));
    let html = super::page("/").unwrap().1;
    assert!(html.contains("이 창의 연결이 끝났습니다"), "{html}");
    assert!(html.contains("가장 오래된 창으로 밀려났습니다"), "{html}");
}

#[test]
fn 다른_host는_거절한다() {
    let (server, fake) = start();
    let port = server.port;
    let w = login(&server);
    for host in [
        None,
        Some("evil.example".to_string()),
        Some(format!("evil.example:{port}")),
        Some("127.0.0.1".to_string()),
        Some(format!("127.0.0.1:{}", port.wrapping_add(1))),
        Some(format!("127.0.0.2:{port}")),
        Some(format!("[::1]:{port}")),
    ] {
        let g = get(port, "/api/cards", host.as_deref(), &w.api());
        assert_eq!(g.status, 403, "{host:?}: {}", g.body);
    }
    let h = format!("Host: 127.0.0.1:{port}");
    let g = get(
        port,
        "/api/cards",
        Some(&format!("127.0.0.1:{port}")),
        &[&h, &w.cookie, &w.key],
    );
    assert_eq!(g.status, 403);
    let token = server.gate.issue().unwrap();
    let g = get(port, &format!("/?t={token}"), Some("evil.example"), &[]);
    assert_eq!(g.status, 403);
    assert!(fake.calls.lock().unwrap().is_empty());
    for host in [format!("127.0.0.1:{port}"), format!("localhost:{port}")] {
        let g = get(port, "/api/cards", Some(&host), &w.api());
        assert_eq!(g.status, 200, "{host}: {}", g.body);
    }
}

#[test]
fn 다른_origin과_다른_사이트는_거절한다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let bad_origins = [
        "Origin: http://evil.example".to_string(),
        format!("Origin: http://evil.example:{port}"),
        format!("Origin: https://127.0.0.1:{port}"),
        format!("Origin: http://127.0.0.1:{}", port.wrapping_add(1)),
        "Origin: null".to_string(),
    ];
    for path in ["/api/cards", "/api/events", "/"] {
        for o in &bad_origins {
            let g = get(port, path, Some(&host), &[&w.cookie, &w.key, o]);
            assert_eq!(g.status, 403, "{path} {o}: {}", g.body);
        }
        for site in ["Sec-Fetch-Site: cross-site", "Sec-Fetch-Site: same-site"] {
            let g = get(port, path, Some(&host), &[&w.cookie, &w.key, site]);
            assert_eq!(g.status, 403, "{path} {site}");
        }
    }
    let token = server.gate.issue().unwrap();
    let g = get(
        port,
        &format!("/?t={token}"),
        Some(&host),
        &["Sec-Fetch-Site: cross-site"],
    );
    assert_eq!(g.status, 403);

    let body = Some(r#"{"number":28,"index":1,"text":"조건"}"#);
    for method in ["POST", "PUT", "DELETE"] {
        let g = send(
            port,
            method,
            "/api/card/check",
            Some(&host),
            &[&w.cookie, &w.key, JSON],
            body,
        );
        assert_eq!(g.status, 403, "{method} Origin 없음: {}", g.body);
        for o in &bad_origins {
            let g = send(
                port,
                method,
                "/api/card/check",
                Some(&host),
                &[&w.cookie, &w.key, o, JSON],
                body,
            );
            assert_eq!(g.status, 403, "{method} {o}");
        }
        let o = origin(port);
        for site in ["Sec-Fetch-Site: none", "Sec-Fetch-Site: same-site"] {
            let g = send(
                port,
                method,
                "/api/card/check",
                Some(&host),
                &[&w.cookie, &w.key, &o, site, JSON],
                body,
            );
            assert_eq!(g.status, 403, "{method} {site}");
        }
    }
    let o = origin(port);
    for method in ["PUT", "DELETE"] {
        let g = send(
            port,
            method,
            "/api/card/check",
            Some(&host),
            &[&w.cookie, &w.key, &o, JSON],
            body,
        );
        assert_eq!(g.status, 405, "{method}: {}", g.body);
    }
    assert!(fake.calls.lock().unwrap().is_empty());
    let g = get(
        port,
        "/api/cards",
        Some(&host),
        &[&w.cookie, &w.key, &o, "Sec-Fetch-Site: same-origin"],
    );
    assert_eq!(g.status, 200);
    let g = send(
        port,
        "POST",
        "/api/card/check",
        Some(&host),
        &[&w.cookie, &w.key, &o, "Sec-Fetch-Site: same-origin", JSON],
        body,
    );
    assert_eq!(g.status, 200, "{}", g.body);
}

#[test]
fn 화면_파일과_읽기_요청을_주고_cors는_열지_않는다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);

    let g = get(port, "/", Some(&host), &[&w.cookie]);
    assert_eq!(g.status, 200);
    assert!(g.header("Content-Type").unwrap().starts_with("text/html"));
    assert!(g.body.contains("<html lang=\"ko\">"), "{}", g.body);
    assert!(g.body.contains(r#"id="tree-sec""#), "{}", g.body);
    let csp = g.header("Content-Security-Policy").unwrap();
    assert!(csp.contains("default-src 'none'") && csp.contains("frame-ancestors 'none'"));
    assert!(csp.contains("script-src 'self';"), "{csp}");
    assert!(csp.contains("font-src 'self';"), "{csp}");
    assert_eq!(g.header("Cache-Control").as_deref(), Some("no-store"));
    assert_eq!(
        g.header("X-Content-Type-Options").as_deref(),
        Some("nosniff")
    );
    assert!(
        !g.head.to_ascii_lowercase().contains("access-control-"),
        "{}",
        g.head
    );
    for (path, ty) in [
        ("/app.js", "text/javascript"),
        ("/work.js", "text/javascript"),
        ("/app.css", "text/css"),
        ("/schedule.js", "text/javascript"),
        ("/questions.js", "text/javascript"),
        ("/followup.js", "text/javascript"),
        ("/limits.js", "text/javascript"),
    ] {
        let g = get(port, path, Some(&host), &[&w.cookie]);
        assert_eq!(g.status, 200, "{path}");
        assert!(g.header("Content-Type").unwrap().starts_with(ty), "{path}");
    }

    let g = get(port, "/api/cards", Some(&host), &w.api());
    assert_eq!(g.status, 200);
    assert_eq!(g.header("Cache-Control").as_deref(), Some("no-store"));
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "cards");
    assert_eq!(v["cards"][0]["title"], "한글 카드 제목");
    assert_eq!(v["cards"][0]["state"], "검토");
    let g = get(port, "/api/card?n=28", Some(&host), &w.api());
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["card"]["number"], 28);
    let g = get(port, "/api/knowledge", Some(&host), &w.api());
    assert!(g.body.contains(r"C:\\회사 저장소\\가 나"), "{}", g.body);
    let g = get(port, "/api/ledger?node=2&limit=5", Some(&host), &w.api());
    assert_eq!(g.status, 200, "{}", g.body);

    assert_eq!(
        get(port, "/api/card?n=일", Some(&host), &w.api()).status,
        400
    );
    assert_eq!(get(port, "/api/send", Some(&host), &w.api()).status, 404);
    assert_eq!(
        get(port, "/api/session/send", Some(&host), &w.api()).status,
        404
    );
    assert_eq!(
        get(port, "/../dendra.db", Some(&host), &[&w.cookie]).status,
        404
    );
    assert_eq!(
        *fake.calls.lock().unwrap(),
        vec![
            Request::CardList { state: None },
            Request::CardShow { number: 28 },
            Request::KnowledgeShow,
            Request::LedgerList {
                node_id: Some(2),
                limit: Some(5)
            },
        ]
    );
}

fn get_bytes(port: u16, path: &str, extra: &[&str]) -> (String, Vec<u8>) {
    let mut t = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    for e in extra {
        t.push_str(e);
        t.push_str("\r\n");
    }
    t.push_str("\r\n");
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(t.as_bytes()).unwrap();
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    let at = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8(buf[..at].to_vec()).unwrap();
    (head, buf[at + 4..].to_vec())
}

#[test]
fn 글꼴은_이_서버에서만_받고_오래_둔다() {
    let (server, _fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let csp = get(port, "/", Some(&host), &[&w.cookie])
        .header("Content-Security-Policy")
        .unwrap();
    let dirs: Vec<&str> = csp.split(';').map(str::trim).collect();
    assert_eq!(
        dirs,
        [
            "default-src 'none'",
            "script-src 'self'",
            "style-src 'self'",
            "connect-src 'self'",
            "img-src 'self' data:",
            "font-src 'self'",
            "base-uri 'none'",
            "form-action 'none'",
            "frame-ancestors 'none'",
        ],
        "{csp}"
    );

    let css = super::page("/app.css").unwrap().1;
    let mut faces = 0;
    for weight in ["Regular", "Medium", "SemiBold", "Bold"] {
        let path = format!("/fonts/1.3.9/Pretendard-{weight}.woff2");
        assert!(css.contains(&format!("url({path})")), "{path}");
        faces += 1;
        let (head, body) = get_bytes(
            port,
            &path,
            &[
                &w.cookie,
                &o,
                "Sec-Fetch-Site: same-origin",
                "Sec-Fetch-Dest: font",
            ],
        );
        assert!(head.starts_with("HTTP/1.1 200"), "{path}: {head}");
        assert!(head.contains("\r\nContent-Type: font/woff2\r\n"), "{head}");
        assert!(
            head.contains("\r\nCache-Control: public, max-age=31536000, immutable\r\n"),
            "{head}"
        );
        assert!(!head.contains("no-store"), "{head}");
        assert!(head.contains("Content-Security-Policy:"), "{head}");
        assert!(body.starts_with(b"wOF2") && body.len() > 700_000, "{path}");
        let (head, _) = get_bytes(port, &path, &[]);
        let open = super::gate::OPEN_FILES.contains(&path.as_str());
        let want = if open { "HTTP/1.1 200" } else { "HTTP/1.1 401" };
        assert!(head.starts_with(want), "{path}: {head}");
        assert_eq!(open, weight != "Medium", "{path}");
        let (head, _) = get_bytes(port, &path, &["Sec-Fetch-Site: cross-site"]);
        assert!(head.starts_with("HTTP/1.1 403"), "{path}: {head}");
    }
    assert_eq!(css.matches("@font-face").count(), faces);
    assert_eq!(css.matches("font-display: swap").count(), faces);
    let (head, _) = get_bytes(port, "/fonts/1.3.9/Pretendard-Thin.woff2", &[&w.cookie]);
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");

    let g = get(port, "/fonts/LICENSE.txt", Some(&host), &[&w.cookie]);
    assert_eq!(g.status, 200);
    assert!(g.header("Content-Type").unwrap().starts_with("text/plain"));
    assert!(
        g.body.contains("SIL OPEN FONT LICENSE Version 1.1"),
        "{}",
        g.body
    );
    assert!(g.body.contains("Reserved Font Name Pretendard"));
    let g = get(port, "/fonts/NOTICE.txt", Some(&host), &[&w.cookie]);
    assert_eq!(g.status, 200);
    assert!(g.body.contains("Pretendard 1.3.9"), "{}", g.body);

    for path in [
        "/",
        "/closed.css",
        "/app.css",
        "/app.js",
        "/approvals.js",
        "/work.js",
        "/setup.js",
        "/schedule.js",
        "/questions.js",
        "/followup.js",
        "/limits.js",
        "/agents.js",
        "/fill.js",
        "/check.js",
    ] {
        let text = super::page(path).unwrap().1;
        for bad in ["http://", "https://", "//fonts.", "@import"] {
            let hits: Vec<&str> = text
                .lines()
                .filter(|l| l.contains(bad))
                .filter(|l| !l.contains("xmlns='http://www.w3.org/2000/svg'"))
                .filter(|l| !l.contains("xmlns=\"http://www.w3.org/2000/svg\""))
                .filter(|l| !l.contains(".startsWith('https://')"))
                .filter(|l| !l.contains("SVG_NS = 'http://www.w3.org/2000/svg'"))
                .collect();
            assert!(hits.is_empty(), "{path}에 {bad}: {hits:?}");
        }
    }
}

#[test]
fn 읽기_요청_목록에는_읽는_요청만_있다() {
    let req = |q: &str| http::Req {
        method: "GET".into(),
        path: String::new(),
        query: q.into(),
        headers: vec![],
        body: vec![],
    };
    for path in [
        "/api/ping",
        "/api/knowledge",
        "/api/nodes",
        "/api/running",
        "/api/cards",
        "/api/card",
        "/api/session",
        "/api/ledger",
        "/api/ledger/entry",
        "/api/schedules",
        "/api/limits",
        "/api/delegations",
        "/api/services",
    ] {
        let r = super::read_request(path, &req("n=3&node=3&id=3"))
            .unwrap()
            .unwrap();
        assert!(
            matches!(
                r,
                Request::Ping
                    | Request::KnowledgeShow
                    | Request::NodeList
                    | Request::SessionRunning
                    | Request::CardList { .. }
                    | Request::CardShow { .. }
                    | Request::SessionShow { .. }
                    | Request::LedgerList { .. }
                    | Request::LedgerShow { .. }
                    | Request::ScheduleList
                    | Request::Limits
                    | Request::Delegations { from_node: None }
                    | Request::ServiceList
            ),
            "{r:?}"
        );
    }
    assert_eq!(
        super::read_request("/api/agents", &req("node=3")),
        Some(Ok(Request::Agents {
            op: AgentsOp::Show {
                node: Some(3),
                card: None,
            },
        }))
    );
    assert_eq!(
        super::read_request("/api/roles", &req("node=3")),
        Some(Ok(Request::Roles {
            node: Some(3),
            role: None,
            card: None,
        }))
    );
    assert_eq!(
        super::read_request(
            "/api/roles",
            &req("role=%EB%B0%B1%EC%97%94%EB%93%9C%20%EA%B0%9C%EB%B0%9C")
        ),
        Some(Ok(Request::Roles {
            node: None,
            role: Some("백엔드 개발".into()),
            card: None,
        }))
    );
    assert_eq!(
        super::read_request("/api/roles", &req("card=12")),
        Some(Ok(Request::Roles {
            node: None,
            role: None,
            card: Some(12),
        }))
    );
    assert_eq!(
        super::read_request("/api/ledger", &req("limit=99999")),
        Some(Ok(Request::LedgerList {
            node_id: None,
            limit: Some(200)
        }))
    );
    use dendra_core::personal::Op;
    assert_eq!(
        super::read_request("/api/personal", &req("")),
        Some(Ok(Request::Personal { op: Op::List }))
    );
    assert_eq!(
        super::read_request("/api/personal/item", &req("key=g1a2b3")),
        Some(Ok(Request::Personal {
            op: Op::Show {
                key: "g1a2b3".into()
            }
        }))
    );
    assert!(matches!(
        super::read_request("/api/personal/item", &req("key=..%2F..")),
        Some(Err(_))
    ));
    for path in [
        "/api/send",
        "/api/session_send",
        "/api/session/send",
        "/api/hr",
        "/api/approvals",
        "/api/personal/copy",
        "/api/shutdown",
        "/api/card/move",
        "/api/card/new",
        "/api/card/role",
        "/api/service/add",
        "/api/hr/plan",
    ] {
        assert!(super::read_request(path, &req("")).is_none(), "{path}");
    }
    assert!(super::read_request("/api/ready/start", &req("id=1")).is_none());
    for path in [
        "/api/schedule/add",
        "/api/schedule",
        "/api/trigger",
        "/api/ready/skip",
        "/api/schedule/start",
    ] {
        assert!(super::read_request(path, &req("")).is_none(), "{path}");
        assert!(super::write_request(path, b"{}").is_none(), "{path}");
    }
}

#[test]
fn 쓰기_요청_목록은_카드와_중단과_시작_기다림의_시작뿐이다() {
    let w = |path: &str, body: &str| super::write_request(path, body.as_bytes());
    assert_eq!(
        w(
            "/api/card/new",
            r#"{"title":"한글 카드","conditions":["조건 하나","  "],"service":""}"#
        ),
        Some(Ok(Request::CardNew {
            title: "한글 카드".into(),
            service: None,
            feature: None,
            role: None,
            conditions: vec!["조건 하나".into()],
            body: None,
            requester: None,
        }))
    );
    assert_eq!(
        w(
            "/api/card/move",
            r#"{"number":7,"to":"완료","by":"김 대리","reason":"","waiting":""}"#
        ),
        Some(Ok(Request::CardMove {
            number: 7,
            to: "완료".into(),
            by: Some("김 대리".into()),
            reason: None,
            waiting: None,
        }))
    );
    assert_eq!(
        w(
            "/api/card/check",
            r#"{"number":7,"index":2,"undo":true,"text":"표를 붙였다"}"#
        ),
        Some(Ok(Request::CardCheck {
            number: 7,
            index: 2,
            undo: true,
            seen: Some("표를 붙였다".into()),
            by: None,
        }))
    );
    assert_eq!(
        w(
            "/api/card/check",
            r#"{"number":7,"index":2,"text":"표를 붙였다","by":"이수진"}"#
        ),
        Some(Ok(Request::CardCheck {
            number: 7,
            index: 2,
            undo: false,
            seen: Some("표를 붙였다".into()),
            by: Some("이수진".into()),
        }))
    );
    assert!(matches!(
        w("/api/card/check", r#"{"number":7,"index":2,"undo":true}"#),
        Some(Err(_))
    ));
    assert_eq!(
        w("/api/card/session", r#"{"number":7}"#),
        Some(Ok(Request::CardSession {
            number: 7,
            cwd: None
        }))
    );
    let agents = |op| Some(Ok(Request::Agents { op }));
    assert_eq!(
        w("/api/agents/pick", r#"{"node_id":3,"side":"codex"}"#),
        agents(AgentsOp::Pick {
            node: Some(3),
            card: None,
            side: Some(Side::Codex),
        })
    );
    assert_eq!(
        w("/api/agents/pick", r#"{"number":7,"side":null}"#),
        agents(AgentsOp::Pick {
            node: None,
            card: Some(7),
            side: None,
        })
    );
    assert_eq!(
        w("/api/agents/fresh", r#"{"number":7,"side":"claude"}"#),
        agents(AgentsOp::Fresh {
            card: 7,
            side: Side::Claude,
        })
    );
    assert_eq!(
        w(
            "/api/agents/company",
            r#"{"default":"codex","other_reviews":false}"#
        ),
        agents(AgentsOp::Company {
            default: Some(Side::Codex),
            other_reviews: false,
        })
    );
    for (path, body) in [
        ("/api/agents/pick", r#"{"node_id":3,"side":"gemini"}"#),
        (
            "/api/agents/pick",
            r#"{"node_id":3,"side":"codex","by":"a"}"#,
        ),
        ("/api/agents/fresh", r#"{"number":7}"#),
        ("/api/agents/company", r#"{"default":"codex"}"#),
    ] {
        assert!(matches!(w(path, body), Some(Err(_))), "{path} {body}");
    }
    assert_eq!(
        w("/api/card/review", r#"{"number":7}"#),
        Some(Ok(Request::CardReview {
            number: 7,
            fresh: false,
            role: None
        }))
    );
    assert_eq!(
        w("/api/card/review", r#"{"number":7,"role":"개발 리드"}"#),
        Some(Ok(Request::CardReview {
            number: 7,
            fresh: false,
            role: Some("개발 리드".into())
        }))
    );
    assert_eq!(
        w("/api/card/review", r#"{"number":7,"role":" "}"#),
        Some(Ok(Request::CardReview {
            number: 7,
            fresh: false,
            role: None
        }))
    );
    for body in [
        r#"{"number":7,"fresh":true}"#,
        r#"{"number":7,"cwd":"C:\\작업 폴더"}"#,
        r#"{"number":7,"node_id":3}"#,
        r#"{"number":"7"}"#,
        r#"{}"#,
        "7",
    ] {
        assert!(
            matches!(w("/api/card/review", body), Some(Err(_))),
            "{body}"
        );
    }
    assert_eq!(
        w("/api/session/interrupt", r#"{"node_id":3}"#),
        Some(Ok(Request::SessionInterrupt { node_id: 3 }))
    );
    assert_eq!(
        w("/api/ready/start", r#"{"id":3}"#),
        Some(Ok(Request::ReadyStart { id: 3, by: None }))
    );
    for body in [
        r#"{"id":3,"by":"이 대표"}"#,
        r#"{"id":3,"auth":"api_key"}"#,
        r#"{"id":3,"message":"다른 일"}"#,
        r#"{"id":"3"}"#,
        r#"{}"#,
    ] {
        assert!(
            matches!(w("/api/ready/start", body), Some(Err(_))),
            "{body}"
        );
    }
    assert_eq!(
        w(
            "/api/card/new",
            r#"{"title":"a","role":"HR팀장","conditions":["된다"]}"#
        ),
        Some(Ok(Request::CardNew {
            title: "a".into(),
            service: None,
            feature: None,
            role: Some("HR팀장".into()),
            conditions: vec!["된다".into()],
            body: None,
            requester: None,
        }))
    );
    assert_eq!(
        w("/api/card/role", r#"{"number":7,"role":"개발 리드"}"#),
        Some(Ok(Request::CardRole {
            number: 7,
            role: Some("개발 리드".into()),
            by: None
        }))
    );
    assert_eq!(
        w("/api/card/role", r#"{"number":7,"role":""}"#),
        Some(Ok(Request::CardRole {
            number: 7,
            role: None,
            by: None
        }))
    );
    assert_eq!(
        w(
            "/api/card/edit",
            r#"{"number":3,"title":" 견적서 ","conditions":["가"," ","나 "]}"#
        ),
        Some(Ok(Request::CardEdit {
            number: 3,
            title: Some("견적서".into()),
            conditions: Some(vec!["가".into(), "나".into()]),
            by: None,
            seen: None,
        }))
    );
    assert_eq!(
        w("/api/card/edit", r#"{"number":3,"conditions":[]}"#),
        Some(Ok(Request::CardEdit {
            number: 3,
            title: None,
            conditions: Some(Vec::new()),
            by: None,
            seen: None,
        }))
    );
    assert!(matches!(
        w(
            "/api/card/edit",
            r#"{"number":3,"title":"새","seen_title":"옛","conditions":["가"],"seen_conditions":[]}"#
        ),
        Some(Ok(Request::CardEdit { seen: Some(s), .. }))
            if s.title.as_deref() == Some("옛") && s.conditions == Some(Vec::new())
    ));
    let long500 = "가".repeat(501);
    let many: Vec<String> = (0..31).map(|i| format!("\"{i}\"")).collect();
    for body in [
        r#"{"number":3}"#.to_string(),
        r#"{"number":3,"title":"  "}"#.to_string(),
        r#"{"number":3,"title":"a","by":"이 대표"}"#.to_string(),
        format!(r#"{{"number":3,"title":"{long500}"}}"#),
        format!(r#"{{"number":3,"conditions":["{long500}"]}}"#),
        format!(r#"{{"number":3,"conditions":[{}]}}"#, many.join(",")),
    ] {
        assert!(matches!(w("/api/card/edit", &body), Some(Err(_))), "{body}");
    }
    assert_eq!(
        w(
            "/api/service/add",
            r#"{"name":" 상점 앱 ","repo":"C:\\작업 폴더\\shop app"}"#
        ),
        Some(Ok(Request::ServiceAdd {
            name: "상점 앱".into(),
            repo: r"C:\작업 폴더\shop app".into(),
        }))
    );
    let long = "가".repeat(101);
    for (path, body) in [
        (
            "/api/card/role",
            r#"{"number":7,"role":"a","by":"이 대표"}"#.to_string(),
        ),
        ("/api/card/role", r#"{"number":"7","role":"a"}"#.to_string()),
        (
            "/api/card/role",
            format!(r#"{{"number":7,"role":"{long}"}}"#),
        ),
        ("/api/service/add", r#"{"name":"앱","repo":""}"#.to_string()),
        (
            "/api/service/add",
            r#"{"name":"","repo":"C:\\a"}"#.to_string(),
        ),
        (
            "/api/service/add",
            r#"{"name":"앱","repo":"상대 폴더"}"#.to_string(),
        ),
        (
            "/api/service/add",
            format!(r#"{{"name":"{long}","repo":"C:\\a"}}"#),
        ),
        (
            "/api/service/add",
            r#"{"name":"앱","repo":"C:\\a","url":"x"}"#.to_string(),
        ),
    ] {
        assert!(matches!(w(path, &body), Some(Err(_))), "{path} {body}");
    }
    for (path, body) in [
        ("/api/card/new", r#"{"title":"a","requester":"대표"}"#),
        ("/api/card/new", r#"{"title":"a","model":"opus"}"#),
        ("/api/card/session", r#"{"number":7,"cwd":"C:\\"}"#),
        ("/api/card/check", r#"{"number":7}"#),
        ("/api/session/interrupt", r#"{"node_id":"3"}"#),
        ("/api/card/new", r#"{"title":"   "}"#),
        ("/api/card/new", "제목"),
    ] {
        assert!(matches!(w(path, body), Some(Err(_))), "{path} {body}");
    }
    for path in [
        "/api/session/send",
        "/api/hr/plan",
        "/api/hr",
        "/api/personal",
        "/api/node/add",
        "/api/session/start",
        "/api/session/stop",
        "/api/knowledge/connect",
        "/api/shutdown",
        "/api/cards",
    ] {
        assert!(w(path, "{}").is_none(), "{path}");
    }
}

#[test]
fn 검토_세션_열기는_문을_지난_post만_받는다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let body = Some(r#"{"number":28}"#);
    let path = "/api/card/review";
    for (what, headers) in [
        ("열쇠 없음", vec![w.cookie.as_str(), o.as_str(), JSON]),
        ("Origin 없음", vec![w.cookie.as_str(), w.key.as_str(), JSON]),
        (
            "다른 사이트",
            vec![
                w.cookie.as_str(),
                w.key.as_str(),
                o.as_str(),
                "Sec-Fetch-Site: cross-site",
                JSON,
            ],
        ),
        (
            "다른 Origin",
            vec![
                w.cookie.as_str(),
                w.key.as_str(),
                "Origin: http://evil.example",
                JSON,
            ],
        ),
    ] {
        let g = send(port, "POST", path, Some(&host), &headers, body);
        assert!(
            matches!(g.status, 401 | 403),
            "{what}: {} {}",
            g.status,
            g.body
        );
    }
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let g = send(
        port,
        "POST",
        path,
        Some(&host),
        &api,
        Some(r#"{"number":28,"fresh":true}"#),
    );
    assert_eq!(g.status, 400, "{}", g.body);
    let g = send(
        port,
        "POST",
        path,
        Some(&host),
        &[
            w.cookie.as_str(),
            w.key.as_str(),
            o.as_str(),
            "Content-Type: text/plain",
        ],
        body,
    );
    assert_ne!(g.status, 200, "{}", g.body);
    let g = send(port, "GET", path, Some(&host), &api, None);
    assert_ne!(g.status, 200, "{}", g.body);
    assert!(
        !fake
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|r| matches!(r, Request::CardReview { .. })),
        "문을 못 지난 요청이 데몬에 갔다"
    );
    let g = send(port, "POST", path, Some(&host), &api, body);
    assert_eq!(g.status, 200, "{}", g.body);
    let calls = fake.calls.lock().unwrap();
    assert_eq!(
        calls
            .iter()
            .filter(|r| matches!(
                r,
                Request::CardReview {
                    number: 28,
                    fresh: false,
                    role: None
                }
            ))
            .count(),
        1
    );
}

#[test]
fn 폴더_고르기_창은_문을_지난_post만_받고_경로를_그대로_준다() {
    use dendra_core::proto::FolderPurpose;
    let w = |body: &str| super::write_request("/api/folder/pick", body.as_bytes());
    assert_eq!(
        w(r#"{"purpose":"new","start":"C:\\가 나\\다"}"#),
        Some(Ok(Request::PickFolder {
            purpose: FolderPurpose::New,
            start: Some(r"C:\가 나\다".into()),
        }))
    );
    assert_eq!(
        w(r#"{"purpose":"repo","start":"  "}"#),
        Some(Ok(Request::PickFolder {
            purpose: FolderPurpose::Repo,
            start: None,
        }))
    );
    assert_eq!(
        w(r#"{"purpose":"knowledge"}"#),
        Some(Ok(Request::PickFolder {
            purpose: FolderPurpose::Knowledge,
            start: None,
        }))
    );
    for body in [
        r#"{"purpose":"home"}"#,
        r#"{}"#,
        r#"{"purpose":"repo","path":"C:\\"}"#,
        "repo",
    ] {
        assert!(matches!(w(body), Some(Err(_))), "{body}");
    }
    let get_req = http::Req {
        method: "GET".into(),
        path: "/api/folder/pick".into(),
        query: String::new(),
        headers: vec![],
        body: vec![],
    };
    assert!(super::read_request("/api/folder/pick", &get_req).is_none());

    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let path = "/api/folder/pick";
    let body = Some(r#"{"purpose":"new"}"#);
    for (what, headers) in [
        ("열쇠 없음", vec![w.cookie.as_str(), o.as_str(), JSON]),
        ("Origin 없음", vec![w.cookie.as_str(), w.key.as_str(), JSON]),
        (
            "다른 Origin",
            vec![
                w.cookie.as_str(),
                w.key.as_str(),
                "Origin: http://evil.example",
                JSON,
            ],
        ),
    ] {
        let g = send(port, "POST", path, Some(&host), &headers, body);
        assert!(
            matches!(g.status, 401 | 403),
            "{what}: {} {}",
            g.status,
            g.body
        );
    }
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let g = send(port, "GET", path, Some(&host), &api, None);
    assert_ne!(g.status, 200, "{}", g.body);
    assert!(
        !fake
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|r| matches!(r, Request::PickFolder { .. })),
        "문을 못 지난 요청이 데몬에 갔다"
    );
    let g = send(port, "POST", path, Some(&host), &api, body);
    assert_eq!(g.status, 200, "{}", g.body);
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "folder");
    assert_eq!(v["path"], r"C:\Users\나\문서\회사 지식 저장소");
    assert_eq!(v["empty"], false);
    let g = send(
        port,
        "POST",
        path,
        Some(&host),
        &api,
        Some(r#"{"purpose":"repo","start":"취소"}"#),
    );
    assert_eq!(g.status, 200, "{}", g.body);
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "folder");
    assert!(v["path"].is_null(), "{v}");
    assert!(v.get("empty").is_none(), "{v}");
}

#[test]
fn 폴더_고르기_중_웹_연결이_끊기면_창을_닫는다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let body = r#"{"purpose":"repo","start":"기다려"}"#;
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        s,
        "POST /api/folder/pick HTTP/1.1\r\nHost: {host}\r\n{}\r\n{}\r\n{o}\r\n{JSON}\r\nContent-Length: {}\r\n\r\n{body}",
        w.cookie,
        w.key,
        body.len()
    )
    .unwrap();
    s.flush().unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while fake.calls.lock().unwrap().is_empty() {
        assert!(Instant::now() < until, "폴더 고르기가 데몬에 가지 않았다");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert!(!fake.pick_closed.load(Ordering::SeqCst));
    drop(s);
    let until = Instant::now() + Duration::from_secs(30);
    while !fake.pick_closed.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < until,
            "웹 연결이 끊긴 것을 알아차리지 못했다"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn 쓰기는_post와_json_본문만_받는다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let body = r#"{"title":"웹에서 만든 카드","conditions":["한글 조건"]}"#;
    let g = send(port, "POST", "/api/card/new", Some(&host), &api, Some(body));
    assert_eq!(g.status, 200, "{}", g.body);
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "card_change");
    let plain = [
        w.cookie.as_str(),
        w.key.as_str(),
        o.as_str(),
        "Content-Type: text/plain",
    ];
    assert_eq!(
        send(
            port,
            "POST",
            "/api/card/new",
            Some(&host),
            &plain,
            Some(body)
        )
        .status,
        415
    );
    let form = [
        w.cookie.as_str(),
        w.key.as_str(),
        o.as_str(),
        "Content-Type: application/x-www-form-urlencoded",
    ];
    assert_eq!(
        send(
            port,
            "POST",
            "/api/card/new",
            Some(&host),
            &form,
            Some("title=a")
        )
        .status,
        415
    );
    let mut t = format!("POST /api/card/new HTTP/1.1\r\nHost: {host}\r\n");
    for h in api {
        t.push_str(h);
        t.push_str("\r\n");
    }
    let no_len = format!("{t}\r\n");
    assert_eq!(raw(port, &no_len).status, 411);
    let chunked = format!("{t}Transfer-Encoding: chunked\r\n\r\n0\r\n\r\n");
    assert_eq!(raw(port, &chunked).status, 501);
    let big = format!("{t}Content-Length: {}\r\n\r\n", http::MAX_BODY + 1);
    assert_eq!(raw(port, &big).status, 413);
    assert_eq!(
        send(port, "POST", "/api/hr", Some(&host), &api, Some("{}")).status,
        404
    );
    assert_eq!(
        send(port, "POST", "/api/cards", Some(&host), &api, Some("{}")).status,
        404
    );
    assert_eq!(
        send(port, "POST", "/api/card/move", Some(&host), &api, Some("{")).status,
        400
    );
    assert_eq!(
        send(port, "POST", "/", Some(&host), &api, Some("{}")).status,
        404
    );
    assert_eq!(
        *fake.calls.lock().unwrap(),
        vec![
            Request::KnowledgeShow,
            Request::CardNew {
                title: "웹에서 만든 카드".into(),
                service: None,
                feature: None,
                role: None,
                conditions: vec!["한글 조건".into()],
                body: None,
                requester: None,
            }
        ]
    );
}

#[test]
fn 시작_기다림의_시작은_창_열쇠와_origin과_json을_거쳐야_한다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let body = Some(r#"{"id":4}"#);
    let path = "/api/ready/start";
    for heads in [
        vec![w.cookie.as_str(), o.as_str(), JSON],
        vec![w.key.as_str(), o.as_str(), JSON],
        vec![w.cookie.as_str(), w.key.as_str(), JSON],
        vec![
            w.cookie.as_str(),
            w.key.as_str(),
            "Origin: http://evil.example",
            JSON,
        ],
        vec![
            w.cookie.as_str(),
            w.key.as_str(),
            o.as_str(),
            "Sec-Fetch-Site: cross-site",
            JSON,
        ],
    ] {
        let g = send(port, "POST", path, Some(&host), &heads, body);
        assert!(
            g.status == 401 || g.status == 403,
            "{heads:?}: {} {}",
            g.status,
            g.body
        );
    }
    assert_eq!(get(port, path, Some(&host), &w.api()).status, 404);
    let plain = [
        w.cookie.as_str(),
        w.key.as_str(),
        o.as_str(),
        "Content-Type: text/plain",
    ];
    assert_eq!(
        send(port, "POST", path, Some(&host), &plain, body).status,
        415
    );
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let g = send(
        port,
        "POST",
        path,
        Some(&host),
        &api,
        Some(r#"{"id":4,"by":"이 대표"}"#),
    );
    assert_eq!(g.status, 400, "{}", g.body);
    assert!(fake.calls.lock().unwrap().is_empty());
    let g = send(
        port,
        "POST",
        path,
        Some(&host),
        &[
            w.cookie.as_str(),
            w.key.as_str(),
            o.as_str(),
            "Sec-Fetch-Site: same-origin",
            JSON,
        ],
        body,
    );
    assert_eq!(g.status, 200, "{}", g.body);
    assert_eq!(
        *fake.calls.lock().unwrap(),
        vec![
            Request::KnowledgeShow,
            Request::ReadyStart { id: 4, by: None }
        ]
    );
}

fn read_events(r: &mut impl BufRead) -> (String, Vec<(String, serde_json::Value)>) {
    let mut head = String::new();
    let mut line = String::new();
    loop {
        line.clear();
        r.read_line(&mut line).unwrap();
        if line == "\r\n" {
            break;
        }
        head.push_str(&line);
    }
    let mut events = Vec::new();
    let mut name = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line).unwrap() == 0 {
            break;
        }
        if let Some(n) = line.strip_prefix("event: ") {
            name = n.trim().to_string();
        } else if let Some(d) = line.strip_prefix("data: ") {
            let v: serde_json::Value = serde_json::from_str(d.trim()).unwrap();
            events.push((name.clone(), v));
            if name == "end" {
                break;
            }
        }
    }
    (head, events)
}

fn post_send(port: u16, w: &Win, body: &str) -> TcpStream {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(
        s,
        "POST /api/session/send HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{}\r\n{}\r\n{}\r\n{JSON}\r\n\
         Content-Length: {}\r\n\r\n{body}",
        w.cookie,
        w.key,
        origin(port),
        body.len()
    )
    .unwrap();
    s
}

#[test]
fn 보내기는_응답을_스트림으로_보낸다() {
    let (server, fake) = start();
    let port = server.port;
    let w = login(&server);
    let s = post_send(
        port,
        &w,
        r#"{"node_id":2,"message":"한글 메시지\n둘째 줄"}"#,
    );
    let (head, events) = read_events(&mut BufReader::new(s));
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("text/event-stream"), "{head}");
    assert!(!head.to_ascii_lowercase().contains("access-control-"));
    let names: Vec<&str> = events.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["start", "assistant", "end"], "{events:?}");
    assert_eq!(events[1].1["text"], "첫 줄\n둘째 줄 \"따옴표\"");
    assert_eq!(events[1].1["tools"], 1);
    assert_eq!(events[2].1["type"], "turn");
    assert_eq!(events[2].1["report"]["outcome"], "completed");
    assert_eq!(
        *fake.sends.lock().unwrap(),
        vec![(2, "한글 메시지\n둘째 줄".to_string())]
    );
    let host = format!("127.0.0.1:{port}");
    let o = origin(port);
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    for body in [
        r#"{"node_id":2,"message":"  "}"#,
        r#"{"node_id":2,"message":"a","options":{"model":"opus"}}"#,
        r#"{"node_id":2}"#,
    ] {
        let g = send(
            port,
            "POST",
            "/api/session/send",
            Some(&host),
            &api,
            Some(body),
        );
        assert_eq!(g.status, 400, "{body}: {}", g.body);
    }
    assert_eq!(fake.sends.lock().unwrap().len(), 1);
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[test]
fn hr팀장_계획은_문을_지난_post만_받아_스트림으로_끝을_알린다() {
    let (server, fake) = start();
    let port = server.port;
    let w = login(&server);
    let host = format!("127.0.0.1:{port}");
    let o = origin(port);
    let body = r#"{"note":"학부모 상담 역할"}"#;
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(
        s,
        "POST /api/hr/plan HTTP/1.1\r\nHost: {host}\r\n{}\r\n{}\r\n{o}\r\n{JSON}\r\n\
         Content-Length: {}\r\n\r\n{body}",
        w.cookie,
        w.key,
        body.len()
    )
    .unwrap();
    let (head, events) = read_events(&mut BufReader::new(s));
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("text/event-stream"), "{head}");
    let names: Vec<&str> = events.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["start", "end"], "{events:?}");
    assert_eq!(events[1].1["type"], "knowledge");
    assert_eq!(events[1].1["hr"], "제안 2건을 승인 기다림에 올렸습니다.");
    assert_eq!(
        *fake.hr_plans.lock().unwrap(),
        vec![Some("학부모 상담 역할".to_string())]
    );

    let long = format!(r#"{{"note":"{}"}}"#, "가".repeat(2001));
    let cases: Vec<(&str, Vec<&str>, &str)> = vec![
        ("POST", vec![&w.cookie, &o, JSON], "{}"),
        ("POST", vec![&w.cookie, &w.key, JSON], "{}"),
        ("POST", vec![&w.key, &o, JSON], "{}"),
        (
            "POST",
            vec![&w.cookie, &w.key, &o, "Content-Type: text/plain"],
            "{}",
        ),
        (
            "POST",
            vec![&w.cookie, &w.key, &o, JSON],
            r#"{"note":"a","model":"opus"}"#,
        ),
        ("POST", vec![&w.cookie, &w.key, &o, JSON], &long),
        ("GET", vec![&w.cookie, &w.key], ""),
    ];
    for (method, extra, body) in cases {
        let g = send(
            port,
            method,
            "/api/hr/plan",
            Some(&host),
            &extra,
            (method == "POST").then_some(body),
        );
        assert!(
            (400..500).contains(&g.status),
            "{method} {extra:?} {body}: {} {}",
            g.status,
            g.body
        );
    }
    assert_eq!(fake.hr_plans.lock().unwrap().len(), 1);
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[test]
fn 지난_답_메시지는_문_뒤에서_노드_번호로만_읽는다() {
    let (server, _fake) = start();
    let port = server.port;
    let w = login(&server);
    let host = format!("127.0.0.1:{port}");
    let g = get(port, "/api/session/messages?node=2", Some(&host), &w.api());
    assert_eq!(g.status, 200, "{}", g.body);
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "messages");
    assert_eq!(v["items"][0]["turn_id"], 1);
    assert_eq!(v["items"][0]["text"], "초안: <b>그대로</b>");
    assert_eq!(v["items"][1]["text"], "마지막 답");
    let g = get(port, "/api/session/messages?node=9", Some(&host), &w.api());
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "error");
    for q in ["", "?node=", "?node=2;3", "?node=..%2F"] {
        let g = get(
            port,
            &format!("/api/session/messages{q}"),
            Some(&host),
            &w.api(),
        );
        assert_eq!(g.status, 400, "{q}");
    }
    let g = get(
        port,
        "/api/session/messages?node=2",
        Some(&host),
        &[&w.cookie],
    );
    assert_ne!(g.status, 200);
}

#[test]
fn 창이_닫히면_데몬에_알린다() {
    let (server, fake) = start();
    let port = server.port;
    let w = login(&server);
    let s = post_send(port, &w, r#"{"node_id":2,"message":"기다려"}"#);
    let mut r = BufReader::new(s.try_clone().unwrap());
    let mut seen = String::new();
    let mut line = String::new();
    while !seen.contains("event: assistant") {
        line.clear();
        assert!(r.read_line(&mut line).unwrap() > 0);
        seen.push_str(&line);
    }
    drop(r);
    drop(s);
    let until = Instant::now() + Duration::from_secs(30);
    while !fake.stopped_by_close.load(Ordering::SeqCst) {
        assert!(Instant::now() < until, "창이 닫힌 것을 알아차리지 못했다");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn 스트림은_노드_트리와_진행_중인_턴과_활동을_보낸다() {
    let (server, _) = start();
    let port = server.port;
    let w = login(&server);
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(
        s,
        "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{}\r\n{}\r\nAccept: text/event-stream\r\n\r\n",
        w.cookie, w.key
    )
    .unwrap();
    let mut r = BufReader::new(s);
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 200"), "{line}");
    let mut head = String::new();
    loop {
        line.clear();
        r.read_line(&mut line).unwrap();
        if line == "\r\n" {
            break;
        }
        head.push_str(&line);
    }
    assert!(head.contains("text/event-stream"), "{head}");
    assert!(!head.to_ascii_lowercase().contains("access-control-"));
    let mut event = String::new();
    while !event.contains("data: ") {
        line.clear();
        r.read_line(&mut line).unwrap();
        event.push_str(&line);
    }
    assert!(event.contains("event: change"), "{event}");
    assert!(event.contains("카드 노드"), "{event}");
    assert!(event.contains("\"node_ids\":[2]"), "{event}");
    assert!(event.contains("\"activity\":{\"entries\":[]"), "{event}");
    assert!(event.contains("\"type\":\"ledger\""), "{event}");
}

#[test]
fn 요청_머리가_틀리거나_너무_크면_거절한다() {
    let read = |t: &str| http::read_request(&mut t.as_bytes());
    assert!(read("GET / HTTP/1.1\r\nHost: a\r\n\r\n").is_ok());
    assert_eq!(read("").unwrap_err(), Bad(400, "빈 요청"));
    assert_eq!(read("GET /\r\n\r\n").unwrap_err().0, 400);
    assert_eq!(read("GET / HTTP/2\r\n\r\n").unwrap_err().0, 505);
    assert_eq!(read("get / HTTP/1.1\r\n\r\n").unwrap_err().0, 400);
    assert_eq!(read("GET x HTTP/1.1\r\n\r\n").unwrap_err().0, 400);
    assert_eq!(
        read("GET / HTTP/1.1\r\nno colon\r\n\r\n").unwrap_err().0,
        400
    );
    let many: String = (0..70).map(|i| format!("X-{i}: v\r\n")).collect();
    assert_eq!(
        read(&format!("GET / HTTP/1.1\r\n{many}\r\n"))
            .unwrap_err()
            .0,
        431
    );
    let long: String = (0..60)
        .map(|i| format!("X-{i}: {}\r\n", "a".repeat(400)))
        .collect();
    assert_eq!(
        read(&format!("GET / HTTP/1.1\r\n{long}\r\n"))
            .unwrap_err()
            .0,
        431
    );

    let (server, _) = start();
    let port = server.port;
    let long = format!(
        "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Long: {}\r\n\r\n",
        "가".repeat(10_000)
    );
    assert_eq!(raw(port, &long).status, 431);
}

#[test]
fn 머리를_조금씩_보내도_기한이_지나면_닫는다() {
    let fake = Arc::new(Fake::default());
    let server = Server::start_with(
        Arc::clone(&fake) as Arc<dyn Source>,
        Duration::from_millis(800),
    )
    .unwrap();
    let port = server.port;
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let started = Instant::now();
    write!(s, "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n").unwrap();
    let mut got = Vec::new();
    while started.elapsed() < Duration::from_secs(20) {
        if s.write_all(b"X").is_err() {
            break;
        }
        let mut buf = [0u8; 512];
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => got.extend_from_slice(&buf[..n]),
            Err(_) => {}
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(10),
        "기한이 지나도 닫지 않았다: {took:?}"
    );
    let text = String::from_utf8_lossy(&got);
    assert!(
        text.is_empty() || text.starts_with("HTTP/1.1 408"),
        "{text}"
    );
}

fn open_events(port: u16, w: &Win) -> BufReader<TcpStream> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(
        s,
        "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{}\r\n{}\r\n\r\n",
        w.cookie, w.key
    )
    .unwrap();
    let mut r = BufReader::new(s);
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 200"), "{line}");
    while line != "event: change\n" {
        line.clear();
        assert!(r.read_line(&mut line).unwrap() > 0, "change 전에 끝났다");
    }
    r
}

fn bye(r: &mut BufReader<TcpStream>) -> String {
    let started = Instant::now();
    let mut line = String::new();
    loop {
        line.clear();
        assert!(r.read_line(&mut line).unwrap() > 0, "bye 없이 끝났다");
        if line == "event: bye\n" {
            break;
        }
    }
    line.clear();
    r.read_line(&mut line).unwrap();
    let v: serde_json::Value =
        serde_json::from_str(line.trim_start_matches("data: ").trim()).unwrap();
    let mut rest = Vec::new();
    r.read_to_end(&mut rest).unwrap();
    assert!(
        started.elapsed() < super::TICK * 2 + Duration::from_secs(1),
        "알림이 늦게 끝났다: {:?}",
        started.elapsed()
    );
    v["reason"].as_str().unwrap().to_string()
}

#[test]
fn 같은_창_열쇠로_알림을_다시_열면_앞_것이_끝난다() {
    let (server, _) = start();
    let port = server.port;
    let w = login(&server);
    let mut old = open_events(port, &w);
    let _new = open_events(port, &w);
    assert_eq!(bye(&mut old), "replaced");
    let l = server.listeners.lock().unwrap();
    assert_eq!(l.len(), 1);
}

#[test]
fn 창이_많이_열려_알림이_많아도_보내기와_읽기는_된다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let wins: Vec<Win> = (0..super::gate::MAX_WINDOWS)
        .map(|_| login(&server))
        .collect();
    let _streams: Vec<_> = wins.iter().map(|w| open_events(port, w)).collect();
    assert_eq!(
        server.events.load(Ordering::SeqCst),
        super::gate::MAX_WINDOWS
    );
    let w = &wins[0];
    assert_eq!(get(port, "/api/cards", Some(&host), &w.api()).status, 200);
    for i in 0..3 {
        let s = post_send(
            port,
            w,
            &format!(r#"{{"node_id":2,"message":"보내기 {i}"}}"#),
        );
        let (head, events) = read_events(&mut BufReader::new(s));
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert_eq!(events.last().unwrap().0, "end", "{events:?}");
    }
    assert_eq!(fake.sends.lock().unwrap().len(), 3);
}

#[test]
fn 응답_뒤에_조금씩_계속_보내도_연결_자리가_풀린다() {
    let fake = Arc::new(Fake::default());
    let server = Server::start_with(
        Arc::clone(&fake) as Arc<dyn Source>,
        Duration::from_millis(300),
    )
    .unwrap();
    let port = server.port;
    let stop = Arc::new(AtomicBool::new(false));
    let tricklers: Vec<_> = (0..super::MAX_CONNS)
        .map(|_| {
            let stop = Arc::clone(&stop);
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            std::thread::spawn(move || {
                let _ = write!(s, "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
                while !stop.load(Ordering::SeqCst) {
                    if s.write_all(b"X").is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            })
        })
        .collect();
    let until = Instant::now() + Duration::from_secs(30);
    while server.conns.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < until, "조금씩 보내는 연결을 받지 않았다");
        std::thread::sleep(Duration::from_millis(5));
    }
    let until = Instant::now() + Duration::from_secs(15);
    while server.conns.load(Ordering::SeqCst) > 0 {
        assert!(
            Instant::now() < until,
            "조금씩 보내는 동안 연결 자리가 풀리지 않는다: {}",
            server.conns.load(Ordering::SeqCst)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let host = format!("127.0.0.1:{port}");
    assert_eq!(get(port, "/api/cards", Some(&host), &[]).status, 401);
    stop.store(true, Ordering::SeqCst);
    for t in tricklers {
        t.join().unwrap();
    }
}

#[test]
fn 화면의_hidden은_display_규칙보다_앞선다() {
    let css = include_str!("page/app.css");
    assert!(
        css.contains("[hidden] { display: none !important; }"),
        "app.css에 [hidden] 규칙이 없다"
    );
    let html = include_str!("page/index.html");
    assert!(html.contains(r#"id="reopen" class="reopen" role="alert" hidden"#));
}

#[test]
fn 시작_기다림_화면은_번호만_보내고_글은_textcontent로_넣는다() {
    let js = include_str!("page/schedule.js");
    assert!(!js.contains("innerHTML") && !js.contains("insertAdjacentHTML"));
    assert_eq!(js.matches("post(").count(), 1, "쓰기는 하나뿐");
    assert!(js.contains("post('/api/ready/start', { id: r.id })"));
    let html = include_str!("page/index.html");
    assert!(html.contains(
        r#"<button id="ready-nav" type="button" class="navrow" aria-controls="ready-box" hidden>"#
    ));
    assert!(html.contains(
        r#"<section id="ready-box" class="appr" aria-labelledby="h-ready" hidden></section>"#
    ));
    let a = html.find(r#"id="approvals""#).unwrap();
    let r = html.find(r#"id="ready-box""#).unwrap();
    assert!(a < r);
}

#[derive(Default)]
struct FakeOnboard {
    ops: Mutex<Vec<super::OnboardOp>>,
    asks: Mutex<Vec<dendra_core::proto::ask::AskOp>>,
    pending: Mutex<Vec<dendra_core::proto::ask::AskPending>>,
}

impl super::Onboarding for FakeOnboard {
    fn view(&self, _call: &(dyn Fn(&Request) -> Response + Sync)) -> serde_json::Value {
        serde_json::json!({ "type": "onboard", "stage": "start", "rev": 0 })
    }
    fn act(
        &self,
        op: super::OnboardOp,
        call: &(dyn Fn(&Request) -> Response + Sync),
    ) -> Result<serde_json::Value, String> {
        let bad = matches!(op, super::OnboardOp::Back { .. });
        self.ops.lock().unwrap().push(op);
        let _ = call(&Request::KnowledgeShow);
        if bad {
            return Err("앞 질문이 없습니다.".into());
        }
        Ok(serde_json::json!({ "type": "onboard", "stage": "ask", "rev": 1 }))
    }
    fn ask(
        &self,
        op: &dendra_core::proto::ask::AskOp,
        _call: &(dyn Fn(&Request) -> Response + Sync),
    ) -> Result<dendra_core::proto::ask::AskView, String> {
        self.asks.lock().unwrap().push(op.clone());
        Ok(dendra_core::proto::ask::AskView {
            pending: self.pending.lock().unwrap().clone(),
            ..Default::default()
        })
    }
}

fn start_onboard() -> (Arc<Server>, Arc<Fake>, Arc<FakeOnboard>) {
    let fake = Arc::new(Fake::default());
    let onb = Arc::new(FakeOnboard::default());
    let server = Server::start_full(
        Arc::clone(&fake) as Arc<dyn Source>,
        Some(Arc::clone(&onb) as Arc<dyn super::Onboarding>),
        super::REQUEST_DEADLINE,
    )
    .unwrap();
    (server, fake, onb)
}

#[test]
fn 처음_설정은_창_열쇠와_origin과_json을_거쳐야_쓴다() {
    let (server, fake, onb) = start_onboard();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let body = Some(r#"{"op":"start","rev":0}"#);

    let g = get(port, "/api/onboard", Some(&host), &[&w.cookie, &w.key]);
    assert_eq!(g.status, 200, "{}", g.body);
    assert!(g.body.contains(r#""stage":"start""#), "{}", g.body);
    assert_eq!(
        get(port, "/api/onboard", Some(&host), &[&w.cookie]).status,
        401
    );
    assert_eq!(get(port, "/api/onboard", Some(&host), &[]).status, 401);

    let no_key = [w.cookie.as_str(), o.as_str(), JSON];
    assert_eq!(
        send(port, "POST", "/api/onboard", Some(&host), &no_key, body).status,
        401
    );
    let no_cookie = [w.key.as_str(), o.as_str(), JSON];
    assert_eq!(
        send(port, "POST", "/api/onboard", Some(&host), &no_cookie, body).status,
        401
    );
    let no_origin = [w.cookie.as_str(), w.key.as_str(), JSON];
    assert_eq!(
        send(port, "POST", "/api/onboard", Some(&host), &no_origin, body).status,
        403
    );
    let evil = [
        w.cookie.as_str(),
        w.key.as_str(),
        "Origin: http://evil.example",
        JSON,
    ];
    assert_eq!(
        send(port, "POST", "/api/onboard", Some(&host), &evil, body).status,
        403
    );
    let cross = [
        w.cookie.as_str(),
        w.key.as_str(),
        o.as_str(),
        JSON,
        "Sec-Fetch-Site: cross-site",
    ];
    assert_eq!(
        send(port, "POST", "/api/onboard", Some(&host), &cross, body).status,
        403
    );
    let text = [
        w.cookie.as_str(),
        w.key.as_str(),
        o.as_str(),
        "Content-Type: text/plain",
    ];
    assert_eq!(
        send(port, "POST", "/api/onboard", Some(&host), &text, body).status,
        415
    );
    assert!(onb.ops.lock().unwrap().is_empty());

    for bad in [
        r#"{"op":"start","rev":0,"path":"C:\\"}"#,
        r#"{"op":"install","rev":0}"#,
        r#"{"op":"create"}"#,
        r#"{"op":"location","rev":0,"path":"C:\\a","token":"x"}"#,
        "start",
    ] {
        let g = send(port, "POST", "/api/onboard", Some(&host), &api, Some(bad));
        assert_eq!(g.status, 400, "{bad}: {}", g.body);
    }
    assert!(onb.ops.lock().unwrap().is_empty());

    let g = send(port, "POST", "/api/onboard", Some(&host), &api, body);
    assert_eq!(g.status, 200, "{}", g.body);
    assert!(g.body.contains(r#""stage":"ask""#), "{}", g.body);
    let g = send(
        port,
        "POST",
        "/api/onboard",
        Some(&host),
        &api,
        Some(r#"{"op":"back","rev":1}"#),
    );
    assert_eq!(g.status, 200);
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "error");
    assert_eq!(v["message"], "앞 질문이 없습니다.");
    assert_eq!(
        *onb.ops.lock().unwrap(),
        vec![
            super::OnboardOp::Start { rev: 0 },
            super::OnboardOp::Back { rev: 1 }
        ]
    );
    assert!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .all(|r| matches!(r, Request::KnowledgeShow))
    );
}

#[test]
fn 처음_설정을_못_하는_데몬은_404이고_준비_점검도_열쇠가_있어야_한다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    assert_eq!(
        get(port, "/api/onboard", Some(&host), &[&w.cookie, &w.key]).status,
        404
    );
    let g = send(
        port,
        "POST",
        "/api/onboard",
        Some(&host),
        &api,
        Some(r#"{"op":"start","rev":0}"#),
    );
    assert_eq!(g.status, 404);
    assert_eq!(
        get(port, "/api/setup", Some(&host), &[&w.cookie]).status,
        401
    );
    assert_eq!(get(port, "/api/setup", Some(&host), &[]).status, 401);
    assert_eq!(
        send(port, "POST", "/api/setup", Some(&host), &api, Some("{}")).status,
        404
    );
    {
        let r = server.ready.lock().unwrap();
        assert!(r.last.is_none() && !r.running, "돌지 않아야 한다");
    }
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[test]
fn 준비_점검은_기다리지_않고_한_번에_하나만_돌고_다시_확인에도_간격이_있다() {
    use std::sync::atomic::AtomicUsize;
    let fake = Arc::new(Fake::default());
    let runs = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let (r2, s2, g2) = (Arc::clone(&runs), Arc::clone(&seen), Arc::clone(&gate));
    let checker: super::Checker = Arc::new(move |scope| {
        r2.fetch_add(1, Ordering::SeqCst);
        s2.lock()
            .unwrap()
            .push(scope.repo.as_ref().map(|p| p.display().to_string()));
        let (open, cv) = &*g2;
        let _ = cv
            .wait_timeout_while(open.lock().unwrap(), Duration::from_secs(60), |o| !*o)
            .unwrap();
        vec![]
    });
    let server = Server::start_inner(
        Arc::clone(&fake) as Arc<dyn Source>,
        Some(Arc::new(FakeOnboard::default()) as Arc<dyn super::Onboarding>),
        super::REQUEST_DEADLINE,
        checker,
        Arc::new(super::setup_tests::NoLaunch),
    )
    .unwrap();
    assert_eq!(super::READY_FRESH, Duration::from_secs(5));
    server.set_ready_fresh(Duration::from_secs(600));
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let api = [w.cookie.as_str(), w.key.as_str()];
    for path in ["/api/setup", "/api/setup?fresh=1", "/api/setup?fresh=1"] {
        let g = get(port, path, Some(&host), &api);
        assert_eq!(g.status, 200, "{}", g.body);
        assert!(g.body.contains(r#""checking":true"#), "{}", g.body);
    }
    let many: Vec<_> = (0..8)
        .map(|_| {
            let (h, c, k) = (host.clone(), w.cookie.clone(), w.key.clone());
            std::thread::spawn(move || {
                (0..5)
                    .map(|_| get(port, "/api/setup?fresh=1", Some(&h), &[&c, &k]))
                    .map(|g| (g.status, g.body.contains(r#""checking":true"#)))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let got: Vec<(u16, bool)> = many.into_iter().flat_map(|h| h.join().unwrap()).collect();
    assert!(got.len() > super::MAX_CONNS, "{}", got.len());
    assert!(got.iter().all(|&g| g == (200, true)), "{got:?}");
    assert_eq!(get(port, "/api/onboard", Some(&host), &api).status, 200);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    {
        let (open, cv) = &*gate;
        *open.lock().unwrap() = true;
        cv.notify_all();
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let g = get(port, "/api/setup", Some(&host), &api);
        if g.body.contains(r#""checking":false"#) {
            break;
        }
        assert!(Instant::now() < deadline, "끝나지 않는다");
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut checked = 0;
    for _ in 0..5 {
        let g = get(port, "/api/setup?fresh=1", Some(&host), &api);
        assert!(g.body.contains(r#""checking":false"#), "{}", g.body);
        checked += 1;
    }
    assert!(checked > 0);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert_eq!(
        *seen.lock().unwrap(),
        vec![Some(r"C:\회사 저장소\가 나".to_string())]
    );
}

#[test]
fn 허락_요청의_답은_같은_문을_지나_세션에_간다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let path = super::PERMISSION_PATH;
    assert_eq!(path, "/api/session/permission");
    let body = r#"{"node_id":2,"request_id":"req-1","allow":true}"#;
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];

    let cases: Vec<(Vec<String>, u16)> = vec![
        (vec![w.cookie.clone(), o.clone(), JSON.into()], 401),
        (vec![w.cookie.clone(), w.key.clone(), JSON.into()], 403),
        (
            vec![
                w.cookie.clone(),
                w.key.clone(),
                "Origin: http://evil.example".into(),
                JSON.into(),
            ],
            403,
        ),
        (
            vec![
                w.cookie.clone(),
                w.key.clone(),
                o.clone(),
                "Sec-Fetch-Site: cross-site".into(),
                JSON.into(),
            ],
            403,
        ),
        (
            vec![
                w.cookie.clone(),
                w.key.clone(),
                o.clone(),
                "Content-Type: text/plain".into(),
            ],
            415,
        ),
    ];
    for (h, want) in &cases {
        let h: Vec<&str> = h.iter().map(String::as_str).collect();
        let g = send(port, "POST", path, Some(&host), &h, Some(body));
        assert_eq!(g.status, *want, "{h:?}: {}", g.body);
    }
    assert_eq!(get(port, path, Some(&host), &w.api()).status, 404);
    for bad in [
        r#"{"node_id":2,"request_id":"req-1","allow":true,"remember":true}"#,
        r#"{"node_id":2,"request_id":"req-1","allow":true,"always":"yes"}"#,
        r#"{"node_id":2,"request_id":"req-1","allow":true,"updatedPermissions":[]}"#,
        r#"{"node_id":2,"request_id":"req-1","allow":"yes"}"#,
        r#"{"node_id":2,"request_id":"req-1"}"#,
        r#"{"node_id":2,"request_id":"","allow":true}"#,
        r#"{"node_id":2,"request_id":"../x","allow":true}"#,
        r#"{"node_id":2,"request_id":"요청","allow":true}"#,
        "허락",
    ] {
        let g = send(port, "POST", path, Some(&host), &api, Some(bad));
        assert_eq!(g.status, 400, "{bad}: {}", g.body);
    }
    let long = format!(
        r#"{{"node_id":2,"request_id":"{}","allow":true}}"#,
        "a".repeat(101)
    );
    assert_eq!(
        send(port, "POST", path, Some(&host), &api, Some(&long)).status,
        400
    );
    assert!(fake.permissions.lock().unwrap().is_empty());

    let g = send(port, "POST", path, Some(&host), &api, Some(body));
    assert_eq!(g.status, 200, "{}", g.body);
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "error");
    assert!(v["message"].as_str().unwrap().contains("이미 답했거나"));
    assert!(fake.permissions.lock().unwrap().is_empty());
    assert!(super::write_request(path, body.as_bytes()).is_none());
    assert!(
        super::read_request(
            path,
            &http::Req {
                method: "GET".into(),
                path: path.into(),
                query: String::new(),
                headers: vec![],
                body: vec![],
            }
        )
        .is_none()
    );
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[test]
fn 보내기_스트림은_도구_줄과_허락_요청을_싣는다() {
    struct Asking;
    impl Source for Asking {
        fn answer(&self, req: &Request) -> Response {
            panic!("부르면 안 되는 요청: {req:?}")
        }
        fn send(
            &self,
            node_id: i64,
            _message: &str,
            on: &dyn Fn(Progress),
            _closed: &(dyn Fn() -> bool + Sync),
        ) -> Response {
            on(Progress::Started);
            on(Progress::Assistant {
                text: String::new(),
                tools: 1,
                steps: vec![crate::words::step(
                    "t1",
                    "Write",
                    &serde_json::json!({ "file_path": r"C:\작업 폴더\메모 파일.txt", "content": "가" }),
                    std::path::Path::new(r"C:\작업 폴더"),
                )],
            });
            on(Progress::Permission(Box::new(crate::words::asked(
                "req-1",
                Some("t1"),
                "Write",
                &serde_json::json!({ "file_path": r"C:\작업 폴더\메모 파일.txt", "content": "가\n나" }),
                std::path::Path::new(r"C:\작업 폴더"),
                300,
            ))));
            on(Progress::ToolDone {
                id: "t1".into(),
                ok: false,
            });
            Response::Turn {
                report: Box::new(TurnReport {
                    node_id,
                    turn_id: 1,
                    session_id: "s".into(),
                    outcome: "completed".into(),
                    is_error: false,
                    text: "끝".into(),
                    cost_usd: None,
                    duration_ms: None,
                    assistant_uuids: vec![],
                    pid: 1,
                    notices: vec![],
                    ledger_id: Some(1),
                }),
            }
        }
    }
    let server = Server::start(Arc::new(Asking) as Arc<dyn Source>).unwrap();
    let w = login(&server);
    let s = post_send(server.port, &w, r#"{"node_id":2,"message":"써 줘"}"#);
    let (_, events) = read_events(&mut BufReader::new(s));
    let names: Vec<&str> = events.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        ["start", "assistant", "permission", "tool_done", "end"]
    );
    let step = &events[1].1["steps"][0];
    assert_eq!(step["doing"], "파일을 쓰는 중");
    assert_eq!(step["target"], "메모 파일.txt");
    assert!(
        !events[1].1.to_string().contains("[도구"),
        "{}",
        events[1].1
    );
    let p = &events[2].1;
    assert_eq!(p["id"], "req-1");
    assert_eq!(p["title"], "파일을 만들려 합니다");
    assert_eq!(p["preview"][1]["k"], "+");
    assert_eq!(p["preview"][1]["s"], "나");
    assert_eq!(p["wait_secs"], 300);
    assert_eq!(events[3].1, serde_json::json!({ "id": "t1", "ok": false }));
}

#[test]
fn 화면_스크립트는_html을_글로_넣지_않는다() {
    for path in ["/app.js", "/work.js"] {
        let js = super::page(path).unwrap().1;
        let code: Vec<&str> = js
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect();
        for bad in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "document.write",
            "DOMParser",
            "eval(",
        ] {
            let hits: Vec<&&str> = code.iter().filter(|l| l.contains(bad)).collect();
            assert!(hits.is_empty(), "{path}에 {bad}: {hits:?}");
        }
    }
    let html = super::page("/").unwrap().1;
    assert!(html.contains(r#"<script src="/work.js" defer></script>"#));
    let js = super::page("/app.js").unwrap().1;
    assert!(
        js.contains("bad ? 'assertive' : 'polite'") && js.contains("role: bad ? 'alert' : null")
    );
}

#[test]
fn 카드를_바꾸면_대화도_그_카드_것이고_답의_마크다운은_글로_그린다() {
    let js = super::page("/app.js").unwrap().1;
    let body = |name: &str| -> String {
        let at = js
            .find(name)
            .unwrap_or_else(|| panic!("app.js에 {name}가 없다"));
        let rest = &js[at..];
        rest[..rest.find("\n}\n").unwrap()].to_string()
    };
    let show = body("async function showCard(");
    for need in [
        "const seq = ++showSeq;",
        "if (chatNode != null && !cardOwns(known, chatNode)) closeChat();",
        "if (seq !== showSeq) return;",
        "if (!cardOwns(c, chatNode)) openChat(work);",
        "} else if (!cardOwns(c, chatNode)) {",
    ] {
        assert!(show.contains(need), "showCard에 {need}가 없다");
    }
    assert!(
        !show.contains("!cardByNode.has(chatNode)"),
        "카드에 딸리지 않은 대화를 남겨 두면 안 된다"
    );
    let owns = body("function cardOwns(");
    let works = body("function workNodes(");
    assert!(works.contains("c.worker_nodes") && !works.contains("c.workers"));
    assert!(owns.contains("workNodes(c).includes(node) || (c.reviewers || []).includes(node)"));
    let open_new = body("function openNewCard(");
    assert!(open_new.contains("clearCard();") && open_new.contains("closeChat();"));
    let send = body("async function send(");
    assert!(send.contains("!cardOwns(cardData, node)"), "{send}");
    assert!(
        send.find("!cardOwns(cardData, node)").unwrap()
            < send.find("await sendTo(node, text);").unwrap()
    );
    assert!(body("async function sendTo(").contains("fetch('/api/session/send'"));
    assert_eq!(js.matches("fetch('/api/session/send'").count(), 1);
    assert_eq!(js.matches("sendTo(node, text)").count(), 3);
    assert!(body("async function openCardChat(").contains("return v.node.id;"));
    assert!(js.contains("{ clearCard(); openChat(n.id); }"));

    let md = body("function mdBlocks(");
    assert!(md.contains("el('pre'") && md.contains("el('table'"));
    let safe = body("function mdSafeUrl(");
    assert!(safe.contains("x.protocol === 'http:' || x.protocol === 'https:' ? x.href : null"));
    let inline = body("function mdInline(");
    assert!(inline.contains("href ? el('a', { href, target: '_blank', rel: 'noopener noreferrer'"));
    assert!(js.contains("const said = md(text);"));
    assert!(js.contains("el('div', { class: 'text' }, said),"));
    for bad in [
        "innerHTML",
        "createContextualFragment",
        "srcdoc",
        "javascript:",
    ] {
        assert!(!md.contains(bad) && !inline.contains(bad), "{bad}");
    }

    let work = super::page("/work.js").unwrap().1;
    assert!(
        work.contains(&format!("const FOLD = {};", crate::words::PREVIEW_LINES)),
        "work.js의 FOLD가 words::PREVIEW_LINES와 다르다"
    );
    assert!(work.contains("b.replaceWith(...lines.slice(FOLD).map(row));"));

    let html = super::page("/").unwrap().1;
    let right = &html[html.find(r#"<aside id="right""#).unwrap()..];
    let first = right.find(r#"<div id="card""#).unwrap();
    for later in [r#"id="chain""#, r#"id="approvals""#, r#"id="hr-box""#] {
        assert!(right.find(later).is_some_and(|i| i > first), "{later}");
    }
}

#[test]
fn 마크다운_그리개는_깊이와_길이에_상한이_있고_예외를_메시지_안에_가둔다() {
    let js = super::page("/app.js").unwrap().1;
    let body = |name: &str| -> String {
        let at = js
            .find(name)
            .unwrap_or_else(|| panic!("app.js에 {name}가 없다"));
        let rest = &js[at..];
        rest[..rest.find("\n}\n").unwrap()].to_string()
    };
    let num = |name: &str| -> usize {
        let at = js.find(&format!("const {name} = ")).unwrap() + name.len() + 9;
        js[at..js[at..].find(';').unwrap() + at].parse().unwrap()
    };
    assert!((1..=16).contains(&num("MD_DEPTH")), "깊이 상한");
    assert!((1000..=100_000).contains(&num("MD_MAX")), "길이 상한");
    let md = body("function md(");
    for need in [
        "if (s.length > MD_MAX) s = s.slice(0, MD_MAX) + '…';",
        "try {",
        "const box = mdBlocks(bare, 0);",
        "} catch (e) {",
        "el('p', {}, s)",
    ] {
        assert!(md.contains(need), "md()에 {need}가 없다");
    }
    let blocks = body("function mdBlocks(");
    assert!(blocks.contains("if (depth > MD_DEPTH) {"));
    assert_eq!(blocks.matches("mdBlocks(").count(), 5, "{blocks}");
    assert_eq!(blocks.matches(", depth + 1)").count(), 4);
    assert!(!blocks.contains(" md("));
    assert!(body("function mdInline(").contains("if ((depth || 0) > 4) return [mdEntities(s)];"));
    assert!(body("function agentItem(").contains("md(text)"));
}

#[test]
fn 인라인_마크다운은_코드를_자르지_않고_괄호_주소를_받는다() {
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .map_or(true, |o| !o.status.success())
    {
        eprintln!("node가 없어 건너뛴다");
        return;
    }
    let js = super::page("/app.js").unwrap().1;
    let from = js.find("const MD_INLINE = ").unwrap();
    let to = js[js.find("function mdInline(").unwrap()..]
        .find("\n}\n")
        .unwrap()
        + js.find("function mdInline(").unwrap()
        + 3;
    let harness = r#"
let execs = 0;
const exec0 = RegExp.prototype.exec;
RegExp.prototype.exec = function (s) { if (this.source === MD_INLINE.source) execs++; return exec0.call(this, s); };
class Node {}
class E extends Node { constructor(t, a) { super(); this.t = t; this.a = a || {}; this.k = []; } }
function el(t, a, ...k) { const e = new E(t, a); for (const x of k) if (x != null) e.k.push(x); return e; }
function show(xs) {
  return xs.map(x => typeof x === 'string' ? x
    : '<' + x.t + (x.a.href ? ' ' + x.a.href : '') + '>' + show(x.k) + '</' + x.t + '>').join('');
}
const out = {};
for (const [k, v] of Object.entries(JSON.parse(process.argv[2]))) {
  execs = 0;
  const r = show(mdInline(v));
  out[k] = { r, execs };
}
console.log(JSON.stringify(out));
"#;
    let tmp = crate::scratch::Scratch::new("마크다운 인라인");
    let file = tmp.join(r"공백 폴더\인라인 시험.js");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, format!("{}\n{harness}", &js[from..to])).unwrap();
    let many = "`a` ".repeat(2000);
    let cases = serde_json::json!({
        "cross": "**a `x` b `c**d`",
        "wrap": "**a `x` b**",
        "wiki": "[위키](https://en.wikipedia.org/wiki/Foo_(bar))",
        "two": "[둘](https://a.example/(b(c)))",
        "plain": "[x](https://a.example/c) 끝",
        "many": many,
    });
    let o = std::process::Command::new("node")
        .arg(&file)
        .arg(cases.to_string())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let r = |k: &str| v[k]["r"].as_str().unwrap().to_string();
    assert_eq!(r("cross"), "**a <code>x</code> b <code>c**d</code>");
    assert_eq!(r("wrap"), "<strong>a <code>x</code> b</strong>");
    assert_eq!(
        r("wiki"),
        "<a https://en.wikipedia.org/wiki/Foo_(bar)>위키</a>"
    );
    assert!(!r("two").contains("<a"), "{}", r("two"));
    assert_eq!(r("plain"), "<a https://a.example/c>x</a> 끝");
    assert_eq!(r("many").matches("<code>").count(), 2000);
    assert!(v["many"]["execs"].as_u64().unwrap() <= 2, "{}", v["many"]);
}

#[test]
fn 역할_이름_겹침_표시는_흉내를_가리고_검토_쪽에도_붙는다() {
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .map_or(true, |o| !o.status.success())
    {
        eprintln!("node가 없어 건너뛴다");
        return;
    }
    let js = super::page("/app.js").unwrap().1;
    let cut = |from: &str, last: &str| -> String {
        let a = js.find(from).unwrap();
        let b = js[a..].find(last).unwrap() + a;
        let e = js[b..].find("\n}\n").unwrap() + b + 3;
        js[a..e].to_string()
    };
    let code = format!(
        "{}\n{}",
        cut("const BASE_ROLE = ", "function roleBit("),
        cut("function reviewRoleName(", "function clashName(")
    );
    let harness = r#"
function t(s) { return s; }
class Node {}
class E extends Node { constructor(t, a) { super(); this.t = t; this.a = a || {}; this.k = []; } }
function el(t, a, ...k) { const e = new E(t, a); for (const x of k) if (x != null) e.k.push(x); return e; }
function show(x) { return typeof x === 'string' ? x : '<' + (x.a.class || x.t) + '>' + x.k.map(show).join('') + '</>'; }
"#;
    let run = format!(
        "{harness}\n{code}\n\
         setRoleNames([{{role:'dev1',title:'개발자'}},{{role:'dev2',title:'개발자'}},{{role:'evil',title:'개발자 (dev1)'}},{{role:'ok',title:'디자인'}}]);\n\
         console.log(JSON.stringify({{\n\
           dev1: roleName('dev1'), dev2: roleName('dev2'), evil: roleName('evil'), ok: roleName('ok'),\n\
           review: clashName('evil', reviewRoleName('개발자 (dev1)(팀원)')), plain: clashName('ok', '디자인'),\n\
           bit: show(roleBit('evil')), bitOk: show(roleBit('ok'))\n\
         }}));\n\
         setRoleNames([{{role:'dev1',title:'개발자'}},{{role:'evil',title:'개발자 (DEV1)'}},{{role:'ok',title:'디자인 (시안)'}}]);\n\
         console.log(JSON.stringify({{ dev1: roleName('dev1'), evil: roleName('evil'), ok: roleName('ok') }}));\n"
    );
    let tmp = crate::scratch::Scratch::new("역할 이름");
    let file = tmp.join(r"겹침 표시\역할 이름 시험.js");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, run).unwrap();
    let o = std::process::Command::new("node")
        .arg(&file)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let mut lines = out.lines();
    let v: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    let alone: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert_eq!(alone["dev1"], "개발자");
    assert_eq!(alone["evil"], "개발자 (DEV1) (evil)");
    assert_eq!(alone["ok"], "디자인 (시안)");
    assert_eq!(v["dev1"], "개발자 (dev1)");
    assert_eq!(v["dev2"], "개발자 (dev2)");
    assert_eq!(v["evil"], "개발자 (dev1) (evil)");
    assert_eq!(v["ok"], "디자인");
    assert_eq!(v["review"], "개발자 (dev1) (evil)");
    assert_eq!(v["plain"], "디자인");
    assert_eq!(
        v["bit"],
        "<rname><rname-t>개발자 (dev1)</><rname-d> (evil)</></>"
    );
    assert_eq!(v["bitOk"], "<rname><rname-t>디자인</></>");
}

struct Changes {
    cwd: std::path::PathBuf,
    entries: Vec<(i64, Vec<String>)>,
    opened: Arc<Mutex<Vec<std::path::PathBuf>>>,
}

impl Source for Changes {
    fn answer(&self, req: &Request) -> Response {
        match req {
            Request::SessionShow { node_id: 2 } => {
                let mut n = node(2, Some(1), "카드 노드");
                n.cwd = Some(self.cwd.to_string_lossy().into_owned());
                Response::Session {
                    info: Box::new(dendra_core::proto::SessionInfo {
                        node: n,
                        running_pid: None,
                        turns: vec![],
                        messages: vec![],
                    }),
                }
            }
            Request::SessionShow { node_id } => Response::Error {
                message: format!("노드 {node_id}이 없습니다."),
            },
            Request::LedgerList {
                node_id: Some(2), ..
            } => Response::Ledger {
                entries: self
                    .entries
                    .iter()
                    .map(|(id, files)| {
                        serde_json::from_value(serde_json::json!({
                            "id": id, "requested_at": "2026-12-14T00:00:00Z", "requester": "홍 길동",
                            "node_id": 2, "request_type": null, "duration_ms": 1, "tokens": null,
                            "cost_usd": null, "files": files.len(), "outcome": "completed",
                            "is_error": false, "request_preview": "일"
                        }))
                        .unwrap()
                    })
                    .collect(),
                total: self.entries.len() as i64,
            },
            Request::LedgerShow { id } => {
                let files = &self.entries.iter().find(|(i, _)| i == id).unwrap().1;
                let files: Vec<serde_json::Value> = files
                    .iter()
                    .map(|p| serde_json::json!({ "path": p, "tool": true, "git": true }))
                    .collect();
                Response::LedgerEntry {
                    entry: serde_json::from_value(serde_json::json!({
                        "id": id, "requested_at": "2026-12-14T00:00:00Z",
                        "recorded_at": "2026-12-14T00:00:01Z", "request": "일", "requester": "홍 길동",
                        "node_id": 2, "turn_id": 1, "session_id": "s", "request_type": null,
                        "duration_ms": 1, "wall_ms": 1, "usage": null, "cost_usd": null, "files": files,
                        "git_checked": true, "outcome": "completed", "is_error": false, "result_text": "끝"
                    }))
                    .unwrap(),
                }
            }
            Request::CardShow { number: 7 } => Response::Card {
                card: Box::new(
                    serde_json::from_value(serde_json::json!({
                        "number": 7, "file": "0007.md", "title": "일", "service": null,
                        "feature": null, "requester": null, "state": null, "state_text": "진행",
                        "role": null, "node_id": 2, "workers": [], "conditions": []
                    }))
                    .unwrap(),
                ),
            },
            Request::CardShow { number } => Response::Error {
                message: format!("카드 {number}이 없습니다."),
            },
            other => panic!("부르면 안 되는 요청: {other:?}"),
        }
    }

    fn reveal(&self, path: &std::path::Path) -> Result<(), String> {
        self.opened.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }

    fn send(
        &self,
        _: i64,
        _: &str,
        _: &dyn Fn(Progress),
        _: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        panic!("보내기는 부르지 않는다")
    }
}

fn run_git(dir: &std::path::Path, args: &[&str]) {
    let o = std::process::Command::new("git")
        .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

fn short_name(p: &std::path::Path) -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let o = std::process::Command::new("cmd")
            .raw_arg(format!(
                "/d /c for %I in (\"{}\") do @echo %~sfI",
                p.display()
            ))
            .output()
            .ok()?;
        let full = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let last = full.rsplit('\\').next()?.to_string();
        (!last.is_empty() && !last.eq_ignore_ascii_case(".git") && last.is_ascii()).then_some(last)
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        None
    }
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[test]
fn 바뀐_파일은_대장이_적은_작업_폴더_안의_것만_미리_본다() {
    use dendra_core::paths::native;
    let tmp = crate::scratch::Scratch::new("바뀐 파일");
    let root = tmp.to_path_buf();
    let cwd = root.join(native(r"작업 폴더\서비스 가"));
    std::fs::create_dir_all(cwd.join("메모")).unwrap();
    std::fs::write(cwd.join("README.md"), "첫 줄\n둘째 줄\n").unwrap();
    std::fs::write(cwd.join("기록된.md"), "가\n").unwrap();
    std::fs::write(root.join("밖.txt"), "작업 폴더 밖의 비밀\n").unwrap();
    run_git(&cwd, &["init", "-q", "-b", "main"]);
    run_git(&cwd, &["config", "user.name", "시험 사용자"]);
    run_git(&cwd, &["config", "user.email", "test@example.invalid"]);
    run_git(&cwd, &["add", "-A"]);
    run_git(&cwd, &["commit", "-q", "-m", "처음"]);
    std::fs::write(cwd.join("기록된.md"), "가\n나\n").unwrap();
    run_git(&cwd, &["commit", "-q", "-am", "기록"]);
    std::fs::write(cwd.join("README.md"), "첫 줄\n둘째 줄 고침\n").unwrap();
    let new_file = native(r"메모\새 파일.txt");
    std::fs::write(cwd.join(&new_file), "안녕\n").unwrap();
    let outside_abs = root.join("밖.txt").to_string_lossy().into_owned();
    let up = native(r"..\..\밖.txt");
    run_git(
        &cwd,
        &[
            "config",
            "remote.origin.url",
            "https://비밀토큰@example.invalid/x.git",
        ],
    );
    let mut git_paths = vec![
        native(r".git\config"),
        native(r".GIT\config"),
        native(r".git.\config"),
    ];
    if let Some(short) = short_name(&cwd.join(".git")) {
        git_paths.push(format!("{short}\\config"));
    }
    let src = Changes {
        opened: Arc::default(),
        cwd: cwd.clone(),
        entries: vec![
            (
                1,
                vec![
                    "README.md".into(),
                    "기록된.md".into(),
                    outside_abs.clone(),
                    up.clone(),
                ]
                .into_iter()
                .chain(git_paths.iter().cloned())
                .collect(),
            ),
            (2, vec![new_file.clone(), "README.md".into()]),
        ],
    };
    let server = Server::start(Arc::new(src) as Arc<dyn Source>).unwrap();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let json = |path: &str| -> (u16, serde_json::Value, String) {
        let g = get(port, path, Some(&host), &w.api());
        let v = serde_json::from_str(&g.body).unwrap_or(serde_json::Value::Null);
        (g.status, v, g.body)
    };

    assert_eq!(
        get(port, "/api/changes?node=2", Some(&host), &[&w.cookie]).status,
        401
    );
    let (st, v, body) = json("/api/changes?node=2");
    assert_eq!(st, 200, "{body}");
    assert_eq!(v["git"], true);
    let files = v["files"].as_array().unwrap();
    let by = |p: &str| {
        files
            .iter()
            .find(|f| f["path"] == p)
            .unwrap_or_else(|| panic!("{p}: {body}"))
    };
    assert_eq!(files.len(), 5 + git_paths.len(), "{body}");
    for g in &git_paths {
        assert_eq!(by(g)["state"], "outside", "{g}");
        let (st, _, body) = json(&format!("/api/changes/file?node=2&path={}", enc(g)));
        assert_eq!(st, 403, "{g}: {body}");
        assert!(!body.contains("비밀토큰"), "{body}");
    }
    assert!(!body.contains("비밀토큰"), "{body}");
    assert_eq!(files[0]["path"], new_file.as_str(), "새 줄의 파일이 앞이다");
    assert_eq!(
        (
            &by(&new_file)["last"],
            &by(&new_file)["state"],
            &by(&new_file)["added"]
        ),
        (&true.into(), &"new".into(), &1.into())
    );
    let r = by("README.md");
    assert_eq!(
        (&r["last"], &r["state"], &r["added"], &r["removed"]),
        (&true.into(), &"changed".into(), &1.into(), &1.into())
    );
    assert_eq!(
        (&by("기록된.md")["last"], &by("기록된.md")["state"]),
        (&false.into(), &"saved".into())
    );
    assert_eq!(by(&outside_abs)["state"], "outside");
    assert_eq!(by(&up)["state"], "outside");

    let (st, v, body) = json("/api/changes/file?node=2&path=README.md");
    assert_eq!(st, 200, "{body}");
    assert_eq!(v["kind"], "diff");
    let lines: Vec<(String, String)> = v["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["k"].as_str().unwrap().into(),
                l["s"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert!(lines.contains(&("-".into(), "둘째 줄".into())), "{lines:?}");
    assert!(
        lines.contains(&("+".into(), "둘째 줄 고침".into())),
        "{lines:?}"
    );
    assert!(lines.contains(&(" ".into(), "첫 줄".into())), "{lines:?}");
    let (st, v, body) = json(&format!("/api/changes/file?node=2&path={}", enc(&new_file)));
    assert_eq!(st, 200, "{body}");
    assert_eq!(v["kind"], "new");
    assert_eq!(v["lines"], serde_json::json!([{ "k": "+", "s": "안녕" }]));
    let (st, v, body) = json(&format!(
        "/api/changes/file?node=2&path={}",
        enc("기록된.md")
    ));
    assert_eq!(st, 200, "{body}");
    assert_eq!(v["kind"], "saved");
    assert!(
        v["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["k"] == "+" && l["s"] == "나"),
        "{body}"
    );

    for (path, want) in [
        (enc(&outside_abs), 403),
        (enc(&up), 403),
        (enc(&native(r".git\HEAD")), 404),
        (enc("밖.txt"), 404),
        (enc(&native(r"메모\..\..\..\밖.txt")), 404),
        ("%FF".into(), 400),
        ("a%2".into(), 400),
    ] {
        let (st, _, body) = json(&format!("/api/changes/file?node=2&path={path}"));
        assert_eq!(st, want, "{path}: {body}");
        assert!(!body.contains("비밀"), "{body}");
    }
    assert_eq!(json("/api/changes/file?node=2").0, 400);
    assert_eq!(json("/api/changes?node=둘").0, 400);
    assert_eq!(json("/api/changes?node=7").0, 404);
    let o = origin(port);
    let g = send(
        port,
        "POST",
        "/api/changes",
        Some(&host),
        &[&w.cookie, &w.key, &o, JSON],
        Some("{}"),
    );
    assert_eq!(g.status, 404);
    drop(server);
}

#[derive(Default)]
struct AskingSource {
    answers: Mutex<Vec<(i64, String, bool)>>,
}

impl Source for AskingSource {
    fn answer(&self, req: &Request) -> Response {
        panic!("부르면 안 되는 요청: {req:?}")
    }

    fn send(
        &self,
        node_id: i64,
        _message: &str,
        on: &dyn Fn(Progress),
        closed: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        on(Progress::Started);
        on(Progress::Permission(Box::new(crate::words::asked(
            "req-1",
            Some("t1"),
            "Bash",
            &serde_json::json!({ "command": "dir" }),
            std::path::Path::new(r"C:\작업 폴더"),
            300,
        ))));
        let until = Instant::now() + Duration::from_secs(10);
        while self.answers.lock().unwrap().is_empty() && !closed() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        Response::Turn {
            report: Box::new(TurnReport {
                node_id,
                turn_id: 1,
                session_id: "s".into(),
                outcome: "completed".into(),
                is_error: false,
                text: "끝".into(),
                cost_usd: None,
                duration_ms: None,
                assistant_uuids: vec![],
                pid: 1,
                notices: vec![],
                ledger_id: Some(1),
            }),
        }
    }

    fn answer_permission(
        &self,
        node_id: i64,
        request_id: &str,
        allow: bool,
        _keep: crate::always::Keep,
    ) -> Result<bool, String> {
        self.answers
            .lock()
            .unwrap()
            .push((node_id, request_id.to_string(), allow));
        Ok(allow)
    }
}

#[test]
fn 허락_요청은_보내기를_띄운_창에서만_답한다() {
    let src = Arc::new(AskingSource::default());
    let server = Server::start(Arc::clone(&src) as Arc<dyn Source>).unwrap();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let a = login(&server);
    let b = login(&server);
    let o = origin(port);
    let path = super::PERMISSION_PATH;
    let stream = post_send(port, &a, r#"{"node_id":2,"message":"해 줘"}"#);
    let reader = std::thread::spawn(move || read_events(&mut BufReader::new(stream)).1);
    let until = Instant::now() + Duration::from_secs(30);
    while !server.asks.lock().unwrap().contains_key("req-1") {
        assert!(Instant::now() < until, "허락 요청이 오지 않았다");
        std::thread::sleep(Duration::from_millis(10));
    }
    let body = r#"{"node_id":2,"request_id":"req-1","allow":true}"#;
    let post = |w: &Win, body: &str| {
        send(
            port,
            "POST",
            path,
            Some(&host),
            &[w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON],
            Some(body),
        )
    };
    let g = post(&b, body);
    assert_eq!(g.status, 403, "{}", g.body);
    let g = post(&a, r#"{"node_id":3,"request_id":"req-1","allow":true}"#);
    assert_eq!(g.status, 403, "{}", g.body);
    assert!(src.answers.lock().unwrap().is_empty());
    let g = post(&a, body);
    assert_eq!(g.status, 200, "{}", g.body);
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(
        (v["type"].as_str(), v["allow"].as_bool()),
        (Some("answered"), Some(true))
    );
    let v: serde_json::Value = serde_json::from_str(&post(&a, body).body).unwrap();
    assert_eq!(v["type"], "error");
    let events = reader.join().unwrap();
    let names: Vec<&str> = events.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["start", "permission", "end"]);
    assert_eq!(events[1].1["target"], "dir");
    assert_eq!(
        *src.answers.lock().unwrap(),
        vec![(2, "req-1".to_string(), true)]
    );
    assert!(server.asks.lock().unwrap().is_empty());
}

#[test]
fn 맡긴_일은_문_뒤의_읽기로_받아_트리에_글로만_보인다() {
    let (server, fake) = start();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    assert_eq!(
        get(port, "/api/delegations", Some(&host), &[&w.cookie]).status,
        401
    );
    let g = get(port, "/api/delegations", Some(&host), &[&w.cookie, &w.key]);
    assert_eq!(g.status, 200, "{}", g.body);
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "delegations");
    assert_eq!(v["items"][0]["from_node"], 1);
    assert_eq!(v["items"][0]["to_node"], 2);
    assert_eq!(v["items"][0]["state"], "running");
    let mut r = open_events(port, &w);
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    let snap: serde_json::Value =
        serde_json::from_str(line.trim_start_matches("data: ").trim()).unwrap();
    assert_eq!(snap["delegations"]["items"][0]["to_node"], 2, "{snap}");
    assert!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .all(|r| !matches!(r, Request::SessionWait { .. })),
        "웹 화면은 기다리지 않는다"
    );
    assert!(
        super::read_request(
            "/api/session/wait",
            &http::Req {
                method: "GET".into(),
                path: String::new(),
                query: "node=2".into(),
                headers: vec![],
                body: vec![],
            }
        )
        .is_none()
    );
    assert!(super::write_request("/api/session/wait", b"{}").is_none());
    let js = include_str!("page/app.js");
    assert!(js.contains("api('/api/delegations')"));
    assert!(js.contains("if (v.delegations) setDelegations(v.delegations);"));
    let start = js.find("const DELEG_WORD").unwrap();
    let end = js[start..].find("function setNodes").unwrap() + start;
    let part = &js[start..end];
    for bad in [
        "innerHTML",
        "insertAdjacentHTML",
        "outerHTML",
        "document.write",
        "post(",
    ] {
        assert!(!part.contains(bad), "{bad}");
    }
    assert!(part.contains("el('li'"));
    let sched = include_str!("page/schedule.js");
    assert!(sched.contains("'이어가기'"));
    assert!(sched.contains("startsWith('맡긴 일 결과 이어가기')"));
    assert!(crate::delegate::READY_REF.starts_with("맡긴 일 결과 이어가기"));
    assert!(sched.contains("startsWith('맡기기 승인 기다림')"));
    assert!(crate::delegate::APPROVE_REF.starts_with("맡기기 승인 기다림"));
    assert!(sched.contains(
        "t('에이전트가 맡기려 한 메시지(사람이 쓴 글이 아닙니다):') + '\\n' + String(r.message)"
    ));
    assert!(!sched.contains("innerHTML"));
}

#[test]
fn 질문함_화면은_정한_길로만_쓰고_글은_textcontent로_넣는다() {
    let js = include_str!("page/questions.js");
    assert!(!js.contains("innerHTML") && !js.contains("insertAdjacentHTML"));
    let posts: Vec<&str> = js.lines().filter(|l| l.contains("post(")).collect();
    assert_eq!(posts.len(), 6, "{posts:?}");
    for l in &posts {
        assert!(
            l.contains("post('/api/questions'")
                || l.contains("post('/api/chain'")
                || l.contains("post('/api/team/nosuggest'")
                || l.contains("post('/api/facts/edit'")
                || l.contains("post('/api/team/keepline'"),
            "{l}"
        );
        assert!(!l.contains("by:"), "{l}");
    }
    let html = include_str!("page/index.html");
    assert!(html.contains(r#"<script src="/questions.js" defer></script>"#));
    for id in ["q-nav", "questions", "chain", "qconfirm"] {
        assert!(html.contains(&format!(r#"id="{id}""#)), "{id}");
    }
    assert!(js.contains("되돌릴 수 없습니다"));
}

#[test]
fn 에이전트_화면은_정한_길로만_쓰고_하나뿐이면_숨는다() {
    let js = super::page("/agents.js").unwrap().1;
    assert!(!js.contains("innerHTML") && !js.contains("insertAdjacentHTML"));
    let posts: Vec<&str> = js.lines().filter(|l| l.contains("post('")).collect();
    assert_eq!(posts.len(), 3, "{posts:?}");
    for l in &posts {
        assert!(l.contains("post('/api/agents/"), "{l}");
    }
    assert!(!js.contains("fetch("));
    assert!(js.contains("if (!v.both) return;"));
    assert!(js.contains("if (!shows(v)) { line.hidden = true; return; }"));
    let html = include_str!("page/index.html");
    assert!(html.contains(r#"<script src="/agents.js" defer></script>"#));
    for id in ["agents-setup", "agent-line"] {
        assert!(html.contains(&format!(r#"id="{id}""#)), "{id}");
    }
}

#[test]
fn 먼지_친구들은_꾸미기만_하고_끌_수_있다() {
    let js = super::page("/bots.js").unwrap().1;
    let names = js.replace("$('left')", "");
    for no in [
        "innerHTML",
        "insertAdjacentHTML",
        "fetch(",
        "api(",
        "post(",
        "toggle('left'",
        "add('left'",
    ] {
        assert!(!names.contains(no), "{no}");
    }
    assert!(js.contains("class: 'bots', 'aria-hidden': 'true'"));
    let css = include_str!("page/app.css").replace("\r\n", "\n");
    assert!(css.contains("@media (max-width: 599px) {\n  .bots { display: none; }"));
    assert!(js.contains("if (mode() === 'off') return;"));
    assert!(js.contains("const quiet = mode() !== 'on' || calm.matches;"));
    assert!(js.contains("if (!layer || document.hidden) return;"));
    for role in ["secretary", "curator", "hr"] {
        assert!(js.contains(&format!("    {role}: {{ name: t('")), "{role}");
    }
    let css = include_str!("page/app.css");
    for act in [
        "note", "bow", "mail", "book", "wipe", "dust", "scope", "sign", "water",
    ] {
        assert!(js.contains(&format!("['{act}', ")), "{act}");
        assert!(css.contains(&format!(".do-{act} ")), "{act}");
    }
    for path in ["/app.js", "/approvals.js", "/bots.js"] {
        let body = super::page(path).unwrap().1;
        for line in body.lines().filter(|l| l.contains("HR팀장")) {
            assert!(
                line.trim_start().starts_with("//")
                    || line.contains("HR_TITLES")
                    || line.contains("; //"),
                "{path}: {line}"
            );
        }
    }
    let app = super::page("/app.js").unwrap().1;
    assert!(app.contains("nb, ...chips)].filter(Boolean));"));
    assert!(!app.contains("onbMeet") && app.contains("Bots.intro()"));
    let html = include_str!("page/index.html");
    assert!(html.contains(r#"<script src="/bots.js" defer></script>"#));
    assert!(html.contains(r##"<use href="#logo"/>"##));
}

#[test]
fn 사용_한도_표시는_읽기만_하고_글은_textcontent로_넣는다() {
    let js = include_str!("page/limits.js");
    assert!(!js.contains("innerHTML") && !js.contains("insertAdjacentHTML"));
    assert!(!js.contains("post(") && !js.contains("fetch("));
    assert_eq!(js.matches("api(").count(), 1);
    assert!(js.contains("api('/api/limits')"));
    assert!(js.contains("box.hidden = !list.length"));
    assert!(js.contains(&format!(
        "const LIMIT_HIGH = {};",
        dendra_core::adapter::limit::HIGH_PCT
    )));
    let html = include_str!("page/index.html");
    assert!(html.contains(r#"<span id="limits" class="limits" hidden></span>"#));
    assert!(html.contains(r#"<script src="/limits.js" defer></script>"#));
    let css = include_str!("page/app.css");
    let lim: Vec<&str> = css.lines().filter(|l| l.contains(".lim")).collect();
    assert!(!lim.is_empty());
    for l in &lim {
        assert!(
            !l.contains("--s-bad") && !l.contains("--t-bad") || l.contains("lv-full"),
            "{l}"
        );
    }
}

#[test]
fn 화면은_역할의_실제_권한을_글로_보인다() {
    let js = super::page("/app.js").unwrap().1;
    assert!(js.contains("api('/api/roles?role='") && js.contains("api('/api/roles?node='"));
    assert!(js.contains("law.textContent = lawText(v)"));
    assert!(js.contains("if (g.run) s += ' · ' + t('이 역할은 명령으로 파일을 쓸 수 있음')"));
    assert!(js.contains("v.claude_gaps") && js.contains("lawTitle(v, r.gaps)"));
    assert!(js.contains("if (v.os_wall) s += ' · ' + v.os_wall.split('. ')[0]"));
    assert!(!js.contains("post('/api/roles"));
    assert!(js.contains("row('i-team', t('담당 역할의 급'), rank)"));
    assert!(!js.contains("row('i-team', '급', rank)"));
    assert!(js.contains("rank.textContent = v.rank ||"));
    assert!(!js.contains("rank.innerHTML"));
    assert!(js.contains("row('i-eye', stateName('검토'), rvInfo)"));
    assert!(js.contains("api('/api/roles?card=' + encodeURIComponent(c.number))"));
    assert!(
        !js.contains("review_check"),
        "역할만 본 값으로 체크 여부를 보이지 않는다"
    );
    assert!(js.contains(
        "const may = v.check === true ? t('지금 완료 조건 체크 가능') : t('지금 완료 조건 체크 불가');"
    ));
    assert!(js.contains("{may}({why})', { node: v.node, role: v.role, may, why: v.why }"));
    assert!(js.contains("rvInfo.textContent = v ? reviewLine(v, CLOSED.has(c.state)) : t('노드 {n} · 지금 완료 조건 체크 불가(읽지 못함)', { n: shownRv });"));
    assert!(js.contains(".catch(() => { rvInfo.textContent = t('노드 {n} · 지금 완료 조건 체크 불가(읽지 못함)', { n: shownRv }); })"));
    assert!(!js.contains("rvInfo.innerHTML"));
    assert!(js.contains("const keep = list.filter(v => v.latest || v.node === chatNode);"));
    assert!(
        js.contains("pick(many ? stateName('검토') + ' · ' + clashName(v.dir, reviewRoleName(v.role)) : stateName('검토'), v.node,")
    );
    assert!(js.contains("'검토 대화가 맡을 역할'") && js.contains("'역할 없음(체크 안 함)'"));
    assert!(js.contains("if (pick.value) body.role = pick.value;"));
    assert!(js.contains("post('/api/card/review', body)"));
}

#[test]
fn 화면_틀의_글은_화면_말로_바뀐다() {
    use dendra_core::lang::{self, Lang};
    let ko = lang::with(Lang::Ko, || super::page("/").unwrap().1);
    let en = lang::with(Lang::En, || super::page("/").unwrap().1);
    for h in [ko, en] {
        assert!(!h.contains("{{") && !h.contains("}}"), "{h}");
    }
    assert!(ko.contains(r#"<html lang="ko">"#) && ko.contains(">준비 점검</h2>"));
    assert!(en.contains(r#"<html lang="en">"#) && en.contains(">Readiness check</h2>"));
    assert!(!en.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)));
    assert_eq!(
        super::render_html("<p title=\"{{x}}\">{{a<b>&\"'}}</p>", Lang::Ko),
        "<p title=\"x\">a&lt;b&gt;&amp;&quot;&#39;</p>"
    );
    let k = "ab".repeat(32);
    let p = lang::with(Lang::En, || super::page_with_key(&k));
    assert!(p.contains(&format!(r#"<meta name="dndr-key" content="{k}">"#)));
    assert!(p.contains(r#"<html lang="en">"#) && p.contains(">Readiness check</h2>"));
    let js = lang::with(Lang::En, || super::page("/lang.js").unwrap().1);
    assert!(
        js.starts_with("'use strict';\nwindow.DENDRA_LANG = \"en\";\nwindow.DENDRA_T = {"),
        "{js}"
    );
    assert!(js.contains("function t(s, v)"));
    let v: serde_json::Value = serde_json::from_str(lang::web_table(Lang::En)).unwrap();
    assert_eq!(v["준비 점검"], "Readiness check");
    let js = lang::with(Lang::Ko, || super::page("/lang.js").unwrap().1);
    assert!(
        js.contains("window.DENDRA_LANG = \"ko\";\nwindow.DENDRA_T = {};\n"),
        "{js}"
    );
}

#[test]
fn 호스팅은_보기와_받아_오기와_올리기와_자리_정하기만_웹으로_받는다() {
    use dendra_core::proto::hosting::HostingOp;
    let req = |q: &str| http::Req {
        method: "GET".into(),
        path: String::new(),
        query: q.into(),
        headers: vec![],
        body: vec![],
    };
    assert_eq!(
        super::read_request("/api/hosting", &req("check=1")),
        Some(Ok(Request::Hosting {
            op: HostingOp::Status { check: true }
        }))
    );
    assert_eq!(
        super::read_request("/api/hosting", &req("")),
        Some(Ok(Request::Hosting {
            op: HostingOp::Status { check: false }
        }))
    );
    let w = |path: &str, body: &str| super::write_request(path, body.as_bytes());
    assert_eq!(
        w("/api/hosting/sync", r#"{"repo":"","keep_theirs":true}"#),
        Some(Ok(Request::Hosting {
            op: HostingOp::Sync {
                repo: None,
                keep_theirs: true
            }
        }))
    );
    assert_eq!(
        w("/api/hosting/share", r#"{"repo":"경영"}"#),
        Some(Ok(Request::Hosting {
            op: HostingOp::Share {
                repo: Some("경영".into()),
                title: None
            }
        }))
    );
    assert!(matches!(
        w("/api/hosting/share", r#"{"title":"x"}"#),
        Some(Err(_))
    ));
    assert!(matches!(
        w("/api/hosting/sync", r#"{"force":true}"#),
        Some(Err(_))
    ));
    use dendra_core::hosting::me::PersonRole;
    assert_eq!(
        w("/api/hosting/me", r#"{"role":"staff"}"#),
        Some(Ok(Request::Hosting {
            op: HostingOp::Me {
                role: Some(PersonRole::Staff)
            }
        }))
    );
    assert!(matches!(
        w("/api/hosting/me", r#"{"role":"admin"}"#),
        Some(Err(_))
    ));
    assert!(matches!(w("/api/hosting/me", r#"{}"#), Some(Err(_))));
    for path in [
        "/api/hosting/create",
        "/api/hosting/link",
        "/api/hosting/clone",
        "/api/hosting/protect",
        "/api/hosting/push",
    ] {
        assert!(w(path, "{}").is_none(), "{path}");
        assert!(super::read_request(path, &req("")).is_none(), "{path}");
    }
    assert!(super::read_request("/api/hosting/sync", &req("")).is_none());
}

#[test]
fn 처음_설정의_이름은_이_폴더에서_만든_기록일_때만_쓴다() {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let top = std::env::temp_dir().join(format!("dendra 시험 이름 {}-{n}", std::process::id()));
    let dir = top.join("회사 저장소");
    std::fs::create_dir_all(dir.join(".dendra")).unwrap();
    let write = |repo: &std::path::Path, name: &str| {
        let v = serde_json::json!({
            "repo_path": repo.to_string_lossy(),
            "answers": { "approver": { "val": { "text": name } } }
        });
        std::fs::write(dir.join(".dendra").join("onboarding.json"), v.to_string()).unwrap();
    };
    write(&dir, "박 원장");
    assert_eq!(crate::who::onboard_name(&dir).as_deref(), Some("박 원장"));
    write(&top.join("다른 곳"), "남의 이름");
    assert_eq!(crate::who::onboard_name(&dir), None);
    assert_eq!(
        crate::who::clean_name("  김 대리 \n둘째").as_deref(),
        Some("김 대리")
    );
    assert_eq!(crate::who::clean_name("   "), None);
    assert_eq!(crate::who::clean_name("a\u{7}b"), None);
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn 바뀜_신호가_바뀌면_알림을_다시_보낸다() {
    let (server, fake) = start();
    let port = server.port;
    let w = login(&server);
    let mut r = open_events(port, &w);
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    let snap: serde_json::Value =
        serde_json::from_str(line.trim_start_matches("data: ").trim()).unwrap();
    assert_eq!(snap["mark"], 0, "{snap}");
    fake.mark.store(3, Ordering::SeqCst);
    let started = Instant::now();
    loop {
        line.clear();
        assert!(r.read_line(&mut line).unwrap() > 0, "알림이 끝났다");
        if line == "event: change\n" {
            break;
        }
        assert!(
            started.elapsed() < super::TICK * 3,
            "신호가 바뀌었는데 change가 오지 않았다"
        );
    }
    line.clear();
    r.read_line(&mut line).unwrap();
    let snap: serde_json::Value =
        serde_json::from_str(line.trim_start_matches("data: ").trim()).unwrap();
    assert_eq!(snap["mark"], 3, "{snap}");
    let js = include_str!("page/app.js");
    assert!(js.contains("if (newId !== lastId || markMoved) refreshCards();"));
    assert!(js.contains("refreshCards();\n      } else if (name === 'draft')"));
}

#[test]
fn 이차_녹화_qa의_화면_고침() {
    let js = include_str!("page/app.js");
    let appr = include_str!("page/approvals.js");
    let work = include_str!("page/work.js");
    assert!(js.contains(
        "if (flying) items.push(...flying.items.filter(x => x !== flying.live), flying.live);"
    ));
    assert!(js.contains("dl.lastElementChild.classList.add('full');"));
    assert!(js.contains("short ? roleName(v.role) : roleName(v.role) + ' · ' + roleShort(v)"));
    assert!(js.contains("path: whereFull ? dir + sep + folder : (last === 'Documents' ? t('문서') : last) + sep + folder,"));
    assert!(appr.contains("if (x && !/^<[^<>]*>$/.test(x)) return x;"));
    assert!(js.contains("return t('두리에게 인력계획을 부탁했습니다');"));
    assert!(js.contains(
        "toast(changeText(v, made), why.length || (c.notices && c.notices.length) ? 'note' : false, why.join('\\n'));"
    ));
    assert!(appr.contains("refreshRolePickers();"));
    assert!(js.contains("t('모델: {model}', { model: e.model })"));
    assert!(js.contains("const NOT_CARD_ROLES = new Set(['curator', 'hr']);"));
    assert!(work.contains("if (!body.every(l => l.k === want)) return null;"));
    assert!(work.contains("md(whole)"));
    assert!(!work.contains(".innerHTML"));
    assert!(js.contains("go.setAttribute('aria-busy', 'true');"));
    assert!(js.contains("const NAME_BAD = /[,，\\r\\n]/;"));
    assert!(js.contains(
        "input.value = mine ? cleanName(localStorage.getItem('dendra.name') || myName()) : '';"
    ));
    assert!(js.contains(
        ": t('이 검토 대화는 조건을 읽고 판정해 기록에 남깁니다. 체크 표시는 사람이 합니다');"
    ));
    assert!(js.contains(
        "? t('닫힌 카드라 이 검토 대화는 읽기만 합니다. 판정 기록은 검토 중에만 남깁니다')"
    ));
    assert!(js.contains("reviewLine(v, CLOSED.has(c.state))"));
    assert!(
        include_str!("../../../dendra-core/lang/en/web.json").contains(
            "\"닫힌 카드라 이 검토 대화는 읽기만 합니다. 판정 기록은 검토 중에만 남깁니다\""
        )
    );
    assert!(js.contains("if (isCurator(e.node_id)) return t('폴폴의 정리');"));
    assert!(js.contains("!isHrPlan(id) && !isCurator(id)) unseen.add(id);"));
    assert!(include_str!("page/curator.js").contains("const done = wasRunning && !view.running;"));
    assert!(js.contains("busyButton(go, t('만드는 중'));"));
}

#[test]
fn 보내기_스트림은_턴_앞_알림과_도구_이름을_싣는다() {
    struct Moving;
    impl Source for Moving {
        fn answer(&self, req: &Request) -> Response {
            panic!("부르면 안 되는 요청: {req:?}")
        }
        fn send(
            &self,
            node_id: i64,
            _message: &str,
            on: &dyn Fn(Progress),
            _closed: &(dyn Fn() -> bool + Sync),
        ) -> Response {
            let moved = "보낸 일을 받아 카드 001의 상태를 진행으로 바꿨습니다.".to_string();
            on(Progress::Notices(vec![moved.clone()]));
            on(Progress::Started);
            let cwd = std::path::Path::new(r"C:\작업 폴더");
            on(Progress::Assistant {
                text: String::new(),
                tools: 0,
                steps: vec![
                    crate::words::step("t1", "Read", &serde_json::json!({}), cwd),
                    crate::words::step(
                        "t2",
                        "Read",
                        &serde_json::json!({ "file_path": r"C:\작업 폴더\메모.txt" }),
                        cwd,
                    ),
                ],
            });
            on(Progress::ToolDone {
                id: "t1".into(),
                ok: false,
            });
            on(Progress::ToolDone {
                id: "t2".into(),
                ok: true,
            });
            Response::Turn {
                report: Box::new(TurnReport {
                    node_id,
                    turn_id: 1,
                    session_id: "s".into(),
                    outcome: "completed".into(),
                    is_error: false,
                    text: "끝".into(),
                    cost_usd: None,
                    duration_ms: None,
                    assistant_uuids: vec![],
                    pid: 1,
                    notices: vec![moved],
                    ledger_id: Some(1),
                }),
            }
        }
    }
    let server = Server::start(Arc::new(Moving) as Arc<dyn Source>).unwrap();
    let w = login(&server);
    let s = post_send(server.port, &w, r#"{"node_id":2,"message":"해 줘"}"#);
    let (_, events) = read_events(&mut BufReader::new(s));
    let names: Vec<&str> = events.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "notice",
            "start",
            "assistant",
            "tool_done",
            "tool_done",
            "end"
        ]
    );
    assert_eq!(
        events[0].1["notices"][0],
        "보낸 일을 받아 카드 001의 상태를 진행으로 바꿨습니다."
    );
    assert!(!events[0].1.to_string().contains("을(를)"));
    let steps = &events[2].1["steps"];
    assert_eq!(steps[0]["tool"], "Read");
    assert_eq!(steps[1]["tool"], "Read");
    assert_eq!(
        events[5].1["report"]["notices"][0],
        "보낸 일을 받아 카드 001의 상태를 진행으로 바꿨습니다."
    );
}

#[test]
fn 삼차_녹화_qa의_화면_고침() {
    let js = include_str!("page/app.js");
    let work = include_str!("page/work.js");
    let qs = include_str!("page/questions.js");
    let lim = include_str!("page/limits.js");
    let css = include_str!("page/app.css");
    let body = |src: &str, name: &str| -> String {
        let at = src.find(name).unwrap_or_else(|| panic!("{name}가 없다"));
        let rest = &src[at..];
        rest[..rest.find("\n}\n").unwrap()].to_string()
    };
    assert!(js.contains("const MD_ENTITY = { nbsp: '\\u00a0', amp: '&', lt: '<', gt: '>',"));
    let ent = body(js, "function mdEntities(");
    assert!(ent.contains("Object.prototype.hasOwnProperty.call(MD_ENTITY, k) ? MD_ENTITY[k] : m"));
    let inline = body(js, "function mdInline(");
    assert!(
        inline.contains("el('code', { class: 'md-code', translate: 'no' }, s.slice(cs[2], cs[3])")
    );
    assert!(inline.contains("mdSafeUrl(mdEntities(m[4]))"));
    assert!(inline.contains("const spans = mdCodeSpans(s);"));
    let nc = body(js, "function mdNoComments(");
    assert!(nc.contains(
        "const s = mdCutComments(buf.join('\\n').replace(/\\u0000/g, ''), hidden, gone);"
    ));
    let cut = body(js, "function mdCutComments(");
    assert!(cut.contains("hidden.push(s.slice(i, end + 3));"));
    assert!(cut.contains("if (end < 0) { noClose = true; i += 4; continue; }"));
    assert!(
        cut.contains("i = r.p < r.at.length && r.line[r.p] === line ? r.at[r.p] + (j - i) : j;")
    );
    let part = &js[js.find("const MD_INLINE =").unwrap()..js.find("function lawText(v)").unwrap()];
    assert!(!part.contains("\\1"), "뒤 참조 정규식");
    assert!(js.contains("const MD_INLINE = /\\*\\*(?=\\S)([\\s\\S]*?\\S)\\*\\*|\\*(?=[^\\s*])([^*\\n]*?[^\\s*])\\*(?!\\*)|\\[([^\\[\\]\\n]+)\\]\\(((?:[^()\\[\\]\\s]|\\([^()\\[\\]\\s]*\\))+)\\)/g;"));
    assert!(nc.contains("const bare = line.replace(MD_QUOTE, '');"));
    assert!(nc.contains("const f = bare.match(MD_FENCE);"));
    assert!(nc.contains("if (bare.trim().startsWith(fence)) fence = null;"));
    let md = body(js, "function md(");
    assert!(md.contains("const bare = mdNoComments(s.replace(/\\r\\n?/g, '\\n'), hidden);"));
    assert!(md.contains("const box = mdBlocks(bare, 0);") && md.contains("el('p', {}, s)"));
    assert!(js.contains("const DONE_MARK = /^<!--\\s*done[:：][\\s\\S]*-->$/i;"));
    assert!(
        md.contains("const shown = hidden.filter(h => !ASK_MARK.test(h) && !RESULT_MARK.test(h) && !DONE_MARK.test(h) && !NO_ROLE_MARK.test(h) && !RUN_MARK.test(h));")
    );
    assert!(md.contains("if (shown.length) box.append(mdHiddenNote(shown));"));
    assert!(md.contains("if (kept) box.append(kept);"));
    let keep = body(js, "function mdKeptNote(");
    assert!(keep.contains("class: 'md-hidden md-keep'") && keep.contains("line.slice(0, 200)"));
    assert!(include_str!("page/followup.js").contains("return mdKeptNote(hidden);"));
    let note = body(js, "function mdHiddenNote(");
    assert!(note.contains("el('details', { class: 'md-hidden' },"));
    assert!(note.contains("t('숨긴 주석 {n}개', { n: hidden.length })"));
    assert!(note.contains("el('code', {}, hidden.join('\\n'))"));
    assert!(
        md.find("if (s.length > MD_MAX)").unwrap() < md.find("mdNoComments(").unwrap(),
        "길이 상한을 먼저 건다"
    );
    for bad in [
        "innerHTML",
        "DOMParser",
        "createContextualFragment",
        "srcdoc",
    ] {
        assert!(
            !ent.contains(bad) && !nc.contains(bad) && !cut.contains(bad),
            "{bad}"
        );
    }
    assert!(js.contains(
        "const cell = (tag, c) => el(tag, { class: c.length <= MD_SHORT_CELL ? 'nw' : null }"
    ));
    assert!(css.contains(".md .md-tablewrap { overflow-x: auto; }"));
    assert!(css.contains(".md table.md-table .nw { white-space: nowrap; }"));
    assert!(
        js.contains("item.append(el('p', { class: 'md-lip' }, ...mdInline(more.join('\\n'))));")
    );
    assert!(work.contains("if (!no && !asked.has(v.id)) failedRows.push(r);"));
    assert!(work.contains("if (!f._s || f._s.tool !== tool) return true;"));
    assert!(work.contains("if (!fixed && f._s.target && f._s.target !== s.target) return true;"));
    assert!(work.contains("const fixed = tool.startsWith('mcp__') || s.target === tool;"));
    assert!(work.contains("if (!empty && fixed && f._s.detail !== s.detail) return true;"));
    assert!(work.contains("if (a.tool) asked.add(a.tool);"));
    assert!(work.contains("if (cls === 'no' && a.tool) denied.add(a.tool);"));
    assert!(work.contains(
        "if (a.tool === v.id && !a.answering) settle(a, t('답이 없어 거절했습니다'), 'no');"
    ));
    assert!(work.contains("a.answering = true;"));
    assert!(work.contains("f.classList.add('retried');"));
    assert!(work.contains("it.hidden = it.classList.contains('retried') ||"));
    assert!(js.contains("} else if (name === 'notice') {"));
    assert!(
        js.contains("const after = topNotes.length ? topNotes[topNotes.length - 1].li : mine;")
    );
    assert!(js.contains("if (k >= 0) { shown.splice(k, 1); continue; }"));
    assert!(work.contains("const body = (v.lines || []).filter(l => l.k !== '@');"));
    assert!(work.contains("el('div', { class: 'pv pvtext' + (prose ? ' prose' : '')"));
    assert!(js.contains(
        "e.model ? el('span', { class: 'mdl', translate: 'no' }, modelShort(e.model)) : null,"
    ));
    assert!(css.contains(".activity .where > .rest { flex: 1 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; }"));
    assert!(qs.contains("const FIRST = 5;"));
    assert!(qs.contains("t('나머지 {n}개 보기', { n: list.length - shown.length })"));
    assert!(lim.contains("el('span', { class: 'lim-head' }, t('사용 한도'))"));
    assert!(
        js.contains("pick.append(el('option', { value: v.role, title: rank }, roleName(v.role)));")
    );
    assert!(js.contains("hint.textContent = pick.value && r ? t('급: {rank}', { rank: r }) : '';"));
    let show = body(js, "async function showCard(");
    for row in [
        "row('i-team', open ? t('실제 권한') : t('담당 역할의 권한'), law);",
        "row('i-team', t('담당 역할의 급'), rank);",
        "row('i-eye', stateName('검토'), rvInfo);",
    ] {
        let at = show.find(row).unwrap_or_else(|| panic!("{row}"));
        assert!(
            show[at..]
                .trim_start_matches(row)
                .trim_start()
                .starts_with("// 카드 083")
                || show[at + row.len()..]
                    .trim_start()
                    .starts_with("dl.lastElementChild.classList.add('full');"),
            "{row}"
        );
    }
}

#[test]
fn 사차_녹화_qa의_화면_고침() {
    let js = include_str!("page/app.js");
    let work = include_str!("page/work.js");
    let css = include_str!("page/app.css");
    let lib = include_str!("../lib.rs");
    let en = include_str!("../../../dendra-core/lang/en/web.json");
    let body = |src: &str, name: &str| -> String {
        let at = src.find(name).unwrap_or_else(|| panic!("{name}가 없다"));
        let rest = &src[at..];
        rest[..rest.find("\n}\n").unwrap()].to_string()
    };
    let blocks = body(js, "function mdBlocks(");
    let blank = blocks
        .find("const blank = line.match(/^\\s{0,3}(_{3,})\\s*$/);")
        .expect("적는 칸");
    assert!(
        blank
            < blocks
                .find("box.append(el('hr', { class: 'md-hr' }))")
                .unwrap()
    );
    assert!(blocks.contains("el('p', { class: 'md-blank' + (blank[1].length > MD_SHORT_BLANK ? ' long' : ''), role: 'img', 'aria-label': t('적는 칸') })"));
    assert!(css.contains(".md p.md-blank { width: 10em; max-width: 100%; height: 1.7em; box-shadow: inset 0 -1px 0 var(--label2); }"));
    assert!(css.contains(".md hr.md-hr { width: 100%; height: 0; margin: 4px 0; border: 0; border-top: 1px solid var(--edge); }"));
    let part = &js[js.find("const MD_INLINE =").unwrap()..js.find("function lawText(v)").unwrap()];
    assert!(!part.contains("\\1"), "뒤 참조 정규식");
    assert!(!part.contains("innerHTML"));
    let toast = body(js, "function toast(");
    assert!(js.contains("const NOTE_MS = 9000;"));
    assert!(toast.contains("if (!bad) {"));
    assert!(toast.contains("let left = note ? NOTE_MS : 3200;"));
    assert!(toast.contains("item.addEventListener('pointerenter', hold);"));
    let grow = body(js, "function growArea(");
    assert!(grow.contains("ta.style.height = (max > 0 ? Math.min(h, max) : h) + 'px';"));
    assert!(!grow.contains("setAttribute('style'"));
    assert!(js.contains("$('nc-cond').addEventListener('input', () => growArea($('nc-cond')));"));
    assert!(css.contains("#nc-cond { max-height: 50vh; overflow-y: auto; resize: none; }"));
    let line = body(js, "function lawLine(");
    assert!(
        line.find("if (reviewOf.has(node)) {").unwrap()
            < line
                .find("if (card && CLOSED.has(card.state) && card.role) {")
                .unwrap()
    );
    assert!(!line.contains("닫힌 카드의 검토 대화"));
    assert!(line.contains("t('{card} 역할로 일한 닫힌 카드라 그 역할은 더 붙지 않습니다 · 지금 보내면: {role} · 실제 권한: {law}'"));
    assert!(line.contains("t('검토 대화(읽기만) · {who} · 실제 권한: {law}', { who: t('{role} 역할', { role: ISO }), law })"));
    assert!(!js.contains("review_check"));
    assert!(js.contains("const li = logItem('note', lawLine(node, rv.node));"));
    assert!(js.contains(
        "t('이 검토 대화는 조건을 읽고 판정해 기록에 남깁니다. 체크 표시는 사람이 합니다')"
    ));
    let turn = &lib[lib
        .find("let resp = cards::handle_as(&r, sessions, chain.first().copied());")
        .unwrap()..];
    let turn = &turn[..turn.find("resp\n").unwrap()];
    assert!(turn.contains("matches!(r, Request::CardMove { .. } | Request::CardCheck { .. })"));
    assert!(turn.contains("sessions.notify_change();"));
    assert!(js.contains(
        "const canReview = c.state === '검토' && work != null && !reviewers.length && !running.has(work);"
    ));
    assert!(js.contains("if (!sending.has(id) && cardData && currentCard === cardData.number && cardOwns(cardData, id)) showCard(currentCard);"));
    assert!(js.contains("row('i-chat', t('대화'), seg);"));
    assert!(js.contains("return String(role || '').replace(/\\s*\\([^()]*\\)$/, '') || role;"));
    assert!(css.contains("dl.info dt:has(+ dd.full) { grid-column: 1 / -1; }"));
    assert!(css.contains("ul.files .pvbox .pv { max-height: min(420px, calc(100vh - 220px)); overscroll-behavior: contain; }"));
    assert!(css.contains("ul.files .pvbox .pvmd pre.md-pre { max-height: none; }"));
    assert!(work.contains("if (box.isConnected) box.scrollIntoView({ block: 'nearest' });"));
    let form = body(js, "function newCardForm(");
    let at = form.find("const v = await post('/api/card/new'").unwrap();
    let after = &form[at..];
    assert!(
        after
            .find("const shown = c && stayed ? showCard(c.number) : null;")
            .unwrap()
            < after
                .find("if (!c) { form.hidden = true; renderEmpty(); }")
                .unwrap()
    );
    assert!(!after[..after.find("const shown").unwrap()].contains("renderEmpty()"));
    for k in [
        "\"적는 칸\"",
        "\"{role} 역할\"",
        "\"담당 역할의 권한\"",
        "\"검토 대화(읽기만) · {who} · 실제 권한: {law}\"",
        "\"이 검토 대화는 조건을 읽고 판정해 기록에 남깁니다. 체크 표시는 사람이 합니다\"",
    ] {
        assert!(en.contains(k), "{k}");
    }
}

#[test]
fn 오차_녹화_qa의_화면_고침() {
    let js = include_str!("page/app.js");
    let css = include_str!("page/app.css");
    let en = include_str!("../../../dendra-core/lang/en/web.json");
    let body = |src: &str, name: &str| -> String {
        let at = src.find(name).unwrap_or_else(|| panic!("{name}가 없다"));
        let rest = &src[at..];
        rest[..rest.find("\n}\n").unwrap()].to_string()
    };
    let hist = body(js, "async function loadHistory(");
    let review =
        "t('아직 대화가 없습니다. 확인할 점을 적거나 \"이 카드를 검토해 주세요\"를 보내십시오.')";
    assert!(hist.contains(&format!(
        "if (!items.length) items.push(logItem('note empty', reviewOf.has(node)\n      ? {review}"
    )));
    assert!(hist.contains(": t('아직 대화가 없습니다. 할 일을 쓰고 보내기를 누르십시오.')"));
    assert!(css.contains(".toasts, .mid:has(#composer:not([hidden])) .toasts { position: fixed; top: auto; left: 12px; right: auto; bottom: 60px; width: calc(var(--sw) - 24px);"));
    assert!(!css.contains("top: 64px; bottom: auto;"));
    let shows = body(js, "function treeShows(");
    assert!(shows.contains("if (cardNodeWait && n.kind === 'card' && n.id > cardNodeWait.after && !n.last_used_at) return false;"));
    assert!(!shows.contains("lastByNode"));
    let empty = body(js, "function renderEmpty(");
    let work = &empty[empty.find("work.addEventListener('click'").unwrap()..];
    assert!(work.contains("await openCardChat(c.number)"));
    let work = body(js, "async function openCardChat(");
    assert!(work.find("waitCardNode();").unwrap() < work.find("post('/api/card/session'").unwrap());
    assert!(
        work.find("await loadCards();\n    cardNodeWait = null;")
            .is_some()
    );
    assert!(
        shows.find("if (running.has(n.id)) return true;").unwrap()
            < shows.find("n.kind === 'card'").unwrap()
    );
    assert!(js.contains("const shown = nodes.filter(treeShows);"));
    let act = body(js, "function renderActivity(");
    assert!(act.contains("const live = [...running].sort((a, b) => b - a).map(runningRow);"));
    assert!(act.contains(
        "...(live.length ? [] : [el('li', { class: 'muted' }, t('아직 보낸 일이 없습니다.'))])"
    ));
    assert!(act.contains("box.replaceChildren(...live, ...items);"));
    let row = body(js, "function runningRow(");
    assert!(row.contains("const sent = sending.has(id) ? sending.get(id).text : null;"));
    assert!(row.contains("dot(badge(t('작업 중'), 'st-work'))"));
    assert!(js.contains("sending.set(node, { node, live, items: [], text });"));
    let name = body(js, "function roleName(");
    assert!(name.contains("if (BASE_ROLE[id]) return BASE_ROLE[id];"));
    assert!(name.contains("return roleShown.get(id) || id;"));
    assert!(
        body(js, "function setRoleNames(")
            .contains("const plain = v => BASE_ROLE[v.role] || v.title || v.role;")
    );
    let line = body(js, "function lawLine(");
    assert!(line.contains("const label = card && card.role && roleClash.has(card.role) ? v.role : (v.title || v.role);"));
    assert!(
        line.contains(
            "return isoLine(t('{role} · 실제 권한: {law}', { role: ISO, law }), [label]);"
        )
    );
    assert!(
        body(js, "function isoLine(")
            .contains("el('span', { class: 'rname-i', dir: 'auto' }, names[i - 1])")
    );
    let names = body(js, "function setRoleNames(");
    assert!(names.contains("roleShown.set(v.role, clash ? p + ' (' + v.role + ')' : p);"));
    assert!(names.contains("t('역할 없음')"));
    assert!(js.contains("cardData.role ? roleBit(cardData.role) : null"));
    assert!(css.contains(".meta .rname-t { display: inline-block; max-width: 24ch; overflow: hidden; text-overflow: ellipsis;"));
    assert!(!css.contains(".meta .rname { display: inline-block; max-width: 24ch;"));
    assert!(body(js, "async function loadRoles(").contains("renderHead();"));
    assert!(body(js, "async function reloadAll(").contains("loadRoles();"));
    let leave = body(js, "function leaveOnboard(");
    assert!(leave.contains("if (window.loadCurator) window.loadCurator();"));
    assert!(leave.contains("if (typeof loadApprovals === 'function') loadApprovals();"));
    assert!(en.contains(
        "\"아직 대화가 없습니다. 확인할 점을 적거나 \\\"이 카드를 검토해 주세요\\\"를 보내십시오.\": \"No chat yet. Write what to check, or send \\\"Please review this card.\\\"\""
    ));
}

#[test]
fn 역할_목록은_화면_이름을_싣는다() {
    let r = dendra_core::law::Role {
        name: "scheduler-developer".into(),
        file: Some("roles/scheduler-developer/role.md".into()),
        text: None,
        parsed: Default::default(),
        rank: Default::default(),
        agent: None,
        base: false,
        duty: None,
        title: Some("Scheduler Developer".into()),
        persona: Vec::new(),
    };
    let v = serde_json::to_value(dendra_core::law::View::of_role(&r, None)).unwrap();
    assert_eq!(v["role"], "scheduler-developer");
    assert_eq!(v["title"], "Scheduler Developer");
}

struct Mixed {
    cwd: std::path::PathBuf,
}

impl Mixed {
    fn summary(id: i64, node: i64, at: &str, files: usize) -> serde_json::Value {
        serde_json::json!({
            "id": id, "requested_at": at, "requester": "홍 길동", "node_id": node, "request_type": null,
            "duration_ms": 1, "tokens": null, "cost_usd": null, "files": files, "outcome": "completed",
            "is_error": false, "request_preview": "일"
        })
    }

    fn entry(id: i64) -> (i64, &'static str, &'static str, Vec<(&'static str, bool)>) {
        match id {
            10 => (
                2,
                "2026-12-14T00:00:00Z",
                "2026-12-14T00:00:10Z",
                vec![
                    ("a.md", true),
                    ("b.md", false),
                    ("c.md", false),
                    ("d.md", false),
                ],
            ),
            11 => (
                3,
                "2026-12-14T00:00:05Z",
                "2026-12-14T00:00:20Z",
                vec![("b.md", true)],
            ),
            12 => (
                3,
                "2026-12-14T00:05:00Z",
                "2026-12-14T00:05:10Z",
                vec![("d.md", true)],
            ),
            _ => panic!("없는 줄 {id}"),
        }
    }
}

impl Source for Mixed {
    fn answer(&self, req: &Request) -> Response {
        match req {
            Request::SessionShow { node_id: 2 } => {
                let mut n = node(2, Some(1), "카드 노드");
                n.cwd = Some(self.cwd.to_string_lossy().into_owned());
                Response::Session {
                    info: Box::new(dendra_core::proto::SessionInfo {
                        node: n,
                        running_pid: None,
                        turns: vec![],
                        messages: vec![],
                    }),
                }
            }
            Request::LedgerList { node_id, .. } => {
                let ids: &[i64] = if node_id.is_some() {
                    &[10]
                } else {
                    &[12, 11, 10]
                };
                Response::Ledger {
                    entries: ids
                        .iter()
                        .map(|id| {
                            let (node, at, _, files) = Mixed::entry(*id);
                            serde_json::from_value(Mixed::summary(*id, node, at, files.len()))
                                .unwrap()
                        })
                        .collect(),
                    total: ids.len() as i64,
                }
            }
            Request::LedgerShow { id } => {
                let (node, at, end, files) = Mixed::entry(*id);
                let files: Vec<serde_json::Value> = files
                    .iter()
                    .map(|(p, tool)| serde_json::json!({ "path": p, "tool": tool, "git": true }))
                    .collect();
                Response::LedgerEntry {
                    entry: serde_json::from_value(serde_json::json!({
                        "id": id, "requested_at": at, "recorded_at": end, "request": "일",
                        "requester": "홍 길동", "node_id": node, "turn_id": 1, "session_id": "s",
                        "request_type": null, "duration_ms": 1, "wall_ms": 1, "usage": null,
                        "cost_usd": null, "files": files, "git_checked": true, "outcome": "completed",
                        "is_error": false, "result_text": "끝"
                    }))
                    .unwrap(),
                }
            }
            other => panic!("부르면 안 되는 요청: {other:?}"),
        }
    }

    fn send(
        &self,
        _: i64,
        _: &str,
        _: &dyn Fn(Progress),
        _: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        panic!("보내기는 부르지 않는다")
    }
}

#[test]
fn 바뀐_파일에_함께_돈_다른_카드의_파일은_섞이지_않는다() {
    let tmp = crate::scratch::Scratch::new("섞인 파일");
    let cwd = tmp.to_path_buf();
    for f in ["a.md", "b.md", "c.md", "d.md"] {
        std::fs::write(cwd.join(f), "가\n").unwrap();
    }
    let server = Server::start(Arc::new(Mixed { cwd: cwd.clone() }) as Arc<dyn Source>).unwrap();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let g = get(port, "/api/changes?node=2", Some(&host), &w.api());
    assert_eq!(g.status, 200, "{}", g.body);
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    let mut paths: Vec<&str> = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    paths.sort();
    assert_eq!(paths, ["a.md", "c.md", "d.md"], "{}", g.body);
    let g = get(
        port,
        "/api/changes/file?node=2&path=b.md",
        Some(&host),
        &w.api(),
    );
    assert_eq!(g.status, 404, "{}", g.body);
}

#[test]
fn 회사_이름은_회사_개요의_칸에서_읽는다() {
    let tmp = crate::scratch::Scratch::new("회사 이름");
    let repo = tmp.to_path_buf();
    assert_eq!(super::company_name(&repo), None);
    std::fs::create_dir_all(repo.join("company")).unwrap();
    let profile = repo.join("company").join("profile.md");
    std::fs::write(&profile, "# 회사 개요\n\n- 회사 이름: <>\n").unwrap();
    assert_eq!(super::company_name(&repo), None);
    std::fs::write(
        &profile,
        "# 회사 개요\n\n- 회사 이름: 골목커피\n- 하는 일: 카페\n",
    )
    .unwrap();
    assert_eq!(super::company_name(&repo).as_deref(), Some("골목커피"));
    std::fs::write(
        &profile,
        "# Company overview\n\n- Company name: Pine & Co\n",
    )
    .unwrap();
    assert_eq!(super::company_name(&repo).as_deref(), Some("Pine & Co"));
}

#[test]
fn 카드_글_고치기와_대화_안_완료_단추는_허용된_요청만_쓴다() {
    let app = include_str!("page/app.js");
    assert!(!app.contains("완료 조건을 하나 이상 쓰십시오"));
    for f in [
        "function cardEditor(",
        "function emptyConditions(",
        "function renderFinish(",
    ] {
        let at = app.find(f).unwrap_or_else(|| panic!("{f}"));
        let body = &app[at..at + app[at..].find("\n}\n").unwrap()];
        assert!(!body.contains("innerHTML"), "{f}");
        for path in body.split("post('").skip(1) {
            let path = &path[..path.find('\'').unwrap()];
            assert!(
                ["/api/card/edit", "/api/card/move", "/api/card/check"].contains(&path),
                "{f}: {path}"
            );
        }
    }
    let work = include_str!("page/work.js");
    let at = work.find("async function replyFiles(").unwrap();
    let body = &work[at..at + work[at..].find("\n  }\n").unwrap()];
    assert!(!body.contains("innerHTML") && !body.contains("post("));
    let html = include_str!("page/index.html");
    assert!(html.contains("id=\"busy-note\""));
    assert!(!html.contains("창을 닫으면 에이전트도 멈춥니다"));
}

struct NamedRepo(std::path::PathBuf);

impl NamedRepo {
    fn new(tag: &str, name: &str, approver: Option<&str>) -> Self {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "dendra 시험 웹 이름 {tag} {}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(dir.join("company").join("rules")).unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .status()
                .unwrap()
                .success();
            assert!(ok, "{args:?}");
        };
        git(&["init", "-q"]);
        git(&["config", "--local", "user.name", name]);
        if let Some(a) = approver {
            std::fs::write(
                dir.join("company").join("rules").join("approvals.md"),
                format!("# 승인\n\n- 기본 승인자: {a}\n"),
            )
            .unwrap();
        }
        NamedRepo(dir)
    }
}

impl Drop for NamedRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn 카드_글_고치기의_고친_사람은_웹이_저장소_이름으로_채운다() {
    let (server, fake) = start();
    let repo = NamedRepo::new("고친 사람", "김 담당", None);
    *fake.knowledge.lock().unwrap() = Some(repo.0.to_string_lossy().into_owned());
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let g = send(
        port,
        "POST",
        "/api/card/edit",
        Some(&host),
        &api,
        Some(r#"{"number":3,"title":"새 제목","conditions":["가"]}"#),
    );
    assert_eq!(g.status, 200, "{}", g.body);
    let g = send(
        port,
        "POST",
        "/api/card/edit",
        Some(&host),
        &api,
        Some(r#"{"number":3,"title":"새 제목","by":"남의 이름"}"#),
    );
    assert_eq!(g.status, 400, "{}", g.body);
    let edits: Vec<Request> = fake
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|r| matches!(r, Request::CardEdit { .. }))
        .cloned()
        .collect();
    assert_eq!(
        edits,
        [Request::CardEdit {
            number: 3,
            title: Some("새 제목".into()),
            conditions: Some(vec!["가".into()]),
            by: Some("김 담당".into()),
            seen: None,
        }]
    );
}

#[test]
fn 회사_이름은_승인자면_바로_고치고_아니면_확인_기다림에_올린다() {
    use dendra_core::proto::ask::AskOp;
    let (server, fake, onb) = start_onboard();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let post = |body: &str| {
        let g = send(
            port,
            "POST",
            "/api/company/name",
            Some(&host),
            &api,
            Some(body),
        );
        let v: serde_json::Value = serde_json::from_str(&g.body).unwrap_or_default();
        (g.status, v)
    };
    let long = format!(r#"{{"name":"{}"}}"#, "가".repeat(101));
    for bad in [
        r#"{"name":"  "}"#,
        r#"{"name":"가\n나"}"#,
        long.as_str(),
        r#"{"name":"가","by":"남"}"#,
        r#"{}"#,
    ] {
        assert_eq!(post(bad).0, 400, "{bad}");
    }
    let g = send(
        port,
        "POST",
        "/api/company/name",
        Some(&host),
        &[w.cookie.as_str(), o.as_str(), JSON],
        Some(r#"{"name":"가"}"#),
    );
    assert_eq!(g.status, 401);
    assert!(onb.asks.lock().unwrap().is_empty());

    let boss = NamedRepo::new("승인자", "이 대표", Some("이 대표"));
    *fake.knowledge.lock().unwrap() = Some(boss.0.to_string_lossy().into_owned());
    let edit = || {
        let g = get(port, "/api/knowledge", Some(&host), &w.api());
        serde_json::from_str::<serde_json::Value>(&g.body).unwrap()["company_edit"].clone()
    };
    assert_eq!(edit(), false);
    std::fs::create_dir_all(boss.0.join(".dendra")).unwrap();
    std::fs::write(boss.0.join(".dendra").join("onboarding.json"), "{}").unwrap();
    assert_eq!(edit(), true);
    let (st, v) = post(r#"{"name":" 학원 가나 "}"#);
    assert_eq!((st, &v["saved"]), (200, &serde_json::json!(true)), "{v}");
    assert!(
        v["message"].as_str().unwrap().contains("\"학원 가나\""),
        "{v}"
    );
    let staff = NamedRepo::new("직원", "박 직원", Some("이 대표"));
    *fake.knowledge.lock().unwrap() = Some(staff.0.to_string_lossy().into_owned());
    let (st, v) = post(r#"{"name":"학원 다라"}"#);
    assert_eq!((st, &v["saved"]), (200, &serde_json::json!(false)), "{v}");
    assert!(v["message"].as_str().unwrap().contains("이 대표"), "{v}");
    let none = NamedRepo::new("승인자 없음", "최 혼자", None);
    *fake.knowledge.lock().unwrap() = Some(none.0.to_string_lossy().into_owned());
    assert_eq!(post(r#"{"name":"혼자 회사"}"#).1["saved"], true);
    let id = crate::in_turn::COMPANY_NAME.to_string();
    assert_eq!(
        *onb.asks.lock().unwrap(),
        [
            AskOp::Answer {
                id: id.clone(),
                value: "학원 가나".into(),
                by: Some("이 대표".into()),
                agent: false
            },
            AskOp::Propose {
                id: id.clone(),
                value: "학원 다라".into(),
                by: Some("박 직원".into()),
            },
            AskOp::Answer {
                id,
                value: "혼자 회사".into(),
                by: Some("최 혼자".into()),
                agent: false
            },
        ]
    );
}

#[test]
fn 질문함으로도_회사_이름은_승인자_판정을_거친다() {
    use dendra_core::proto::ask::{AskOp, AskPending};
    let (server, fake, onb) = start_onboard();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let post = |body: &str| {
        let g = send(
            port,
            "POST",
            "/api/questions",
            Some(&host),
            &api,
            Some(body),
        );
        assert_eq!(g.status, 200, "{}", g.body);
        serde_json::from_str::<serde_json::Value>(&g.body).unwrap()
    };
    let id = crate::in_turn::COMPANY_NAME.to_string();
    *onb.pending.lock().unwrap() = vec![
        AskPending {
            no: 3,
            id: id.clone(),
            title: "회사 이름".into(),
            ask: "회사 이름".into(),
            value: "학원 마바".into(),
            current: None,
            sensitive: None,
            by: "박 직원".into(),
            at: "2026-12-20".into(),
        },
        AskPending {
            no: 4,
            id: "tone".into(),
            title: "말투".into(),
            ask: "말투".into(),
            value: "da".into(),
            current: None,
            sensitive: None,
            by: "박 직원".into(),
            at: "2026-12-20".into(),
        },
    ];
    let staff = NamedRepo::new("질문함 직원", "박 직원", Some("이 대표"));
    *fake.knowledge.lock().unwrap() = Some(staff.0.to_string_lossy().into_owned());
    post(&format!(
        r#"{{"op":"answer","id":"{id}","value":"학원 마바"}}"#
    ));
    post(r#"{"op":"answer","id":"tone","value":"da"}"#);
    let v = post(r#"{"op":"confirm","no":3}"#);
    assert_eq!(v["type"], "error", "{v}");
    assert!(v["message"].as_str().unwrap().contains("이 대표"), "{v}");
    post(r#"{"op":"confirm","no":4}"#);
    let boss = NamedRepo::new("질문함 승인자", "이 대표", Some("이 대표"));
    *fake.knowledge.lock().unwrap() = Some(boss.0.to_string_lossy().into_owned());
    post(r#"{"op":"confirm","no":3}"#);
    post(&format!(
        r#"{{"op":"answer","id":"{id}","value":"학원 사아"}}"#
    ));
    let asks: Vec<AskOp> = onb
        .asks
        .lock()
        .unwrap()
        .iter()
        .filter(|a| !matches!(a, AskOp::List))
        .cloned()
        .collect();
    assert_eq!(
        asks,
        [
            AskOp::Propose {
                id: id.clone(),
                value: "학원 마바".into(),
                by: Some("박 직원".into()),
            },
            AskOp::Answer {
                id: "tone".into(),
                value: "da".into(),
                by: Some("박 직원".into()),
                agent: false,
            },
            AskOp::Confirm {
                no: 4,
                by: Some("박 직원".into()),
            },
            AskOp::Confirm {
                no: 3,
                by: Some("이 대표".into()),
            },
            AskOp::Answer {
                id,
                value: "학원 사아".into(),
                by: Some("이 대표".into()),
                agent: false,
            },
        ]
    );
}

#[test]
fn 회사_이름_고치기_칸은_이름만_보낸다() {
    let js = include_str!("page/app.js");
    let posts: Vec<&str> = js
        .lines()
        .filter(|l| l.contains("post('/api/company/name'"))
        .collect();
    assert_eq!(
        posts,
        ["      const v = await post('/api/company/name', { name });"]
    );
    let html = include_str!("page/index.html");
    for id in [
        "company-edit",
        "company-form",
        "company-name",
        "company-cancel",
    ] {
        assert!(html.contains(&format!(r#"id="{id}""#)), "{id}");
    }
    assert!(html.contains(r#"maxlength="100""#));
    assert!(js.contains("name === 'finishing'"));
    assert!(js.contains("$('stop').hidden = !busy || finishing.has(chatNode);"));
}

#[test]
fn 작업판_맞추기_주기는_한도_안에서만_받는다() {
    use dendra_core::board::sync::SyncOp;
    let w = |body: &str| super::write_request("/api/board/sync/set", body.as_bytes());
    assert_eq!(
        w(r#"{"on":true,"every":3600}"#),
        Some(Ok(Request::BoardSync {
            op: SyncOp::On { every: Some(3600) }
        }))
    );
    for body in [
        r#"{"on":true,"every":3601}"#,
        r#"{"on":true,"every":9}"#,
        r#"{"on":true,"every":18446744073709551616}"#,
        r#"{"on":true,"every":-1}"#,
    ] {
        assert!(matches!(w(body), Some(Err(_))), "{body}");
    }
}

#[test]
fn 작업판_웹_요청은_정한_꼴만_받는다() {
    use dendra_core::board::COMMENT_MAX;
    use dendra_core::board::sync::SyncOp;
    let w = |path: &str, body: &str| super::write_request(path, body.as_bytes());
    assert_eq!(
        w(
            "/api/card/assign",
            r#"{"number":2,"to":"  김 담당 ","note":"이어서 부탁합니다"}"#
        ),
        Some(Ok(Request::CardAssign {
            number: 2,
            to: Some("김 담당".into()),
            by: None,
            note: Some("이어서 부탁합니다".into()),
        }))
    );
    for body in [r#"{"number":2}"#, r#"{"number":2,"to":"","note":"  "}"#] {
        assert_eq!(
            w("/api/card/assign", body),
            Some(Ok(Request::CardAssign {
                number: 2,
                to: None,
                by: None,
                note: None,
            })),
            "{body}"
        );
    }
    let long_name = "가".repeat(101);
    let long_note = "나".repeat(COMMENT_MAX + 1);
    for body in [
        r#"{"number":2,"to":"김","by":"남의 이름"}"#.to_string(),
        r#"{"number":"2","to":"김"}"#.to_string(),
        format!(r#"{{"number":2,"to":"{long_name}"}}"#),
        format!(r#"{{"number":2,"to":"김","note":"{long_note}"}}"#),
    ] {
        assert!(
            matches!(w("/api/card/assign", &body), Some(Err(_))),
            "{body}"
        );
    }
    let full = "다".repeat(COMMENT_MAX);
    assert_eq!(
        w(
            "/api/card/comment",
            &format!(r#"{{"number":12,"body":"{full}"}}"#)
        ),
        Some(Ok(Request::CardComment {
            number: 12,
            body: full.clone(),
            by: None,
        }))
    );
    assert_eq!(
        w(
            "/api/card/comment",
            r#"{"number":12,"body":"<b>굵게</b>\n둘째 줄"}"#
        ),
        Some(Ok(Request::CardComment {
            number: 12,
            body: "<b>굵게</b>\n둘째 줄".into(),
            by: None,
        }))
    );
    for body in [
        r#"{"number":12,"body":"   "}"#.to_string(),
        r#"{"number":12}"#.to_string(),
        r#"{"number":12,"body":"가","by":"남의 이름"}"#.to_string(),
        format!(r#"{{"number":12,"body":"{full}라"}}"#),
    ] {
        assert!(
            matches!(w("/api/card/comment", &body), Some(Err(_))),
            "{}",
            &body[..body.len().min(80)]
        );
    }
    assert_eq!(
        w("/api/board/sync", "{}"),
        Some(Ok(Request::BoardSync { op: SyncOp::Now }))
    );
    assert!(matches!(
        w("/api/board/sync", r#"{"op":"off"}"#),
        Some(Err(_))
    ));
    assert_eq!(
        w("/api/board/sync/set", r#"{"on":false}"#),
        Some(Ok(Request::BoardSync { op: SyncOp::Off }))
    );
    assert_eq!(
        w("/api/board/sync/set", r#"{"on":true}"#),
        Some(Ok(Request::BoardSync {
            op: SyncOp::On { every: None }
        }))
    );
    assert!(matches!(
        w("/api/board/sync/set", r#"{"on":true,"by":"김"}"#),
        Some(Err(_))
    ));
    let req = |q: &str| super::http::Req {
        method: "GET".into(),
        path: "/api/board/sync".into(),
        query: q.into(),
        headers: Vec::new(),
        body: Vec::new(),
    };
    assert_eq!(
        super::read_request("/api/board/sync", &req("")),
        Some(Ok(Request::BoardSync { op: SyncOp::Watch }))
    );
    for path in [
        "/api/card/assign",
        "/api/card/comment",
        "/api/board/sync/set",
    ] {
        assert!(super::read_request(path, &req("")).is_none(), "{path}");
    }
}

#[test]
fn 작업판_웹_쓰기는_에이전트_턴_안에서_거절된다() {
    use crate::in_turn::{Rule, rule, sensitive};
    use dendra_core::lang::{self, Lang};
    let writes = [
        (
            "/api/card/assign",
            r#"{"number":2,"to":"김","note":"메모"}"#,
        ),
        ("/api/card/assign", r#"{"number":2}"#),
        ("/api/card/comment", r#"{"number":2,"body":"댓글"}"#),
        ("/api/board/sync", "{}"),
        ("/api/board/sync/set", r#"{"on":true,"every":30}"#),
        ("/api/board/sync/set", r#"{"on":false}"#),
    ];
    for (path, body) in writes {
        let r = super::write_request(path, body.as_bytes())
            .unwrap_or_else(|| panic!("{path}"))
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(matches!(rule(&r), Rule::Deny(_)), "{path}: {r:?}");
        assert!(
            matches!(lang::with(Lang::En, || rule(&r)), Rule::Deny(_)),
            "{path}"
        );
        assert!(sensitive(&r), "{path}");
    }
    let status = Request::BoardSync {
        op: dendra_core::board::sync::SyncOp::Status,
    };
    assert_eq!(rule(&status), Rule::Read);
    assert!(!sensitive(&status));
}

#[test]
fn 작업판_웹_쓰기는_창_열쇠를_지나고_한_사람은_웹이_채운다() {
    let (server, fake) = start();
    let repo = NamedRepo::new("작업판", "김 담당", None);
    *fake.knowledge.lock().unwrap() = Some(repo.0.to_string_lossy().into_owned());
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let post = |path: &str, headers: &[&str], body: &str| {
        send(port, "POST", path, Some(&host), headers, Some(body))
    };
    let g = post(
        "/api/card/assign",
        &api,
        r#"{"number":5,"to":"이 직원","note":"넘깁니다"}"#,
    );
    assert_eq!(g.status, 200, "{}", g.body);
    let g = post(
        "/api/card/comment",
        &api,
        r#"{"number":5,"body":"확인했습니다"}"#,
    );
    assert_eq!(g.status, 200, "{}", g.body);
    let g = post(
        "/api/card/comment",
        &api,
        r#"{"number":5,"body":"가","by":"남의 이름"}"#,
    );
    assert_eq!(g.status, 400, "{}", g.body);
    let no_key = [w.cookie.as_str(), o.as_str(), JSON];
    assert_eq!(
        post("/api/card/comment", &no_key, r#"{"number":5,"body":"가"}"#).status,
        401
    );
    let evil = "Origin: http://evil.example";
    let bad_origin = [w.cookie.as_str(), w.key.as_str(), evil, JSON];
    assert_eq!(post("/api/board/sync", &bad_origin, "{}").status, 403);
    assert_eq!(post("/api/board/sync", &api, "{}").status, 200);
    let g = post("/api/board/sync/set", &api, r#"{"on":false}"#);
    assert_eq!(g.status, 200, "{}", g.body);
    let g = get(port, "/api/board/sync", Some(&host), &w.api());
    assert_eq!(g.status, 200, "{}", g.body);
    let v: serde_json::Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "board_sync");
    assert_eq!(v["view"]["on"], true);
    let calls = fake.calls.lock().unwrap().clone();
    let mine: Vec<&Request> = calls
        .iter()
        .filter(|r| {
            matches!(
                r,
                Request::CardAssign { .. }
                    | Request::CardComment { .. }
                    | Request::BoardSync { .. }
            )
        })
        .collect();
    use dendra_core::board::sync::SyncOp;
    assert_eq!(
        mine,
        [
            &Request::CardAssign {
                number: 5,
                to: Some("이 직원".into()),
                by: Some("김 담당".into()),
                note: Some("넘깁니다".into()),
            },
            &Request::CardComment {
                number: 5,
                body: "확인했습니다".into(),
                by: Some("김 담당".into()),
            },
            &Request::BoardSync { op: SyncOp::Now },
            &Request::BoardSync { op: SyncOp::Off },
            &Request::BoardSync { op: SyncOp::Watch },
        ]
    );
}

#[test]
fn 작업판_화면은_허용된_요청만_쓰고_글을_그대로_넣는다() {
    let board = include_str!("page/board.js");
    let app = include_str!("page/app.js");
    let html = include_str!("page/index.html");
    assert!(!board.contains("innerHTML") && !board.contains("insertAdjacentHTML"));
    let mut posts: Vec<&str> = board
        .split("post('")
        .skip(1)
        .map(|p| &p[..p.find('\'').unwrap()])
        .collect();
    posts.sort();
    posts.dedup();
    assert_eq!(
        posts,
        [
            "/api/board/sync",
            "/api/board/sync/set",
            "/api/card/assign",
            "/api/card/comment"
        ]
    );
    for path in &posts {
        assert!(
            super::write_request(path, b"{}").is_some(),
            "허용 목록 밖: {path}"
        );
    }
    assert!(!board.contains("by:") && !board.contains(".by ="));
    assert!(board.contains(&format!(
        "const COMMENT_MAX = {};",
        dendra_core::board::COMMENT_MAX
    )));
    assert!(html.contains(r#"<script src="/board.js" defer></script>"#));
    for id in ["bsync", "bsync-setup"] {
        assert!(html.contains(&format!(r#"id="{id}""#)), "{id}");
    }
    let (ty, body) = super::page("/board.js").expect("board.js");
    assert!(ty.starts_with("text/javascript"));
    assert_eq!(body, board);
    for call in [
        "BoardSync.listLine(c)",
        "BoardSync.afterList(cards)",
        "BoardSync.infoRows(c, row, dl, handBox)",
        "BoardSync.topNotes(c)",
        "BoardSync.comments(c)",
        "BoardSync.chatNotes(node)",
    ] {
        assert!(app.contains(call), "{call}");
    }
}

#[test]
fn 작업판_화면_글은_두_말이고_개발_말이_없다() {
    let board = include_str!("page/board.js");
    let en: std::collections::HashMap<String, String> =
        serde_json::from_str(include_str!("../../../dendra-core/lang/en/web.json")).unwrap();
    let mut keys: Vec<String> = Vec::new();
    for line in board.lines().filter(|l| !l.trim_start().starts_with("//")) {
        for (at, _) in line.match_indices("t('") {
            let before = line[..at].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') {
                continue;
            }
            let part = &line[at + 3..];
            let Some(end) = part.find('\'') else { continue };
            let k = part[..end].to_string();
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    assert!(keys.len() > 40, "{}", keys.len());
    let holes = |s: &str| {
        let mut v: Vec<String> = s
            .split('{')
            .skip(1)
            .filter_map(|p| p.split_once('}').map(|(h, _)| h.to_string()))
            .collect();
        v.sort();
        v
    };
    let bare = |s: &str| {
        let mut out = String::new();
        let mut depth = 0;
        for c in s.chars() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ if depth == 0 => out.push(c),
                _ => {}
            }
        }
        out.to_lowercase()
    };
    for k in &keys {
        let v = en.get(k).unwrap_or_else(|| panic!("영어 표에 없다: {k}"));
        assert!(
            !v.chars().any(|c| ('\u{ac00}'..='\u{d7a3}').contains(&c)),
            "영어에 한글: {v}"
        );
        assert_eq!(holes(k), holes(v), "{k} → {v}");
        for word in ["커밋", "갈래", "브랜치", "push", "노드"] {
            assert!(!bare(k).contains(word), "{k}");
        }
        let words: Vec<String> = bare(v)
            .split(|c: char| !c.is_alphanumeric())
            .map(str::to_string)
            .collect();
        for word in ["commit", "commits", "branch", "push", "node", "git"] {
            assert!(!words.iter().any(|w| w == word), "{v}");
        }
    }
}

#[test]
fn 작업판_화면은_이름을_거르고_넘긴_사람은_마지막_줄에서만_읽는다() {
    let css = include_str!("page/app.css");
    assert!(
        css.contains(".who, .working, .comments .ch b, .bnote .bsub { unicode-bidi: isolate; }")
    );
    let board = include_str!("page/board.js");
    assert!(
        !board.contains("view.dropped || []).map"),
        "브라우저 저장소로 알림 기준을 잡는다"
    );
    let script = format!(
        r#"
globalThis.document = {{ addEventListener() {{}}, querySelector() {{ return null; }}, getElementById() {{ return null; }} }};
globalThis.localStorage = {{ getItem() {{ return null; }}, setItem() {{}} }};
globalThis.t = (s, v) => s.replace(/\{{(\w+)\}}/g, (_, k) => (v && k in v ? String(v[k]) : ''));
const shown = [];
globalThis.toast = (m) => shown.push(m);
{board}
const B = BoardSync;
const out = {{
  plain: B.plain(' 김\u202e 대표\u2066 '),
  ctrl: B.plain('가\u0007나\u001b'),
  sep: B.plain('가\u2028나\u2029다'),
  long: [...B.plain('이\u202e' + '가'.repeat(300))].length,
  ko: B.handedBy(['2026-12-20 맡은 사람: 김 → 이 담당(넘긴 사람: 박 팀장).'], '이 담당'),
  en: B.handedBy(['2026-12-20 Assignee: Kim → Lee (handed over by Park).'], 'Lee'),
  bidi: B.handedBy(['맡은 사람: 김 → 이\u202e 담당(넘긴 사람: 박\u202e).'], '이 담당'),
  notLast: B.handedBy(['맡은 사람: 김 → 이 담당(넘긴 사람: 박).', '조건 1 체크'], '이 담당'),
  other: B.handedBy(['맡은 사람: 이 담당 → 최(넘긴 사람: 박).'], '이 담당'),
  middle: B.handedBy(['메모 → 이 담당(넘긴 사람: 사장) 그리고 더'], '이 담당'),
  empty: B.handedBy([], '이 담당'),
}};
console.log(JSON.stringify(out));
"#
    );
    let mut child = match std::process::Command::new("node")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("node가 없어 화면 동작 시험을 건너뜁니다: {e}");
            return;
        }
    };
    use std::io::Write as _;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value =
        serde_json::from_str(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
    assert_eq!(v["plain"], "김 대표");
    assert_eq!(v["ctrl"], "가 나");
    assert_eq!(v["sep"], "가 나 다");
    assert_eq!(v["long"], 100);
    assert_eq!(v["ko"], "박 팀장");
    assert_eq!(v["en"], "Park");
    assert_eq!(v["bidi"], "박");
    for k in ["notLast", "other", "middle", "empty"] {
        assert!(v[k].is_null(), "{k}: {v}");
    }
}

#[test]
fn 카드_094_화면_고침() {
    let js = include_str!("page/app.js");
    let agents = include_str!("page/agents.js");
    let board = include_str!("page/board.js");
    let en = include_str!("../../../dendra-core/lang/en/web.json");
    let body = |src: &str, name: &str| -> String {
        let at = src.find(name).unwrap_or_else(|| panic!("{name}가 없다"));
        let rest = &src[at..];
        let end = rest.find("\n}\n").unwrap_or(rest.len());
        rest[..end].to_string()
    };
    let status = body(js, "function statusControl(");
    assert!(status.contains("if (to === '진행' && !card.conditions.length) {"));
    assert!(status.contains("noConditionText(card)"));
    assert!(status.contains("const target = $('cond-take') || $('cond-write');"));
    assert!(
        status.contains(
            "to === '진행' && /`## /.test(e.message) ? noConditionText(card) : e.message"
        )
    );
    let text = body(js, "function noConditionText(");
    assert!(text.contains("\"이 조건으로 진행\"으로 받으십시오"));
    assert!(text.contains("\"완료 조건 적기\"로 먼저 적으십시오"));
    assert!(!text.contains("카드 파일"));
    assert!(js.contains("id: 'cond-take' }, t('이 조건으로 진행')"));
    assert!(js.contains("takeConditions(c, proposed, [take, fix], null)"));
    assert!(js.contains("takeConditions(c, proposed, [go, fix], msg)"));
    assert!(js.contains("id: 'cond-write' }, t('완료 조건 적기')"));
    assert!(js.contains("el('section', { class: 'condsec', id: 'cond-sec' })"));
    let toast = body(js, "function toast(");
    assert!(toast.contains(
        "if (said && said.firstChild && said.firstChild.textContent === text) old.remove();"
    ));
    assert!(toast.contains("kept.length - (TOAST_KEEP - 1)"));
    assert!(js.contains("const TOAST_KEEP = 3;"));
    assert!(body(js, "function clearCard(").contains("if (currentCard != null) clearToasts();"));
    assert!(
        body(js, "async function showCard(")
            .contains("if (currentCard !== n) { $('right').scrollTop = 0; clearToasts(); }")
    );
    assert!(
        body(js, "async function openChat(")
            .contains("if (currentCard == null && chatNode !== node) clearToasts();")
    );
    let enter = body(js, "function enterOnboard(");
    assert!(enter.contains("if (typeof Agents !== 'undefined') Agents.setup();"));
    assert!(enter.contains("if (bs) bs.hidden = true;"));
    assert!(agents.contains(
        "later && !v.staff ? t('회사 지식을 만든 뒤 준비 점검에서 바꿀 수 있습니다.') : t('회사 설정은 승인하는 사람만 바꿉니다.')"
    ));
    assert!(board.contains(
        "if (!view || (typeof onboarding !== 'undefined' && onboarding)) { box.hidden = true; return; }"
    ));
    let lang = include_str!("page/lang.js");
    let css = include_str!("page/app.css");
    assert!(!lang.contains("aria-pressed"));
    assert!(js.contains("role: 'radio', 'aria-checked': 'false', 'data-id': o.id }, o.label)"));
    assert!(css.contains(".seg button[role=\"radio\"][aria-checked=\"true\"]"));
    for k in [
        "완료 조건 칸으로",
        "회사 지식을 만든 뒤 준비 점검에서 바꿀 수 있습니다.",
    ] {
        assert!(en.contains(&format!("\"{k}\": ")), "{k}");
    }
}

#[test]
fn 다른_화면은_맨_위부터_열린다() {
    let app = include_str!("page/app.js");
    assert!(app.contains("function pageTop()") && app.contains("function pageBack()"));
    for (page, class) in [
        (include_str!("page/team.js"), "v-book"),
        (include_str!("page/questions.js"), "v-questions"),
        (include_str!("page/curator.js"), "v-book"),
        (include_str!("page/fill.js"), "v-book"),
    ] {
        let page = page.replace("\r\n", "\n");
        assert!(page.contains(&format!(
            "    pageTop();\n    document.body.classList.add('{class}');"
        )));
        assert_eq!(page.matches("pageBack();").count(), 1);
    }
}

#[test]
fn 카드_095_한_번에_시키고_적게_누르기() {
    let js = include_str!("page/app.js");
    let html = include_str!("page/index.html");
    let cur = include_str!("page/curator.js");
    let en = include_str!("../../../dendra-core/lang/en/web.json");
    let body = |src: &str, name: &str| -> String {
        let at = src.find(name).unwrap_or_else(|| panic!("{name}가 없다"));
        let rest = &src[at..];
        let end = rest.find("\n}\n").unwrap_or(rest.len());
        rest[..end].to_string()
    };
    let go = html.find("id=\"nc-go\"").unwrap();
    let only = html.find("id=\"nc-only\"").unwrap();
    assert!(go < only);
    assert!(
        html[..only]
            .rfind("<button type=\"submit\" class=\"primary\" id=\"nc-go\"")
            .is_some()
    );
    let form = body(js, "function newCardForm(");
    assert!(form.contains("const go = !(ev.submitter && ev.submitter.id === 'nc-only');"));
    assert!(form.contains("if (go && c) begin(c.number, text, picked);"));
    let start = body(js, "async function startCard(");
    assert!(start.contains("const node = await openCardChat(number);"));
    assert!(start.contains("if (node != null) sendTo(node, text);"));
    assert!(!start.contains("post("));
    let open = body(js, "async function openCardChat(");
    assert!(open.contains("post('/api/card/session', { number })"));
    let kind = body(js, "function finishKind(");
    assert!(kind.contains("if (c.state === '검토') return 'done';"));
    assert!(kind.contains("if (reviewOf.has(node)) return c.state === '검토' ? 'done' : null;"));
    assert!(kind.contains(
        "if (has && !left && ['대기', '진행', '검토'].includes(c.state)) return 'finish';"
    ));
    assert!(kind.contains(
        "if (c.state === '진행' && left && (has || conds.some(x => x.checked))) return 'confirm';"
    ));
    assert!(
        kind.contains("if (c.state === '대기' && !conds.length && proposed.length) return 'take';")
    );
    assert!(kind.contains("running.has(node) || sending.has(node)"));
    let fin = body(js, "function renderFinish(");
    assert!(fin.contains("takeConditions(c, proposed, [go, fix], msg)"));
    let taken = body(js, "async function takeConditions(");
    assert!(taken.contains(
        "post('/api/card/edit', { number: c.number, conditions: proposed, seen_conditions:"
    ));
    assert!(taken.contains("input.value = TAKE_TEXT;"));
    assert!(fin.contains(
        "if (kind === 'confirm') await post('/api/card/move', { number: c.number, to: '검토' });"
    ));
    assert!(fin.contains("post('/api/card/move', pick ? { number: c.number, to: '완료', by, left: pick } : { number: c.number, to: '완료', by })"));
    assert!(fin.contains(
        "if (!by) { setMsg(msg, t('빈 칸을 채우십시오.'), true); input.focus(); return; }"
    ));
    assert!(!fin.contains("log.append(li)"));
    assert_eq!(fin.matches("showFinish(li);").count(), 5);
    let one = body(js, "async function finishCard(");
    let copy = one.find("await Work.toClipboard(text)").unwrap();
    assert!(copy < one.find("post('/api/card/finish'").unwrap());
    assert!(one.contains("ledger_id: ledger"));
    let show = body(js, "function showFinish(");
    assert!(show.contains("if (near) toEnd();"));
    let take = js
        .split("const TAKE_TEXT = t('")
        .nth(1)
        .and_then(|r| r.split("');").next())
        .unwrap();
    for w in crate::curator::RULE_WORDS {
        assert!(!take.to_lowercase().contains(w), "{w}: {take}");
    }
    let rule = body(cur, "function ruleItem(");
    assert!(rule.contains("'- ' + (c.line || '')"));
    assert!(rule.contains("t('넣을 곳: {path} 끝에 한 줄', { path: nm(c.path) })"));
    assert!(rule.contains("const asked = it.asked || [];"));
    assert!(rule.contains("act('/api/curator/confirm', { id: it.id, approve }"));
    assert!(!rule.contains("innerHTML"));
    assert!(cur.contains("if ((it.change || {}).type === 'add') return ruleItem(it);"));
    for k in [
        "만들고 시키기",
        "만들기만",
        "이 조건으로 진행",
        "회사 규칙 제안",
        "넣기",
        "넣지 않음",
    ] {
        assert!(en.contains(&format!("\"{k}\":")), "{k}");
    }
}

#[test]
fn 카드_099_여러_줄_할_일과_남은_조건과_대화_안의_넣기() {
    let js = include_str!("page/app.js");
    let html = include_str!("page/index.html");
    let cur = include_str!("page/curator.js");
    let en = include_str!("../../../dendra-core/lang/en/web.json");
    let body = |src: &str, name: &str| -> String {
        let at = src.find(name).unwrap_or_else(|| panic!("{name}가 없다"));
        let rest = &src[at..];
        let end = rest.find("\n}\n").unwrap_or(rest.len());
        rest[..end].to_string()
    };
    assert!(html.contains("<textarea id=\"nc-title\" rows=\"2\" required"));
    assert!(!html.contains("<input id=\"nc-title\""));
    let form = body(js, "function newCardForm(");
    assert!(form.contains("let text = $('nc-title').value.trim();"));
    assert!(form.contains("const title = cardTitleOf(text);"));
    assert!(form.contains(
        "if (ev.key !== 'Enter' || ev.shiftKey || ev.isComposing || ev.keyCode === 229) return;"
    ));
    assert!(form.contains("$('nc-go').click();"));
    assert!(form.contains("post('/api/card/new', { title, body: cardBodyOf(text), conditions,"));
    let from = js.find("const TITLE_MAX = 200;").unwrap();
    let to = from + js[from..].find("\n}\n").unwrap() + 3;
    let script = format!(
        r#"{fun}
const long = '가'.repeat(250);
console.log(JSON.stringify({{
  one: cardTitleOf('휴무 공지 써줘'),
  table: cardTitleOf('\n  이번 주 매출 정리해 줘  \r\n날짜\t메뉴\t개수\n12/15\t아메리카노\t40'),
  sep: cardTitleOf('첫 줄\u2028둘째 줄'),
  long: [...cardTitleOf(long)].length,
  tail: cardTitleOf(long).endsWith('…'),
  blank: cardTitleOf(' \n \n'),
}}));"#,
        fun = &js[from..to]
    );
    if let Some(v) = run_node(&script) {
        assert_eq!(v["one"], "휴무 공지 써줘");
        assert_eq!(v["table"], "이번 주 매출 정리해 줘");
        assert_eq!(v["sep"], "첫 줄");
        assert_eq!(v["long"], 200);
        assert_eq!(v["tail"], true);
        assert_eq!(v["blank"], "");
    }
    assert!(js.contains("el('p', { class: 'grp pad todo' }, c.todo)"));
    assert!(js.contains("if (c.todo && !input.value.trim()) input.value ="));
    let fin = body(js, "function renderFinish(");
    assert!(fin.contains(".filter(x => !x.checked)"));
    assert!(fin.contains(
        "const key = JSON.stringify([c.number, kind, (c.conditions || []).map(x => [x.text, !!x.checked]),"
    ));
    assert!(fin.contains("const box = el('input', { type: 'checkbox', id });"));
    assert!(
        fin.contains("const ready = () => { go.disabled = boxes.some(b => !b.box.checked); };")
    );
    let all = fin
        .find("if (boxes.some(b => !b.box.checked)) { setMsg(msg, t('남은 조건을 줄마다 확인해 체크하십시오.'), true); return; }")
        .unwrap();
    let worker = fin
        .find("const refused = personRefusal(by, c.workers);")
        .unwrap();
    let check = fin
        .find("await post('/api/card/check', { number: c.number, index: b.x.index, undo: false, text: b.x.text, by });")
        .expect("남은 조건 체크");
    assert!(all < check && worker < check);
    assert!(!fin.contains("for (const x of left) await post"));
    assert!(js.contains(
        "const body = { number: c.number, index: i + 1, undo: !box2.checked, text: x.text };"
    ));
    let review = fin
        .find("if (kind === 'confirm') await post('/api/card/move', { number: c.number, to: '검토' });")
        .unwrap();
    let done = fin.find("post('/api/card/move', pick ?").unwrap();
    assert!(check < review && review < done);
    let need = fin
        .find("if (!by) { setMsg(msg, t('빈 칸을 채우십시오.'), true); input.focus(); return; }")
        .unwrap();
    assert!(need < check);
    assert!(!fin.contains("null,"));
    let rules = body(js, "function renderChatRules(");
    assert!(rules.contains("window.Curator.pendingRules(node)"));
    assert!(rules.contains("!running.has(node) && !sending.has(node)"));
    assert!(rules.contains("window.Curator.ruleBox(it)"));
    assert!(rules.contains("showFinish(li, log.querySelector(':scope > li.finish'));"));
    assert!(
        body(js, "function showFinish(").contains("if (before) $('log').insertBefore(li, before);")
    );
    assert!(js.contains("window.chatRules = renderChatRules;"));
    assert!(body(js, "function replyExtras(").contains("renderChatRules();"));
    assert!(cur.contains(
        "return (view.items || []).filter(i => i.state === 'confirm' && ['add', 'facts'].includes((i.change || {}).type) && i.node === node);"
    ));
    assert!(cur.contains("ruleBox(it) { return confirmItem(it); },"));
    let render =
        &cur[cur.find("  function render(").unwrap()..cur.find("  function open(").unwrap()];
    assert_eq!(render.matches("window.chatRules();").count(), 2);
    for k in [
        "(첫 줄이 제목입니다. 표나 긴 글을 붙여 넣으면 모두 에이전트에게 보냅니다)",
        "Enter로 만들고 시키고 Shift+Enter로 줄을 바꿉니다",
        "아래 조건은 아직 체크되지 않았습니다. 줄마다 확인해 체크한 뒤 누르십시오. 체크한 줄을 확인한 사람 이름으로 체크하고 완료로 옮깁니다(검토를 거쳐 기록에 남습니다).",
        "남은 조건을 줄마다 확인해 체크하십시오.",
        "{who}은(는) 이 카드를 일한 쪽이라 확인한 사람이 될 수 없습니다.",
        "이 대화에서 올라온 회사 규칙 제안입니다. 여기서 바로 넣을 수 있습니다(폴폴 칸에도 있습니다).",
    ] {
        assert!(en.contains(&format!("\"{k}\":")), "{k}");
    }
}

fn run_node(script: &str) -> Option<serde_json::Value> {
    use std::io::Write as _;
    let mut child = match std::process::Command::new("node")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("node가 없어 화면 동작 시험을 건너뜁니다: {e}");
            return None;
        }
    };
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(serde_json::from_str(String::from_utf8_lossy(&out.stdout).trim()).unwrap())
}

#[test]
fn 화면_스크립트가_모두_읽힌다() {
    let html = super::page("/").unwrap().1;
    let files: Vec<(&str, &str)> = html
        .split("<script src=\"")
        .skip(1)
        .filter_map(|x| x.split('"').next())
        .map(|p| (p, super::page(p).unwrap_or_else(|| panic!("{p}")).1))
        .collect();
    assert!(
        files.iter().any(|(p, _)| *p == "/work.js"),
        "{}",
        files.len()
    );
    let script = format!(
        "const vm = require('vm'); const files = {};\n\
         for (const [name, text] of files) new vm.Script(text, {{ filename: name }});\n\
         new vm.Script(files.map(f => f[1]).join('\\n;\\n'), {{ filename: 'all' }});\n\
         console.log(JSON.stringify({{ n: files.length }}));",
        serde_json::to_string(&files).unwrap()
    );
    if let Some(v) = run_node(&script) {
        assert_eq!(v["n"], files.len());
    }
}

#[test]
fn 카드_097_낱개_체크의_이름과_여러_줄_체크_되돌리기() {
    let js = include_str!("page/app.js");
    let cur = include_str!("page/curator.js");
    let en = include_str!("../../../dendra-core/lang/en/web.json");
    let body = |src: &str, name: &str| -> String {
        let at = src.find(name).unwrap_or_else(|| panic!("{name}가 없다"));
        let rest = &src[at..];
        let end = rest.find("\n}\n").unwrap_or(rest.len());
        rest[..end].to_string()
    };
    let show = body(js, "async function showCard(");
    assert!(show.contains("return me && !personRefusal(me, c.workers) ? me : null;"));
    assert!(show.contains("const by = box2.checked ? checker() : null;"));
    assert!(show.contains("if (by) body.by = by;"));
    assert!(show.contains("const v = await post('/api/card/check', body);"));
    assert!(show.contains("t('체크하면 기록에 \"확인: {who}\"로 남습니다.', { who })"));
    let fin = body(js, "function renderFinish(");
    let pre = fin
        .find("(await api('/api/card?n=' + encodeURIComponent(c.number))).card")
        .unwrap();
    let first = fin
        .find("await post('/api/card/check', { number: c.number, index: b.x.index, undo: false")
        .unwrap();
    assert!(pre < first);
    assert!(fin.contains("return !cur || cur.text.trim() !== b.x.text.trim() || cur.checked;"));
    assert!(fin.contains("done.push(b);"));
    assert!(fin.contains("for (const b of done.reverse()) {"));
    assert!(fin.contains(
        "await post('/api/card/check', { number: c.number, index: b.x.index, undo: true, text: b.x.text });"
    ));
    let cleared = fin.find("done.length = 0;").unwrap();
    let moved = fin.find("to: '검토' });").unwrap();
    assert!(cleared < moved);
    assert!(cur.contains("noAskList(view.no_ask || [], view.no_ask_note)"));
    assert!(cur.contains("note ? el('p', { class: 'aask noask-why' }"));
    for k in [
        "체크하면 기록에 \\\"확인: {who}\\\"로 남습니다.",
        "그 사이 완료 조건이 바뀌었습니다. 아무것도 체크하지 않았습니다. 다시 읽은 조건을 확인하십시오.",
    ] {
        assert!(en.contains(&format!("\"{k}\": ")), "{k}");
    }
}

#[test]
fn 낱개_체크의_확인한_사람을_웹이_넘긴다() {
    let req = super::write_request(
        "/api/card/check",
        br#"{"number":1,"index":2,"undo":false,"text":"Text with \"quotes\"","by":"Lee Sujin"}"#,
    )
    .unwrap()
    .unwrap();
    match req {
        Request::CardCheck { seen, by, .. } => {
            assert_eq!(seen.as_deref(), Some("Text with \"quotes\""));
            assert_eq!(by.as_deref(), Some("Lee Sujin"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn 화면의_이름_정리는_가운데_빈칸을_접는다() {
    let js = include_str!("page/app.js");
    assert!(js.contains("const NAME_BAD = /[,，\\r\\n]/;"));
    assert!(js.contains(".split(NAME_BAD)[0].split(/\\s+/).filter(Boolean).join(' ')"));
    for (raw, want) in [
        ("Mina   Park", "Mina Park"),
        ("  홍  길동 ", "홍 길동"),
        ("Mina Park, lead", "Mina Park"),
    ] {
        assert_eq!(
            dendra_core::board::Who::parse(raw.split([',', '，']).next().unwrap()).unwrap(),
            dendra_core::board::Who::Person(want.into())
        );
    }
}

#[test]
fn 서비스_추가는_네트워크_경로를_거절하고_새_카드의_할_일을_넘긴다() {
    for repo in [r"\\\\server\\share", r"\\\\?\\C:\\x", "relative"] {
        let body = format!(r#"{{"name":"쇼핑","repo":"{repo}"}}"#);
        let r = super::write_request("/api/service/add", body.as_bytes()).unwrap();
        assert!(r.is_err(), "{repo}: {r:?}");
    }
    let r = super::write_request(
        "/api/card/new",
        r#"{"title":"표","body":"둘째 줄\n셋째 줄"}"#.as_bytes(),
    )
    .unwrap()
    .unwrap();
    let Request::CardNew { body, .. } = r else {
        panic!()
    };
    assert_eq!(body.as_deref(), Some("둘째 줄\n셋째 줄"));
}

#[test]
fn 화면은_끊긴_턴과_끝난_창과_고른_카드를_가린다() {
    let js = super::page("/app.js").unwrap().1;
    for (word, kind) in [
        ("stopped", "o === 'stopped'"),
        ("interrupted", "o === 'interrupted'"),
        ("daemon_stopped", "o === 'daemon_stopped'"),
        ("aborted_tools", "o.startsWith('aborted')"),
    ] {
        assert_eq!(
            dendra_core::store::delegation_state(word, true, &[]),
            "stopped"
        );
        assert!(js.contains(kind), "{word}");
    }
    assert!(js.contains("last.is_error && !cutKind(last.outcome)"));
    assert!(js.contains("rep.is_error && !cutKind(rep.outcome)"));
    assert!(js.contains("if (cutKind(e.outcome)) return badge(t('멈춤'), 'st-rest');"));
    assert!(js.contains("if (streaming && e instanceof TypeError) addLog(node, logItem('note', cutText('restart')));"));
    assert!(js.contains("history.replaceState(null, '', '#' + n)"));
    assert!(js.contains(r"/^#(\d{1,7})$/.exec(location.hash)"));
    assert!(js.contains("e instanceof TypeError && ++lost >= 4"));
    assert!(!js.contains("localStorage.setItem('dendra.key'"));
}

#[test]
fn 카드_109_화면과_데몬의_이름_열쇠가_같다() {
    let js = include_str!("page/app.js");
    let from = js.find("function personKey(s) {").unwrap();
    let to = from + js[from..].find("\n}\n").unwrap() + 3;
    let names = [
        "Kim Mina.",
        "kim  MINA",
        "ｋｉｍ　ｍｉｎａ！",
        "김 민아",
        "김민아",
        "\u{1100}\u{1175}\u{11B7}",
        "claude  CODE",
        "José-Luis O'Neil",
        "..",
        "123",
        "Mina\u{200B}",
        "①②",
    ];
    let script = format!(
        "{}\nconsole.log(JSON.stringify({}.map(personKey)));",
        &js[from..to],
        serde_json::to_string(&names).unwrap()
    );
    if let Some(v) = run_node(&script) {
        let daemon: Vec<String> = names
            .iter()
            .map(|n| dendra_core::board::person_key(n))
            .collect();
        assert_eq!(v, serde_json::json!(daemon));
    }
}

#[test]
fn 카드_110_내려받기와_폴더에서_보기는_대장의_작업_폴더_안_파일만() {
    use dendra_core::paths::native;
    let tmp = crate::scratch::Scratch::new("꺼내기");
    let root = tmp.to_path_buf();
    let cwd = root.join(native(r"작업 폴더\결과, 모음"));
    let out = root.join("바깥 폴더");
    std::fs::create_dir_all(cwd.join(".git")).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(cwd.join("보고서 초안.md"), "# 제목\n").unwrap();
    std::fs::write(cwd.join(".git").join("config"), "비밀\n").unwrap();
    std::fs::write(out.join("밖.txt"), "밖의 비밀\n").unwrap();
    let link = cwd.join("링크");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let made = std::process::Command::new("cmd")
            .raw_arg(format!(
                "/d /c mklink /J \"{}\" \"{}\"",
                link.display(),
                out.display()
            ))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(&out, &link).unwrap();
    let listed = [
        "보고서 초안.md".to_string(),
        "없는 파일.txt".to_string(),
        native(r".git\config"),
        native(r"링크\밖.txt"),
        native(r"..\..\바깥 폴더\밖.txt"),
        out.join("밖.txt").to_string_lossy().into_owned(),
        r"\\server\share\x.txt".to_string(),
    ];
    let opened: Arc<Mutex<Vec<std::path::PathBuf>>> = Arc::default();
    let src = Changes {
        cwd: cwd.clone(),
        entries: vec![(1, listed.to_vec())],
        opened: opened.clone(),
    };
    let server = Server::start(Arc::new(src) as Arc<dyn Source>).unwrap();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let origin = format!("Origin: http://{host}");
    let json = "Content-Type: application/json";
    let [cookie, key] = w.api();
    let head = [cookie, key, origin.as_str(), json];
    let reveal = |card: u32, file: &str, head: &[&str]| {
        let body = serde_json::json!({ "card": card, "file": file }).to_string();
        send(
            port,
            "POST",
            "/api/file/reveal",
            Some(&host),
            head,
            Some(&body),
        )
    };
    let raw_of = |file: &str, head: &[&str]| {
        let path = format!("/api/changes/raw?node=2&path={}", enc(file));
        get(port, &path, Some(&host), head)
    };

    let g = raw_of(&listed[0], &[cookie, key]);
    assert_eq!((g.status, g.body.as_str()), (200, "# 제목\n"));
    assert_eq!(raw_of(&listed[0], &[cookie]).status, 401);
    assert_eq!(
        reveal(7, &listed[0], &[cookie, origin.as_str(), json]).status,
        401
    );
    let other = [cookie, key, "Origin: http://evil.example", json];
    assert_eq!(reveal(7, &listed[0], &other).status, 403);
    assert!(opened.lock().unwrap().is_empty());

    let ok = reveal(7, &listed[0], &head);
    assert_eq!(ok.status, 200, "{}", ok.body);
    let got = opened.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    assert_eq!(
        got[0],
        dendra_core::paths::final_path(&cwd.join("보고서 초안.md")).unwrap()
    );

    for (file, status) in [
        ("없는 파일.txt", 404),
        ("대장에 없는 것.txt", 404),
        (listed[2].as_str(), 403),
        (listed[3].as_str(), 403),
        (listed[4].as_str(), 403),
        (listed[5].as_str(), 403),
        (listed[6].as_str(), 403),
    ] {
        assert_eq!(reveal(7, file, &head).status, status, "{file}");
        assert_eq!(raw_of(file, &[cookie, key]).status, status, "{file}");
    }
    assert_eq!(reveal(8, &listed[0], &head).status, 404);
    let body = r#"{"card":7,"file":"보고서 초안.md","path":"C:\\Windows"}"#;
    let extra = send(
        port,
        "POST",
        "/api/file/reveal",
        Some(&host),
        &head,
        Some(body),
    );
    assert_eq!(extra.status, 400);
    assert_eq!(opened.lock().unwrap().len(), 1);
}

#[test]
fn 카드_110_폴더_열기_명령은_셸을_거치지_않는다() {
    let dir = dendra_core::paths::native(r"C:\작업 폴더\가, 나");
    let file = std::path::Path::new(&dir).join("보고서 초안.md");
    let (program, args) = super::outbox::command_line(&file);
    #[cfg(windows)]
    {
        assert!(
            program.to_lowercase().ends_with(r"\explorer.exe"),
            "{program}"
        );
        assert_eq!(args, [r#"/select,"C:\작업 폴더\가, 나\보고서 초안.md""#]);
    }
    #[cfg(not(windows))]
    {
        assert_eq!(program, "xdg-open");
        assert_eq!(args, [dir]);
    }
}

#[test]
fn 카드_112_꺼낸_표에_링크가_남고_보통_글은_그대로다() {
    let js = include_str!("page/work.js");
    let from = js.find("function outInline(").unwrap();
    let to = js.find("const Work = (() => {").unwrap();
    let script = format!(
        r#"{}
const text = s => ({{ nodeType: 3, textContent: s }});
const tag = (tagName, childNodes, attrs) => ({{ nodeType: 1, tagName, childNodes, children: childNodes, getAttribute: k => (attrs || {{}})[k] || null }});
const link = tag('A', [text('상점')], {{ href: 'https://example.com/a?x=1&y=2' }});
const wrap = {{ querySelectorAll: () => [tag('TR', [tag('TD', [link]), tag('TD', [tag('STRONG', [link])])])] }};
const plain = [['+82 10', '@확인', '- 할인 (10%)', '+ 좋아요!', '-그대로']];
const bad = [['=1+1', '+SUM(A1)', '@SUM (A1)', '-cmd|x', "+1+cmd|' /C calc'!A0", '-A1', '＝1']];
process.stdout.write(JSON.stringify([outRows(wrap), outTsv(plain), outTsv(bad), outTsv(plain, true)]));
"#,
        &js[from..to]
    );
    if let Some(v) = run_node(&script) {
        let shop = "상점 (https://example.com/a?x=1&y=2)";
        assert_eq!(v[0][0][0], shop);
        assert_eq!(v[0][0][1], shop);
        assert_eq!(v[1], "+82 10\t@확인\t- 할인 (10%)\t+ 좋아요!\t-그대로");
        for cell in v[2].as_str().unwrap().split('\t') {
            assert!(cell.starts_with('\''), "{cell}");
        }
        for cell in v[3].as_str().unwrap().split('\t') {
            assert!(cell.starts_with('\''), "{cell}");
        }
    }
}

#[test]
fn 카드_113_찾기와_목록_묶음() {
    let js = include_str!("page/app.js");
    let from = js.find("const LIST_ORDER").unwrap();
    let to = js.find("function renderCards(").unwrap();
    let script = format!(
        r#"const STATES = ['대기', '진행', '검토', '막힘', '완료', '취소', '종료'];
const num3 = n => String(n).padStart(3, '0');
let currentCard = 9;
const running = new Set();
const workNode = () => null;
const attnReason = (node, card) => (card.number === 5 ? 'x' : null);
{}
const c = (number, state, title, extra) => ({{ number, state, title, ...extra }});
const list = [c(1, '대기', '환불 안내 문장'), c(2, '막힘', 'Ship labels', {{ assignee: '김 민지' }}), c(3, '검토', '배송 답장', {{ role: '디자인' }})];
for (let n = 4; n < 14; n++) list.push(c(n, '대기', '대기 ' + n));
const hit = q => list.filter(x => cardMatches(x, findKey(q))).map(x => x.number);
const g = cardGroups(list, '');
process.stdout.write(JSON.stringify([
  hit('환불안내'), hit('환불 안내'.normalize('NFD')), hit('#003'), hit('민지'), hit('디자 인'), hit('ship LABELS'), hit('ㅎㅂ'),
  g.map(x => x.st), g.map(x => x.shown.map(y => y.number)), cardGroups(list, findKey('대기')).map(x => x.shown.length),
]));
"#,
        &js[from..to]
    );
    if let Some(v) = run_node(&script) {
        for (i, want) in [(0, 1), (1, 1), (2, 3), (3, 2), (4, 3), (5, 2)] {
            assert_eq!(v[i], serde_json::json!([want]), "{i}");
        }
        assert_eq!(v[6], serde_json::json!([]), "초성만으로는 찾지 않는다");
        assert_eq!(v[7], serde_json::json!(["검토", "막힘", "대기"]));
        assert_eq!(v[8][2], serde_json::json!([5, 13, 12, 11, 10, 9]));
        assert_eq!(v[9], serde_json::json!([10]), "찾을 때는 접지 않는다");
    }
}

#[test]
fn 카드_110_표는_수식이_실행되지_않게_꺼낸다() {
    let js = include_str!("page/work.js");
    let from = js.find("function outRisky(").unwrap();
    let to = js.find("const Work = (() => {").unwrap();
    let script = format!(
        "{}\nconst rows = [['이름', '값'], ['=1+1', '-3,000'], ['+15%', '010-1234-5678'], ['@SUM(A1)', '-cmd|x'], ['\"=2\"', '가,\\n나'], ['\\tx', '-12.5']];\nconst nums = [['01012345678', '110123456789', '0.5', '2026', '0']];\nprocess.stdout.write(JSON.stringify([outTsv(rows), outCsv(rows), outTsv(nums, true), outTsv(nums), outCsv(nums)]));\n",
        &js[from..to]
    );
    if let Some(v) = run_node(&script) {
        assert_eq!(
            v[0],
            "이름\t값\r\n'=1+1\t-3,000\r\n+15%\t010-1234-5678\r\n'@SUM(A1)\t'-cmd|x\r\n'\"=2\"\t가, 나\r\n' x\t-12.5"
        );
        assert_eq!(
            v[1],
            "\u{feff}\"이름\",\"값\"\r\n\"\t=1+1\",\"-3,000\"\r\n\"+15%\",\"010-1234-5678\"\r\n\"\t@SUM(A1)\",\"\t-cmd|x\"\r\n\"\t\"\"=2\"\"\",\"가,\n나\"\r\n\"\t\tx\",\"-12.5\"\r\n"
        );
        assert_eq!(v[2], "'01012345678\t'110123456789\t0.5\t2026\t0");
        assert_eq!(v[3], "01012345678\t110123456789\t0.5\t2026\t0");
        assert_eq!(
            v[4],
            "\u{feff}\"\t01012345678\",\"\t110123456789\",\"0.5\",\"2026\",\"0\"\r\n"
        );
    }
}

#[test]
fn 카드116_화면의_고침이_남아_있다() {
    let app = include_str!("page/app.js");
    assert!(app.contains(r"/^#0*(\d+)$/"));
    assert!(include_str!("page/bots.js").contains("if (!all.length) return null;"));
    assert!(include_str!("page/work.js").contains("rfread"));
    let setup = include_str!("page/setup.js");
    assert!(setup.contains("items.push(hostFold(host, job))"));
    assert!(!app.contains("t('확인하고 완료로 옮기기')"));
    assert!(app.contains("t('{state} · 답 옴'"));
    assert!(app.contains("if (stays && !why && text.length > 140)"));
    assert!(app.contains("class: 'kdev'"));
    assert!(!app.contains("답하지 않은 질문 {n}개가 있습니다"));
}

#[test]
fn 카드120_화면의_고침이_남아_있다() {
    let page = |p| super::page(p).unwrap().1;
    let app = page("/app.js");
    assert!(app.contains("function keepOpen(det, key)"));
    assert!(app.contains("starting.has(cardData.number)") && app.contains("t('시작하는 중')"));
    assert!(app.contains("finally {\n    doneStarting(number);"));
    assert!(app.contains("function shortFolder(path)") && app.contains("onbPathLine(v)"));
    let curator = page("/curator.js");
    assert!(curator.contains("keepOpen(el('details', { class: 'adet' }"));
    assert!(curator.contains("'/api/curator/reopen'"));
    for p in ["/app.js", "/bots.js"] {
        assert!(!page(p).contains("t('폴폴 · 큐레이터')"), "{p}");
        assert!(!page(p).contains("job: t('큐레이터')"), "{p}");
    }
}

#[test]
fn 화면_대본의_맨_위_이름은_겹치지_않는다() {
    let files = [
        include_str!("page/lang.js"),
        include_str!("page/app.js"),
        include_str!("page/bots.js"),
        include_str!("page/approvals.js"),
        include_str!("page/work.js"),
        include_str!("page/setup.js"),
        include_str!("page/schedule.js"),
        include_str!("page/followup.js"),
        include_str!("page/questions.js"),
        include_str!("page/curator.js"),
        include_str!("page/limits.js"),
        include_str!("page/agents.js"),
        include_str!("page/hosting.js"),
        include_str!("page/board.js"),
    ];
    let mut seen = std::collections::HashSet::new();
    for line in files.iter().flat_map(|f| f.lines()) {
        let line = line.strip_prefix("async ").unwrap_or(line);
        let Some(rest) = ["const ", "let ", "var ", "function ", "class "]
            .iter()
            .find_map(|k| line.strip_prefix(k))
        else {
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
            .collect();
        assert!(name.is_empty() || seen.insert(name.clone()), "{name}");
    }
}

#[test]
fn 끝내기는_파이프_요청이_아니다() {
    assert!(super::write_request(super::FINISH_PATH, b"{}").is_none());
}

#[test]
fn 복사하는_줄의_수식_막기() {
    let js = include_str!("page/work.js");
    let part = |from: &str, to: &str| {
        let a = js.find(from).unwrap();
        &js[a..a + js[a..].find(to).unwrap()]
    };
    let guard = part("function outGuard(", "function outHeading(");
    let heading = part("function outHeading(", "function outRows(");
    let risky = part("function outRisky(", "function outDigits(");
    let stop = [
        "=cmd|' /C calc'!A1",
        "=HYPERLINK(\"http://x\",\"y\")",
        "+1+1",
        "@SUM(1,2)",
        "-A1",
        "값\t=1+1",
    ];
    let pass = [
        "= 영업시간 =",
        "- 아메리카노 3,000원",
        "+82 10-0000-0000",
        "@골목카페",
        "오늘 하루 = 행복",
    ];
    let script = format!(
        "{guard}{heading}{risky}\nconst [stop, pass] = {};\nconsole.log(JSON.stringify([stop.filter(s => outGuard(s) === s), pass.filter(s => outGuard(s) !== s)]));",
        serde_json::json!([stop, pass])
    );
    if let Some(v) = run_node(&script) {
        assert_eq!(v, serde_json::json!([[], []]));
    }
    assert!(js.contains("return outGuard(outInline(e));"));
    assert!(js.contains("return outGuard(shown);"));
}

#[test]
fn 빈칸은_한_번만_묻고_채운_글도_수식을_막는다() {
    let js = include_str!("page/work.js");
    let part = |from: &str, to: &str| {
        let a = js.find(from).unwrap();
        &js[a..a + js[a..].find(to).unwrap()]
    };
    let guard = part("function outGuard(", "function outHeading(");
    let heading = part("function outHeading(", "function outRows(");
    let risky = part("function outRisky(", "function outDigits(");
    let blanks = part("function blankEach(", "const Work = (() => {");
    let script = format!(
        r#"{guard}{heading}{risky}{blanks}
const text = '문의: 【가게 전화】 또는 【가게전화】\n전화: 【 】\n- 영업시간: 평일 【 】\n【 】\n【이름】님';
const list = blankList(text).map(b => [b.label, b.n]);
const fill = (s, o) => fillBlanks(s, new Map(Object.entries(o)));
process.stdout.write(JSON.stringify([
  list,
  fill(text, {{ 'w:가게전화': '02-123-4567', 'w:이름': '  ' }}),
  fill('【a】\n- 【a】\n표\t【a】\n값 【a】', {{ 'w:a': '=1+1' }}),
  fill('【a】 【b】', {{ 'w:a': '$& $1 【b】', 'w:b': '둘' }}),
  fill("'=SUM(A1)\n【a】", {{ 'w:a': '여러\n줄\t값' }}),
  fill("'-cmd|x\t【a】", {{ 'w:a': '@SUM(1)' }}),
]));
"#
    );
    if let Some(v) = run_node(&script) {
        assert_eq!(
            v[0],
            serde_json::json!([
                ["가게 전화", 2],
                ["전화", 1],
                ["영업시간 평일", 1],
                ["", 1],
                ["이름", 1]
            ])
        );
        assert_eq!(
            v[1],
            "문의: 02-123-4567 또는 02-123-4567\n전화: 【 】\n- 영업시간: 평일 【 】\n【 】\n【이름】님"
        );
        assert_eq!(v[2], "'=1+1\n- =1+1\n표\t'=1+1\n값 =1+1");
        assert_eq!(v[3], "$& $1 【b】 둘");
        assert_eq!(v[4], "'=SUM(A1)\n여러 줄 값");
        assert_eq!(v[5], "'-cmd|x\t'@SUM(1)");
    }
}

#[test]
fn 카드_198_돌리지_못한_시험을_이어_맡길_담당() {
    let js = include_str!("page/app.js").replace("\r\n", "\n");
    let cut = |from: &str| -> &str {
        let at = js.find(from).unwrap_or_else(|| panic!("{from}가 없다"));
        &js[at..at + js[at..].find("\n}\n").unwrap() + 3]
    };
    let line = |from: &str| -> &str {
        let at = js.find(from).unwrap_or_else(|| panic!("{from}가 없다"));
        &js[at..at + js[at..].find('\n').unwrap()]
    };
    let (mark, runner, strip) = (
        cut("function runMark("),
        cut("function runnerFor("),
        cut("function mdNoComments("),
    );
    let cuts = cut("function mdCutComments(").to_string() + cut("function mdRuns(");
    let quote = line("const MD_QUOTE = ");
    let (re, fence, no) = (
        line("const RUN_MARK = "),
        line("const MD_FENCE = "),
        line("const NOT_CARD_ROLES = "),
    );
    let script = format!(
        r#"const CLOSED = new Set(['완료', '취소']);
const roleName = r => r;
{re}
{fence}
{quote}
{cuts}
{no}
{strip}
{mark}
{runner}
const r = (role, run) => ({{ role, effective: {{ run }} }});
const all = [r('secretary', true), r('기획', false), r('테스트', true), r('개발', true)];
const who = (c, list) => {{ const v = runnerFor(c, list); return v ? v.role : null; }};
const c = {{ service: '퍼즐앱', state: '진행', role: '기획' }};
console.log(JSON.stringify([
  who(c, all), who({{ ...c, role: '' }}, all), who({{ ...c, role: '개발' }}, all), who({{ ...c, service: '' }}, all),
  who({{ ...c, state: '완료' }}, all), who(c, all.slice(0, 2)), who(c, all.slice(0, 3)), who(c, []),
  runMark('고쳤습니다.\n<!-- needs-run: npm  test -->\n<!-- result: 고침 -->'), runMark('고쳤습니다.\n<!-- result: 고침 -->'),
  runMark('```\n<!-- needs-run: 가 -->\n```'),
]));"#
    );
    if let Some(v) = run_node(&script) {
        assert_eq!(
            v,
            serde_json::json!([
                "개발",
                "개발",
                null,
                null,
                null,
                null,
                "테스트",
                null,
                "npm test",
                "",
                ""
            ])
        );
    }
    let left = cut("function runLeft(");
    let send = &left[left.find("send: ").unwrap()..];
    assert!(!send.contains("what"), "{send}");
}

#[test]
fn 카드_138_예고뿐인_답과_검토_역할과_이어받기() {
    let js = include_str!("page/app.js").replace("\r\n", "\n");
    let cut = |from: &str| -> &str {
        let at = js.find(from).unwrap_or_else(|| panic!("{from}가 없다"));
        &js[at..at + js[at..].find("\n}\n").unwrap() + 3]
    };
    let announce = cut("const ANNOUNCE = ");
    let review = cut("function reviewRoleOf(");
    let script = format!(
        r#"const Work = {{ drafts: x => x.includes('```send') ? ['d'] : [], plainOf: x => x.replace(/<!--[\s\S]*?-->/g, '') }};
const NOT_CARD_ROLES = new Set(['curator', 'hr', 'secretary']);
{announce}
{review}
const one = (text, tools) => onlyAnnounced({{ texts: [text], tools }});
const roles = [{{ file: 'f', role: 'developer', title: '개발 담당' }}, {{ file: 'f', role: 'reviewer', title: '검토 담당' }}, {{ file: 'f', role: 'secretary', title: '비서 검토' }}];
console.log(JSON.stringify([
  one('코드 확인과 시험 추가, 완료 조건 제안을 마쳤고 이제 결과를 정리합니다.', true),
  one('결과 파일 작성과 완료 조건 제안을 마쳤고, 이제 검토 내용을 정리해 답합니다.', true),
  one('코드 확인과 시험 추가를 마쳤고 이제 결과를 정리합니다.', false),
  one('네, 그 파일은 지워도 됩니다.', true),
  one('끝 날짜가 빠지던 원인을 고치고 시험 2개를 더했습니다. 이제 정리합니다.', true),
  one('drafts/안내.md를 만들었고 이제 정리합니다.', true),
  one('어느 쪽으로 정리해 드릴까요?', true),
  one('이제 정리합니다.\n<!-- ask -->', true),
  one('회사 규칙 제안을 올렸습니다. 승인하는 분이 누르면 적용됩니다.', true),
  one('비운 양은 모두 308리터입니다. 세 파일을 끝까지 읽었고, 이제 답을 정리합니다.', true),
  one('시작.md부터 마지막 장까지 읽었으며, 이제 결과를 정리해 드립니다.', true),
  one('정리 파일을 만들었고, 지금 결과를 알려 드리려던 참입니다.', true),
  one('부품은 베어링(19만 원)과 패킹(14만 원)이고, 합계는 33만 원입니다.', true),
  one('이제 결과를 정리해 드립니다. 표는 결과.md에 있습니다.', true),
  one('63분입니다. 이제 결과를 정리합니다.\n<!-- result: 63분 -->', true),
  reviewRoleOf(roles, 'developer'),
  reviewRoleOf(roles, 'reviewer'),
  reviewRoleOf([...roles, {{ file: 'f', role: 'qa', title: '코드 리뷰' }}], 'developer'),
]));"#
    );
    if let Some(v) = run_node(&script) {
        assert_eq!(
            v,
            serde_json::json!([
                true, true, false, false, false, false, false, false, false, true, true, true,
                false, false, false, "reviewer", "", ""
            ])
        );
    }
    let follow = cut("function followCard(");
    assert!(follow.contains("service: c.service || '', role: c.role || ''"));
    let open = cut("function openNewCard(");
    assert!(open.contains("$('nc-svc').value = fill.service || '';"));
    assert!(open.contains("fillRoles($('nc-role'), carry.role || '');"));
    let finish = cut("function finishBox(");
    assert!(finish.find("shortAnswer(answer)").unwrap() < finish.find("받고 끝내기").unwrap());
}

#[test]
fn 카드_173_덜_온_답은_어느_대화에서나_이어서_받는다() {
    let js = include_str!("page/app.js").replace("\r\n", "\n");
    let cut = |from: &str| -> &str {
        let at = js.find(from).unwrap_or_else(|| panic!("{from}가 없다"));
        &js[at..at + js[at..].find("\n}\n").unwrap() + 3]
    };
    let parts: String = [
        "function looksUnfinished(",
        "const ANNOUNCE = ",
        "function waitsReply(",
        "function markedAsk(",
        "function looksAsking(",
        "function shortAnswer(",
        "function moreButton(",
        "function renderShort(",
    ]
    .map(cut)
    .concat();
    let script = format!(
        r#"const t = x => x;
const Work = {{ drafts: x => x.includes('```send') ? ['d'] : [], plainOf: x => x.replace(/<!--[\s\S]*?-->/g, '') }};
let items = [];
const log = {{ querySelector: s => items.find(x => s.endsWith('li.' + x.cls)) || null }};
const $ = () => log;
const el = (tag, a, ...kids) => ({{ tag, cls: a.class, dataset: {{ key: a['data-key'] }}, kids, on: {{}},
  addEventListener(k, f) {{ this.on[k] = f; }}, remove() {{ items = items.filter(x => x !== this); }} }});
const showFinish = li => items.push(li);
const running = new Set();
const CLOSED = new Set(['완료', '취소']);
const cardOwns = () => true;
const sending = new Map();
const sent = [];
const sendAsPerson = x => sent.push(x);
let answer = null;
{parts}
const one = text => {{ const s = shortAnswer({{ texts: [text], tools: true }}); return s ? s.label : null; }};
const six = [
  '투자자용 12월 지표 초안을 만들어 두었고, 지금 보낼 글과 확인할 점을 정리하고 있습니다.',
  '검토 결과를 카드에 적었고, 이제 결과를 정리해 알려 드리겠습니다.',
  '결과 파일 작성과 완료 조건 제안을 마쳤고, 이제 검토 내용을 정리해 답합니다.',
  '코드 확인과 시험 추가, 완료 조건 제안을 마쳤고 이제 결과를 정리합니다.',
  '검토 결과를 카드 기록에 적었고, 이제 판정을 정리해 알려 드립니다.',
  '화면 캡처가 끝나지 않아 중단했고, 파일 내용을 기준으로 판정을 정리합니다.',
].map(one);
const english = [
  "The plan is done, and I'm putting the answer together now.",
  "Saving is done. I'm now writing up the handoff for the reviewer.",
  "The page is checked at both widths; I’m writing up the result now.",
  "The review is recorded on the card. Now summarizing the findings.",
  "The files are saved, and I'll summarize the result.",
].map(one);
const whole = '레벨 수와 연말 이벤트 포함 여부는 확인했고, 이제 세 줄로 답합니다.\n\n' + '- 이번 판에는 새 레벨이 들어갑니다. 연말 이벤트는 빼기로 정리했습니다.\n'.repeat(5);
const fine = [whole, '파일을 모두 읽었고 합은 1951입니다.', '네, 지워도 됩니다.', '이제 정리합니다.\n<!-- ask -->', '어느 쪽으로 할까요?',
  'The page now reports the right total.', 'Yes, you can delete it now.', 'Done. The notice is saved and ready to send.',
  "I'll write the tests if you want them.", 'The summary is in the handoff note.'].map(one);
const shown = (kind, c) => {{ renderShort(c, 7, kind); return items.length; }};
answer = {{ node: 7, ledger: 3, li: {{ isConnected: true }}, texts: ['검토 결과를 카드에 적었고, 이제 결과를 정리해 알려 드리겠습니다.'], tools: true }};
const where = [shown(null, null), shown(null, {{ state: '진행' }}), shown('done', {{ state: '검토' }}), shown('finish', {{ state: '진행' }}), shown(null, {{ state: '취소' }}), shown(null, null)];
const quiet = sent.length;
items[0].kids[0].kids[1].kids[0].on.click();
sending.set(7, {{}});
const after = shown(null, null);
sending.delete(7);
answer = null;
console.log(JSON.stringify([six, english, fine, where, quiet, sent, after, shown(null, null)]));"#
    );
    if let Some(v) = run_node(&script) {
        let got = "이어서 받기";
        assert_eq!(
            v,
            serde_json::json!([
                ["마저 해 달라고 하기", got, got, got, got, got],
                [got, got, got, got, got],
                [null, null, null, null, null, null, null, null, null, null],
                [1, 1, 1, 0, 0, 1],
                0,
                ["앞의 일은 다시 하지 말고 결과를 끝까지 답해 주세요."],
                0,
                0
            ])
        );
    }
    assert!(cut("function renderFinish(").contains("renderShort(c, node, kind);"));
}

#[test]
fn 카드_194_일은_셋까지_함께_돌고_넘치면_줄을_선다() {
    let js = super::page("/app.js").unwrap().1;
    let at = js.find("const SEND_MAX = 3;").unwrap();
    let end = at + js[at..].find("\n})();\n").unwrap() + 6;
    let slots = &js[at..end];
    let script = format!(
        r#"const held = new Map(), wait = new Map();
const navigator = {{ locks: {{ request(name, opts, cb) {{
  return new Promise((done, fail) => {{
    const run = async () => {{ held.set(name, 1); await cb({{ name }}); held.delete(name); done(); const q = wait.get(name) || []; if (q.length) q.shift()(); }};
    if (!held.has(name)) return run();
    if (opts.ifAvailable) return done(cb(null));
    const q = wait.get(name) || []; wait.set(name, q); q.push(run);
    opts.signal.addEventListener('abort', () => {{ const i = q.indexOf(run); if (i >= 0) {{ q.splice(i, 1); fail(new Error('abort')); }} }});
  }});
}} }} }};
{slots}
const log = [], free = {{}};
const go = k => Slots.take(k, () => log.push('wait ' + k)).then(f => {{ log.push((f ? 'run ' : 'drop ') + k); free[k] = f; }});
const tick = () => new Promise(r => setTimeout(r, 5));
(async () => {{
  for (const k of ['a', 'b', 'c', 'd', 'e', 'f']) {{ go(k); await tick(); }}
  Slots.drop('e'); await tick();
  free.b(); await tick();
  log.push('left ' + Slots.waiting());
  free.a(); await tick();
  free.c(); await tick(); go('g'); await tick();
  console.log(JSON.stringify(log));
}})();"#
    );
    if let Some(v) = run_node(&script) {
        assert_eq!(
            v,
            serde_json::json!([
                "run a", "run b", "run c", "wait d", "wait e", "wait f", "drop e", "run d",
                "left 1", "run f", "run g"
            ])
        );
    }
}

#[test]
fn 카드_138_누름의_몸통은_모르는_칸을_받지_않는다() {
    use super::{PutInUndoBody, SeenBody};
    let undo = |s: &str| serde_json::from_str::<PutInUndoBody>(s).is_ok();
    assert!(undo(r#"{"number":1,"merge":"a"}"#));
    assert!(!undo(r#"{"number":1,"merge":"a","force":true}"#));
    let seen = |s: &str| serde_json::from_str::<SeenBody>(s).is_ok();
    assert!(seen(r#"{"number":1,"text":"a"}"#));
    assert!(!seen(r#"{"number":1,"text":"a","who":"b"}"#));
}

#[test]
fn 카드_133_근거와_합치기와_무게() {
    let cur = include_str!("page/curator.js").replace("\r\n", "\n");
    let en = include_str!("../../../dendra-core/lang/en/web.json");
    let body = |name: &str| -> String {
        let at = cur.find(name).unwrap_or_else(|| panic!("{name}가 없다"));
        let rest = &cur[at..];
        rest[..rest.find("\n  }\n").unwrap_or(rest.len())].to_string()
    };
    let rule = body("function ruleItem(");
    assert!(rule.contains("t('앞 답에서 에이전트가 쓴 문장:')"));
    assert!(rule.contains("t('그 답에 사람이 한 대답:')"));
    let join = body("function combineItem(");
    assert!(join.contains("(c.lines || []).map("));
    assert!(join.contains("act('/api/curator/confirm', body,"));
    assert!(join.contains("typedConfirm("));
    assert!(!join.contains("innerHTML"));
    assert!(cur.contains("if ((it.change || {}).type === 'combine') return combineItem(it);"));
    let weight = body("function weightLine(");
    assert!(weight.contains("el('details', { class: 'weight' }"));
    assert!(!weight.contains("innerHTML") && !weight.contains("warn"));
    assert!(cur.contains("weightLine(view.weight),"));
    for k in [
        "앞 답에서 에이전트가 쓴 문장:",
        "그 답에 사람이 한 대답:",
        "한 줄로 합치기",
        "그대로 두기",
        "일 하나에 우리 회사 지식이 약 {tokens}토큰 실립니다 (규칙 {rules}줄, 수첩 {facts}줄, 끝낸 일 {done}건)",
    ] {
        assert!(en.contains(&format!("\"{k}\":")), "{k}");
    }
}

#[test]
fn 이어진_곳_목록은_켠_것만_보낸다() {
    let js = include_str!("page/curator.js").replace("\r\n", "\n");
    assert!(js.contains("if ((it.change || {}).type === 'links') return linksItem(it);"));
    assert!(js.contains(
        "post('/api/curator/decide', approve ? { id: it.id, approve, confirm, links: links.keys() }"
    ));
    assert!(js.contains("if (old != null) body.links = links.keys();"));
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .map_or(true, |o| !o.status.success())
    {
        eprintln!("node가 없어 건너뛴다");
        return;
    }
    let from = js.find("const linkOff = new Set();").unwrap();
    let to = js.find("function linksItem(it) {").unwrap();
    let code = format!(
        r#"const t = (s, v) => s.replace(/\{{(\w+)\}}/g, (_, k) => v[k]);
const el = (tag, attrs, ...kids) => ({{ tag, ...attrs, kids: kids.filter(Boolean), on: {{}}, addEventListener(n, f) {{ this.on[n] = f; }} }});
const linkOn2 = null;
{}
const rows = [
  {{ key: 'a', kind: 'certain', place: 'p', old: 'o', new: 'n' }},
  {{ key: 'b', kind: 'model', place: 'p', old: 'o', new: 'n' }},
  {{ key: 'c', kind: 'unsure', place: 'p', old: 'o', new: 'n' }},
  {{ key: '', kind: 'apart', place: 'p', old: 'o' }},
  {{ key: '', kind: 'locked', place: 'p', old: 'o' }},
];
const list = linkList({{ id: 1, links: rows }});
const text = JSON.stringify(list.el);
process.stdout.write(JSON.stringify({{ keys: list.keys(), count: list.count, boxes: (text.match(/"checkbox"/g) || []).length, apart: text.includes('따로 정한 값') }}));
"#,
        &js[from..to]
    );
    let dir = std::env::temp_dir().join(format!("dendra-links-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("links.js");
    std::fs::write(&file, code).unwrap();
    let o = std::process::Command::new("node")
        .arg(&file)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["keys"], serde_json::json!(["a", "b"]));
    assert_eq!(v["count"], 3);
    assert_eq!(v["boxes"], 3);
    assert_eq!(v["apart"], true);
}

#[test]
fn 카드_161의_화면_고침() {
    let page = |p| super::page(p).unwrap().1.replace("\r\n", "\n");
    let app = page("/app.js");
    assert!(app.contains("!isLeadReview(id) && !isHrPlan(id)"));
    assert!(app.contains("return nodeName(nodeById.get(e.node_id));"));
    assert!(app.contains("if (Split.waiting(c)) return has ? 'wait' : null;"));
    assert!(app.contains("t('다음 차례가 남아 있습니다.')"));
    assert!(
        page("/split.js")
            .contains("if (node != null && chatNode === node) await loadHistory(node);")
    );
    assert!(app.contains("if (!blankValue(st.values.get(b.key))) n++;"));
    assert!(app.contains("document.dispatchEvent(new Event('dendra:newcard'));"));
    assert!(app.contains("if (typeof closePersonal === 'function') closePersonal();\n  document"));
    for (file, close) in [
        ("/questions.js", "closeBox"),
        ("/team.js", "closeBox"),
        ("/curator.js", "closeBook"),
    ] {
        let line = format!("document.addEventListener('dendra:newcard', {close});");
        assert!(page(file).contains(&line), "{file}");
    }
    assert!(app.contains("window.Curator.carded(from, c.number)"));
    assert!(page("/curator.js").contains("/api/curator/linkscard"));
    assert!(app.contains("t('기다리는 것: {what}', { what: c.waiting })"));
    assert!(app.contains("post('/api/card/move', { number: c.number, to: '대기' })"));
}

#[test]
fn 하는_일_저장은_열쇠가_있어야_하고_글만_받는다() {
    let (server, _fake, _onb) = start_onboard();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let post = |headers: &[&str], body: &str| {
        send(
            port,
            "POST",
            "/api/my-work",
            Some(&host),
            headers,
            Some(body),
        )
    };
    assert_eq!(
        post(&[w.cookie.as_str(), o.as_str(), JSON], r#"{"work":"개발"}"#).status,
        401
    );
    for bad in [r#"{}"#, r#"{"work":"개발","name":"남"}"#] {
        assert_eq!(post(&api, bad).status, 400, "{bad}");
    }
    let g = get(port, "/api/my-work", Some(&host), &w.api());
    assert!(g.body.contains("\"my_work\""), "{}", g.body);
}

#[test]
fn 문서_넣기는_열쇠가_있어야_하고_모르는_칸은_거절한다() {
    let (server, _fake, _onb) = start_onboard();
    let port = server.port;
    let host = format!("127.0.0.1:{port}");
    let w = login(&server);
    let o = origin(port);
    let api = [w.cookie.as_str(), w.key.as_str(), o.as_str(), JSON];
    let post = |path: &str, headers: &[&str], body: &str| {
        send(port, "POST", path, Some(&host), headers, Some(body))
    };
    let add = r#"{"name":"","data":"67CA7Iah67mE"}"#;
    assert_eq!(
        post(
            "/api/curator/fill/add",
            &[w.cookie.as_str(), o.as_str(), JSON],
            add
        )
        .status,
        401
    );
    assert_eq!(
        post(
            "/api/curator/fill/add",
            &[w.cookie.as_str(), w.key.as_str(), JSON],
            add
        )
        .status,
        403
    );
    for (path, bad) in [
        (
            "/api/curator/fill/add",
            r#"{"name":"","data":"","path":"C:\\x"}"#,
        ),
        ("/api/curator/fill/start", r#"{"force":true}"#),
        ("/api/curator/fill/put", r#"{"picks":[{"id":1,"by":"남"}]}"#),
        ("/api/curator/fill/nothing", r#"{}"#),
    ] {
        assert_eq!(post(path, &api, bad).status, 400, "{path} {bad}");
    }
    let big = format!(r#"{{"name":"a.txt","data":"{}"}}"#, "A".repeat(600 * 1024));
    assert_eq!(post("/api/curator/fill/add", &api, &big).status, 200);
}

#[test]
fn 카드_200_고칠_카드의_제목은_짧고_남은_줄은_아래에_있다() {
    let js = include_str!("page/curator.js").replace("\r\n", "\n");
    let at = js.find("  function fixAsk(").unwrap();
    let ask = &js[at..at + js[at..].find("\n  }\n").unwrap() + 5];
    let script = format!(
        r#"const t = (s, a) => s.replace(/\{{(\w+)\}}/g, (_, k) => a[k]);
{ask}
const c = {{ type: 'links', old: '한 판은 90초', new: '한 판은 60초 안에 끝나게 만든다. '.repeat(4) }};
const own = [{{ place: '초안 "가 나"', old: '- 90초 안에' }}, {{ place: '초안 "다"', old: '- 90초 기준' }}];
const d = fixAsk(c, own, 'draft');
console.log(JSON.stringify([
  d.title.startsWith('한 판은 60초') && d.title.endsWith('… · 초안에 남은 옛 말 고치기') && [...d.title].length < 70,
  d.body.includes('옛 말: 한 판은 90초 / 새 말: ' + c.new) && d.body.endsWith('- 초안 "가 나": - 90초 안에\n- 초안 "다": - 90초 기준'),
  fixAsk({{ ...c, new: '60초' }}, [own[1]], 'locked').title,
  fixAsk({{ type: 'facts' }}, [own[1]], 'locked'),
]));"#
    );
    if let Some(v) = run_node(&script) {
        assert_eq!(
            v,
            serde_json::json!([
                true,
                true,
                "60초 · 초안 \"다\"에 남은 옛 말 고치기",
                {"title": "초안 \"다\"의 옛 말 고치기: - 90초 기준"}
            ])
        );
    }
}

#[test]
fn 카드_208_짐작보다_먼저_눌러도_보낸다() {
    let js = include_str!("page/followup.js").replace("\r\n", "\n");
    let part = |from: &str| {
        let at = js.find(from).unwrap();
        &js[at..at + js[at..].find("\n  }\n").unwrap() + 5]
    };
    let at = js.find("  const wants = ").unwrap();
    let wants = &js[at..at + js[at..].find('\n').unwrap()];
    let at = js.find("  const FIX = ").unwrap();
    let fix = &js[at..at + js[at..].find('\n').unwrap()];
    let (say, named, typed, guess, pick) = (
        part("  function say("),
        part("  function named("),
        part("  function typed("),
        part("  function guess("),
        part("  function mustPick("),
    );
    let script = format!(
        r#"const t = (s, a) => s; const CODE = /배포/;
const mk = () => ({{ value: '', hidden: true, kids: [], replaceChildren(...k) {{ this.kids = k; }}, querySelector: () => ({{ focus() {{}} }}), addEventListener() {{}} }});
const box = {{ 'nc-svc': mk(), 'nc-title': mk(), 'nc-svc-hint': mk() }};
const $ = id => box[id]; const el = () => mk(); const hint = () => $('nc-svc-hint');
let names = ['가', '나'], touched = false, filled = '', held = null, sent = 0;
{fix}
{say}
{named}
{typed}
{wants}
{guess}
{pick}
const out = [];
$('nc-title').value = '화요일 배포 차례';
out.push(mustPick('화요일 배포 차례', () => {{ sent += 1; }}));
guess(null);
out.push([sent, hint().hidden]);
guess('가');
out.push([sent, $('nc-svc').value, hint().hidden]);
guess('가');
out.push(sent);
names = ['창고앱', '안내 자료'];
const go = x => {{ $('nc-svc').value = ''; filled = ''; touched = false; $('nc-title').value = x; typed(); return $('nc-svc').value; }};
out.push([go('안내자료 장애 기록에 남은 날짜 고쳐줘'), go('안내자료에 적힌 날짜가 며칠이야?'), go('창고앱이랑 안내자료 둘 다 고쳐줘')]);
go('안내자료 배포 순서 고쳐줘'); guess('창고앱');
out.push([$('nc-svc').value, mustPick('안내자료 배포 순서 고쳐줘', () => {{}})]);
console.log(JSON.stringify(out));"#
    );
    if let Some(v) = run_node(&script) {
        assert_eq!(
            v,
            serde_json::json!([
                true,
                [0, false],
                [1, "가", true],
                1,
                ["안내 자료", "", ""],
                ["안내 자료", false]
            ])
        );
    }
}

#[test]
fn 카드_211_초안_이름은_데몬과_화면이_같다() {
    let js = include_str!("page/work.js").replace("\r\n", "\n");
    let at = js.find("  function draftTitle(").unwrap();
    let part = &js[at..at + js[at..].find("\n  }\n").unwrap() + 5];
    let stems: Vec<&str> = crate::words::DRAFTS.iter().map(|d| d.0).collect();
    let script = format!(
        "const t = (s, a) => a.name;\n{part}\nconsole.log(JSON.stringify({}.map(x => draftTitle('drafts/' + x + '.md'))));",
        serde_json::to_string(&stems).unwrap()
    );
    if let Some(v) = run_node(&script) {
        let want: Vec<String> = stems.iter().map(|s| crate::words::draft_name(s)).collect();
        assert_eq!(v, serde_json::json!(want));
    }
}

#[test]
fn 카드_216_답하면_화면이_이어_간다() {
    let js = include_str!("page/split.js").replace("\r\n", "\n");
    let at = js.find("  const asksBack = ").unwrap();
    let part = &js[at..at + js[at..].find("\n  }\n").unwrap() + 5];
    let script = format!(
        r#"let goes = true, stop = 5; const went = [];
const views = new Map([[7, {{ stages: [{{ node: 5 }}, {{ node: 6 }}] }}]]), cards = [{{ number: 7 }}];
const load = async () => ({{ goes }}), stoppedAt = () => stop, run = (c, plan) => went.push([c.number, plan]);
{part}
(async () => {{
  await answered(5, '그게 무슨 뜻이야?');
  await answered(6, '네가 권한 대로 해줘');
  await answered(99, '네가 권한 대로 해줘');
  goes = false; await answered(5, '네가 권한 대로 해줘');
  const before = went.length;
  goes = true; await answered(5, '네가 권한 대로 해줘');
  console.log(JSON.stringify([before, went]));
}})();"#
    );
    if let Some(v) = run_node(&script) {
        assert_eq!(v, serde_json::json!([0, [[7, false]]]));
    }
}
